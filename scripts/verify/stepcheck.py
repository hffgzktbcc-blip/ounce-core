#!/usr/bin/env python3
"""stepcheck driver: compare ounce-core with this CPU, one instruction at a time (docs/verify/stepcheck/README.md).

For each static AArch64 ELF it runs the native tracer (tools/stepcheck/stepcheck.c) and the emulator
(`run-elf --cpu=interpreter` with OUNCE_TRACE_SUMMARY) on the same program, then runs `ounce-core trace-diff`
with the native trace as the expected side. Programs of at most 65536 instructions are compared in full;
longer ones in windows (the first, the last and evenly spaced ones), with the full register state compared by hash
at each window start. A deliberately corrupted copy of the first program must be reported as a divergence at the
right step, which shows the check can fail. Exit status 0 only if every program matches and the corruption is caught.
"""
import argparse
import gzip
import hashlib
import json
import os
import platform
import re
import shutil
import struct
import subprocess
import sys
import time
from pathlib import Path

MAX_TRACE_STEPS = 65536  # OUNCE_TRACE_STEPS maximum (src/trace_summary.rs)
WINDOW_LEN = 16384
WINDOW_COUNT = 8
EMU_STACK_TOP = 0x7FFF_0000_0000  # Layout::emulated().stack_top (src/linux/layout.rs)
AUXV_PAIRS = 18  # src/linux/elf.rs build_stack_with_auxv
# Programs and the CPU features they need (Features line of /proc/cpuinfo).
PROGRAMS = {
    "basic_math": (),
    "crypto_kat": ("aes", "pmull", "sha1", "sha2", "sha512"),
    "lse_kat": ("atomics",),
}


# Programs the native tool must refuse, with the reason: lse_kat is the known-answer test of LDXP/STXP and the
# other exclusives, and single-stepping breaks the exclusive monitor (a STXP can never succeed).
EXPECTED_REFUSED = {"lse_kat": "uses load/store exclusives"}


def emu_initial_sp(argv):
    """The stack pointer `run-elf` gives a static program with this argv and an empty environment."""
    sp = EMU_STACK_TOP - 16
    sp -= len(argv[0]) + 1  # AT_EXECFN
    sp -= len(b"aarch64\0") + 16  # AT_PLATFORM, AT_RANDOM
    for arg in reversed(argv):
        sp -= len(arg) + 1
    sp &= ~15
    words = 1 + len(argv) + 1 + 1 + 2 * AUXV_PAIRS  # argc, argv, NULL, envp NULL, auxv
    return (sp - words * 8) & ~15


def plan_windows(total, length=WINDOW_LEN, count=WINDOW_COUNT):
    """`(skip, len)` windows covering a run of `total` instructions: all of it if it fits one trace, else the
    first and last `length` instructions and `count - 2` evenly spaced ones between them."""
    if total <= MAX_TRACE_STEPS:
        return [(0, total)]
    last = total - length
    return [(i * last // (count - 1), length) for i in range(count)]


def vaddr_to_offset(elf, vaddr):
    """File offset of a virtual address in a 64-bit little-endian ELF, or None."""
    phoff = struct.unpack_from("<Q", elf, 32)[0]
    phentsize, phnum = struct.unpack_from("<HH", elf, 54)
    for k in range(phnum):
        p_type, _flags, p_offset, p_vaddr, _pa, p_filesz, _memsz, _al = struct.unpack_from(
            "<IIQQQQQQ", elf, phoff + k * phentsize
        )
        if p_type == 1 and p_vaddr <= vaddr < p_vaddr + p_filesz:
            return p_offset + (vaddr - p_vaddr)
    return None


def is_add_sub_candidate(opcode):
    """ADD (immediate or shifted register), not flag-setting, destination not SP/XZR, immediate not 0 (a SUB of 0
    equals an ADD of 0, so flipping it could not be seen). Flipping bit 30 turns it into the matching SUB."""
    if opcode >> 30 & 1 or opcode >> 29 & 1:  # already SUB, or sets flags
        return False
    rd = opcode & 31
    if rd == 31:
        return False
    top = opcode & 0x1F000000
    if top == 0x11000000:  # immediate
        return (opcode >> 10 & 0xFFF) != 0
    return top == 0x0B000000 and not opcode >> 21 & 1  # shifted register


def corruption_candidates(trace_steps, elf):
    """Executed ADDs to corrupt, first execution first: `{step, pc, offset, old, new}`; a candidate is only
    useful if it changed a register on its first execution."""
    seen, out = set(), []
    for step in trace_steps:
        pc, opcode = int(step["pc"], 16), int(step["opcode"], 16)
        if pc in seen:
            continue
        seen.add(pc)
        if not step["regs"] or not is_add_sub_candidate(opcode):
            continue
        offset = vaddr_to_offset(elf, pc)
        if offset is not None and struct.unpack_from("<I", elf, offset)[0] == opcode:
            out.append({"step": step["i"], "pc": pc, "offset": offset, "old": opcode, "new": opcode ^ (1 << 30)})
    return out


def run(cmd, cwd, env=None, stdout=None, stderr=None):
    return subprocess.run(cmd, cwd=cwd, env=env, stdout=stdout, stderr=stderr, check=False)


def cpu_model():
    """CPU description from /proc/cpuinfo (implementer/part on arm64) and the feature list."""
    info, feats = {}, ""
    try:
        for line in Path("/proc/cpuinfo").read_text().splitlines():
            key, _, value = line.partition(":")
            key, value = key.strip(), value.strip()
            if key == "Features" and not feats:
                feats = value
            elif key in ("CPU implementer", "CPU part", "model name", "Model name"):
                info.setdefault(key, value)
    except OSError:
        pass
    desc = ", ".join(f"{k}={v}" for k, v in info.items()) or platform.processor() or platform.machine()
    return desc, set(feats.split())


class Emulator:
    def __init__(self, ounce_core):
        self.exe = ounce_core

    def run(self, cwd, elf_name, summary=None, steps=None, skip=None, state=None):
        env = {k: v for k, v in os.environ.items() if not k.startswith("OUNCE_TRACE")}
        if summary:
            env.update(OUNCE_TRACE_SUMMARY=str(summary), OUNCE_TRACE_STEPS=str(steps), OUNCE_TRACE_SKIP=str(skip))
            env["OUNCE_TRACE_STATE_FILE"] = str(state)
        p = run([self.exe, "run-elf", elf_name, "--cpu=interpreter"], cwd, env, subprocess.PIPE, subprocess.PIPE)
        return p

    def count(self, cwd, elf_name):
        p = self.run(cwd, elf_name)
        m = re.search(rb"instructions=(\d+)", p.stderr)
        if not m:
            raise RuntimeError(f"run-elf printed no instruction count: {p.stderr[-300:]!r}")
        return int(m.group(1)), p.stdout, p.returncode

    def trace_diff(self, expected, actual):
        """Compare two trace files; returns (exit code, summary dict or None, message)."""
        out = Path(str(actual) + ".diff.json")
        p = run([self.exe, "trace-diff", str(expected), str(actual), "--json", str(out)], None, None,
                subprocess.PIPE, subprocess.PIPE)
        summary = json.loads(out.read_text()) if out.exists() else None
        out.unlink(missing_ok=True)
        return p.returncode, summary, (p.stdout + p.stderr).decode(errors="replace").strip()


def gzip_file(path):
    with open(path, "rb") as src, gzip.open(str(path) + ".gz", "wb", 6) as dst:
        shutil.copyfileobj(src, dst)
    os.unlink(path)


def check_program(emu, tool, name, elf_src, work, log):
    """Native vs emulator for one program. Returns its report dict (verdict: match | divergence | unsupported | error)."""
    pdir = work / name
    shutil.rmtree(pdir, ignore_errors=True)
    clean = pdir / "clean"
    clean.mkdir(parents=True)
    elf_name = f"{name}.elf"  # argv[0] is the same string on both sides, so the stack layout is the same
    shutil.copy(elf_src, clean / elf_name)
    total, emu_out, emu_rc = emu.count(clean, elf_name)
    windows = plan_windows(total)
    sp0 = emu_initial_sp([elf_name])
    report = {
        "program": name,
        "elf_sha256": hashlib.sha256(Path(elf_src).read_bytes()).hexdigest(),
        "emulator_instructions": total,
        "emulator_exit": emu_rc,
        "emu_sp0": hex(sp0),
        "windows": [],
    }
    native_cmd = [str(tool), "--emu-sp0", hex(sp0)]
    for k, (skip, length) in enumerate(windows):
        native_cmd += ["--window", f"{skip}:{length}:{pdir}/native-{k}.json"]
    native_cmd.append(elf_name)
    with open(pdir / "native.stdout", "wb") as out, open(pdir / "native.log", "wb") as err:
        t = time.time()
        native = run(native_cmd, clean, None, out, err)
        report["native_seconds"] = round(time.time() - t, 1)
    native_log = (pdir / "native.log").read_text(errors="replace")
    log(f"  native: {native_log.strip().splitlines()[-1] if native_log.strip() else '(no output)'}")
    if native.returncode != 0:
        report["verdict"] = "unsupported" if native.returncode == 2 else "error"
        report["detail"] = native_log.strip().splitlines()[-1] if native_log.strip() else f"exit {native.returncode}"
        return report
    m = re.search(r"steps=(\d+) exit=(\d+)", native_log)
    report["native_steps"], report["native_exit"] = int(m.group(1)), int(m.group(2))
    report["stdout_equal"] = (pdir / "native.stdout").read_bytes() == emu_out
    report["exit_equal"] = report["native_exit"] == emu_rc
    report["steps_equal"] = report["native_steps"] == total
    compared, verdict = 0, "match"
    for k, (skip, length) in enumerate(windows):
        nat, emt, est = pdir / f"native-{k}.json", pdir / f"emulator-{k}.json", pdir / f"emulator-{k}.state"
        emu.run(clean, elf_name, emt, length, skip, est)
        nstate = Path(f"{nat}.state").read_text().strip()
        estate = est.read_text().strip() if est.exists() else "missing"
        rc, summary, msg = emu.trace_diff(nat, emt)
        win = {"skip": skip, "len": length, "state_hash_native": nstate, "state_hash_emulator": estate,
               "state_hash_equal": nstate == estate, "trace_diff_exit": rc,
               "compared_steps": summary["compared_steps"] if summary else None, "message": msg}
        if summary and not summary["match"]:
            win["divergence"] = {k2: summary[k2] for k2 in ("step", "field", "name", "expected", "actual",
                                                            "pc_expected", "opcode_expected", "window")}
            win["divergence"]["step_in_run"] = skip + summary["step"]
        report["windows"].append(win)
        if rc == 0:
            compared += win["compared_steps"]
        if rc != 0 or not win["state_hash_equal"]:
            verdict = "divergence"
        log(f"  window {skip}:{length}: {msg}; state hash {'equal' if win['state_hash_equal'] else 'DIFFERS'}")
        for path in (nat, emt):
            gzip_file(path)
    report["compared_steps"] = compared
    if not (report["stdout_equal"] and report["exit_equal"] and report["steps_equal"]):
        verdict = "divergence"
    report["verdict"] = verdict
    return report


def negative_control(emu, reference, work, log, name="basic_math", elf_src=None):
    """Corrupt one ADD of the program (to the matching SUB) and run the emulator on the copy: `reference` (the
    native trace of the clean program) must then differ at exactly that instruction."""
    ref = json.loads(Path(reference).read_text())  # plain JSON, not .gz
    elf = Path(elf_src).read_bytes()
    bad = work / name / "corrupt"
    elf_name = f"{name}.elf"
    for cand in corruption_candidates(ref["steps"], elf)[:8]:
        bad.mkdir(parents=True, exist_ok=True)
        patched = bytearray(elf)
        struct.pack_into("<I", patched, cand["offset"], cand["new"])
        (bad / elf_name).write_bytes(patched)
        trace, state = bad / "emulator.json", bad / "emulator.state"
        emu.run(bad, elf_name, trace, MAX_TRACE_STEPS, 0, state)
        rc, summary, msg = emu.trace_diff(reference, trace)
        step = summary["step"] if summary else None
        log(f"  corrupted add->sub at pc {cand['pc']:#x} (step {cand['step']}): {msg}")
        if rc == 1 and step == cand["step"] and summary["pc_expected"] == f"{cand['pc']:#018x}":
            gzip_file(trace)
            return {"verdict": "detected", "corrupted_pc": hex(cand["pc"]), "old_opcode": f"{cand['old']:#010x}",
                    "new_opcode": f"{cand['new']:#010x}", "step": step, "field": summary["field"],
                    "name": summary["name"], "message": msg}
    return {"verdict": "NOT detected", "message": "no corrupted ADD was reported at its own step"}


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--ounce-core", required=True)
    ap.add_argument("--stepcheck", required=True, help="the built tools/stepcheck/stepcheck")
    ap.add_argument("--work", required=True)
    ap.add_argument("--commit", default=os.environ.get("GITHUB_SHA", ""))
    ap.add_argument("elfs", nargs="+")
    args = ap.parse_args(argv)
    work = Path(args.work).resolve()
    work.mkdir(parents=True, exist_ok=True)
    emu = Emulator(os.path.abspath(args.ounce_core))
    cpu, features = cpu_model()

    def log(line):
        print(line, flush=True)

    results, total_steps = [], 0
    log(f"stepcheck on {platform.system()}/{platform.machine()} kernel {platform.release()}; CPU {cpu}")
    for path in args.elfs:
        name = Path(path).stem
        need = PROGRAMS.get(name, ())
        log(f"==> {name}")
        missing = [f for f in need if f not in features]
        if missing:
            r = {"program": name, "verdict": "skipped", "detail": f"CPU lacks {' '.join(missing)}"}
        else:
            r = check_program(emu, args.stepcheck, name, path, work, log)
        total_steps += r.get("compared_steps", 0)
        results.append(r)
    negative = None
    first = next((r for r in results if r["program"] == "basic_math" and r["verdict"] == "match"), None)
    if first:
        log("==> negative control (corrupted copy of basic_math)")
        raw = work / "basic_math" / "native-ref.json"
        with gzip.open(work / "basic_math" / "native-0.json.gz") as src:
            raw.write_bytes(src.read())
        negative = negative_control(emu, raw, work, log, elf_src=next(p for p in args.elfs if Path(p).stem == "basic_math"))
        raw.unlink()
    for r in results:
        if r["verdict"] == "unsupported" and r["program"] in EXPECTED_REFUSED and "exclusive" in r.get("detail", ""):
            r["verdict"] = "refused"  # expected, see EXPECTED_REFUSED
    ok = all(r["verdict"] in ("match", "skipped", "refused") for r in results) and (negative is None or negative["verdict"] == "detected")
    ok = ok and negative is not None
    report = {"tool": "stepcheck", "commit": args.commit, "cpu": cpu, "kernel": platform.release(),
              "date_utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()), "programs": results,
              "negative_control": negative, "result": "pass" if ok else "fail"}
    (work / "report.json").write_text(json.dumps(report, indent=2) + "\n")
    print()
    print("stepcheck verdict (native ptrace single-step on this CPU vs `run-elf --cpu=interpreter`)")
    for r in results:
        if r["verdict"] in ("match", "divergence"):
            detail = f"{r['compared_steps']} steps compared in {len(r['windows'])} window(s) of {r['emulator_instructions']}"
            if r["verdict"] == "match":
                print(f"  {r['program']:<11} IDENTICAL   {detail}; start state hash, stdout and exit status equal")
            else:
                bad = next((w for w in r["windows"] if "divergence" in w or not w["state_hash_equal"]), None)
                where = ""
                if bad and "divergence" in bad:
                    d = bad["divergence"]
                    where = f"first divergence at step {d['step_in_run']} pc {d['pc_expected']} {d['field']} {d['name'] or ''} expected(native) {d['expected']} actual(emulator) {d['actual']}"
                elif bad:
                    where = f"state hash differs at the start of window {bad['skip']}"
                else:
                    where = f"stdout/exit/step count differ (stdout_equal={r['stdout_equal']} exit_equal={r['exit_equal']} steps_equal={r['steps_equal']})"
                print(f"  {r['program']:<11} DIVERGENCE  {where}")
        else:
            print(f"  {r['program']:<11} {r['verdict'].upper():<11} {r.get('detail', '')}")
    if negative:
        print(f"  negative    {negative['verdict'].upper()}   " + negative["message"])
    result = f"RESULT: stepcheck {'PASS' if ok else 'FAIL'} programs={len(results)} steps_compared={total_steps} commit={args.commit[:12]}"
    print(result)
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
