#!/usr/bin/env python3
"""Audit, 25 Dec 2026: targeted checks on the real ARM chip. Writes OUT/special.txt.

1. A 16-byte store that faults across a page end, in eight store forms: does the chip write the
   accessible first half? (ounce-core writes it for STR Q, STP D and STP X on an x86-64 host.)
2. Self-modifying code, a fault inside a hot loop, and the aux vector: chip against each engine.
3. Sandbox escapes with --root (emulator only; the chip would read the real files).
4. Host memory from a guest that forks 12 children over 512 MiB each, on an ARM host.
5. Tier-4 compile time for one large FP block on an ARM host (Cranelift's AArch64 backend).

env: OUNCE (ounce-core binary), OUT (results folder)
"""
import os, struct, subprocess, sys, time

B, OUT = os.environ["OUNCE"], os.environ["OUT"]
D = os.path.dirname(os.path.abspath(__file__))
TMP = os.environ.get("RUNNER_TEMP", "/tmp")
ENG = ["interpreter", "tier3", "tier4", "native"]
log = open(os.path.join(OUT, "special.txt"), "w")


def say(*a):
    print(*a); print(*a, file=log); log.flush()


def cc(src, out, march="armv8.6-a+lse"):
    r = subprocess.run(["clang", f"-march={march}", "-nostdlib", "-static", "-fuse-ld=lld",
                        "-Wl,-Ttext=0x400000", src, "-o", out], capture_output=True, text=True)
    if r.returncode:
        say("ASM FAIL", src, r.stderr[:300])
    return r.returncode == 0


def run(cmd, t=120):
    try:
        p = subprocess.run(cmd, capture_output=True, timeout=t)
        return p.returncode, p.stdout, p.stderr[-300:].decode("utf-8", "replace")
    except subprocess.TimeoutExpired:
        return -999, b"", "timeout"


def eng(cpu, elf, *extra):
    return run([B, "run-elf", elf, f"--cpu={cpu}", *extra])


say("== host"); say(subprocess.run(["uname", "-a"], capture_output=True, text=True).stdout.strip())
for ln in open("/proc/cpuinfo"):
    if ln.startswith(("Features", "CPU implementer", "CPU part")):
        say(ln.strip())
    if ln.strip() == "":
        break

# 1. Page-crossing 16-byte stores
say("\n== 1. page-crossing 16-byte store, first 8 bytes after the fault (0 = nothing written)")
base = open(os.path.join(D, "qc3.S")).read()
assert "  str q0, [x22]\n" in base
forms = ["str q0, [x22]", "stur q0, [x22]", "str q0, [x22], #0", "str q0, [x22, xzr]",
         "stp d0, d1, [x22]", "st1 {v0.16b}, [x22]", "stp x0, x1, [x22]", "stp q0, q1, [x22, #-16]",
         "str x0, [x22, #4]", "stp w0, w1, [x22, #4]"]
for f in forms:
    src = base.replace("  str q0, [x22]\n", "  " + f + "\n", 1).replace(
        "  movi v0.16b, #0xab\n", "  movi v0.16b, #0xab\n  movi v1.16b, #0xcd\n  mov x0, #-1\n  mov x1, #-1\n", 1)
    S, E = f"{TMP}/qf.S", f"{TMP}/qf.elf"
    open(S, "w").write(src)
    if not cc(S, E):
        continue
    row = []
    for who, r in [("chip", run([E]))] + [(c, eng(c, E)) for c in ENG]:
        d = r[1]
        if len(d) == 48:
            w = struct.unpack("<6Q", d)
            row.append(f"{who}={'WRITTEN' if w[0] else 'none'}({w[0]:#x})")
        else:
            row.append(f"{who}=rc{r[0]}/{len(d)}B")
    say(f"{f:26s} " + " ".join(row))

# 2. Chip against engines on small programs
say("\n== 2. chip vs engines (stdout bytes)")
for name in ["smc", "sigprec", "auxv"]:
    S, E = os.path.join(D, name + ".S"), f"{TMP}/{name}.elf"
    if not cc(S, E):
        continue
    chip = run([E])
    outs = {c: eng(c, E) for c in ENG}
    say(f"{name}: chip rc={chip[0]} out={chip[1][:120]!r}")
    for c, o in outs.items():
        say(f"   {c:11s} rc={o[0]} {'SAME' if o[1] == chip[1] else 'DIFF ' + repr(o[1][:120])} {o[2][-120:] if o[0] else ''}")

# 3. Sandbox escapes
say("\n== 3. sandbox escapes with --root (emulator only)")
R = "/home/runner/esc25"
subprocess.run(["rm", "-rf", R])
os.makedirs(f"{R}/outside"); os.makedirs(f"{R}/root/dir"); os.makedirs(f"{R}/root/etc")
open(f"{R}/outside/secret", "w").write("HOST-SECRET-FILE\n")
open(f"{R}/root/etc/hostname", "w").write("guest-root\n")
for link, tgt in [("abs", f"{R}/outside/secret"), ("absdir", f"{R}/outside"), ("rel", "../outside/secret"),
                  ("up", ".."), ("dir/rel2", "../../outside/secret")]:
    os.symlink(tgt, f"{R}/root/{link}")
for name in ["esc", "esc2"]:
    S, E = os.path.join(D, name + ".S"), f"{TMP}/{name}.elf"
    if not cc(S, E):
        continue
    for c in ["interpreter", "tier3", "tier4"]:
        o = eng(c, E, f"--root={R}/root")
        leaked = b"HOST-SECRET-FILE" in o[1]
        say(f"{name} {c:11s} rc={o[0]} leaked_secret={leaked}")
        if c == "interpreter":
            say("   output: " + o[1].decode("utf-8", "replace")[:1500].replace("\n", " | "))

# 4. Fork memory on an ARM host
say("\n== 4. fork memory (12 children x 512 MiB, --max-insns=60000000)")
say(open("/proc/meminfo").readline().strip())
E = f"{TMP}/forkmem.elf"
if cc(os.path.join(D, "forkmem.S"), E):
    for c in ["tier3", "tier4"]:
        r = subprocess.run(["python3", "-I", os.path.join(D, "mon.py"), "12000", "300", B, "run-elf", E,
                            f"--cpu={c}", "--max-insns=60000000"], capture_output=True, text=True)
        say(f"{c}: " + r.stdout.splitlines()[0] if r.stdout else f"{c}: no output {r.stderr[-200:]}")

# 5. Tier-4 compile time on an ARM host
say("\n== 5. one hot block of 2,000 by-element FMLA")
E = f"{TMP}/bb.elf"
if cc(os.path.join(D, "bigblock-2000.S"), E):
    t = time.time(); run([E]); say(f"chip        {time.time() - t:6.2f} s")
    for c in ENG:
        t = time.time(); o = eng(c, E); say(f"{c:11s} {time.time() - t:6.2f} s rc={o[0]}")
say("\nDONE")
