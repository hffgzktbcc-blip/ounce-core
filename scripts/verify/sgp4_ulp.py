#!/usr/bin/env python3
"""Classify the differences between two SGP4 Big Tech outputs in ulp and in physical units.

Both files have the format written by docs/verify/bigtech/sgp4_drv.cpp: per line
`<sat> <minutes> <x> <y> <z> <vx> <vy> <vz>` with each value the 16-hex-digit IEEE-754 bit
pattern of a double (position in km, velocity in km/s), or an `EXC` / `TLE-EXC` / summary line.

  scripts/verify/sgp4_ulp.py REFERENCE OUTPUT        # e.g. docs/verify/sgp4-bigtech/expected.txt out.sgp4_O2.interpreter

Reports: lines compared, non-numeric lines that differ, numeric lines that differ, the ulp distance
per component (median / 95th percentile / max), and the largest position and velocity differences
in metres and mm/s. It compares bits, so it names no reference beyond the two files you give it:
say which is which (for the committed expected.txt it is a macOS-libm native build; the OUTPUT is a
musl-libm guest ELF run under ounce-core). Exit 0 always; this is a report, not a pass/fail gate.
"""
import struct
import sys


def bits(h):
    return struct.unpack(">d", bytes.fromhex(h))[0], int(h, 16)


def ulp_distance(a_bits, b_bits):
    """Number of representable doubles between two values (sign-magnitude to ordered integers)."""
    def ordered(b):
        return b if b < 1 << 63 else -(b - (1 << 63))
    return abs(ordered(a_bits) - ordered(b_bits))


def pct(sorted_vals, q):
    return sorted_vals[min(len(sorted_vals) - 1, int(q * len(sorted_vals)))]


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    ref = open(sys.argv[1]).read().splitlines()
    out = open(sys.argv[2]).read().splitlines()
    if len(ref) != len(out):
        sys.exit(f"line counts differ: {len(ref)} vs {len(out)}")
    nonnum_diff = num_rows = num_diff = 0
    ulps = []
    worst_pos = worst_vel = (0.0, "")
    for a, b in zip(ref, out):
        fa, fb = a.split(), b.split()
        numeric = len(fa) == 8 and len(fb) == 8
        if not numeric:
            nonnum_diff += a != b
            continue
        num_rows += 1
        if a == b:
            continue
        num_diff += 1
        va = [bits(h) for h in fa[2:]]
        vb = [bits(h) for h in fb[2:]]
        ulps += [ulp_distance(x[1], y[1]) for x, y in zip(va, vb)]
        dpos = sum((x[0] - y[0]) ** 2 for x, y in zip(va[:3], vb[:3])) ** 0.5 * 1000.0  # km -> m
        dvel = sum((x[0] - y[0]) ** 2 for x, y in zip(va[3:], vb[3:])) ** 0.5 * 1e6  # km/s -> mm/s
        tag = f"sat {fa[0]} t={fa[1]} min"
        worst_pos = max(worst_pos, (dpos, tag))
        worst_vel = max(worst_vel, (dvel, tag))
    nonzero = sorted(u for u in ulps if u)
    print(f"lines: {len(ref)}; non-numeric lines differing: {nonnum_diff}")
    print(f"numeric rows: {num_rows}; rows with any difference: {num_diff}; "
          f"identical numeric rows: {num_rows - num_diff}")
    print(f"components compared in differing rows: {len(ulps)}; differing components: {len(nonzero)}")
    if nonzero:
        print(f"ulp distance of differing components: median {pct(nonzero, 0.5)}, "
              f"p95 {pct(nonzero, 0.95)}, max {nonzero[-1]}")
        print(f"largest position difference: {worst_pos[0]:.3e} m ({worst_pos[1]})")
        print(f"largest velocity difference: {worst_vel[0]:.3e} mm/s ({worst_vel[1]})")


if __name__ == "__main__":
    main()
