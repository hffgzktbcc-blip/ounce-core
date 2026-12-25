#!/usr/bin/env python3
"""Mutate guest ELFs (headers mostly) and run them; record host panics, host signals, hangs."""
import os, random, subprocess, struct, sys, glob, json, resource
B = os.environ["OUNCE"]
seeds = sorted(glob.glob(os.path.join(os.environ["REPO"], "tests/linux-elf/bin/*.elf")))
R = random.Random(int(sys.argv[1])); n = int(sys.argv[2])
outd = os.path.join(os.environ["OUT"], "elffuzz"); os.makedirs(outd, exist_ok=True)
log = open(os.path.join(outd, f"log-{sys.argv[1]}.jsonl"), "a")
def lim():
    resource.setrlimit(resource.RLIMIT_AS, (8 << 30, 8 << 30))
INTERESTING = [0, 1, 0xff, 0x7f, 0x80, 0xffffffff, 0x7fffffff, 0x80000000, 0xffffffffffffffff, 0x1000, 0x40, 0x38]
for i in range(n):
    src = R.choice(seeds); d = bytearray(open(src, "rb").read())
    phoff = struct.unpack_from("<Q", d, 32)[0]; phn = struct.unpack_from("<H", d, 56)[0]
    shoff = struct.unpack_from("<Q", d, 40)[0]
    for _ in range(R.randrange(1, 6)):
        k = R.random()
        if k < 0.35 and phn:   # a program-header field
            o = phoff + 56 * R.randrange(phn) + R.choice([0, 4, 8, 16, 24, 32, 40, 48])
        elif k < 0.55: o = R.randrange(0, 64)          # ELF header
        elif k < 0.7 and shoff and shoff < len(d) - 64: o = shoff + R.randrange(0, 64 * 4)
        else: o = R.randrange(0, len(d))
        if o >= len(d) - 8: continue
        m = R.random()
        if m < 0.4: d[o] ^= 1 << R.randrange(8)
        elif m < 0.7: struct.pack_into("<Q" if R.random() < 0.5 else "<I", d, o, R.choice(INTERESTING) & (0xffffffff if True else 0))
        else: d[o] = R.randrange(256)
    if R.random() < 0.1: d = d[:R.randrange(16, len(d))]
    p = os.path.join(outd, "cur.elf"); open(p, "wb").write(d)
    try:
        r = subprocess.run([B, "run-elf", p, f"--cpu={R.choice(['interpreter','tier3','tier4'])}", "--max-insns=3000000"],
                           capture_output=True, timeout=20, preexec_fn=lim)
        rc, err = r.returncode, r.stderr.decode("utf-8", "replace")
    except subprocess.TimeoutExpired:
        rc, err = "timeout", ""
    bad = rc == "timeout" or (isinstance(rc, int) and (rc < 0 or rc == 101)) or "panicked" in err or "RUST_BACKTRACE" in err
    if bad:
        keep = os.path.join(outd, f"bad-{sys.argv[1]}-{i}.elf"); open(keep, "wb").write(d)
        log.write(json.dumps({"i": i, "src": os.path.basename(src), "rc": rc, "err": err[-500:], "file": keep}) + "\n"); log.flush()
print("done", n)
