#!/usr/bin/env python3
"""Small, deterministic TWA driver for running hawking_tw.py under ounce-core.

Stdlib + numpy + scipy only. No multiprocessing (ounce-core has no fork).
Output is plain text with no timings, so two runs on different engines can be
compared with `cmp`. See OUNCE_RUN.md for the commands and what is checked.
"""
import hashlib
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import numpy as np  # noqa: E402

import hawking_tw as h  # noqa: E402


def digest(a):
    return hashlib.sha256(np.ascontiguousarray(a).tobytes()).hexdigest()


def residual(wigner):
    cfg = h.make_cfg(tmax=4.0, nsnap=3)
    r = h.simulate((cfg, np.random.SeedSequence(2026), 2, False, wigner, True))
    return float(np.abs(r["dens"] / cfg["n"] - 1.0).max())


def stationarity():
    """Noise-free flow: density must stay at n. The pass/fail line matches
    selftest() check 2 (noise=False, wigner=False). The wigner=True line is
    informational: without noise, nothing compensates the g/dx Wigner shift,
    so that flow is not stationary and the residual is expected to be large."""
    print("== stationarity (noise-free, N=512, t=4, nsnap=3)")
    resid = residual(False)
    print("max |dens/n - 1| (noise=False, wigner=False, as selftest) = %.3e" % resid)
    print("residual < 1e-10: %s" % ("yes" if resid < 1e-10 else "NO"))
    print("info: max |dens/n - 1| (noise=False, wigner=True) = %.3e" % residual(True))
    return resid


def noisy():
    cfg = h.make_cfg(tmax=4.0, nsnap=3)
    seeds = np.random.SeedSequence(2026).spawn(2)
    for i, s in enumerate(seeds):
        r = h.simulate((cfg, s, 4, True, True, True))
        print("== noisy batch %d (batch=4)" % i)
        for name in sorted(r):
            a = np.asarray(r[name])
            print("%s %s %s" % (name, tuple(a.shape), digest(a)))
        print("mean(dens) = %.17g" % float(np.mean(r["dens"])))


def main():
    stationarity()
    noisy()


if __name__ == "__main__":
    main()
