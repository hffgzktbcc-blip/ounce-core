#!/usr/bin/env python3
"""Sensitivity sweep for arXiv 2202.03401. The rules are in SWEEP.md, written before the first run.

Standard library only. The fit is check.py's own (imported, not copied or edited).
usage: python3 -I sweep.py [DIR]   (DIR holds table3.csv and table4.csv, default archive-crosscheck/data)
exit 0: both controls passed. exit 1: a control failed.
"""
import importlib.util, itertools, math, os, random, sys

sys.dont_write_bytecode = True
HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("check", os.path.join(HERE, "check.py"))
check = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check)

FUTURE_BJD = 2462502.5  # 2030-01-01
QUAD16 = list(itertools.product((False, True), repeat=4))  # floor, clip, sigma0, scale
LIN8 = list(itertools.product((False, True), repeat=3))    # floor, clip, sigma0
SEEDS = range(20)


def period_change(pts, per, floor, clip, add, scale):
    """dP/dt in ms/yr and its error, usual equation, one reading. None if too few times."""
    p = check.prepare(pts, floor, clip, 2)
    if len(p) < 4 or not check.enough(p, 2):
        return None
    s0 = check.sigma0(check.prepare(pts, floor, clip, 1), 1) if add else 0.0
    c, e, chi, _ = check.wls(p, s0, 2)
    conv = 2 / per * check.MS_PER_YR
    f = math.sqrt(chi / (len(p) - 3)) if scale else 1.0
    return c[2] * conv, e[2] * f * conv


def detected(fit, claim):
    return fit is not None and fit[0] * claim > 0 and abs(fit[0]) >= 3 * fit[1]


def sweep16(pts, per, claim):
    """Returns (readings detected, readings with the claimed sign, fits)."""
    fits = [period_change(pts, per, *r) for r in QUAD16]
    return (sum(detected(f, claim) for f in fits),
            sum(f is not None and f[0] * claim > 0 for f in fits), fits)


def word(n, of):
    return "survives" if n == of else "does not survive" if n == 0 else "depends on method"


def main():
    data = sys.argv[1] if len(sys.argv) > 1 else os.path.join(HERE, "archive-crosscheck", "data")
    t3, t4 = check.load(data)
    obs = {}
    for r in t4:
        try:
            t, s = float(r[2]), float(r[3])
        except ValueError:
            continue
        if s > 0:
            obs.setdefault(r[0], []).append((t, s, r[6].strip()))
    rows = {r[0]: r for r in t3}
    planets = [(n, v, float(rows[n][4]), float(rows[n][6])) for n, v, _ in check.DPDT]

    print("\n== A: is the period changing? 16 readings each, rule: claimed sign and >= 3 sigma ==")
    tally = {}
    for name, val, per, t0 in planets:
        pts = check.points(obs[name], t0, per)
        hit, sign, fits = sweep16(pts, per, val)
        got = [f for f in fits if f is not None]
        sig = [abs(v) / e for v, e in got]
        verdict = word(hit, len(QUAD16))
        tally[verdict] = tally.get(verdict, 0) + 1
        print("%s claim %.2f ms/yr: %s | detected %d/16, claimed sign %d/16 | value %.2f to %.2f,"
              " %.1f to %.1f sigma, n=%d" % (name, val, verdict, hit, sign, min(v for v, _ in got),
                                            max(v for v, _ in got), min(sig), max(sig), len(pts)))
    print("A totals: " + ", ".join("%s %d" % (k, tally[k]) for k in sorted(tally)))

    def leave_one_out(floor, add):
        for name, val, per, t0 in planets:
            base = period_change(check.points(obs[name], t0, per), per, floor, False, add, False)
            if not detected(base, val):
                print("%s: not detected with all sources (%.2f +/- %.2f)" % (name, base[0], base[1]))
                continue
            sources = sorted({x[2] for x in obs[name]})
            broke = []
            for src in sources:
                kept = [x for x in obs[name] if x[2] != src]
                fit = period_change(check.points(kept, t0, per), per, floor, False, add, False)
                if not detected(fit, val):
                    got = "too few times left" if fit is None else "%.2f +/- %.2f" % fit
                    broke.append("%s (%d of %d times; then %s)" %
                                 (src, len(obs[name]) - len(kept), len(obs[name]), got))
            print("%s: %d sources, %s" % (name, len(sources),
                  "detected without any one of them" if not broke else "lost without: " + " | ".join(broke)))

    print("\n== A: leave one source out (rule's fit: sigma0 added, no floor, no clipping) ==")
    leave_one_out(False, True)

    print("\n== Added after the first run (no rule changed) ==")
    print("The paper's period changes reproduce without sigma0 (RECEIPT.md), so the fit above is not theirs.")
    print("detected, split by sigma0 (8 readings each):")
    for name, val, per, t0 in planets:
        fits = sweep16(check.points(obs[name], t0, per), per, val)[2]
        by = [sum(detected(f, val) for r, f in zip(QUAD16, fits) if r[2] == add) for add in (False, True)]
        print("  %s: without sigma0 %d/8, with sigma0 %d/8" % (name, by[0], by[1]))
    print("leave one source out again (0.0003 d floor, no sigma0, no clipping):")
    leave_one_out(True, False)

    print("\n== B: do the published P and T0 predict the 2030 transit? 8 readings, rule: within claimed 1 sigma ==")
    tally, names, worst = {}, {}, []
    for r in t3:
        name = r[0]
        if r[9].strip() != "This work":
            continue
        per, ep, t0, et = float(r[4]), float(r[5]), float(r[6]), float(r[7])
        times = obs.get(name, [])
        if name in ("WASP-161", "XO-6"):
            times = [x for x in times if x[2] == "This work"]
        if name == "HAT-P-19":
            times = [x for x in times if abs(x[0] - 2458699.53657) > 1e-6]
        pts = check.points(times, t0, per)
        if not check.enough(pts, 1):
            continue
        n = round((FUTURE_BJD - t0) / per)
        claimed = math.hypot(et, n * ep)
        off = []
        for floor, clip, add in LIN8:
            p = check.prepare(pts, floor, clip, 1)
            if not check.enough(p, 1):
                continue
            c = check.wls(p, check.sigma0(p, 1) if add else 0.0, 1)[0]
            off.append(abs(c[0] + c[1] * n) / claimed)
        verdict = word(sum(o <= 1 for o in off), len(off))
        tally[verdict] = tally.get(verdict, 0) + 1
        names.setdefault(verdict, []).append(name)
        worst.append((max(off), name, max(off) * claimed * 1440))
    print("rows swept: %d" % len(worst))
    for k in sorted(tally):
        print("  %s: %d" % (k, tally[k]))
    for k in ("does not survive", "depends on method"):
        print("%s: %s" % (k, ", ".join(names.get(k, [])) or "none"))
    print("largest disagreements at 2030 (times the claimed 1 sigma, minutes):")
    for ratio, name, minutes in sorted(worst, reverse=True)[:10]:
        print("  %s %.1f sigma, %.1f min" % (name, ratio, minutes))

    print("\n== Controls ==")
    survivors, trials = 0, 0
    for name, val, per, t0 in planets:
        pts = check.points(obs[name], t0, per)
        s0 = check.sigma0(pts, 1)
        for seed in SEEDS:
            rng = random.Random("%s:%d" % (name, seed))
            fake = [(k, rng.gauss(0.0, math.hypot(s, s0)), s) for k, _, s in pts]
            survivors += sweep16(fake, per, val)[0] == len(QUAD16)
            trials += 1
    null_ok = survivors <= trials // 20
    print("control 1 (no period change): %d of %d trials detected in all 16 readings, limit %d: %s" %
          (survivors, trials, trials // 20, "passed" if null_ok else "FAILED"))
    flipped = sum(sweep16(check.points(obs[n], t0, per), per, -val)[0] == len(QUAD16)
                  for n, val, per, t0 in planets)
    print("control 2 (claimed sign negated): %d planets survive, limit 0: %s" %
          (flipped, "passed" if flipped == 0 else "FAILED"))
    print("detrending: could_not_check (this starts from the released mid-times, not light curves)")
    if not (null_ok and flipped == 0):
        print("a control failed: conclusion A is undetermined")
        sys.exit(1)


if __name__ == "__main__":
    main()
