"""Compare the released TrES-3 rows with Saha et al. (2021), Table 8.

This is a deterministic transcription audit, not a new statistical test. The
source values were inspected before this script was written. The exact rule and
a known-wrong control are frozen in results-tres3-source.txt. Standard library
only; run from any directory with python3 -I.
"""
import csv
import re
import sys
from decimal import Decimal, ROUND_HALF_UP
from pathlib import Path

HERE = Path(__file__).resolve().parent.parent
REFERENCE = "2021AJ....162...18S"
VALUE = re.compile(r"\$\{(\d+\.\d+)\}_\{-(\d+\.\d+)\}\^\{\+(\d+\.\d+)\}\$")


def source_rows():
    rows = []
    target = ""
    with (HERE / "data/ajac01ddt8_ascii.txt").open(encoding="utf-8") as handle:
        for line in handle:
            if not line.startswith("\t"):
                target = line.split("\t", 1)[0]
            if target != "TrES-3 b":
                continue
            match = VALUE.search(line)
            if match:
                central, lower, upper = match.groups()
                rows.append((central, lower, upper))
    return rows


def released_rows():
    with (HERE / "data/table4.csv").open(encoding="utf-8-sig", newline="") as handle:
        rows = [row for row in csv.DictReader(handle)
                if row["System"] == "TrES-3" and row["Reference"].strip() == REFERENCE]
    return sorted(rows, key=lambda row: int(row["Orbit number"]))


def rounds_to(value, released):
    return value.quantize(Decimal(released), rounding=ROUND_HALF_UP) == Decimal(released)


def matches(source, released_time, released_uncertainty):
    central, lower, upper = (Decimal(value) for value in source)
    return (rounds_to(central, released_time)
            and rounds_to(max(lower, upper), released_uncertainty))


def main():
    sources = source_rows()
    released = released_rows()
    available = list(sources)
    matched = 0

    print("source: Saha et al. (2021), Table 8, DOI 10.3847/1538-3881/ac01dd")
    print("rule: released central time = source rounded to released digits; "
          "released uncertainty = larger one-sided source uncertainty rounded to released digits")

    for row in released:
        if not available:
            sys.exit("Could not check: no unused source row remains")
        released_time = row["T_mid"]
        index = min(range(len(available)),
                    key=lambda i: abs(Decimal(available[i][0]) - Decimal(released_time)))
        source = available.pop(index)
        central, lower, upper = source
        ok = matches(source, released_time, row["Uncertainty (days)"])
        matched += ok
        print("epoch %s: source %s +%s/-%s -> released %s +/-%s %s" % (
            row["Orbit number"], central, upper, lower, released_time,
            row["Uncertainty (days)"], "MATCH" if ok else "MISMATCH"))

    print("source rows checked: %d of %d released rows; source-only rows not checked: %d (%s)" % (
        matched, len(released), len(available), ", ".join(row[0] for row in available)))

    if sources:
        control_ok = not matches((str(Decimal(sources[0][0]) + Decimal("0.00001")),
                                  sources[0][1], sources[0][2]),
                                 released[0]["T_mid"], released[0]["Uncertainty (days)"])
    else:
        control_ok = False
    print("negative control: source time +0.00001 d -> %s (wanted MISMATCH) %s" % (
        "MISMATCH" if control_ok else "MATCH", "ok" if control_ok else "FAILED"))

    ok = bool(released) and matched == len(released) and not available and control_ok
    print("result: %d MATCH, %d MISMATCH; %s, residual cause not checked" % (
        matched, len(released) - matched,
        "transcription confirmed" if ok else "transcription check FAILED"))
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
