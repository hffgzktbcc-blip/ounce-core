#!/usr/bin/env python3
"""Rebuild the ephemeris claims of arXiv 2202.03401 from its released transit times.

Standard library only. Pass marks are in CLAIMS.md.
usage: python3 -I check.py [DIR]   (DIR holds table3.csv and table4.csv; else download from Zenodo)
"""
import csv, hashlib, io, itertools, math, os, statistics, sys, urllib.request, zipfile
from decimal import Decimal

URL = "https://zenodo.org/api/records/5904270/files/tt-master.zip/content"
ZIP_SHA = "e61dd108cd8138c004d6b1dc998a694e05e915bf9828b6e7c315b7aefadd6453"
SHA = {"table3.csv": "368335b7355a007088a7853badcdb324a925408596b2ae3c2d90c847f1732fa4",
       "table4.csv": "1660b204ffb06f3d56f9260c5b9f65fbb1cb0b8e58d3cd7c0aa6062554b8231c"}
MS_PER_YR = 365.25 * 86400 * 1000
DPDT = [("WASP-012", -30.27, 1.11), ("WASP-004", -5.81, 1.58), ("WASP-045", -262.57, 28.35),
        ("CoRoT-02", -103.76, 6.33), ("TrES-1", -18.36, 3.73), ("TrES-5", -17.47, 3.79),
        ("WASP-161", -15500.0, 350.0), ("WASP-099", -305.85, 104.98), ("WASP-019", -3.54, 1.18),
        ("XO-3", -182.08, 12.96)]
LIN = list(itertools.product((False, True), repeat=3))        # floor, clip, scale
QUAD = list(itertools.product((False, True), repeat=5))       # floor, clip, scale, sigma0, printed


def check_sha(name, blob, want):
    got = hashlib.sha256(blob).hexdigest()
    if got != want:
        sys.exit("Could not check: %s sha256 is %s, expected %s" % (name, got, want))


def load(folder):
    blobs = {}
    if folder:
        for n in SHA:
            with open(os.path.join(folder, n), "rb") as f:
                blobs[n] = f.read()
    else:
        z = urllib.request.urlopen(URL, timeout=600).read()
        check_sha("tt-master.zip", z, ZIP_SHA)
        with zipfile.ZipFile(io.BytesIO(z)) as zf:
            for n in SHA:
                blobs[n] = zf.read("tt-master/3_database/" + n)
    for n, b in blobs.items():
        check_sha(n, b, SHA[n])
        print("input %s sha256 %s" % (n, SHA[n]))
    return [list(csv.reader(io.StringIO(blobs[n].decode("utf-8-sig"))))[1:] for n in sorted(SHA)]


def solve(a, b):
    """Gauss-Jordan; returns solution and inverse."""
    n = len(b)
    m = [a[i][:] + [float(i == j) for j in range(n)] + [b[i]] for i in range(n)]
    for c in range(n):
        p = max(range(c, n), key=lambda r: abs(m[r][c]))
        m[c], m[p] = m[p], m[c]
        m[c] = [v / m[c][c] for v in m[c]]
        for r in range(n):
            if r != c:
                m[r] = [v - m[r][c] * w for v, w in zip(m[r], m[c])]
    return [m[i][-1] for i in range(n)], [m[i][n:2 * n] for i in range(n)]


def wls(pts, s0, deg):
    """pts = (k, y, sigma). Fit y = poly(k). Returns coefficients, errors, chi2, residuals/sigma."""
    w = [1.0 / (s * s + s0 * s0) for _, _, s in pts]
    mid = sum(wi * p[0] for wi, p in zip(w, pts)) / sum(w)
    sc = max(abs(p[0] - mid) for p in pts) or 1.0
    X = [[((p[0] - mid) / sc) ** d for d in range(deg + 1)] for p in pts]
    A = [[math.fsum(wi * x[i] * x[j] for wi, x in zip(w, X)) for j in range(deg + 1)] for i in range(deg + 1)]
    b = [math.fsum(wi * x[i] * p[1] for wi, x, p in zip(w, X, pts)) for i in range(deg + 1)]
    c, cov = solve(A, b)
    z = [(p[1] - sum(ci * xi for ci, xi in zip(c, x))) * math.sqrt(wi) for wi, x, p in zip(w, X, pts)]
    # back to powers of k (k = 0 is the claimed reference transit)
    T = [[math.comb(d, j) * (-mid) ** (d - j) / sc ** d if d >= j else 0.0 for d in range(deg + 1)]
         for j in range(deg + 1)]
    coef = [sum(T[j][d] * c[d] for d in range(deg + 1)) for j in range(deg + 1)]
    err = [math.sqrt(sum(T[j][d] * cov[d][e] * T[j][e] for d in range(deg + 1) for e in range(deg + 1)))
           for j in range(deg + 1)]
    return coef, err, math.fsum(v * v for v in z), z


def prepare(pts, floor, clip, deg):
    if floor:
        pts = [(k, y, max(s, 0.0003)) for k, y, s in pts]
    while clip and len(pts) > deg + 2:
        z = wls(pts, 0.0, deg)[3]
        i = max(range(len(z)), key=lambda j: abs(z[j]))
        if abs(z[i]) <= 5:
            break
        pts = pts[:i] + pts[i + 1:]
    return pts


def sigma0(pts, deg):
    dof = len(pts) - deg - 1
    if dof <= 0 or wls(pts, 0.0, deg)[2] <= dof:
        return 0.0
    lo, hi = 0.0, 1.0
    while wls(pts, hi, deg)[2] > dof:
        hi *= 2
    for _ in range(60):
        m = (lo + hi) / 2
        lo, hi = (m, hi) if wls(pts, m, deg)[2] > dof else (lo, m)
    return hi


def half_unit(text):
    return 0.5 * 10.0 ** Decimal(text).as_tuple().exponent


def enough(pts, deg):
    return len({p[0] for p in pts}) > deg


def points(times, t0, per):
    out = []
    for t, s, _ in times:
        k = round((t - t0) / per)
        out.append((k, (t - t0) - per * k, s))
    return out


def name_of(i, r):
    return "%d:%s%s%s" % (i, "F" if r[0] else "-", "C" if r[1] else "-", "S" if r[2] else "-")


def main():
    t3, t4 = load(sys.argv[1] if len(sys.argv) > 1 else None)
    obs, bad = {}, 0
    for r in t4:
        try:
            t, s = float(r[2]), float(r[3])
        except ValueError:
            bad += 1
            continue
        if not s > 0:
            bad += 1
            continue
        obs.setdefault(r[0], []).append((t, s, r[6].strip()))

    print("\n== C1, C2: counts ==")
    med = statistics.median(len(v) for v in obs.values())
    print("C1 times: claim 8667, release rows %d (unusable: %d): %s" %
          (len(t4), bad, "reproduces" if len(t4) == 8667 else "does not reproduce"))
    print("C1 planets: claim 382, names in table4 %d, rows in table3 %d: %s" %
          (len({r[0] for r in t4}), len(t3),
           "reproduces" if len({r[0] for r in t4}) == 382 == len(t3) else "does not reproduce in full"))
    print("C2 median times per planet: claim 16, release %s: %s" %
          (med, "reproduces" if med == 16 else "does not reproduce"))
    # readings added after the first run
    for label, vals in (("N column, all rows of table3", [float(r[1]) for r in t3]),
                        ("N column, rows fitted by the paper", [float(r[1]) for r in t3 if r[9].strip() == "This work"]),
                        ("release times, planets fitted by the paper",
                         [len(obs.get(r[0], [])) for r in t3 if r[9].strip() == "This work"])):
        m = statistics.median(vals)
        print("C2 added reading (%s): %s: %s" % (label, m, "reproduces" if m == 16 else "does not reproduce"))

    print("\n== C4: printed sample row against the release ==")
    row = next(r for r in t3 if r[0] == "CoRoT-01")
    printed = ["67", "63.83", "0", "1.508968772", "8.3e-8", "2456268.99119", "0.00011"]
    diff = [(h, p, g) for h, p, g in zip("N chi2 sigma0 P eP T0 eT0".split(), printed, row[1:8])
            if float(p) != float(g)]
    print("differences (quantity, printed, release): %s -> %s" %
          (diff, "does not reproduce" if diff else "reproduces"))

    print("\n== C3: ephemerides, refitted. Readings are index:Floor,Clip,Scaled errors ==")
    print("== and the claimed P, T0 against the observations ==")
    allpass = [0] * len(LIN)
    ephpass = [0] * len(LIN)
    qpass = [[0] * 7 for _ in LIN]
    tally, obstally, fitted = {}, {}, 0
    nomatch = [0, 0]
    for r in t3:
        name, ref = r[0], r[9].strip()
        claim = [float(v) for v in r[1:8]]
        _, chi_c, s0_c, per, ep, t0, et = claim
        times = obs.get(name, [])
        if name in ("WASP-161", "XO-6"):
            times = [x for x in times if x[2] == "This work"]
        if name == "HAT-P-19":
            times = [x for x in times if abs(x[0] - 2458699.53657) > 1e-6]
        pts = points(times, t0, per)

        # claimed ephemeris against measurements, no refit
        if not pts:
            seen = "no observation exists"
        elif len(pts) < 3:
            seen = "Could not check (%d times)" % len(pts)
        else:
            dof = len(pts) - 2
            chi = math.fsum((y / s) ** 2 for _, y, s in pts)
            ok = chi <= dof + 3 * math.sqrt(2 * dof)
            seen = "%s (chi2 %.1f, dof %d)" % (
                "matches observations" if ok else "does not match within reported errors", chi, dof)
            if not ok:
                nomatch[s0_c > 0] += 1
        key = seen.split(" (")[0]
        obstally[key] = obstally.get(key, 0) + 1

        if ref != "This work":
            verdict = "undetermined (copied from %s, not a fit by this paper)" % ref
        elif not enough(pts, 1):
            verdict = "undetermined (fewer than 2 distinct transits)"
        else:
            fitted += 1
            good, eph, best = [], [], None
            for i, (floor, clip, scale) in enumerate(LIN):
                p = prepare(pts, floor, clip, 1)
                if not enough(p, 1):
                    continue
                dof = len(p) - 2
                chi = wls(p, 0.0, 1)[2]
                s0 = sigma0(p, 1)
                c, e, chi_s, _ = wls(p, s0, 1)
                f = math.sqrt(chi_s / dof) if scale and dof > 0 else 1.0
                oks = [len(p) == claim[0],
                       abs(chi - chi_c) <= max(0.01, 0.01 * chi_c),
                       abs(s0 - s0_c) <= max(0.00001, 0.05 * s0_c),
                       abs(c[1]) <= max(half_unit(r[4]), 0.1 * ep),
                       abs(e[1] * f - ep) <= max(half_unit(r[5]), 0.1 * ep),
                       abs(c[0]) <= max(half_unit(r[6]), 0.1 * et),
                       abs(e[0] * f - et) <= max(half_unit(r[7]), 0.1 * et)]
                # c is the offset from the claimed T0 and P
                for q, o in enumerate(oks):
                    qpass[i][q] += o
                if all(oks):
                    good.append(i)
                    allpass[i] += 1
                if oks[3] and oks[5]:
                    eph.append(i)
                    ephpass[i] += 1
                if best is None or sum(oks) > best[0]:
                    best = (sum(oks), i, oks, len(p), chi, s0, c, ep, et)
            if good:
                verdict = "reproduces under " + ",".join(name_of(i, LIN[i]) for i in good)
                tally["all seven"] = tally.get("all seven", 0) + 1
            else:
                n, i, oks, np_, chi, s0, c, _, _ = best
                miss = [h for h, o in zip("N chi2 sigma0 P eP T0 eT0".split(), oks) if not o]
                verdict = ("does not reproduce under any of 8; closest %s misses %s (N %d, chi2 %.2f, s0 %.5f,"
                           " dP %+.2f eP, dT0 %+.2f eT0)" %
                           (name_of(i, LIN[i]), "+".join(miss), np_, chi, s0, c[1] / ep, c[0] / et))
                k2 = "P and T0 only" if eph else "neither all seven nor P+T0"
                tally[k2] = tally.get(k2, 0) + 1
        print("%s | fit: %s | claim vs data: %s" % (name, verdict, seen))

    print("\n== C3 totals ==")
    print("rows fitted by the paper and refitted here: %d" % fitted)
    for k in sorted(tally):
        print("  rows passing %s under at least one reading: %d" % (k, tally[k]))
    print("per reading: rows passing all seven | P and T0 | N, chi2, sigma0, P, eP, T0, eT0")
    for i, rd in enumerate(LIN):
        print("  %s  %3d | %3d | %s" % (name_of(i, rd), allpass[i], ephpass[i], " ".join(map(str, qpass[i]))))
    print("claimed P, T0 against observations, all %d rows:" % len(t3))
    for k in sorted(obstally):
        print("  %s: %d" % (k, obstally[k]))
    print("  of the non-matching rows, the paper lists sigma0 > 0 (extra scatter) for %d and 0 for %d" %
          (nomatch[1], nomatch[0]))
    print("observations newer than the paper: none checked (Could not check)")

    print("\n== C5, C6: period change. Readings Floor,Clip,Scaled,sigma0,Printed equation ==")
    rows = {r[0]: r for r in t3}
    for name, val, err in DPDT:
        r = rows[name]
        per, t0 = float(r[4]), float(r[6])
        pts = points(obs[name], t0, per)
        res = []
        for floor, clip, scale, add, printed in QUAD:
            p = prepare(pts, floor, clip, 2)
            if len(p) < 4 or not enough(p, 2):
                continue
            s0 = sigma0(prepare(points(obs[name], t0, per), floor, clip, 1), 1) if add else 0.0
            c, e, chi, _ = wls(p, s0, 2)
            conv = (2 * per if printed else 2 / per) * MS_PER_YR
            f = math.sqrt(chi / (len(p) - 3)) if scale else 1.0
            v, ev = c[2] * conv, e[2] * f * conv
            ok = abs(v - val) <= max(0.5 * err, 0.01) and abs(ev - err) <= 0.1 * err
            tag = "".join(ch if on else "-" for ch, on in zip("FCS0P", (floor, clip, scale, add, printed)))
            res.append((abs(v - val) / err + abs(ev - err) / err, tag, v, ev, ok))
        if not res:
            print("%s claim %.2f +/- %.2f ms/yr | undetermined (too few times)" % (name, val, err))
            continue
        good = [x[1] for x in res if x[4]]
        _, tag, v, ev, _ = min(res)
        text = ("reproduces under %s" % ",".join(good)) if good else "does not reproduce under any of %d" % len(res)
        print("%s claim %.2f +/- %.2f ms/yr | %s | closest %s: %.2f +/- %.2f (n=%d times)" %
              (name, val, err, text, tag, v, ev, len(pts)))


if __name__ == "__main__":
    main()
