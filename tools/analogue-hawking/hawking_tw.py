#!/usr/bin/env python3
"""Truncated-Wigner (TWA) simulation of analogue Hawking radiation in a 1D BEC.

Model (units hbar = m = 1; length unit xi_L = 1/c_L, time unit xi_L/c_L):
  i dpsi/dt = [-1/2 d2/dx2 + V(x) + g(x) (|psi|^2 - 1/dx)] psi      (Wigner GPE, lattice)
The condensate flows at uniform speed v and uniform density n through a SHARP
step in the interaction strength: g = c_L^2/n for x<0 (subsonic, v < c_L) and
g = c_R^2/n for x>0 (supersonic if v > c_R).  V(x) is chosen so that the flow is
an exact stationary solution, so any structure that develops is seeded by the
vacuum noise.  The initial state is the Bogoliubov vacuum of each homogeneous
half, sampled with Wigner noise (<|alpha|^2> = 1/2).  This is NOT the exact
"in" vacuum of the inhomogeneous problem, so a quench transient from the cut
at x=0 exists; the no-horizon control (c_R > v) has the same cut.

Observable: connected density correlation of distinct sites,
  G(x,x') = Cov(|psi(x)|^2, |psi(x')|^2) / (n(x) n(x')),   x != x'
(for distinct sites the symmetric-ordering shift drops out of the covariance).

Kinematic check: for stationary frequency w, Hawking mode (positive norm, sub
region, group velocity < 0) and partner (negative norm, super region, group
velocity > 0) leave the horizon along x_H = vg_H t, x_P = vg_P t, so pairs lie
on the ray x' = -rho x with rho = vg_P/|vg_H| (w-dependent through dispersion).

Usage (needs numpy, scipy, matplotlib; ~5 min on 4 cores for the default run):
  hawking_tw.py selftest [--out-dir D]
  hawking_tw.py run [--samples N] [--tmax T] [--workers W] [--out-dir D]

Result of the default run (2000 trajectories, n=1000, c_L=1, c_R=0.25, v=0.712, t=150,
seed 2026; every number is from this script's own output, reference = Bogoliubov theory):
- Self-tests pass: noise-free flow stationary to 1e-10; uniform vacuum n_k stays within
  max(4 sem, 10%) of Bogoliubov v_k^2 (lowest band about +7% at t=50); condensate phase
  across the step drifts < 0.02 rad over t=100.
- Horizon run: a negative density-correlation ridge between the subsonic and supersonic
  sides, about -3.6e-5 (10-20 sigma per rho bin, bootstrap) at rho = x'/|x| ~ 1.0-1.6, with a
  sharp drop near the hydrodynamic ray rho = (v-c_R)/(c_L-v) = 1.60. Both no-horizon
  controls (c_R = 0.8, c_R = 1.0, same v) are flat to ~1e-6. At t=75 and t=150 the profile
  is the same at small |x| and longer at t=150, as steady emission predicts.
- Not matched: a 2-3 sigma tail beyond rho = 1.6 survives restricting to |x| >= 20 (so it is
  not just bin smearing), and positive bumps (~+1e-5, 5 sigma) at rho ~ 0.85-0.95 for
  |x| >= 20 are unexplained. The pre-set window statistic gave only 3.1 sigma because the
  window is wide. So: ridge location and cutoff agree with the dispersion kinematics; this is
  not a precision test of the dispersion curve.
Archive (not in git, 76 MB): https://github.com/hffgzktbcc-blip/ounce-artifacts/tree/main/analogue-hawking/2026-12-02
(commit 7f5e80f). It holds the three raw .npz data files, the 220 dpi figure, summary.json,
selftest.log and a MANIFEST.txt with the sha256 of every file, the commands and library versions
(MANIFEST.txt itself: f087d9b18a308a9f4167a47de396e97768041b13addc311f3a061d9873a8b1b9). The
default run was done twice with the same seed on one machine (Linux x86-64, Python 3.13.18, numpy
2.5.3, scipy 1.18.1) and gave byte-identical .npz files; other CPUs or numpy/FFT builds may not.
Limits: the initial state is the Bogoliubov vacuum of each homogeneous half, not the exact
"in" vacuum, so a quench transient from the cut at x=0 exists (controls share it, with a
weaker cut). At n=100 the TWA heats the low-k vacuum by 30%+ over t=50, so n=1000 is used;
the compensation of the noise mean-field shift in V is harmless but not shown to matter at
n=1000. This checks the model and numerics only; it says nothing about real black holes.
"""
import argparse
import json
import os
import time
from multiprocessing import Pool

import numpy as np
from scipy import fft as sfft


# ----------------------------------------------------------------- config ---
def make_cfg(**kw):
    cfg = dict(N=512, L=256.0, n=1000.0, cL=1.0, cR=0.25, m_int=29,
               dt=0.02, tmax=150.0, nsnap=7, block=2)
    cfg.update(kw)
    cfg["dx"] = cfg["L"] / cfg["N"]
    cfg["v"] = 2 * np.pi * cfg["m_int"] / cfg["L"]  # periodic box: v*L = 2 pi m
    return cfg


def setup(cfg):
    N, L, dx = cfg["N"], cfg["L"], cfg["dx"]
    x = -L / 2 + dx * np.arange(N)
    k = 2 * np.pi * np.fft.fftfreq(N, d=dx)
    left = x < 0
    g = np.where(left, cfg["cL"] ** 2, cfg["cR"] ** 2) / cfg["n"]
    return x, k, left, g


# ------------------------------------------------------- Bogoliubov pieces ---
def bog_uv(k, c):
    kk = np.where(k == 0, 1.0, k)
    E = kk ** 2 / 2 + c ** 2
    eps = np.sqrt(c ** 2 * kk ** 2 + kk ** 4 / 4)
    u = np.sqrt((E / eps + 1) / 2)
    v = -np.sqrt(np.maximum(E / eps - 1, 0) / 2)
    u[k == 0] = 0.0
    v[k == 0] = 0.0
    return u, v


def vacuum_noise(rng, ns, cfg, k, c):
    """Wigner samples of the Bogoliubov-vacuum fluctuation delta-phi(x), (ns, N)."""
    N, L = cfg["N"], cfg["L"]
    u, v = bog_uv(k, c)
    a = (rng.standard_normal((ns, N)) + 1j * rng.standard_normal((ns, N))) / 2
    a_neg = np.conj(a[:, (-np.arange(N)) % N])  # alpha*_{-k}
    return np.fft.ifft(u * a + v * a_neg, axis=1) * N / np.sqrt(L)


def mf_shift(cfg, k, c):
    """<2|dphi|^2 + dphi^2> - 1/dx for the discrete Bogoliubov vacuum.

    This is the mean-field push that vacuum noise exerts on the condensate in
    the Wigner GPE.  Subtracting g*shift from V keeps the condensate stationary
    on both sides of the step (otherwise the left/right condensate phases drift).
    """
    u, v = bog_uv(k, c)
    return np.sum(u * u + v * v + u * v) / cfg["L"] - 1.0 / cfg["dx"]


# ------------------------------------------------------------- simulation ---
def simulate(job):
    cfg, seed, ns, noise, wigner, shift_comp = job
    N, L, dx, v, n, dt = (cfg[q] for q in ("N", "L", "dx", "v", "n", "dt"))
    block = cfg["block"]
    Nb = N // block
    x, k, left, g = setup(cfg)
    if noise and wigner and shift_comp:
        s = np.where(left, mf_shift(cfg, k, cfg["cL"]), mf_shift(cfg, k, cfg["cR"]))
    else:
        s = np.zeros(N)
    V = -g * n - v * v / 2 - g * s
    shift = g / dx if wigner else np.zeros(N)
    rng = np.random.default_rng(seed)
    phase = np.exp(1j * v * x)

    psi = np.full((ns, N), np.sqrt(n), dtype=complex)
    if noise:
        dL = vacuum_noise(rng, ns, cfg, k, cfg["cL"])
        dR = vacuum_noise(rng, ns, cfg, k, cfg["cR"])
        psi += np.where(left, dL, dR)
    psi *= phase

    nsteps = int(round(cfg["tmax"] / dt))
    times = np.linspace(0, cfg["tmax"], cfg["nsnap"])
    snap = {int(round(t / dt)): i for i, t in enumerate(times)}
    nt = len(times)
    bands = cfg.get("bands") or []
    bmask = [(np.abs(k) >= lo) & (np.abs(k) < hi) for lo, hi in bands]
    out = dict(dens=np.zeros((nt, ns, Nb)), nk_sum=np.zeros((nt, N)),
               phi_sum=np.zeros((nt, N), dtype=complex), norm=np.zeros((nt, ns)),
               band=np.zeros((nt, ns, len(bands))))

    def record(i, p, dens):
        out["dens"][i] = dens.reshape(ns, Nb, block).mean(axis=2)
        phi = p * np.conj(phase)
        pk = sfft.fft(phi, axis=1) * (dx / np.sqrt(L))
        pw = pk.real ** 2 + pk.imag ** 2
        out["nk_sum"][i] = pw.sum(0)
        for j, m in enumerate(bmask):
            out["band"][i, :, j] = pw[:, m].mean(1)  # per-sample band mean (honest sem)
        out["phi_sum"][i] = phi.sum(0)
        out["norm"][i] = dx * dens.sum(1)

    kin = np.exp(-0.5j * k * k * dt)
    nl_phase = lambda dens, f: np.exp(-1j * f * dt * (V + g * dens - shift))
    dens = psi.real ** 2 + psi.imag ** 2
    if 0 in snap:
        record(snap[0], psi, dens)
    psi *= nl_phase(dens, 0.5)  # Strang: N(dt/2) [K(dt) N(dt)]^steps
    for step in range(1, nsteps + 1):
        psi = sfft.ifft(sfft.fft(psi, axis=1, overwrite_x=True) * kin,
                        axis=1, overwrite_x=True)
        dens = psi.real ** 2 + psi.imag ** 2
        psi *= nl_phase(dens, 1.0)
        if step in snap:  # |psi|^2 is unchanged by the pure-phase half step
            record(snap[step], psi * nl_phase(dens, -0.5), dens)
    out["times"] = times
    return out


def run_case(cfg, ns, seed, workers, batch=250, noise=True, wigner=True,
             shift_comp=True, label=""):
    batch = min(batch, ns)
    nb = max(1, ns // batch)
    seeds = np.random.SeedSequence(seed).spawn(nb)
    jobs = [(cfg, s, batch, noise, wigner, shift_comp) for s in seeds]
    t0 = time.time()
    parts = []
    with Pool(min(workers, nb)) as pool:
        for i, r in enumerate(pool.imap(simulate, jobs)):
            parts.append(r)
            print(f"  [{label}] batch {i + 1}/{nb} done, {time.time() - t0:.0f}s", flush=True)
    tot = batch * nb
    return dict(dens=np.concatenate([p["dens"] for p in parts], axis=1),
                nk=sum(p["nk_sum"] for p in parts) / tot,
                phi=sum(p["phi_sum"] for p in parts) / tot,
                norm=np.concatenate([p["norm"] for p in parts], axis=1),
                band=np.concatenate([p["band"] for p in parts], axis=1),
                times=parts[0]["times"], ns=tot)


# -------------------------------------------------------------- kinematics ---
def real_roots(omega, v, c):
    """Real roots k of (w - v k)^2 = c^2 k^2 + k^4/4 with norm sign and group velocity."""
    r = np.roots([0.25, 0.0, c * c - v * v, 2 * omega * v, -omega ** 2])
    out = []
    for kk in r[np.abs(r.imag) < 1e-7 * (1 + np.abs(r.real))].real:
        sgn = np.sign(omega - v * kk)
        vg = v + sgn * np.sign(kk) * (c * c + kk * kk / 2) / np.sqrt(c * c + kk * kk / 4)
        out.append((kk, sgn, vg))
    return out


def pair_kinematics(cfg, nw=60):
    v, cL, cR = cfg["v"], cfg["cL"], cfg["cR"]
    kk = np.linspace(0, 12, 120001)
    wmax = (v * kk - np.sqrt(cR ** 2 * kk ** 2 + kk ** 4 / 4)).max()
    ws = np.linspace(0.02, 0.98, nw) * wmax
    rows = []
    for w in ws:
        H = [r for r in real_roots(w, v, cL) if r[1] > 0 and r[2] < 0]
        P = [r for r in real_roots(w, v, cR) if r[1] < 0 and r[2] > 0]
        if len(H) == 1 and P:
            P = min(P, key=lambda r: abs(r[0]))
            rows.append((w, H[0][2], P[2], P[2] / abs(H[0][2])))
    return wmax, np.array(rows)


# ---------------------------------------------------------------- analysis ---
def g2map(d):
    cov = np.cov(d, rowvar=False)
    return cov


def ridge_profile(cov, nbar, xb, rho_edges, u_rng=(8, 40), w_rng=(2, 66)):
    """Mean G over (x<0, x'>0) pairs binned by rho = x'/|x|."""
    ii = np.where((xb <= -u_rng[0]) & (xb >= -u_rng[1]))[0]
    jj = np.where((xb >= w_rng[0]) & (xb <= w_rng[1]))[0]
    I, J = np.meshgrid(ii, jj, indexing="ij")
    I, J = I.ravel(), J.ravel()
    rho = xb[J] / np.abs(xb[I])
    b = np.digitize(rho, rho_edges) - 1
    ok = (b >= 0) & (b < len(rho_edges) - 1)
    I, J, b = I[ok], J[ok], b[ok]
    G = cov[I, J] / (nbar[I] * nbar[J])
    cnt = np.bincount(b, minlength=len(rho_edges) - 1)
    return np.bincount(b, weights=G, minlength=len(rho_edges) - 1) / np.maximum(cnt, 1), (I, J, b)


def analyse_case(res, cfg, rho_edges, win, nboot, seed=1):
    """Ridge profile A(rho) with bootstrap error, window statistic, and u-profiles."""
    dx, block = cfg["dx"], cfg["block"]
    Nb = cfg["N"] // block
    xb = -cfg["L"] / 2 + dx * block * (np.arange(Nb) + 0.5)
    rng = np.random.default_rng(seed)
    it = res["times"].size - 1
    dens = res["dens"][it]
    ns = dens.shape[0]

    def stat(d, im=None):
        cov = np.cov(d, rowvar=False)
        nbar = d.mean(0) - 1 / (2 * dx)
        A, (I, J, b) = ridge_profile(cov, nbar, xb, rho_edges)
        rc = 0.5 * (rho_edges[1:] + rho_edges[:-1])
        G = cov[I, J] / (nbar[I] * nbar[J])
        inwin = (rc[b] >= win[0]) & (rc[b] <= win[1])
        R = G[inwin].mean() - G[~inwin].mean()
        return A, R

    A0, R0 = stat(dens)
    As, Rs = [], []
    for _ in range(nboot):
        a, r = stat(dens[rng.integers(0, ns, ns)])
        As.append(a)
        Rs.append(r)
    return dict(A=A0, A_err=np.std(As, axis=0), R=R0, R_err=np.std(Rs), xb=xb)


def u_profile(res, cfg, win, it, u_edges):
    """Mean G inside the rho window as a function of u = |x| at snapshot it."""
    dx, block = cfg["dx"], cfg["block"]
    Nb = cfg["N"] // block
    xb = -cfg["L"] / 2 + dx * block * (np.arange(Nb) + 0.5)
    d = res["dens"][it]
    cov = np.cov(d, rowvar=False)
    nbar = d.mean(0) - 1 / (2 * dx)
    ii = np.where((xb < -4) & (xb > -60))[0]
    jj = np.where((xb > 2) & (xb < 60))[0]
    I, J = np.meshgrid(ii, jj, indexing="ij")
    I, J = I.ravel(), J.ravel()
    rho = xb[J] / np.abs(xb[I])
    ok = (rho >= win[0]) & (rho <= win[1])
    I, J = I[ok], J[ok]
    G = cov[I, J] / (nbar[I] * nbar[J])
    b = np.digitize(np.abs(xb[I]), u_edges) - 1
    good = (b >= 0) & (b < len(u_edges) - 1)
    cnt = np.bincount(b[good], minlength=len(u_edges) - 1)
    return np.bincount(b[good], weights=G[good], minlength=len(u_edges) - 1) / np.maximum(cnt, 1)


# ---------------------------------------------------------------- selftest ---
def selftest(out_dir, workers):
    ok_all = True

    def check(name, ok, detail):
        nonlocal ok_all
        ok_all &= bool(ok)
        print(f"[{'PASS' if ok else 'FAIL'}] {name}: {detail}", flush=True)

    # 1. dispersion roots
    cfg = make_cfg()
    wmax, kin = pair_kinematics(cfg)
    err = 0.0
    for w in (0.02, 0.5 * wmax, 0.9 * wmax):
        for c in (cfg["cL"], cfg["cR"]):
            for kk, sgn, vg in real_roots(w, cfg["v"], c):
                err = max(err, abs((w - cfg["v"] * kk) ** 2 - (c * c * kk * kk + kk ** 4 / 4)))
    nsub = len(real_roots(0.5 * wmax, cfg["v"], cfg["cL"]))
    nsup = len(real_roots(0.5 * wmax, cfg["v"], cfg["cR"]))  # w < w_max: 4 real roots
    check("dispersion roots", err < 1e-9 and nsub == 2 and nsup == 4,
          f"residual {err:.1e}, real roots sub={nsub} (expect 2), super={nsup} (expect 4), "
          f"w_max={wmax:.3f}, rho range {kin[:, 3].min():.3f}..{kin[:, 3].max():.3f}")

    # 2. mean-field stationarity (no noise, no Wigner shift): exact plane-wave flow
    c1 = make_cfg(tmax=20.0, nsnap=2)
    r = run_case(c1, 1, 0, 1, noise=False, wigner=False, label="mf")
    dev = np.abs(r["phi"][-1] - np.sqrt(c1["n"])).max()
    check("mean-field flow is stationary", dev < 1e-8, f"max|phi - sqrt(n)| = {dev:.1e} after t=20")

    # 3. uniform vacuum stays the Bogoliubov vacuum: n_k vs v_k^2
    # tolerance fixed in advance: |n_k(t) - v_k^2| <= max(4 sem, 10% of v_k^2)
    bands = [(0.2, 0.5), (0.5, 1.0), (1.0, 2.0), (2.0, 4.0)]
    cu = make_cfg(cR=1.0, tmax=50.0, nsnap=2, bands=bands)
    ns = 1000
    r = run_case(cu, ns, 11, workers, label="uniform")
    x, k, _, _ = setup(cu)
    _, vk = bog_uv(k, cu["cL"])
    worst = 0.0
    print("   |k| band     n_k(t=0)  n_k(t=50)  v_k^2 (Bogoliubov)  sem(t=50)")
    for bi, (lo, hi) in enumerate(bands):
        m = (np.abs(k) >= lo) & (np.abs(k) < hi)
        th = (vk[m] ** 2).mean()
        n0, n1 = r["nk"][0][m].mean() - 0.5, r["nk"][-1][m].mean() - 0.5
        se = r["band"][-1][:, bi].std(ddof=1) / np.sqrt(ns)
        worst = max(worst, abs(n1 - th) / max(4 * se, 0.10 * th))
        print(f"   [{lo:.1f},{hi:.1f})   {n0:9.4f}  {n1:9.4f}   {th:9.4f}          {se:.4f}")
    drift = np.abs(r["norm"][-1] / r["norm"][0] - 1).max()
    check("uniform vacuum stationary", worst < 1.0,
          f"worst deviation = {worst:.2f} x tolerance (<1 passes); max per-sample norm drift {drift:.1e}")
    np.savez(os.path.join(out_dir, "selftest_nk.npz"), k=k, nk0=r["nk"][0] - 0.5,
             nk1=r["nk"][-1] - 0.5, vk2=vk ** 2)

    # 4. condensate phase across the step, with and without the noise mean-field compensation
    ch = make_cfg(tmax=100.0, nsnap=2)
    xs, _, _, _ = setup(ch)
    for comp in (True, False):
        r = run_case(ch, 200, 5, workers, shift_comp=comp, label=f"step comp={comp}")
        ph = r["phi"][-1] / 200
        a = lambda m: np.angle(ph[m].mean())
        dL, dR = a((xs < -20) & (xs > -100)), a((xs > 20) & (xs < 100))
        if comp:
            check("condensate phase stationary across step", abs(dL) < 0.05 and abs(dR) < 0.05,
                  f"phase left {dL:+.3f}, right {dR:+.3f} rad at t=100 (compensated)")
        else:
            print(f"[info] without compensation: phase left {dL:+.3f}, right {dR:+.3f} rad at t=100")
    print("SELFTEST", "PASSED" if ok_all else "FAILED")
    return ok_all


# --------------------------------------------------------------------- run ---
def main_run(args):
    os.makedirs(args.out_dir, exist_ok=True)
    # same flow speed v in all cases; only the right-hand sound speed changes
    cases = {"horizon": make_cfg(tmax=args.tmax),                  # c_R=0.25 < v: supersonic
             "control_step": make_cfg(cR=0.8, tmax=args.tmax),     # subsonic both sides, g step
             "control_uniform": make_cfg(cR=1.0, tmax=args.tmax)}  # no step at all
    res = {}
    for name, cfg in cases.items():
        path = os.path.join(args.out_dir, f"{name}.npz")
        if args.reuse and os.path.exists(path):
            z = np.load(path)
            res[name] = {q: z[q] for q in z.files}
            cases[name]["tmax"] = float(res[name]["times"][-1])  # not the --tmax default
            print(f"reusing {path}")
            continue
        print(f"== {name}: cR={cfg['cR']}, v={cfg['v']:.4f}, samples={args.samples}", flush=True)
        res[name] = run_case(cases[name], args.samples, args.seed, args.workers, label=name)
        np.savez_compressed(path, **res[name])

    cfg = cases["horizon"]
    wmax, kin = pair_kinematics(cfg)
    rho_hydro = (cfg["v"] - cfg["cR"]) / (cfg["cL"] - cfg["v"])
    win = (kin[:, 3].min() - 0.03, kin[:, 3].max() + 0.03)
    rho_edges = np.arange(0.3, 2.41, 0.1)
    rc = 0.5 * (rho_edges[1:] + rho_edges[:-1])
    st = {n: analyse_case(res[n], cases[n], rho_edges, win, args.nboot) for n in res}

    u_edges = np.arange(4, 56, 4.0)
    uc = 0.5 * (u_edges[1:] + u_edges[:-1])
    nsn = res["horizon"]["times"].size
    prof = {(n, i): u_profile(res[n], cases[n], win, i, u_edges)
            for n in res for i in (nsn // 2, nsn - 1)}

    summary = dict(
        params={k: cases["horizon"][k] for k in ("N", "L", "n", "cL", "cR", "v", "dt", "tmax")},
        samples=int(res["horizon"]["ns"]),
        c_R_controls={n: cases[n]["cR"] for n in cases if n != "horizon"},
        omega_max=float(wmax), rho_hydro=float(rho_hydro),
        rho_dispersion_range=[float(kin[:, 3].min()), float(kin[:, 3].max())],
        ridge_window=list(map(float, win)),
        ridge_stat_in_minus_out={n: [float(st[n]["R"]), float(st[n]["R_err"]),
                                     float(st[n]["R"] / st[n]["R_err"])] for n in st},
        ridge_peak_rho={n: float(rc[np.argmax(np.abs(st[n]["A"]))]) for n in st},
    )
    with open(os.path.join(args.out_dir, "summary.json"), "w") as f:
        json.dump(summary, f, indent=2)
    print(json.dumps(summary, indent=2))
    make_figure(args.out_dir, res, cases, st, rc, win, kin, wmax, prof, uc, rho_hydro, args.dpi)


def make_figure(out_dir, res, cases, st, rc, win, kin, wmax, prof, uc, rho_hydro, dpi=130):
    import matplotlib
    matplotlib.use("Agg")
    import matplotlib.pyplot as plt

    cfg = cases["horizon"]
    dx, block = cfg["dx"], cfg["block"]
    Nb = cfg["N"] // block
    xb = -cfg["L"] / 2 + dx * block * (np.arange(Nb) + 0.5)
    fig, ax = plt.subplots(2, 3, figsize=(16, 9.5))

    # A raw G(x,x') map cannot show the ridge: per-pixel sampling noise (~2e-5) is as large as the
    # ridge (~3e-5), and pairs across the periodic wrap set a far larger scale. Average in ray
    # coordinates instead: mean G over pairs binned by rho = x'/|x| and |x|; the ridge is a band.
    def ru_map(r):
        d = r["dens"][-1]
        cov = np.cov(d, rowvar=False)
        nbar = d.mean(0) - 1 / (2 * dx)
        ii = np.where((xb < -4) & (xb > -56))[0]
        jj = np.where((xb > 2) & (xb < 75))[0]
        I, J = np.meshgrid(ii, jj, indexing="ij")
        I, J = I.ravel(), J.ravel()
        u = -xb[I]
        rho = xb[J] / u
        G = cov[I, J] / (nbar[I] * nbar[J])
        ue, re = np.arange(4, 57, 4.0), np.arange(0.3, 2.41, 0.1)
        tot, _, _ = np.histogram2d(u, rho, bins=[ue, re], weights=G)
        cnt, _, _ = np.histogram2d(u, rho, bins=[ue, re])
        return tot / np.maximum(cnt, 1), ue, re

    maps = {n: ru_map(res[n]) for n in res}
    vmax = np.percentile(np.abs(maps["horizon"][0]), 99)
    for a, n, ttl in ((ax[0, 0], "horizon", f"horizon (c_R={cases['horizon']['cR']}, v={cfg['v']:.2f}, c_L=1)"),
                      (ax[0, 1], "control_step", f"no-horizon control (c_R={cases['control_step']['cR']}, subsonic)")):
        m, ue, re = maps[n]
        im = a.imshow(m, origin="lower", aspect="auto", extent=[re[0], re[-1], ue[0], ue[-1]],
                      cmap="RdBu_r", vmin=-vmax, vmax=vmax)
        a.axvline(rho_hydro, color="k", ls="--", lw=1, label=f"hydro ray rho={rho_hydro:.2f}")
        a.axvspan(*win, color="none", ec="k", ls=":", lw=1, label="dispersion window")
        a.axhline((cfg["cL"] - cfg["v"]) * res[n]["times"][-1], color="g", lw=1,
                  label="|x| = (c_L - v) t  (ridge front)")
        a.set_xlabel("rho = x'/|x|")
        a.set_ylabel("|x|  (Hawking side) [xi_L]")
        a.set_title(f"mean G in (rho, |x|) bins at t={res[n]['times'][-1]:.0f}: {ttl}", fontsize=9)
        plt.colorbar(im, ax=a, label="mean G = Cov(n,n')/(n n')")
    ax[0, 0].legend(loc="upper right", fontsize=7)

    a = ax[0, 2]
    for n, col in (("horizon", "C3"), ("control_step", "C0"), ("control_uniform", "C2")):
        a.errorbar(rc, st[n]["A"], st[n]["A_err"], fmt="o-", ms=3, color=col, label=n)
    a.axvspan(*win, color="gray", alpha=0.2, label="predicted rho window")
    a.axvline(rho_hydro, color="k", ls="--", lw=1)
    a.axhline(0, color="k", lw=0.5)
    a.set_xlabel("rho = x'/|x|")
    a.set_ylabel("mean G over pairs (bootstrap 1 sigma)")
    a.set_title("ridge profile vs ray slope", fontsize=9)
    a.legend(fontsize=8)

    a = ax[1, 0]
    for (n, i), p in prof.items():
        t = res[n]["times"][i]
        col = {"horizon": "C3", "control_step": "C0", "control_uniform": "C2"}[n]
        last = i == res[n]["times"].size - 1
        a.plot(uc, p, "o-" if last else "s--", ms=3, label=f"{n}, t={t:.0f}",
               color=col, alpha=1.0 if last else 0.5)
    a.axhline(0, color="k", lw=0.5)
    a.set_xlabel("|x| (distance of Hawking side from horizon) [xi_L]")
    a.set_ylabel("mean G inside rho window")
    a.set_title("steady emission: ridge grows with t, shape fixed", fontsize=9)
    a.legend(fontsize=7)

    a = ax[1, 1]
    a.plot(kin[:, 0] / wmax, kin[:, 3], "C3-", label="rho(w) = vg_P/|vg_H|")
    a.axhline(rho_hydro, color="k", ls="--", lw=1, label="hydrodynamic limit")
    a.set_xlabel("w / w_max")
    a.set_ylabel("rho")
    a.set_title(f"kinematics from Bogoliubov dispersion (w_max={wmax:.3f})", fontsize=9)
    a.legend(fontsize=8)

    a = ax[1, 2]
    p = os.path.join(out_dir, "selftest_nk.npz")
    if os.path.exists(p):
        z = np.load(p)
        m = z["k"] > 0
        a.loglog(z["k"][m], z["vk2"][m], "k-", label="Bogoliubov v_k^2")
        a.loglog(z["k"][m], np.maximum(z["nk0"][m], 1e-6), ".", ms=3, label="TWA t=0")
        a.loglog(z["k"][m], np.maximum(z["nk1"][m], 1e-6), ".", ms=3, label="TWA t=50")
        a.set_xlabel("k")
        a.set_ylabel("n_k")
        a.set_title("self-test: uniform vacuum stays stationary", fontsize=9)
        a.legend(fontsize=8)
    else:
        a.axis("off")
    fig.tight_layout()
    path = os.path.join(out_dir, "hawking_tw.png")
    fig.savefig(path, dpi=dpi)
    print("figure:", path)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("cmd", choices=["selftest", "run"])
    ap.add_argument("--samples", type=int, default=2000)
    ap.add_argument("--tmax", type=float, default=100.0)
    ap.add_argument("--workers", type=int, default=os.cpu_count() or 1)
    ap.add_argument("--nboot", type=int, default=200)
    ap.add_argument("--seed", type=int, default=2026)
    ap.add_argument("--dpi", type=int, default=130, help="figure resolution")
    ap.add_argument("--reuse", action="store_true", help="reuse saved .npz from --out-dir")
    ap.add_argument("--out-dir", default=os.path.dirname(os.path.abspath(__file__)))
    args = ap.parse_args()
    os.makedirs(args.out_dir, exist_ok=True)
    if args.cmd == "selftest":
        raise SystemExit(0 if selftest(args.out_dir, args.workers) else 1)
    main_run(args)


if __name__ == "__main__":
    main()
