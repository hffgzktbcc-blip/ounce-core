#!/usr/bin/env python3
"""The full-length run of hawking_tw.py (t = 150), one batch of 250 trajectories at a time.

usage:
  ounce_twa_full.py batch CASE BATCH SEED [--rows R] [--out DIR] [--tmax T]
      Simulates the first R trajectories (default: all 250) of one batch, with the seeds that run_case() uses, and
      prints one sha256 per trajectory. With --out, also saves the final-time densities to DIR.
  ounce_twa_full.py verdict DIR SAMPLES [--tmax T]
      Joins the saved batches in DIR and prints hawking_tw.analyse_case()'s window statistic and the pass mark.

The initial noise is drawn for the whole batch even when only R trajectories are simulated, so trajectory i is the
same calculation either way. No multiprocessing and no timings, so outputs from two machines can be compared as text.
"""
import argparse
import hashlib
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import numpy as np
import hawking_tw as h

SIZE = 250  # run_case()'s batch size
CASES = {"horizon": {}, "control_step": {"cR": 0.8}, "control_uniform": {"cR": 1.0}}  # as in main_run()


def batch(args):
    cfg = h.make_cfg(tmax=args.tmax, **CASES[args.case])
    seeds = np.random.SeedSequence(args.seed).spawn(args.batch + 1)
    rows = args.rows
    if rows < SIZE:
        whole = h.vacuum_noise
        h.vacuum_noise = lambda rng, ns, c, k, speed: whole(rng, SIZE, c, k, speed)[:ns]
    res = h.simulate((cfg, seeds[args.batch], rows, True, True, True))
    for row in range(rows):
        digest = hashlib.sha256(res["dens"][:, row].tobytes() + res["norm"][:, row].tobytes()).hexdigest()
        print(f"{args.case} seed {args.seed} batch {args.batch} row {row} {digest}")
    if args.out:
        os.makedirs(args.out, exist_ok=True)
        np.save(os.path.join(args.out, f"{args.case}-{args.batch:03d}.npy"), res["dens"][-1])


def verdict(args):
    cases = {name: h.make_cfg(tmax=args.tmax, **extra) for name, extra in CASES.items()}
    _, kin = h.pair_kinematics(cases["horizon"])
    win = (kin[:, 3].min() - 0.03, kin[:, 3].max() + 0.03)
    edges = np.arange(0.3, 2.41, 0.1)
    rc = 0.5 * (edges[1:] + edges[:-1])
    sigmas = {}
    for name, cfg in cases.items():
        parts = [np.load(os.path.join(args.dir, f"{name}-{i:03d}.npy")) for i in range(args.samples // SIZE)]
        dens = np.concatenate(parts, axis=0)
        st = h.analyse_case({"dens": dens[None], "times": np.array([args.tmax])}, cfg, edges, win, 200)
        sigmas[name] = st["R"] / st["R_err"]
        near = np.where((rc >= 1.0) & (rc <= 1.6))[0]
        deepest = near[np.argmin(st["A"][near])]
        print(f"{name}: {dens.shape[0]} trajectories; window statistic R = {st['R']:.3e} +- {st['R_err']:.2e} "
              f"({sigmas[name]:+.2f} sigma); deepest A(rho) for 1.0..1.6 = {st['A'][deepest]:.2e} "
              f"+- {st['A_err'][deepest]:.2e} at rho {rc[deepest]:.2f}")
    # The rule of the 13 December follow-up (ounce-artifacts analogue-hawking/2026-12-13-native-reference).
    ok = sigmas["horizon"] <= -3 and all(abs(sigmas[n]) < 2 for n in ("control_step", "control_uniform"))
    print(f"pass mark (horizon R at least 3 sigma below zero, both controls within 2 sigma): {'PASS' if ok else 'FAIL'}")


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    sub = ap.add_subparsers(dest="cmd", required=True)
    b = sub.add_parser("batch")
    b.add_argument("case", choices=CASES)
    b.add_argument("batch", type=int)
    b.add_argument("seed", type=int)
    b.add_argument("--rows", type=int, default=SIZE, choices=range(1, SIZE + 1), metavar="R")
    b.add_argument("--out")
    b.add_argument("--tmax", type=float, default=150.0)
    v = sub.add_parser("verdict")
    v.add_argument("dir")
    v.add_argument("samples", type=int)
    v.add_argument("--tmax", type=float, default=150.0)
    args = ap.parse_args()
    (batch if args.cmd == "batch" else verdict)(args)


if __name__ == "__main__":
    main()
