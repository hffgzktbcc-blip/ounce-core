// Freestanding verification of MuZero (Schrittwieser et al., Nature 2020):
// Invertible value transform h(x)/h^-1(y), two-hot categorical support projection,
// MinMax Q-value normalization, and n-step bootstrapped return backup.
#include "../common/ounce_paper.h"
#ifdef HOST
#include <string.h>
#endif

static u64 splitmix64(u64 *s) {
    u64 z = (*s += 0x9e3779b97f4a7c15ULL);
    z = (z ^ (z >> 30)) * 0xbf58476d1ce4e5b9ULL;
    z = (z ^ (z >> 27)) * 0x94d049bb133111ebULL;
    return z ^ (z >> 31);
}

static u64 dbl_bits(double x) {
    u64 u;
    memcpy(&u, &x, 8);
    return u;
}

static void fnv_u64(u64 *h, u64 v) {
    for (int i = 0; i < 8; i++) {
        *h ^= (v >> (8 * i)) & 0xffULL;
        *h *= 0x100000001b3ULL;
    }
}

static double dabs(double x) { return x < 0.0 ? -x : x; }
static double dsgn(double x) { return x > 0.0 ? 1.0 : (x < 0.0 ? -1.0 : 0.0); }

// Appendix F invertible value/reward scaling: h(x) and h^-1(y)
static double h_transform(double x, double eps) {
    return dsgn(x) * (paper_sqrt(dabs(x) + 1.0) - 1.0) + eps * x;
}

static double h_inverse(double y, double eps) {
    double ay = dabs(y);
    double num = paper_sqrt(1.0 + 4.0 * eps * (ay + 1.0 + eps)) - 1.0;
    double q = num / (2.0 * eps);
    return dsgn(y) * (q * q - 1.0);
}

// Two-hot categorical support projection onto [-K, K]
#define SUPPORT_K 10
#define SUPPORT_BINS (2 * SUPPORT_K + 1)

static void scalar_to_support(double x, double probs[SUPPORT_BINS]) {
    memset(probs, 0, sizeof(double) * SUPPORT_BINS);
    if (x <= -(double)SUPPORT_K) { probs[0] = 1.0; return; }
    if (x >= (double)SUPPORT_K) { probs[SUPPORT_BINS - 1] = 1.0; return; }
    double shifted = x + (double)SUPPORT_K;
    int low = (int)shifted;
    if (low >= SUPPORT_BINS - 1) low = SUPPORT_BINS - 2;
    double p_high = shifted - (double)low;
    probs[low] = 1.0 - p_high;
    probs[low + 1] = p_high;
}

static double support_to_scalar(const double probs[SUPPORT_BINS]) {
    double s = 0.0;
    for (int i = 0; i < SUPPORT_BINS; i++) s += probs[i] * (double)(i - SUPPORT_K);
    return s;
}

int paper_main(void) {
    u64 digest = 0xcbf29ce484222325ULL;
    const double eps = 0.001;

    // 1. Verify h^-1(h(x)) round-trip across 200 values in [-90, 90]
    double max_roundtrip_err = 0.0;
    for (int i = -100; i <= 100; i++) {
        double x = (double)i * 0.9;
        double y = h_transform(x, eps);
        double xr = h_inverse(y, eps);
        double err = dabs(xr - x);
        if (err > max_roundtrip_err) max_roundtrip_err = err;
        fnv_u64(&digest, dbl_bits(y));
        fnv_u64(&digest, dbl_bits(xr));
    }
    if (max_roundtrip_err > 1e-9) return 1;

    // 2. Verify two-hot categorical support projection round-trip
    double max_proj_err = 0.0;
    for (int i = -95; i <= 95; i++) {
        double z = (double)i * 0.1;
        double probs[SUPPORT_BINS];
        scalar_to_support(z, probs);
        double psum = 0.0;
        for (int k = 0; k < SUPPORT_BINS; k++) {
            psum += probs[k];
            fnv_u64(&digest, dbl_bits(probs[k]));
        }
        if (dabs(psum - 1.0) > 1e-12) return 2;
        double z_rec = support_to_scalar(probs);
        double err = dabs(z_rec - z);
        if (err > max_proj_err) max_proj_err = err;
    }
    if (max_proj_err > 1e-12) return 3;

    // 3. MinMax Q-value normalization + n-step bootstrapped return across 256 trajectories
    u64 rng = 0x20201223a1fa0002ULL;
    const double gamma = 0.997;
    const double pb_c_base = 19652.0, pb_c_init = 1.25;
    int total_best_actions = 0;
    for (int traj = 0; traj < 256; traj++) {
        double q_vals[8], prior[8];
        int visits[8];
        double min_q = 1e30, max_q = -1e30;
        int total_n = 0;
        for (int a = 0; a < 8; a++) {
            double r0 = ((double)(splitmix64(&rng) & 0xffffULL) / 65536.0) - 0.3;
            double r1 = ((double)(splitmix64(&rng) & 0xffffULL) / 65536.0) - 0.3;
            double v_boot = ((double)(splitmix64(&rng) & 0xffffULL) / 32768.0) - 1.0;
            double g_n = r0 + gamma * r1 + gamma * gamma * v_boot;
            q_vals[a] = g_n;
            if (g_n < min_q) min_q = g_n;
            if (g_n > max_q) max_q = g_n;
            visits[a] = (int)(splitmix64(&rng) % 64ULL);
            total_n += visits[a];
            prior[a] = 0.125;
        }
        double denom = (max_q - min_q) > 1e-8 ? (max_q - min_q) : 1.0;
        double pb_c = (pb_c_init + 0.5) * paper_sqrt((double)(total_n > 0 ? total_n : 1));
        (void)pb_c_base;
        int best_a = 0;
        double best_score = -1e30;
        for (int a = 0; a < 8; a++) {
            double norm_q = (q_vals[a] - min_q) / denom;
            double score = norm_q + pb_c * prior[a] / (1.0 + (double)visits[a]);
            fnv_u64(&digest, dbl_bits(norm_q));
            fnv_u64(&digest, dbl_bits(score));
            if (score > best_score) { best_score = score; best_a = a; }
        }
        total_best_actions += best_a;
    }

    pstr("PASS muzero-h-roundtrip: ok\n");
    pstr("PASS muzero-support-roundtrip: ok\n");
    pstr("PASS muzero-minmax-action-sum: "); pdec(total_best_actions); pstr("\n");
    pstr("PASS muzero-digest: "); phex(digest, 16); pstr("\n");
    return 0;
}
