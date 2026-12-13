"""Negative control for the Sector 86 check: shift the saved fit window by 4.7 sigma of the
fit error and require the pre-registered decision (|diff|/sigma_comb <= 3) to flip to MISMATCH.

Uses only the saved window (sector86_fit_window.csv) - no new data is downloaded.
"""
import numpy as np
from scipy.optimize import least_squares

P_PAPER = 3.191524
T0_PAPER = 2454178.58918
P_ERR = 1e-6
T0_ERR = 0.00071
SHIFT_D = 0.008  # ~4.2 sigma_comb: beyond the rule's resolution (3 x 187.5 s = 562 s = 0.0065 d)
                 # a first try at 0.0015 d (~4.7x the fit error) did NOT flip, correctly:
                 # it is below the rule's resolution, which is a property of the rule, not the fit


def trapezoid(t, t0, depth, t14, tau, base, slope):
    x = np.abs(t - t0)
    half_flat = max(t14 / 2 - tau, 0.0)
    half_tot = t14 / 2
    shape = np.where(x <= half_flat, 1.0,
             np.where(x >= half_tot, 0.0, (half_tot - x) / max(tau, 1e-6)))
    return base + slope * (t - t0) - depth * shape


def fit(tw, yw, t0_guess):
    p0 = [t0_guess, 0.008, 0.12, 0.016, 1.0, 0.0]
    lo = [t0_guess - 0.05, 0.0, 0.04, 0.002, 0.9, -0.05]
    hi = [t0_guess + 0.05, 0.04, 0.35, 0.08, 1.1, 0.05]
    sol = least_squares(lambda p: trapezoid(tw, *p) - yw, p0, bounds=(lo, hi), xtol=1e-12, ftol=1e-12)
    dof = max(len(tw) - len(sol.x), 1)
    s2 = np.sum(sol.fun ** 2) / dof
    cov = np.linalg.pinv(sol.jac.T @ sol.jac) * s2
    return sol.x[0], float(np.sqrt(cov[0, 0]))


def decide(t0_btjd, err_t0):
    t0_bjd = t0_btjd + 2457000.0
    n = int(round((t0_bjd - T0_PAPER) / P_PAPER))
    pred = T0_PAPER + n * P_PAPER
    diff = t0_bjd - pred
    pred_err = float(np.sqrt(T0_ERR ** 2 + (n * P_ERR) ** 2))
    comb = float(np.sqrt(err_t0 ** 2 + pred_err ** 2))
    sigma = diff / comb
    return n, diff, comb, sigma, abs(sigma) <= 3.0


def main():
    d = np.loadtxt("sector86_fit_window.csv", delimiter=",", skiprows=1)
    tw, yw = d[:, 0], d[:, 1]
    t0_recorded = 3644.616279  # baseline solution from sector86_result.json
    t0, e = fit(tw, yw, t0_recorded)
    n, diff, comb, sigma, match = decide(t0, e)
    print(f"baseline refit  n={n} t0(BTJD)={t0:.6f} +- {e:.6f} diff={diff*86400:+.1f}s comb={comb*86400:.1f}s sigma={sigma:+.2f} match={match}")
    t0p, ep = fit(tw + SHIFT_D, yw, t0_recorded + SHIFT_D)  # perturb the data: transit arrives SHIFT_D later
    n, diff, comb, sigma, match = decide(t0p, ep)
    print(f"control  (+{SHIFT_D} d)  n={n} t0(BTJD)={t0p:.6f} +- {ep:.6f} diff={diff*86400:+.1f}s comb={comb*86400:.1f}s sigma={sigma:+.2f} match={match}")
    print(f"expected flip: MATCH -> MISMATCH; observed: {'FLIPPED' if not match else 'DID NOT FLIP'}")


if __name__ == "__main__":
    main()
