#!/usr/bin/env python3
"""Compares two fuzz_host SVE traces of the same seed: a real chip and Arm's Sail model (sail_host).

    compare.py <chip.trace> <model.trace>

Exit 0: every word both gave an answer for agrees. 1: at least one disagreement. 2: could not compare.
No emulator is involved. Every disagreement is printed.
"""
import sys

# Output side of a T line, after "=>": NZCV, FPSR, X0-X30, V0-V31, "P", P0-P15.
OUTPUTS = ["NZCV", "FPSR"] + [f"X{i}" for i in range(31)] + [f"V{i}" for i in range(32)] + [None] + [f"P{i}" for i in range(16)]


def stop(why):
    print(f"could not check: {why}")
    sys.exit(2)


def read(path):
    with open(path) as f:
        lines = f.read().splitlines()
    if not lines or lines[0] != "H sve_vl=16":
        stop(f"{path}: expected 'H sve_vl=16', got {lines[0] if lines else 'an empty file'!r}")
    cases = []
    for n, line in enumerate(lines[1:], 2):
        parts = line.split()
        if len(parts) == 2 and parts[0] == "U":
            cases.append(("U", parts[1], None, None))
        elif len(parts) == 3 and parts[0] == "K":
            cases.append(("K", parts[2], None, None))
        elif len(parts) > 2 and parts[0] == "T" and "=>" in parts:
            arrow = parts.index("=>")
            out = parts[arrow + 1:]
            if len(out) != len(OUTPUTS):
                stop(f"{path}:{n}: {len(out)} output fields, expected {len(OUTPUTS)}")
            cases.append(("T", parts[1], parts[2:arrow], out))
        else:
            stop(f"{path}:{n}: unexpected line {line[:80]!r}")
    return cases


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    chip, model = read(sys.argv[1]), read(sys.argv[2])
    if len(chip) != len(model):
        stop(f"{len(chip)} words in the chip trace, {len(model)} in the model trace")
    same = undefined = mismatch = chip_only = model_only = neither = no_model_t = no_model_u = chip_skip = 0
    for (ck, cw, cin, cout), (mk, mw, min_, mout) in zip(chip, model):
        if cw != mw or (cin and min_ and cin != min_):
            stop(f"the traces are not the same word stream (chip {cw}, model {mw}, or their inputs differ)")
        if ck == "K":
            if mk == "K":
                neither += 1
            else:
                chip_skip += 1
        elif mk == "K":
            no_model_t += ck == "T"
            no_model_u += ck == "U"
        elif ck == "U" and mk == "U":
            undefined += 1
        elif mk == "U":
            chip_only += 1
            print(f"DISAGREE {cw}: chip ran it, model says UNDEFINED")
        elif ck == "U":
            model_only += 1
            print(f"DISAGREE {cw}: model ran it, chip says UNDEFINED")
        elif cout == mout:
            same += 1
        else:
            mismatch += 1
            diffs = [f"{name} chip={c} model={m}" for name, c, m in zip(OUTPUTS, cout, mout) if c != m]
            print(f"MISMATCH {cw}: " + "; ".join(diffs))
    print(f"words: {len(chip)}")
    print(f"both ran it, identical: {same}")
    print(f"both UNDEFINED: {undefined}")
    print(f"MISMATCH: {mismatch}")
    print(f"chip ran it, model says UNDEFINED: {chip_only}")
    print(f"model ran it, chip says UNDEFINED: {model_only}")
    print(f"model gave no result: {no_model_t + no_model_u} (chip ran {no_model_t}, chip UNDEFINED {no_model_u})")
    print(f"not run on either: {neither}")
    print(f"not run on the chip only: {chip_skip}")
    if mismatch or chip_only or model_only or chip_skip:
        sys.exit(1)
    if not same:
        stop("no word was run by both")


if __name__ == "__main__":
    main()
