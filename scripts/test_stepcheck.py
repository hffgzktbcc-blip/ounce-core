"""stepcheck: the driver's pure logic, the C core's self-test, and the whole driver against a stand-in for the native tool."""
import gzip
import json
import os
import shutil
import stat
import struct
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "scripts" / "verify"))
import stepcheck as sc  # noqa: E402

BASIC_MATH = ROOT / "tests" / "linux-elf" / "bin" / "basic_math.elf"


def ounce_core():
    """The binary named by OUNCE_CORE, else a cargo build in this tree; None skips the tests that need it."""
    for cand in (os.environ.get("OUNCE_CORE"), ROOT / "target" / "release" / "ounce-core", ROOT / "target" / "debug" / "ounce-core"):
        if cand and Path(cand).is_file():
            return str(cand)
    return None


class PureLogicTests(unittest.TestCase):
    def test_short_runs_are_compared_in_full(self):
        self.assertEqual(sc.plan_windows(69), [(0, 69)])
        self.assertEqual(sc.plan_windows(65536), [(0, 65536)])

    def test_long_runs_get_first_last_and_evenly_spaced_windows(self):
        w = sc.plan_windows(7_774_851)
        self.assertEqual(len(w), 8)
        self.assertEqual(w[0], (0, 16384))
        self.assertEqual(w[-1], (7_774_851 - 16384, 16384))
        self.assertTrue(all(b[0] - a[0] > 16384 for a, b in zip(w, w[1:])))
        self.assertTrue(all(skip + length <= 7_774_851 for skip, length in w))

    def test_initial_sp_formula_is_16_byte_aligned_and_grows_with_argv(self):
        a = sc.emu_initial_sp(["basic_math.elf"])
        self.assertEqual(a % 16, 0)
        self.assertLess(a, sc.EMU_STACK_TOP)
        self.assertLessEqual(sc.emu_initial_sp(["basic_math.elf" + "x" * 40]), a - 32)
        self.assertLess(sc.emu_initial_sp(["a", "b"]), sc.EMU_STACK_TOP)

    def test_add_candidates(self):
        add_imm = 0x91000421  # add x1, x1, #1
        self.assertTrue(sc.is_add_sub_candidate(add_imm))
        self.assertFalse(sc.is_add_sub_candidate(0x910003FD))  # add x29, sp, #0: SUB of 0 is the same
        self.assertFalse(sc.is_add_sub_candidate(0xD1000421))  # already a sub
        self.assertFalse(sc.is_add_sub_candidate(0xB1000421))  # adds sets flags
        self.assertFalse(sc.is_add_sub_candidate(0x910003FF))  # destination sp
        self.assertTrue(sc.is_add_sub_candidate(0x8B020020))  # add x0, x1, x2
        self.assertFalse(sc.is_add_sub_candidate(0x8B220020))  # add x0, x1, w2, uxtb (extended register)
        self.assertFalse(sc.is_add_sub_candidate(0xAA0203E0))  # mov x0, x2

    def test_vaddr_to_offset_and_candidates_on_a_real_elf(self):
        elf = BASIC_MATH.read_bytes()
        entry = struct.unpack_from("<Q", elf, 24)[0]
        off = sc.vaddr_to_offset(elf, entry)
        self.assertIsNotNone(off)
        self.assertIsNone(sc.vaddr_to_offset(elf, 0x10))
        steps = [{"i": 0, "pc": hex(entry), "opcode": f"{struct.unpack_from('<I', elf, off)[0]:#010x}", "regs": {"x0": "0x1"}}]
        self.assertIsInstance(sc.corruption_candidates(steps, elf), list)
        # an opcode that does not match the file is never a candidate
        steps[0]["opcode"] = "0x91000421"
        self.assertEqual(sc.corruption_candidates(steps, elf), [])


class CoreSelfTest(unittest.TestCase):
    def test_c_core_selftest(self):
        cc = shutil.which("cc")
        if not cc:
            self.skipTest("no C compiler")
        with tempfile.TemporaryDirectory() as d:
            exe = Path(d) / "stepcheck_test"
            tools = ROOT / "tools" / "stepcheck"
            subprocess.run([cc, "-std=gnu11", "-O2", "-Wall", "-Wextra", "-Werror", "-o", str(exe), str(tools / "stepcheck_test.c")], check=True)
            p = subprocess.run([str(exe), "selftest"], capture_output=True, text=True)
            self.assertEqual(p.returncode, 0, p.stderr)


FAKE_TOOL = """#!{python}
# Stand-in for tools/stepcheck/stepcheck: records the windows with the emulator, so the driver can be run on any host.
import os, subprocess, sys
args, windows, i = sys.argv[1:], [], 0
while args[i].startswith("--"):
    if args[i] == "--window":
        windows.append(args[i + 1])
    i += 2
elf = args[i]
for w in windows:
    skip, length, out = w.split(":", 2)
    env = dict(os.environ, OUNCE_TRACE_SUMMARY=out, OUNCE_TRACE_STEPS=length, OUNCE_TRACE_SKIP=skip, OUNCE_TRACE_STATE_FILE=out + ".state")
    p = subprocess.run([os.environ["FAKE_OC"], "run-elf", elf, "--cpu=interpreter"], env=env, capture_output=True)
import re
sys.stdout.buffer.write(p.stdout)
n = int(re.search(rb"instructions=(\\d+)", p.stderr).group(1))
sys.stderr.write(f"stepcheck: steps={{n}} exit={{p.returncode}}\\n")
"""


@unittest.skipUnless(ounce_core(), "needs a built ounce-core (cargo build)")
class DriverTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.work = Path(self.tmp.name)
        self.tool = self.work / "fake-stepcheck"
        self.tool.write_text(FAKE_TOOL.format(python=sys.executable))
        self.tool.chmod(self.tool.stat().st_mode | stat.S_IXUSR)
        os.environ["FAKE_OC"] = ounce_core()

    def tearDown(self):
        self.tmp.cleanup()

    def test_driver_reports_identical_and_catches_a_corrupted_copy(self):
        lines = []
        emu = sc.Emulator(ounce_core())
        r = sc.check_program(emu, self.tool, "basic_math", BASIC_MATH, self.work, lines.append)
        self.assertEqual(r["verdict"], "match", r)
        self.assertEqual(r["compared_steps"], r["emulator_instructions"])
        self.assertTrue(r["stdout_equal"] and r["exit_equal"] and r["steps_equal"])
        with gzip.open(self.work / "basic_math" / "native-0.json.gz") as f:
            (self.work / "ref.json").write_bytes(f.read())
        neg = sc.negative_control(emu, self.work / "ref.json", self.work, lines.append, elf_src=BASIC_MATH)
        self.assertEqual(neg["verdict"], "detected", neg)
        self.assertEqual(neg["field"], "opcode")  # the trace records the opcode word, so the patch shows there first
        self.assertEqual(neg["old_opcode"][:4], "0x91")  # an ADD became ...
        self.assertEqual(neg["new_opcode"][:4], "0xd1")  # ... the matching SUB

    def test_initial_sp_formula_and_state_hash_match_the_emulator(self):
        cc = shutil.which("cc")
        if not cc:
            self.skipTest("no C compiler")
        exe = self.work / "stepcheck_test"
        subprocess.run([cc, "-std=gnu11", "-O2", "-o", str(exe), str(ROOT / "tools" / "stepcheck" / "stepcheck_test.c")], check=True)
        shutil.copy(BASIC_MATH, self.work / "basic_math.elf")
        env = dict(os.environ, OUNCE_TRACE_SUMMARY=str(self.work / "t.json"), OUNCE_TRACE_STEPS="1",
                   OUNCE_TRACE_STATE_FILE=str(self.work / "state"))
        subprocess.run([ounce_core(), "run-elf", "basic_math.elf", "--cpu=interpreter"], cwd=self.work, env=env, capture_output=True, check=False)
        entry = struct.unpack_from("<Q", BASIC_MATH.read_bytes(), 24)[0]
        sp = sc.emu_initial_sp(["basic_math.elf"])
        got = subprocess.run([str(exe), "hash", str(entry), str(sp)], capture_output=True, text=True, check=True).stdout.strip()
        self.assertEqual(got, (self.work / "state").read_text().strip())

    def test_traces_of_two_different_programs_are_a_divergence(self):
        emu = sc.Emulator(ounce_core())
        for name, prog in (("a", ROOT / "tests" / "linux-elf" / "bin" / "lse_kat.elf"), ("b", BASIC_MATH)):
            env = dict(os.environ, OUNCE_TRACE_SUMMARY=str(self.work / f"{name}.json"), OUNCE_TRACE_STEPS="500")
            subprocess.run([ounce_core(), "run-elf", str(prog), "--cpu=interpreter"], env=env, capture_output=True, check=False)
        rc, _, msg = emu.trace_diff(self.work / "a.json", self.work / "a.json")
        self.assertEqual(rc, 0, msg)
        rc, summary, msg = emu.trace_diff(self.work / "a.json", self.work / "b.json")
        self.assertEqual(rc, 1, msg)
        self.assertFalse(summary["match"])


if __name__ == "__main__":
    unittest.main()
