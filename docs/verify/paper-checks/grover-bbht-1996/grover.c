// Grover search on a state vector, compared with the closed formula of M. Boyer, G. Brassard, P. Hoyer and A. Tapp,
// "Tight bounds on quantum searching" (arXiv:quant-ph/9605034v1): after j iterations every marked amplitude is
// sin((2j+1)theta)/sqrt(t) and every other one cos((2j+1)theta)/sqrt(N-t), with sin^2(theta) = t/N (equation (3)).
// This is a classical simulation of quantum mechanics. No quantum hardware is involved.
#include "ounce_paper.h"

// Fixed before the first run (paper.json explains both).
#define TOL 1e-11        // absolute: rounding bound of the state vector is below 1.7e-12
#define PRINTED_TOL 5e-5 // half a unit of the last digit of the paper's "0.8442"

#define MAXQ 12
static double amp[1 << MAXQ];
static u8 mark[1 << MAXQ];
static const double PI = 3.14159265358979323846;

static double dabs(double x) { return x < 0 ? -x : x; }
static int within(double err, double tol) { return err <= tol; } // false for NaN
static void worst(double *w, double e) { if (!(e <= *w)) *w = e; } // keeps NaN

// sin and cos by Taylor series on [-pi, pi]; no libm, so the native and AArch64 builds do the same operations.
static double series(double x, int odd) {
    while (x > PI) x -= 2.0 * PI;
    while (x < -PI) x += 2.0 * PI;
    double term = odd ? x : 1.0, sum = term;
    for (int n = odd ? 2 : 1; n < 60; n += 2) {
        term *= -x * x / ((double)n * (double)(n + 1));
        sum += term;
    }
    return sum;
}
static double sine(double x) { return series(x, 1); }
static double cosine(double x) { return series(x, 0); }

// theta in [0, pi/4] with sin(theta) = s, by Newton's method.
static double angle_of(double s) {
    double th = s;
    for (int i = 0; i < 20; i++) th += (s - sine(th)) / cosine(th);
    return th;
}

// Hadamard gate on each of the n qubits (the Walsh-Hadamard transform T).
static void walsh_hadamard(int n) {
    const double r = 0.70710678118654752440; // 1/sqrt(2)
    for (int q = 0; q < n; q++) {
        int bit = 1 << q;
        for (int i = 0; i < (1 << n); i++) {
            if (i & bit) continue;
            double a = amp[i], b = amp[i | bit];
            amp[i] = (a + b) * r;
            amp[i | bit] = (a - b) * r;
        }
    }
}

// One Grover iteration G = -T S0 T S_A (section 6 of the paper).
static void grover_iteration(int n) {
    int N = 1 << n;
    for (int i = 0; i < N; i++) if (mark[i]) amp[i] = -amp[i]; // S_A: oracle
    walsh_hadamard(n);
    amp[0] = -amp[0]; // S0
    walsh_hadamard(n);
    for (int i = 0; i < N; i++) amp[i] = -amp[i];
}

static void pfix(double v, int digits) { // v >= 0
    u64 scale = 1;
    for (int i = 0; i < digits; i++) scale *= 10;
    u64 r = (u64)(v * (double)scale + 0.5);
    pdec((i64)(r / scale));
    pstr(".");
    for (u64 s = scale / 10; s; s /= 10) pdec((i64)(r / s % 10));
}
static void psci(double v) { // v >= 0, two significant digits
    if (v != v) { pstr("nan"); return; }
    if (v == 0.0) { pstr("0"); return; }
    int e = 0;
    while (v >= 10.0) { v /= 10.0; e++; }
    while (v < 1.0) { v *= 10.0; e--; }
    int d = (int)(v * 10.0 + 0.5);
    if (d >= 100) { d = 10; e++; }
    pdec(d / 10); pstr("."); pdec(d % 10); pstr("e"); pdec(e);
}

// n qubits, N = 2^n table entries, t marked ones. Runs j = 0 .. 2m+1 iterations, m = floor(pi/(4 theta)).
static int run_case(int n, int t) {
    int N = 1 << n;
    for (int i = 0; i < N; i++) mark[i] = 0;
    for (int j = 0; j < t; j++) mark[(j * 37 + 3) & (N - 1)] = 1; // t distinct entries: 37 is odd

    double theta = angle_of(paper_sqrt((double)t / (double)N));
    int m = (int)(PI / (4.0 * theta));

    for (int i = 0; i < N; i++) amp[i] = 0.0;
    amp[0] = 1.0;
    walsh_hadamard(n); // equal superposition

    double amp_err = 0.0, p_err = 0.0, p1 = 0.0, pm = 0.0;
    for (int j = 0; j <= 2 * m + 1; j++) {
        if (j) grover_iteration(n);
        double a = (2 * j + 1) * theta, s = sine(a);
        double kj = s / paper_sqrt((double)t), lj = cosine(a) / paper_sqrt((double)(N - t));
        double p = 0.0;
        for (int i = 0; i < N; i++) {
            if (mark[i]) p += amp[i] * amp[i];
            worst(&amp_err, dabs(amp[i] - (mark[i] ? kj : lj)));
        }
        worst(&p_err, dabs(p - s * s));
        if (j == 1) p1 = p;
        if (j == m) pm = p;
    }

    int ok = within(amp_err, TOL) && within(p_err, TOL);
    ok = ok && within((1.0 - pm) - (double)t / (double)N, TOL); // section 3: failure after m iterations <= t/N
    if (4 * t == N) ok = ok && within(dabs(p1 - 1.0), TOL);     // section 3.1: t = N/4 is certain after one

    pstr(ok ? "PASS " : "FAIL ");
    pstr("N="); pdec(N); pstr(" t="); pdec(t); pstr(" m="); pdec(m);
    pstr(" P(m)="); pfix(pm, 9);
    if (4 * t == N) { pstr(" P(1)="); pfix(p1, 9); }
    pstr(" max|amp-formula|="); psci(amp_err);
    pstr(" max|P-formula|="); psci(p_err);
    pstr("\n");
    return ok;
}

// The paper's numerical example (section 3), N = 2^20 and t = 1. Formula only: no state vector of that size here.
static int printed_example(void) {
    double theta = angle_of(paper_sqrt(1.0 / 1048576.0));
    int m = (int)(PI / (4.0 * theta));
    double s = sine((2 * 596 + 1) * theta), p = s * s;
    int ok = m == 804 && within(dabs(p - 0.8442), PRINTED_TOL);
    pstr(ok ? "PASS " : "FAIL ");
    pstr("formula only, N=1048576 t=1: m="); pdec(m); pstr(" (paper 804), P(596)="); pfix(p, 6); pstr(" (paper 0.8442)\n");
    return ok;
}

int paper_main(void) {
    static const int cases[][2] = {
        {2, 1}, {4, 4}, {10, 256}, // t = N/4
        {6, 1}, {8, 1}, {10, 1}, {10, 4}, {11, 3}, {12, 1}, {12, 7},
    };
    pstr("Grover search, classical state-vector simulation (no quantum hardware), tolerance 1e-11\n");
    int ok = 1;
    for (int c = 0; c < (int)(sizeof cases / sizeof cases[0]); c++) ok &= run_case(cases[c][0], cases[c][1]);
    ok &= printed_example();
    pstr(ok ? "PASS\n" : "FAIL\n");
    return ok ? 0 : 1;
}
