#!/usr/bin/env python3
"""Rerun Table 2 of De Leo & Pontani (2022), doi 10.1007/s42496-022-00122-9.

Standard library only. Run from the repository root:

    python3 -I docs/paper-receipts/s42496/check.py

Integrator: Dormand-Prince 5(4) with adaptive steps. Every integration checks
that the modified Jacobi integral of its own arc (paper Eq. 8) stays put.
See CLAIMS.md for the equations, the assumptions and the pass rule.
"""

import math
import multiprocessing
import sys

DU = 384400.0        # km (not printed in the paper)
R_MOON = 1737.4      # km (not printed in the paper)
G0 = 9.8             # m/s^2 (paper)
A_LT = 2e-5 * G0     # m/s^2 (paper)

MUS = {"paper": 1.0 / 82.27, "alt": 0.0121505856}
TUS = {"GM": math.sqrt(DU ** 3 / 403503.2355),
       "sidereal": 27.321661 * 86400.0 / (2.0 * math.pi),
       # added AFTER the first run: GM of the Earth alone. This does not match
       # the paper's definition of TU; it is listed to show what orbit (a) needs.
       "posthoc": math.sqrt(DU ** 3 / 398600.4418)}

# name, C0, alpha (deg), x0, sign of vy0, D_moon (km), T (day)
ROWS = [("a", 3.17, 0.0, 0.99505, 1, 1033.0, 27.4),
        ("b", 3.21, 135.0, 1.0799, 1, 5168.0, 31.3),
        ("c", 3.00, 90.0, 0.79661, 1, 21420.0, 54.3),
        ("d", 2.91, 315.0, 0.95500, -1, 10790.0, 70.6)]

TOL_FINE = 1e-13
TOL_SCAN = 1e-11
JACOBI_LIMIT = 1e-10
C0_HALF_WIDTH = 0.005   # every C0 that rounds to the printed two decimals
# half of the last printed digit of x0
X0_HALF_DIGIT = {"a": 5e-6, "b": 5e-5, "c": 5e-6, "d": 5e-6}
MAX_CROSSING = 8        # the paper searched at most 6
SCAN_POINTS = 101
T_TOL_DAY = 0.1
D_TOL_REL = 0.01


class Collision(Exception):
    """Moon impact or runaway step count; args = (crossings, drift)."""


def rhs(x, y, u, v, mu, ax, ay):
    dx1 = x + mu
    dx2 = x + mu - 1.0
    s1 = dx1 * dx1 + y * y
    s2 = dx2 * dx2 + y * y
    k1 = (1.0 - mu) / (s1 * math.sqrt(s1))
    k2 = mu / (s2 * math.sqrt(s2))
    return (u, v,
            2.0 * v + x - k1 * dx1 - k2 * dx2 + ax,
            -2.0 * u + y - k1 * y - k2 * y + ay)


def jacobi(s, mu, ax, ay):
    x, y, u, v = s
    r1 = math.hypot(x + mu, y)
    r2 = math.hypot(x + mu - 1.0, y)
    return (x * x + y * y + 2.0 * (1.0 - mu) / r1 + 2.0 * mu / r2
            + 2.0 * (ax * x + ay * y) - u * u - v * v)


def step(s, k1, h, mu, ax, ay):
    """One Dormand-Prince step: new state, its derivative, error vector."""
    x0, x1, x2, x3 = s
    a = k1
    k2 = rhs(x0 + h * a[0] / 5, x1 + h * a[1] / 5, x2 + h * a[2] / 5, x3 + h * a[3] / 5, mu, ax, ay)
    b = k2
    k3 = rhs(x0 + h * (3 * a[0] + 9 * b[0]) / 40, x1 + h * (3 * a[1] + 9 * b[1]) / 40,
             x2 + h * (3 * a[2] + 9 * b[2]) / 40, x3 + h * (3 * a[3] + 9 * b[3]) / 40, mu, ax, ay)
    c = k3
    k4 = rhs(*[s[i] + h * (44 / 45 * a[i] - 56 / 15 * b[i] + 32 / 9 * c[i]) for i in range(4)],
             mu, ax, ay)
    d = k4
    k5 = rhs(*[s[i] + h * (19372 / 6561 * a[i] - 25360 / 2187 * b[i] + 64448 / 6561 * c[i]
                           - 212 / 729 * d[i]) for i in range(4)], mu, ax, ay)
    e = k5
    k6 = rhs(*[s[i] + h * (9017 / 3168 * a[i] - 355 / 33 * b[i] + 46732 / 5247 * c[i]
                           + 49 / 176 * d[i] - 5103 / 18656 * e[i]) for i in range(4)], mu, ax, ay)
    f = k6
    new = [s[i] + h * (35 / 384 * a[i] + 500 / 1113 * c[i] + 125 / 192 * d[i]
                       - 2187 / 6784 * e[i] + 11 / 84 * f[i]) for i in range(4)]
    g = rhs(*new, mu, ax, ay)
    err = [h * (71 / 57600 * a[i] - 71 / 16695 * c[i] + 71 / 1920 * d[i]
                - 17253 / 339200 * e[i] + 22 / 525 * f[i] - 1 / 40 * g[i]) for i in range(4)]
    return new, g, err


def refine(s, k, h, func, mu, ax, ay):
    """Find the fraction of the step where func(state) changes sign."""
    lo, hi = 0.0, h
    flo = func(s)
    for _ in range(60):
        mid = 0.5 * (lo + hi)
        new = step(s, k, mid, mu, ax, ay)[0]
        if (func(new) < 0) == (flo < 0):
            lo = mid
        else:
            hi = mid
        if hi - lo < 1e-13:
            break
    return hi, step(s, k, hi, mu, ax, ay)[0]


def integrate(s0, t_end, mu, ax, ay, tol):
    """Integrate for t_end TU. Returns end state, x-axis crossings, closest
    Moon-centre distance (DU) and the largest Jacobi drift."""
    s = list(s0)
    t = 0.0
    h = 1e-4
    k = rhs(*s, mu, ax, ay)
    c_start = jacobi(s, mu, ax, ay)
    drift = 0.0
    crossings = []   # (t, state, closest distance so far)
    moon = 1.0 - mu
    rmin = math.hypot(s[0] - moon, s[1])

    def radial(q):
        return (q[0] - moon) * q[2] + q[1] * q[3]

    steps = 0
    while t < t_end:
        h = min(h, t_end - t)
        new, k_new, err = step(s, k, h, mu, ax, ay)
        norm = max(abs(err[i]) / (tol * (1.0 + abs(s[i]))) for i in range(4))
        if norm > 1.0:
            h *= max(0.1, 0.9 * norm ** -0.2)
            continue
        if radial(s) < 0.0 <= radial(new):
            q = refine(s, k, h, radial, mu, ax, ay)[1]
            rmin = min(rmin, math.hypot(q[0] - moon, q[1]))
        rmin = min(rmin, math.hypot(new[0] - moon, new[1]))
        if rmin * DU < 0.5 * R_MOON:
            raise Collision(crossings, drift)
        if s[1] != 0.0 and (s[1] < 0.0) != (new[1] < 0.0):
            tau, q = refine(s, k, h, lambda z: z[1], mu, ax, ay)
            crossings.append((t + tau, q, rmin))
        t += h
        s, k = new, k_new
        drift = max(drift, abs(jacobi(s, mu, ax, ay) - c_start))
        h *= min(5.0, 0.9 * (norm + 1e-30) ** -0.2)
        steps += 1
        if steps > 400000 or h < 1e-12:
            raise Collision(crossings, drift)
    return s, crossings, rmin, drift


class Reading:
    def __init__(self, mu_name, tu_name, cdef, sign, mirror, asign=1):
        self.asign = asign
        self.mu_name, self.tu_name = mu_name, tu_name
        self.cdef, self.sign, self.mirror = cdef, sign, mirror
        self.mu = MUS[mu_name]
        tu = TUS[tu_name]
        self.day = tu / 86400.0                       # days per TU
        self.vu = DU * 1000.0 / tu                    # m/s per DU/TU
        self.a = A_LT / 1000.0 * tu * tu / DU         # thrust in DU/TU^2

    def label(self):
        return "mu=%-5s TU=%-8s C0=%-9s vy0=%-7s alpha=%-7s thrust=%s" % (
            self.mu_name, self.tu_name, self.cdef,
            "table" if self.sign == 1 else "flipped",
            "table" if self.asign == 1 else "negated",
            "mirror" if self.mirror else "constant")

    def thrust(self, alpha):
        rad = math.radians(self.asign * alpha)
        return self.a * math.cos(rad), self.a * math.sin(rad)

    def start(self, row, c0):
        _, _, alpha, x0, row_sign, _, _ = row
        ax, ay = self.thrust(alpha)
        v2 = jacobi((x0, 0.0, 0.0, 0.0), self.mu, 0.0, 0.0) - c0
        if self.cdef == "modified":
            v2 += 2.0 * ax * x0
        if v2 < 0.0:
            return None
        return (x0, 0.0, 0.0, self.sign * row_sign * math.sqrt(v2))


def half_crossing(reading, row, c0, tol):
    """Arc one, up to 0.65 T + 1.5 d (cut short at a Moon impact).
    Returns start, x-axis crossings and Jacobi drift."""
    s0 = reading.start(row, c0)
    if s0 is None:
        return None, [], 0.0
    ax, ay = reading.thrust(row[2])
    t_end = (0.65 * row[6] + 1.5) / reading.day
    try:
        _, crossings, _, drift = integrate(s0, t_end, reading.mu, ax, ay, tol)
    except Collision as stop:
        crossings, drift = stop.args
    return s0, crossings, drift


def nearest(crossings, t_half):
    if not crossings:
        return None
    i = min(range(len(crossings)), key=lambda j: abs(crossings[j][0] - t_half))
    return i + 1, crossings[i]


def full_loop(reading, row, c0, index=None, tol=TOL_FINE):
    """Whole loop. Thrust switches to -alpha at x-axis crossing `index`
    (default: the one nearest T/2) in the mirror reading."""
    alpha, period_day = row[2], row[6]
    s0, crossings, drift1 = half_crossing(reading, row, c0, tol)
    t_claim = period_day / reading.day
    if index is None:
        found = nearest(crossings, 0.5 * t_claim)
        if found is None:
            raise Collision([], 0.0)
        index = found[0]
    t_k, q, rmin1 = crossings[index - 1]
    ax, ay = reading.thrust(-alpha if reading.mirror else alpha)
    # to the paper's T (miss distance) and to 2*t_k (our own closure)
    end_claim, _, rmin2, drift2 = integrate(q, t_claim - t_k, reading.mu, ax, ay, tol)
    end_own, _, rmin3, drift3 = integrate(q, t_k, reading.mu, ax, ay, tol)

    def miss(e):
        return math.hypot(e[0] - s0[0], e[1] - s0[1]) * DU

    return {"s0": s0, "k": index, "t_first": crossings[0][0] * reading.day,
            "period": 2.0 * t_k * reading.day, "vx": q[2],
            "d": min(rmin1, rmin3) * DU - R_MOON,
            "miss_t": miss(end_claim), "miss_own": miss(end_own),
            "drift": max(drift1, drift2, drift3)}


def printed_values(job):
    reading, row = job
    try:
        return full_loop(reading, row, row[1])
    except (Collision, IndexError, ValueError):
        return None


def scan_point(job):
    reading, row, c0 = job
    crossings = half_crossing(reading, row, c0, TOL_SCAN)[1]
    return [(c[0], c[1][2]) for c in crossings]


def solve_root(job):
    """Secant/bisection on x' at crossing k between two C0 values."""
    reading, row, k, lo, hi = job

    def f(c0):
        crossings = half_crossing(reading, row, c0, TOL_FINE)[1]
        return crossings[k - 1][1][2]

    try:
        flo, fhi = f(lo), f(hi)
        if (flo < 0) == (fhi < 0):
            return None
        side = 0
        for _ in range(60):
            mid = hi - fhi * (hi - lo) / (fhi - flo)     # Illinois method
            if not lo < mid < hi:
                mid = 0.5 * (lo + hi)
            fm = f(mid)
            if abs(fm) < 1e-9 or hi - lo < 1e-14:
                break
            if (fm < 0) == (flo < 0):
                lo, flo = mid, fm
                if side == -1:
                    fhi *= 0.5
                side = -1
            else:
                hi, fhi = mid, fm
                if side == 1:
                    flo *= 0.5
                side = 1
        if abs(fm) >= 1e-8:
            return None
        out = full_loop(reading, row, mid, index=k)
        out["c0"] = mid
        return out
    except (Collision, IndexError, ValueError):
        return None


def find_roots(pool, reading, row):
    """All orthogonal crossings for C0 within its rounding, at this x0."""
    c0 = row[1]
    grid = [c0 - C0_HALF_WIDTH + 2 * C0_HALF_WIDTH * i / (SCAN_POINTS - 1)
            for i in range(SCAN_POINTS)]
    samples = pool.map(scan_point, [(reading, row, c) for c in grid], 4)
    jobs = []
    for i in range(SCAN_POINTS - 1):
        left, right = samples[i], samples[i + 1]
        for k in range(min(len(left), len(right), MAX_CROSSING)):
            t1, u1 = left[k]
            t2, u2 = right[k]
            if abs(t2 - t1) * reading.day < 1.0 and (u1 < 0) != (u2 < 0):
                jobs.append((reading, row, k + 1, grid[i], grid[i + 1]))
    roots = [r for r in pool.map(solve_root, jobs, 1) if r is not None]
    return roots, sum(1 for q in samples if q)


def main():
    base = [(m, t, c, s, a)
            for m in ("paper", "alt") for t in ("GM", "sidereal", "posthoc")
            for c in ("ballistic", "modified") for s in (1, -1) for a in (1, -1)]
    readings = [Reading(m, t, c, s, True, a) for m, t, c, s, a in base]
    constant = [Reading(m, t, c, s, False, a) for m, t, c, s, a in base]
    pool = multiprocessing.Pool()
    worst_drift = 0.0

    print("Constants: DU=%.0f km, R_moon=%.1f km, a_lt=%.3e m/s^2" % (DU, R_MOON, A_LT))
    for name in MUS:
        print("  mu[%s]=%.10f" % (name, MUS[name]))
    for name in TUS:
        print("  TU[%s]=%.2f s" % (name, TUS[name]))

    print("\n=== Part 1: printed values used exactly, every reading ===")
    print("t1 = first return to the x-axis; k = crossing nearest T/2; P = 2*t(k);")
    print("x'(k) must be 0 for a periodic orbit; D = closest distance above the Moon;")
    print("miss = distance from the start after the paper's T.")
    for row in ROWS:
        name, c0, alpha, x0, sign, d_paper, t_paper = row
        print("\nOrbit (%s): C0=%.2f alpha=%.0f x0=%.5f vy0%s0 | paper D=%.0f km, T=%.1f d"
              % (name, c0, alpha, x0, ">" if sign > 0 else "<", d_paper, t_paper))
        todo = readings + constant
        results = pool.map(printed_values, [(r, row) for r in todo], 1)
        for reading, out in zip(todo, results):
            if out is None:
                print("  %s | no result (Moon impact, no start speed or no crossing)" % reading.label())
                continue
            worst_drift = max(worst_drift, out["drift"])
            print("  %s | vy0=%+.6f t1=%6.3f d k=%2d P=%6.2f d x'(k)=%+9.2f m/s D=%8.0f km miss=%9.0f km"
                  % (reading.label(), out["s0"][3], out["t_first"], out["k"], out["period"],
                     out["vx"] * reading.vu, out["d"], out["miss_t"]))
        sys.stdout.flush()

    print("\n=== Part 2: C0 free within its printed rounding, mirror thrust ===")
    print("%d samples over C0 +/- %.3f; every sign change of x' at crossings 1..%d is solved."
          % (SCAN_POINTS, C0_HALF_WIDTH, MAX_CROSSING))
    print("Listed: every orthogonal crossing at the printed x0, then any PASS at x0 +/- half a digit.")
    print("PASS = |P-T| <= %.1f d and |D-D_paper| <= %.0f %%." % (T_TOL_DAY, 100 * D_TOL_REL))
    passed = {r.label(): set() for r in readings}
    for row in ROWS:
        name, c0, _, x0, _, d_paper, t_paper = row
        print("\nOrbit (%s): paper C0=%.2f x0=%.5f D=%.0f km T=%.1f d" % (name, c0, x0, d_paper, t_paper))
        for reading in readings:
            for offset in (0, -1, 1):
                x = x0 + offset * X0_HALF_DIGIT[name]
                trial = row[:3] + (x,) + row[4:]
                roots, usable = find_roots(pool, reading, trial)
                if not roots and offset == 0:
                    print("  %s | no orthogonal crossing (%d/%d samples reach the x-axis)"
                          % (reading.label(), usable, SCAN_POINTS))
                for out in roots:
                    worst_drift = max(worst_drift, out["drift"])
                    ok = (abs(out["period"] - t_paper) <= T_TOL_DAY
                          and abs(out["d"] - d_paper) <= D_TOL_REL * d_paper)
                    if ok:
                        passed[reading.label()].add(name)
                    if offset == 0 or ok:
                        print("  %s | x0=%.6f C0=%.8f k=%d P=%.3f d D=%.0f km miss(own P)=%.3f km miss(paper T)=%.0f km %s"
                              % (reading.label(), x, out["c0"], out["k"], out["period"], out["d"],
                                 out["miss_own"], out["miss_t"], "PASS" if ok else "no"))
            sys.stdout.flush()

    print("\n=== Summary: rows passing under each reading ===")
    for reading in readings:
        rows = sorted(passed[reading.label()])
        print("  %s | %d/4 %s" % (reading.label(), len(rows), ",".join(rows)))
    print("\nLargest modified-Jacobi drift in any reported integration: %.2e (limit %.0e): %s"
          % (worst_drift, JACOBI_LIMIT, "OK" if worst_drift <= JACOBI_LIMIT else "FAILED"))
    pool.close()
    return 0 if worst_drift <= JACOBI_LIMIT else 1


if __name__ == "__main__":
    sys.exit(main())
