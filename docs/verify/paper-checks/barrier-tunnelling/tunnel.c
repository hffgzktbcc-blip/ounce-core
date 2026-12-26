// Transmission through a rectangular barrier, computed from the time-independent Schrodinger equation
// -(1/2) psi'' + U(x) psi = E psi (units hbar = m = 1; U = U0 on 0 <= x <= L, else 0) with classical fourth-order
// Runge-Kutta, and compared with the closed form of OpenStax University Physics Volume 3, section 7.6 (equations
// 7.79 and 7.80, E < U0). The E > U0 form is the same expression with beta = i q; that step is worked out here.
// This is a classical simulation of quantum mechanics. No quantum hardware is involved.
#include "ounce_paper.h"

// Fixed before the first run (paper.json explains both).
#define TOL 1e-10  // relative on T, absolute on R+T-1
#define STEPS 8192 // Runge-Kutta steps across the barrier

static const double U0 = 10.0;
static const double PI = 3.14159265358979323846;

static double dabs(double x) { return x < 0 ? -x : x; }
static int within(double err, double tol) { return err <= tol; } // false for NaN

// Taylor series; no libm, so the native and AArch64 builds do the same operations.
// trig: sin or cos, after reduction to [-pi, pi]. hyp: sinh or cosh, all terms positive for x >= 0.
static double series(double x, int odd, double sign) {
    double term = odd ? x : 1.0, sum = term;
    for (int n = odd ? 2 : 1; n < 90; n += 2) {
        term *= sign * x * x / ((double)n * (double)(n + 1));
        sum += term;
    }
    return sum;
}
static double reduce(double x) {
    while (x > PI) x -= 2.0 * PI;
    while (x < -PI) x += 2.0 * PI;
    return x;
}
static double sine(double x) { return series(reduce(x), 1, -1.0); }
static double cosine(double x) { return series(reduce(x), 0, -1.0); }
static double sinh_of(double x) { return series(x, 1, 1.0); }
static double cosh_of(double x) { return series(x, 0, 1.0); }

// One Runge-Kutta step of length s for y' = dy, dy' = c y.
static void rk4(double *y, double *dy, double c, double s) {
    double k1 = *dy, l1 = c * *y;
    double k2 = *dy + 0.5 * s * l1, l2 = c * (*y + 0.5 * s * k1);
    double k3 = *dy + 0.5 * s * l2, l3 = c * (*y + 0.5 * s * k2);
    double k4 = *dy + s * l3, l4 = c * (*y + s * k3);
    *y += s / 6.0 * (k1 + 2.0 * k2 + 2.0 * k3 + k4);
    *dy += s / 6.0 * (l1 + 2.0 * l2 + 2.0 * l3 + l4);
}

// Numerical T and R: start at x = L with the transmitted wave psi = e^{ik(x-L)} alone, integrate back to x = 0
// and split psi there into A e^{ikx} + B e^{-ikx}. T = 1/|A|^2, R = |B/A|^2.
static void integrate(double E, double L, double *T, double *R) {
    double k = paper_sqrt(2.0 * E), c = 2.0 * (U0 - E), s = -L / STEPS;
    double u = 1.0, du = 0.0, v = 0.0, dv = k; // psi = u + i v
    for (int i = 0; i < STEPS; i++) {
        rk4(&u, &du, c, s);
        rk4(&v, &dv, c, s);
    }
    double are = 0.5 * (u + dv / k), aim = 0.5 * (v - du / k);
    double bre = 0.5 * (u - dv / k), bim = 0.5 * (v + du / k);
    double a2 = are * are + aim * aim;
    *T = 1.0 / a2;
    *R = (bre * bre + bim * bim) / a2;
}

static double closed_form(double E, double L) {
    double k = paper_sqrt(2.0 * E);
    if (E < U0) {
        double beta = paper_sqrt(2.0 * (U0 - E)), g = beta / k - k / beta;
        double ch = cosh_of(beta * L), sh = sinh_of(beta * L);
        return 1.0 / (ch * ch + 0.25 * g * g * sh * sh);
    }
    double q = paper_sqrt(2.0 * (E - U0)), g = q / k + k / q;
    double cs = cosine(q * L), sn = sine(q * L);
    return 1.0 / (cs * cs + 0.25 * g * g * sn * sn);
}

static void psci(double v, int digits) { // v >= 0
    if (v != v) { pstr("nan"); return; }
    if (v == 0.0) { pstr("0"); return; }
    int e = 0;
    while (v >= 10.0) { v /= 10.0; e++; }
    while (v < 1.0) { v *= 10.0; e--; }
    u64 scale = 1;
    for (int i = 1; i < digits; i++) scale *= 10;
    u64 d = (u64)(v * (double)scale + 0.5);
    if (d >= scale * 10) { d /= 10; e++; }
    pdec((i64)(d / scale)); pstr(".");
    for (u64 s = scale / 10; s; s /= 10) pdec((i64)(d / s % 10));
    pstr("e"); pdec(e);
}

// resonance = 1: E is chosen so that q L = pi, where the barrier is transparent (T = 1).
static int run_case(double E, int L, int resonance) {
    double T, R;
    integrate(E, (double)L, &T, &R);
    double want = closed_form(E, (double)L);
    double rel = dabs(T - want) / want, flux = dabs(R + T - 1.0);
    int ok = within(rel, TOL) && within(flux, TOL);
    if (resonance) ok = ok && within(dabs(T - 1.0), TOL);
    pstr(ok ? "PASS " : "FAIL ");
    pstr("L="); pdec(L); pstr(" E="); psci(E, 8);
    pstr(resonance ? " (qL=pi)" : "");
    pstr(" T="); psci(T, 10);
    pstr(" closed="); psci(want, 10);
    pstr(" rel_err="); psci(rel, 2);
    pstr(" |R+T-1|="); psci(flux, 2);
    pstr("\n");
    return ok;
}

int paper_main(void) {
    static const double energies[] = { 1.0, 2.5, 5.0, 7.5, 9.0, 11.0, 15.0, 20.0 };
    static const int widths[] = { 1, 3 };
    pstr("Rectangular barrier U0=10, classical numerics (no quantum hardware), RK4 steps=8192, tolerance 1e-10\n");
    int ok = 1;
    for (int w = 0; w < 2; w++) {
        int L = widths[w];
        for (int i = 0; i < (int)(sizeof energies / sizeof energies[0]); i++) ok &= run_case(energies[i], L, 0);
        ok &= run_case(U0 + PI * PI / (2.0 * L * L), L, 1);
    }
    pstr(ok ? "PASS\n" : "FAIL\n");
    return ok ? 0 : 1;
}
