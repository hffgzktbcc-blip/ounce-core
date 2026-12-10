#!/usr/bin/env python3
"""Set the chip's answer beside ounce-core's and LLVM's for the same words.

  python3 chip_compare.py words.txt chip.txt report.md

words.txt comes from `decode-oracle --dump`, chip.txt from `chip_probe` run on those words.
"""
import collections, sys

import llvm_compare


def is_sve(word):
    return (int(word, 16) >> 25) & 0xF == 0b0010


def tally(words, ounce, llvm, chip):
    """Count (ounce accepts, LLVM accepts, chip runs) over parallel lists."""
    return collections.Counter(zip(ounce, llvm, chip))


def main(words_path, chip_path, out_path):
    rows = [l.split() for l in open(words_path) if l.strip()]
    probe = [l.split() for l in open(chip_path) if l.strip()]
    words = [r[0] for r in rows]
    if words != [p[0] for p in probe]:
        sys.exit("the two files do not list the same words in the same order")
    ounce = [r[1] == "A" for r in rows]
    chip = [p[1] == "ran" for p in probe]
    mnem = llvm_compare.llvm_mnemonics(words)
    llvm = [m not in ("<unknown>", "udf") for m in mnem]
    c = tally(words, ounce, llvm, chip)

    out = [f"# {len(words):,} words: ounce-core, LLVM and the chip", "",
           "| ounce-core | LLVM | chip | words |", "|---|---|---|---:|"]
    for key in sorted(c, reverse=True):
        o, l, h = key
        out.append(f"| {'accepts' if o else 'refuses'} | {'accepts' if l else 'rejects'} "
                   f"| {'runs' if h else 'refuses'} | {c[key]:,} |")

    def section(title, pick):
        got = collections.defaultdict(list)
        for w, o, h, m in zip(words, ounce, chip, mnem):
            if pick(w, o, h):
                got[m].append(w)
        out.extend(["", f"## {title}: {sum(map(len, got.values())):,}", ""])
        if got:
            out.extend(["| LLVM name | words | examples |", "|---|---:|---|"])
            for m, ws in sorted(got.items(), key=lambda kv: -len(kv[1])):
                out.append(f"| `{m}` | {len(ws):,} | {' '.join(ws[:4])} |")

    section("Chip runs it, ounce-core refuses it (the real gap)", lambda w, o, h: h and not o)
    section("ounce-core accepts it, chip refuses it, not SVE", lambda w, o, h: o and not h and not is_sve(w))
    section("ounce-core accepts it, chip refuses it, SVE space (this chip has no SVE)",
            lambda w, o, h: o and not h and is_sve(w))
    open(out_path, "w").write("\n".join(out) + "\n")


if __name__ == "__main__":
    main(*sys.argv[1:4])
