#!/usr/bin/env python3
"""Audit, 25 Dec evening: shrink a random program that the native engine gets wrong, on the real chip.

Removes loop-body lines one at a time while `run-elf --cpu=native` still differs from the chip (and the chip
repeats its own result), then prints the smallest body found. usage: minimize_arm.py SEED PROFILE (env: OUNCE, MARCH)
"""
import os, subprocess, sys
B = os.environ["OUNCE"]; MARCH = os.environ["MARCH"]; D = os.path.dirname(os.path.abspath(__file__))
seed, prof = sys.argv[1], sys.argv[2]; tmp = os.environ.get("RUNNER_TEMP", "/tmp")
S, E = f"{tmp}/min_{seed}.S", f"{tmp}/min_{seed}.elf"
subprocess.run(["python3", "-I", os.path.join(D, "gen.py"), seed, S, prof], check=True, env={**os.environ, "GEN_FULL_LSE": "1"})
lines = open(S).read().split("\n")
a = lines.index("loop:") + 1; b = next(i for i in range(a, len(lines)) if lines[i].startswith("  sub w29, w29, #1"))
head, body, tail = lines[:a], lines[a:b], lines[b:]

def run(cmd):
    try:
        p = subprocess.run(cmd, capture_output=True, timeout=30); return p.returncode, p.stdout
    except subprocess.TimeoutExpired:
        return -999, b""

def bad(bd):
    open(S, "w").write("\n".join(head + bd + tail))
    if subprocess.run(["clang", f"-march={MARCH}", "-nostdlib", "-static", "-fuse-ld=lld", "-Wl,-Ttext=0x400000", S, "-o", E],
                      capture_output=True).returncode:
        return False
    chip = run([E]);
    if chip[0] != 0 or run([E]) != chip: return False
    return run([B, "run-elf", E, "--cpu=native"]) != chip

if not bad(body):
    print(f"MIN seed={seed} prof={prof}: no longer differs on this build"); sys.exit(0)
changed = True
while changed:
    changed = False
    for i in range(len(body) - 1, -1, -1):
        if body[i].rstrip().endswith(":"): continue
        trial = body[:i] + body[i + 1:]
        if bad(trial): body = trial; changed = True
print(f"MIN seed={seed} prof={prof}: {len(body)} body lines still differ: " + " ; ".join(l.strip() for l in body if l.strip()))
