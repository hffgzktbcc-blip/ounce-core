#!/usr/bin/env python3
"""Audit, 25 Dec evening: RMIF with every rotate (0-63) and several masks, start flags and values, on the chip and
each engine. Each case stores the resulting NZCV nibble; the script prints which (rotate, mask) cases differ.
env: OUNCE"""
import os, subprocess, itertools
B = os.environ["OUNCE"]; tmp = os.environ.get("RUNNER_TEMP", "/tmp")
cases = list(itertools.product(range(64), [1, 2, 4, 8, 5, 10, 15], [0x0, 0xF0000000, 0x50000000], [0x123456789ABCDEF0, 0xFFFFFFFFFFFFFFFF, 0x8000000000000001]))
L = [".text", ".global _start", "_start:", "  adrp x20, out", "  add x20, x20, :lo12:out"]
def mov(r, v):
    out = [f"  movz {r}, #{v & 0xffff}"]
    for s in (16, 32, 48):
        out.append(f"  movk {r}, #{(v >> s) & 0xffff}, lsl #{s}")
    return out
for k, (rot, mask, nz, val) in enumerate(cases):
    L += mov("x3", val) + mov("x1", nz) + ["  msr nzcv, x1", f"  rmif x3, #{rot}, #{mask}", "  mrs x2, nzcv",
          "  lsr x2, x2, #28", f"  strb w2, [x20, #{k % 4096}]"]
    if k % 4096 == 4095:
        L += ["  mov x0, #1", "  mov x1, x20", "  mov x2, #4096", "  mov x8, #64", "  svc #0"]
rest = len(cases) % 4096
if rest:
    L += ["  mov x0, #1", "  mov x1, x20", f"  mov x2, #{rest}", "  mov x8, #64", "  svc #0"]
L += ["  mov x0, #0", "  mov x8, #93", "  svc #0", ".bss", ".balign 16", "out: .space 4096"]
S, E = f"{tmp}/rmif.S", f"{tmp}/rmif.elf"
open(S, "w").write("\n".join(L) + "\n")
subprocess.run(["clang", "-march=armv8.4-a", "-nostdlib", "-static", "-fuse-ld=lld", "-Wl,-Ttext=0x400000", S, "-o", E], check=True)
chip = subprocess.run([E], capture_output=True).stdout
print(f"RMIF cases: {len(cases)}, chip bytes: {len(chip)}")
for eng in ["interpreter", "tier3", "tier4", "native"]:
    out = subprocess.run([B, "run-elf", E, f"--cpu={eng}"] + ([] if eng == "native" else ["--max-insns=50000000"]), capture_output=True).stdout
    diff = [cases[i] for i in range(min(len(out), len(chip))) if out[i] != chip[i]]
    rots = sorted({c[0] for c in diff})
    print(f"RMIF {eng:11s} bytes={len(out)} differing cases={len(diff)} rotates={rots}")
