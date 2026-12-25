#!/usr/bin/env python3
"""Random system-call storm: build guests that make many syscalls with hostile arguments; flag host panics/hangs."""
import os, random, subprocess, sys, json, resource
B = os.environ["OUNCE"]
R = random.Random(int(sys.argv[1])); n = int(sys.argv[2])
outd = os.path.join(os.environ["OUT"], "scfuzz"); os.makedirs(outd, exist_ok=True)
log = open(os.path.join(outd, f"log-{sys.argv[1]}.jsonl"), "a")
SKIP = {93, 94, 129, 130, 131}
VALS = [0, 1, 2, 3, 4, 8, 16, 0x1000, 0xffffffff, 0x7fffffff, 0x80000000, -1, -100, -4096, 1 << 47, (1 << 64) - 4096,
        0xffff, 0x400000, 1 << 40, 64, 1024, 4097]
def lim(): resource.setrlimit(resource.RLIMIT_AS, (8 << 30, 8 << 30))
for it in range(n):
    L = [".text\n.global _start\n_start:", "  adrp x28, buf\n  add x28, x28, :lo12:buf"]
    calls = []
    for _ in range(R.randrange(20, 120)):
        nr = R.randrange(0, 460)
        while nr in SKIP: nr = R.randrange(0, 460)
        args = []
        for a in range(6):
            k = R.random()
            if k < 0.35: args.append(("buf", R.randrange(0, 4000)))
            else: args.append(("imm", R.choice(VALS) if R.random() < 0.8 else R.getrandbits(64)))
        calls.append((nr, args))
        for a, (kind, val) in enumerate(args):
            if kind == "buf": L.append(f"  add x{a}, x28, #{val}")
            else:
                v = val & ((1 << 64) - 1)
                L.append(f"  movz x{a}, #{v & 0xffff}")
                for sh in (16, 32, 48):
                    if (v >> sh) & 0xffff: L.append(f"  movk x{a}, #{(v >> sh) & 0xffff}, lsl #{sh}")
        L.append(f"  mov x8, #{nr}\n  svc #0")
    L.append("  mov x0, #0\n  mov x8, #93\n  svc #0")
    L.append(".data\n.balign 4096\nbuf: .space 8192")
    S = os.path.join(outd, "cur.S"); E = os.path.join(outd, "cur.elf")
    open(S, "w").write("\n".join(L) + "\n")
    subprocess.run(["clang", "--target=aarch64-linux-gnu", "-nostdlib", "-static", "-fuse-ld=lld", "-Wl,-Ttext=0x400000", S, "-o", E], check=True)
    cpu = R.choice(["interpreter", "tier3", "tier4"])
    try:
        r = subprocess.run([B, "run-elf", E, f"--cpu={cpu}", "--max-insns=5000000"], capture_output=True, timeout=30, preexec_fn=lim,
                           stdin=subprocess.DEVNULL)
        rc, err = r.returncode, r.stderr.decode("utf-8", "replace")
    except subprocess.TimeoutExpired:
        rc, err = "timeout", ""
    bad = rc == "timeout" or (isinstance(rc, int) and (rc < 0 or rc == 101)) or "panicked" in err
    if bad:
        keep = os.path.join(outd, f"bad-{sys.argv[1]}-{it}.S"); os.replace(S, keep)
        log.write(json.dumps({"it": it, "cpu": cpu, "rc": rc, "err": err[-600:], "file": keep}) + "\n"); log.flush()
print("done", n)
