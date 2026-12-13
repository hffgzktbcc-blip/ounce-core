"""bench/vs_qemu.sh: the parity reference must be independent, or the run must fail/label as self-comparison.

The 12 Dec benchmark rule: the script must not silently compare the engines against the interpreter when neither a
native AArch64 host nor qemu-aarch64 is available, because the engines share one decoder. These tests exercise the
fail-fast branch only; the labelled self-comparison path needs a real binary, Zig and an ELF build, so it is verified
by hand (see the PR log) rather than here.
"""
import os
import platform
import shutil
import subprocess
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SCRIPT = ROOT / "scripts" / "bench" / "vs_qemu.sh"


def _has_independent_reference():
    if shutil.which("qemu-aarch64"):
        return True
    return platform.system() == "Linux" and platform.machine() in ("aarch64", "arm64")


class BenchVsQemuReferenceTests(unittest.TestCase):
    def test_help_documents_the_self_comparison_opt_in(self):
        out = subprocess.run(["bash", str(SCRIPT), "--help"], capture_output=True, text=True)
        self.assertEqual(out.returncode, 0, out.stderr)
        self.assertIn("--allow-self-comparison", out.stdout)

    def test_fails_fast_without_an_independent_reference(self):
        if _has_independent_reference():
            self.skipTest("an independent reference (native AArch64 or qemu-aarch64) is present")
        if not Path("/usr/bin/time").exists():
            self.skipTest("/usr/bin/time is missing, so the script stops before the reference check")
        stub = shutil.which("true")
        if not stub:
            self.skipTest("no true(1) to stand in for ounce-core and Zig")
        # true(1) stands in for ounce-core and Zig: the reference check must stop the run before either is used.
        env = dict(os.environ, OUNCE_CORE=stub, ZIG=stub)
        out = subprocess.run(
            ["bash", str(SCRIPT), "--workloads", "xxhash"],
            capture_output=True, text=True, env=env,
        )
        self.assertEqual(out.returncode, 2, out.stdout + out.stderr)
        self.assertIn("no independent parity reference", out.stderr)
        self.assertNotIn("building xxhash", out.stderr)


if __name__ == "__main__":
    unittest.main()
