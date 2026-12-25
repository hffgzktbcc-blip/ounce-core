#!/usr/bin/env python3
"""Audit, 25 Dec 2026: run random programs on the real ARM chip and on each ounce-core engine, and compare.

Each program (gen.py) loops a random block, then writes x0-x26, NZCV, FPSR, q0-q31 and a 2 KiB buffer
to stdout. The chip's own run is the reference. A mismatching seed is rerun on the chip twice, so a
result the chip itself does not repeat (for example a store-exclusive that failed) is marked unstable.

usage: arm_drive.py LO HI PROFILE OUTDIR    (env: OUNCE, ENGINES, MARCH)
"""
import json, os, struct, subprocess, sys

B = os.environ["OUNCE"]
ENGINES = os.environ.get("ENGINES", "interpreter tier3 tier4 native").split()
MARCH = os.environ.get("MARCH", "armv8.6-a+crc+lse+rcpc+fp16fml+fp16+aes+sha2")
D = os.path.dirname(os.path.abspath(__file__))
lo, hi, prof, outd = int(sys.argv[1]), int(sys.argv[2]), sys.argv[3], sys.argv[4]
os.makedirs(os.path.join(outd, "bad"), exist_ok=True)
res = open(os.path.join(outd, f"res-{prof}-{lo}.jsonl"), "a")
tmp = os.environ.get("RUNNER_TEMP", "/tmp")


def fields(o):
    if len(o) < 752:
        return {"short": len(o)}
    f = {f"x{i}": o[i * 8:i * 8 + 8].hex() for i in range(27)}
    f["nzcv"] = o[216:224].hex()
    f["fpsr"] = o[224:232].hex()
    for i in range(32):
        f[f"q{i}"] = o[240 + i * 16:256 + i * 16].hex()
    f["mem"] = o[752:].hex()
    return f


def run(cmd, t=60):
    try:
        p = subprocess.run(cmd, capture_output=True, timeout=t)
        return p.returncode, p.stdout, p.stderr[-400:].decode("utf-8", "replace")
    except subprocess.TimeoutExpired:
        return -999, b"", "timeout"


for s in range(lo, hi):
    S, E = f"{tmp}/d_{prof}_{s}.S", f"{tmp}/d_{prof}_{s}.elf"
    subprocess.run(["python3", "-I", os.path.join(D, "gen.py"), str(s), S, prof], check=True)
    c = subprocess.run(["clang", f"-march={MARCH}", "-nostdlib", "-static", "-fuse-ld=lld",
                        "-Wl,-Ttext=0x400000", S, "-o", E], capture_output=True, text=True)
    if c.returncode:
        res.write(json.dumps({"seed": s, "asm_error": c.stderr[:300]}) + "\n"); res.flush(); continue
    chip = run([E], 20)
    rec = {"seed": s, "chip_rc": chip[0]}
    if chip[0] == -4:  # SIGILL: this chip lacks an instruction the program uses
        rec["chip_sigill"] = True
        res.write(json.dumps(rec) + "\n"); res.flush(); os.remove(S); os.remove(E); continue
    bad = {}
    for cpu in ENGINES:
        o = run([B, "run-elf", E, f"--cpu={cpu}"] + ([] if cpu == "native" else ["--max-insns=20000000"]))
        ok = o[1] == chip[1] and (o[0] == chip[0] or (chip[0] < 0 and o[0] != 0))
        if not ok:
            fa, fb = fields(o[1]), fields(chip[1])
            bad[cpu] = {"rc": o[0], "err": o[2] if o[0] else "",
                        "diff": {n: [fa.get(n), fb.get(n)] for n in sorted(set(fa) | set(fb)) if fa.get(n) != fb.get(n)}}
    if bad:
        again = [run([E], 20)[1] for _ in range(2)]
        rec["chip_stable"] = all(a == chip[1] for a in again)
        rec["bad"] = bad
        os.replace(S, os.path.join(outd, "bad", os.path.basename(S)))
        os.remove(E)
    else:
        os.remove(S); os.remove(E)
    res.write(json.dumps(rec) + "\n"); res.flush()

# Summary for the job log (artifacts may not be readable where the results are collected).
res.close()
n = asm = sigill = unstable = 0
per = {e: 0 for e in ENGINES}
shown = {e: 0 for e in ENGINES}
for ln in open(os.path.join(outd, f"res-{prof}-{lo}.jsonl")):
    r = json.loads(ln); n += 1
    if "asm_error" in r: asm += 1; continue
    if r.get("chip_sigill"): sigill += 1; continue
    if "bad" not in r: continue
    if not r.get("chip_stable", True): unstable += 1; continue
    for cpu, b in r["bad"].items():
        per[cpu] += 1
        if shown[cpu] < 3:
            shown[cpu] += 1
            d = dict(list(b["diff"].items())[:8])
            print(f"MISMATCH seed={r['seed']} prof={prof} engine={cpu} rc={b['rc']} err={b['err'][-200:]!r} diff={json.dumps(d)[:1200]}")
            src = os.path.join(outd, "bad", f"d_{prof}_{r['seed']}.S")
            if os.path.exists(src) and shown[cpu] == 1:
                body = open(src).read()
                k = body.find("loop:")
                print("SOURCE " + body[k:k + 2500].replace("\n", " ; "))
print(f"SUMMARY prof={prof} seeds={lo}-{hi} programs={n} asm_errors={asm} chip_sigill={sigill} chip_unstable={unstable} "
      + " ".join(f"{e}_mismatched={per[e]}" for e in ENGINES))
