#!/usr/bin/env python3
"""Compare the ounce-core A64 decoder with LLVM on the same words (a second, independent oracle).

Step 1 (needs the Rust tool): decode-oracle --sweep --seed N --count M --dump words.txt
Step 2: python3 tools/decode-oracle/llvm_compare.py words.txt summary.md

LLVM is `clang -c` (assemble `.inst <word>`) plus `llvm-objdump -d --mattr=+all` from the Xcode
toolchain or any LLVM on PATH. Set LLVM_OBJDUMP / CLANG to override. `<unknown>` and `udf` from
LLVM count as "LLVM says undefined". Only accept versus reject and the (ounce variant, LLVM
mnemonic) pairing are compared; operands are not. LLVM `--mattr=+all` accepts every extension it
knows, so "LLVM accepts, ounce rejects" is a coverage gap, not an error.
"""
import collections, os, re, shutil, subprocess, sys, tempfile

XCODE = "/Applications/Xcode.app/Contents/Developer/Toolchains/XcodeDefault.xctoolchain/usr/bin/llvm-objdump"


def find_objdump():
    for c in (os.environ.get("LLVM_OBJDUMP"), shutil.which("llvm-objdump"), XCODE):
        if c and os.path.exists(c):
            return c
    sys.exit("could not find llvm-objdump (set LLVM_OBJDUMP)")


def llvm_mnemonics(words):
    """Return one mnemonic per word ('<unknown>' when LLVM cannot decode it)."""
    objdump, clang = find_objdump(), os.environ.get("CLANG", "clang")
    with tempfile.TemporaryDirectory() as d:
        src, obj = os.path.join(d, "w.s"), os.path.join(d, "w.o")
        with open(src, "w") as f:
            f.write("\t.text\n" + "".join(f"\t.inst 0x{w}\n" for w in words))
        subprocess.run([clang, "-target", "aarch64-linux-gnu", "-c", src, "-o", obj], check=True)
        out = subprocess.run([objdump, "-d", "--mattr=+all", "--no-show-raw-insn", obj],
                             check=True, capture_output=True, text=True).stdout
    rows = {}
    for line in out.splitlines():
        m = re.match(r"\s*([0-9a-f]+):\s*(.*)$", line)
        if m:
            rows[int(m.group(1), 16) // 4] = m.group(2).split()[0]
    if len(rows) != len(words):
        sys.exit(f"LLVM gave {len(rows)} lines for {len(words)} words; refusing to guess")
    return [rows[i] for i in range(len(words))]


def classify(ounce_accepts, mnem):
    llvm_ok = mnem not in ("<unknown>", "udf")
    return {
        (True, True): "both accept",
        (False, False): "both reject",
        (True, False): "ounce accepts, LLVM rejects",
        (False, True): "LLVM accepts, ounce rejects",
    }[(ounce_accepts, llvm_ok)]


def main(words_path, out_path):
    rows = [l.split() for l in open(words_path) if l.strip()]
    words = [r[0] for r in rows]
    mn = llvm_mnemonics(words)
    cnt = collections.Counter()
    pairs = collections.Counter()
    susp = collections.defaultdict(list)
    gap = collections.Counter()
    for (w, v, var), m in zip(rows, mn):
        c = classify(v == "A", m)
        cnt[c] += 1
        if c == "both accept":
            pairs[(var, m)] += 1
        elif c == "ounce accepts, LLVM rejects":
            susp[var].append(w)
        elif c == "LLVM accepts, ounce rejects":
            gap[m] += 1
    n = len(rows)
    o = [f"# ounce-core decoder vs LLVM ({n} words)\n",
         "| check | words | share |", "|---|---:|---:|"]
    for k in ("both accept", "both reject", "ounce accepts, LLVM rejects", "LLVM accepts, ounce rejects"):
        o.append(f"| {k} | {cnt[k]} | {100*cnt[k]/n:.2f}% |")
    o.append("\n## Words ounce-core accepts but LLVM (all extensions on) rejects\n")
    if not susp:
        o.append("None.")
    for var, ws in sorted(susp.items(), key=lambda kv: -len(kv[1])):
        o.append(f"- `{var}`: {len(ws)} words, first few: " + ", ".join("0x" + w for w in ws[:5]))
    o.append("\n## Words LLVM accepts but ounce-core rejects (top LLVM mnemonics)\n")
    o.append(", ".join(f"{m} {c}" for m, c in gap.most_common(40)) or "None.")
    o.append("\n## Which LLVM mnemonics each ounce-core instruction kind lines up with (words both accept)\n")
    by = collections.defaultdict(collections.Counter)
    for (var, m), c in pairs.items():
        by[var][m] += c
    for var in sorted(by):
        tot = sum(by[var].values())
        o.append(f"- `{var}` ({tot}): " + ", ".join(f"{m} {c}" for m, c in by[var].most_common(12)))
    open(out_path, "w").write("\n".join(o) + "\n")
    print("\n".join(o[:8]))


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    main(sys.argv[1], sys.argv[2])
