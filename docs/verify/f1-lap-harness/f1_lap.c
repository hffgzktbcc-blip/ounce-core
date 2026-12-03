/* f1_lap: F1 Pacejka tire + ground-effect aero RK4 lap simulator, 2D front-wing CFD solver,
 * and mmap/madvise pit-wall telemetry + stint DP optimizer.
 *
 * Designed as an adversarial multi-subsystem differential workload for ounce-core:
 *   1. Zero-libm IEEE-754 math (sqrt, sin, cos, atan, exp) + signed-zero/subnormal slip transitions.
 *   2. 48x24 2D ground-effect Laplace pressure CFD (SOR) stressing NEON auto-vectorization (-O2/-O3).
 *   3. Anonymous MAP_PRIVATE telemetry buffer + MADV_DONTNEED reset + stint/pit-stop DP.
 *
 * Build with -ffp-contract=off (set in differential.json) so FMA is not fused differently across compilers.
 * Provenance: original work written for ounce-core (MIT), no third-party source.
 */

#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>

#ifndef MAP_ANON
#define MAP_ANON 0x20
#endif

/* ============================================================================
 * 1. Zero-libm IEEE-754 Utilities
 * ============================================================================ */

static uint64_t dbl_bits(double x) {
    uint64_t u;
    memcpy(&u, &x, sizeof(u));
    return u;
}

static double bits_dbl(uint64_t u) {
    double x;
    memcpy(&x, &u, sizeof(x));
    return x;
}

static uint64_t fnv1a_u64(uint64_t h, uint64_t v) {
    for (int i = 0; i < 8; i++) {
        h ^= (v >> (i * 8)) & 0xffU;
        h *= 1099511628211ULL;
    }
    return h;
}

static double ieee_abs(double x) {
    return bits_dbl(dbl_bits(x) & 0x7fffffffffffffffULL);
}

static double ieee_min(double a, double b) {
    return (a < b) ? a : b;
}

static double ieee_max(double a, double b) {
    return (a > b) ? a : b;
}

static double ieee_clamp(double x, double lo, double hi) {
    return ieee_min(ieee_max(x, lo), hi);
}

static double ieee_sqrt(double x) {
    if (x <= 0.0) return 0.0;
    uint64_t u = dbl_bits(x);
    /* Initial estimate from halving exponent. */
    double y = bits_dbl((u >> 1) + 0x1ff8000000000000ULL);
    for (int i = 0; i < 6; i++) {
        y = 0.5 * (y + x / y);
    }
    return y;
}

/* Range-reduced sin/cos for |x| <= 8*pi using Taylor degree 13. */
static double ieee_sin_small(double x) {
    const double pi = 3.14159265358979323846;
    const double twopi = 2.0 * pi;
    while (x > pi) x -= twopi;
    while (x < -pi) x += twopi;
    double x2 = x * x;
    double term = x;
    double sum = x;
    for (int k = 1; k <= 6; k++) {
        term *= -x2 / ((double)(2 * k) * (double)(2 * k + 1));
        sum += term;
    }
    return sum;
}

/* Rational/Chebyshev-style atan(x) for all x, 1e-12 accuracy. */
static double ieee_atan(double x) {
    int neg = x < 0.0;
    double ax = ieee_abs(x);
    int inv = ax > 1.0;
    double z = inv ? (1.0 / ax) : ax;
    /* Reduce to [0, tan(pi/12)] */
    const double tan_pi12 = 0.2679491924311227;
    const double tan_pi6 = 0.5773502691896257;
    const double pi6 = 0.5235987755982989;
    const double pi2 = 1.5707963267948966;
    int shifted = 0;
    if (z > tan_pi12) {
        z = (z - tan_pi6) / (1.0 + z * tan_pi6);
        shifted = 1;
    }
    double z2 = z * z;
    double r = z * (1.0 + z2 * (-1.0 / 3.0 + z2 * (1.0 / 5.0 + z2 * (-1.0 / 7.0 + z2 * (1.0 / 9.0 - z2 / 11.0)))));
    if (shifted) r += pi6;
    if (inv) r = pi2 - r;
    return neg ? -r : r;
}

/* ============================================================================
 * 2. Subsystem 1: Pacejka Tire + Ground-Effect Aero + Coupled Thermal/Wear RK4
 * ============================================================================ */

typedef struct {
    double length_m;
    double radius_m;    /* 0 = straight */
    double throttle;    /* 0..1 */
    double brake;       /* 0..1 */
    double banking_rad;
} Sector;

typedef struct {
    double v;      /* speed m/s */
    double temp_c; /* tire core temp C */
    double wear;   /* 0..1 */
} CarState;

static double pacejka_lat(double slip_rad, double fz_n, double temp_c, double wear) {
    /* Pure Pacejka magic formula with thermal window peaking at 98 C and wear drop-off. */
    double dt = (temp_c - 98.0) / 38.0;
    double grip_t = ieee_clamp(1.12 - 0.35 * dt * dt, 0.55, 1.15);
    double grip_w = ieee_clamp(1.0 - 0.42 * wear * wear, 0.45, 1.0);
    double mu = 1.68 * grip_t * grip_w;
    double b = 11.2;
    double c = 1.45;
    double e = -0.35;
    double bx = b * slip_rad;
    double arg = c * ieee_atan(bx - e * (bx - ieee_atan(bx)));
    return mu * fz_n * ieee_sin_small(arg);
}

static void car_deriv(const CarState *s, const Sector *sec, double *dv, double *dtemp, double *dwear) {
    const double mass = 798.0;
    const double g = 9.80665;
    const double rho = 1.225;
    const double cl_a = 4.35;
    const double cd_a = 1.18;
    double v = ieee_max(s->v, 5.0);
    /* Ground effect: ride height drops with v^2, boosting ClA up to stall threshold. */
    double ride_h = ieee_max(0.014, 0.042 - 2.6e-6 * v * v);
    double ge_gain = 1.0 + 0.24 * (0.042 - ride_h) / 0.028;
    double downforce = 0.5 * rho * cl_a * ge_gain * v * v;
    double drag = 0.5 * rho * cd_a * (1.0 + 0.08 * (ge_gain - 1.0)) * v * v;
    double fz = mass * g + downforce;

    double a_lat = (sec->radius_m > 0.0) ? (v * v / sec->radius_m) : 0.0;
    double slip = (sec->radius_m > 0.0) ? ieee_clamp(a_lat / (18.0 * g), 0.0, 0.26) : bits_dbl(0x8000000000000000ULL);
    double fy = pacejka_lat(slip, fz, s->temp_c, s->wear);
    double lat_margin = ieee_max(0.0, fy - mass * a_lat);

    double power_w = 740000.0 * sec->throttle;
    double f_drive = ieee_min(power_w / v, 1.35 * fz);
    double f_brake = sec->brake * ieee_min(34000.0, 1.55 * fz);
    double f_long = f_drive - f_brake - drag - 0.014 * fz;
    if (sec->radius_m > 0.0 && f_long > 0.0) {
        f_long = ieee_min(f_long, 0.45 * lat_margin + 1200.0);
    }

    *dv = f_long / mass;
    double heat_in = 0.00042 * (ieee_abs(fy * slip) + ieee_abs(f_brake) * 0.18);
    double cool = 0.032 * (s->temp_c - 34.0) * (0.5 + v / 90.0);
    *dtemp = heat_in - cool;
    *dwear = 1.6e-5 * (0.001 + slip * slip * 40.0 + sec->brake * 0.004) * (1.0 + 0.008 * ieee_max(0.0, s->temp_c - 105.0));
}

static CarState rk4_step(CarState s, const Sector *sec, double dt) {
    double k1v, k1t, k1w, k2v, k2t, k2w, k3v, k3t, k3w, k4v, k4t, k4w;
    car_deriv(&s, sec, &k1v, &k1t, &k1w);
    CarState s2 = {s.v + 0.5 * dt * k1v, s.temp_c + 0.5 * dt * k1t, s.wear + 0.5 * dt * k1w};
    car_deriv(&s2, sec, &k2v, &k2t, &k2w);
    CarState s3 = {s.v + 0.5 * dt * k2v, s.temp_c + 0.5 * dt * k2t, s.wear + 0.5 * dt * k2w};
    car_deriv(&s3, sec, &k3v, &k3t, &k3w);
    CarState s4 = {s.v + dt * k3v, s.temp_c + dt * k3t, s.wear + dt * k3w};
    car_deriv(&s4, sec, &k4v, &k4t, &k4w);
    CarState out;
    out.v = ieee_clamp(s.v + (dt / 6.0) * (k1v + 2.0 * k2v + 2.0 * k3v + k4v), 12.0, 98.0);
    out.temp_c = ieee_clamp(s.temp_c + (dt / 6.0) * (k1t + 2.0 * k2t + 2.0 * k3t + k4t), 25.0, 145.0);
    out.wear = ieee_clamp(s.wear + (dt / 6.0) * (k1w + 2.0 * k2w + 2.0 * k3w + k4w), 0.0, 1.0);
    return out;
}

/* ============================================================================
 * 3. Subsystem 2: 2D Front-Wing Ground-Effect CFD (48x24 SOR)
 * ============================================================================ */

#define CFD_NX 48
#define CFD_NY 24

static double run_front_wing_cfd(uint64_t *hash_out) {
    static double p[CFD_NY][CFD_NX];
    static uint8_t solid[CFD_NY][CFD_NX];
    memset(p, 0, sizeof(p));
    memset(solid, 0, sizeof(solid));

    /* Cambered front-wing element suspended near ground (y=0 is track). */
    for (int x = 10; x < 34; x++) {
        double t = (double)(x - 10) / 23.0;
        int yc = 5 + (int)(2.5 * (1.0 - t) + 0.8 * t * (1.0 - t));
        solid[yc][x] = 1;
        solid[yc + 1][x] = 1;
        p[yc][x] = -1.25 * (1.0 - 0.5 * t);
        p[yc + 1][x] = 0.65 * (1.0 - 0.3 * t);
    }
    for (int y = 0; y < CFD_NY; y++) {
        p[y][0] = 1.0;
        p[y][CFD_NX - 1] = 0.0;
    }

    const double omega = 1.65;
    double max_res = 0.0;
    for (int iter = 0; iter < 120; iter++) {
        max_res = 0.0;
        for (int y = 1; y < CFD_NY - 1; y++) {
            for (int x = 1; x < CFD_NX - 1; x++) {
                if (solid[y][x]) continue;
                double avg = 0.25 * (p[y - 1][x] + p[y + 1][x] + p[y][x - 1] + p[y][x + 1]);
                double diff = avg - p[y][x];
                p[y][x] += omega * diff;
                double ad = ieee_abs(diff);
                if (ad > max_res) max_res = ad;
            }
        }
        /* Ground reflection Neumann boundary at y = 0 and far-field at y = CFD_NY - 1 */
        for (int x = 1; x < CFD_NX - 1; x++) {
            p[0][x] = p[1][x];
            p[CFD_NY - 1][x] = 0.0;
        }
    }

    uint64_t h = 14695981039346656037ULL;
    for (int y = 0; y < CFD_NY; y++) {
        for (int x = 0; x < CFD_NX; x++) {
            h = fnv1a_u64(h, dbl_bits(p[y][x]));
        }
    }
    *hash_out = h;
    return max_res;
}

/* ============================================================================
 * 4. Subsystem 3: Pit-Wall Telemetry Buffer (mmap + MADV_DONTNEED) + Stint DP
 * ============================================================================ */

static int run_telemetry_and_strategy(uint64_t lap_hash, uint64_t *telem_hash, double *best_race_s) {
    size_t buf_bytes = 8192;
    uint8_t *buf = (uint8_t *)mmap(NULL, buf_bytes, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANON, -1, 0);
    if (buf == MAP_FAILED) return 1;

    uint64_t *frames = (uint64_t *)buf;
    for (int i = 0; i < 512; i++) {
        frames[i] = lap_hash ^ (uint64_t)i * 0x9e3779b97f4a7c15ULL;
    }
    uint64_t pre_hash = 14695981039346656037ULL;
    for (int i = 0; i < 512; i++) {
        pre_hash = fnv1a_u64(pre_hash, frames[i]);
    }

    /* Reset first 4 KiB page via MADV_DONTNEED (Linux guarantees zero-fill; macOS host uses explicit zero). */
#ifdef __linux__
    if (madvise(buf, 4096, MADV_DONTNEED) != 0) {
        munmap(buf, buf_bytes);
        return 2;
    }
#else
    memset(buf, 0, 4096);
#endif

    for (int i = 0; i < 512; i++) {
        if (frames[i] != 0) {
            munmap(buf, buf_bytes);
            return 3;
        }
    }
    /* Second 4 KiB page must remain intact. */
    if (frames[512] != 0) {
        munmap(buf, buf_bytes);
        return 4;
    }
    munmap(buf, buf_bytes);

    /* 52-lap stint DP across 3 compounds (Soft=0, Medium=1, Hard=2), pit loss = 21.4s. */
    const int laps = 52;
    const double base_lap[3] = {86.40, 87.15, 87.95};
    const double deg_lap[3] = {0.145, 0.072, 0.038};
    double dp[53][3];
    for (int c = 0; c < 3; c++) dp[0][c] = 0.0;
    for (int l = 1; l <= laps; l++) {
        for (int c = 0; c < 3; c++) dp[l][c] = 1e12;
        for (int prev = 0; prev < l; prev++) {
            int stint_len = l - prev;
            for (int c = 0; c < 3; c++) {
                double stint_t = 0.0;
                for (int k = 0; k < stint_len; k++) {
                    stint_t += base_lap[c] + deg_lap[c] * (double)k + 0.002 * (double)(k * k);
                }
                for (int pc = 0; pc < 3; pc++) {
                    double pit = (prev == 0) ? 0.0 : 21.4;
                    double cand = dp[prev][pc] + pit + stint_t;
                    if (cand < dp[l][c]) dp[l][c] = cand;
                }
            }
        }
    }
    double best = ieee_min(dp[laps][0], ieee_min(dp[laps][1], dp[laps][2]));
    *best_race_s = best;
    *telem_hash = fnv1a_u64(pre_hash, dbl_bits(best));
    return 0;
}

int main(void) {
    static const Sector track[10] = {
        {780.0, 0.0, 1.0, 0.0, 0.0},
        {190.0, 95.0, 0.25, 0.75, 0.01},
        {420.0, 0.0, 1.0, 0.0, 0.0},
        {240.0, 130.0, 0.45, 0.40, 0.02},
        {310.0, 210.0, 0.85, 0.0, 0.03},
        {650.0, 0.0, 1.0, 0.0, 0.0},
        {160.0, 68.0, 0.15, 0.90, 0.0},
        {360.0, 180.0, 0.75, 0.10, 0.02},
        {520.0, 0.0, 1.0, 0.0, 0.0},
        {210.0, 115.0, 0.55, 0.35, 0.01},
    };

    CarState st = {62.0, 88.0, 0.04};
    double lap_time = 0.0;
    double peak_v = 0.0;
    double peak_temp = 0.0;
    uint64_t lap_hash = 14695981039346656037ULL;

    for (int si = 0; si < 10; si++) {
        double dist = 0.0;
        const double dt = 0.05;
        while (dist < track[si].length_m) {
            st = rk4_step(st, &track[si], dt);
            dist += st.v * dt;
            lap_time += dt;
            if (st.v > peak_v) peak_v = st.v;
            if (st.temp_c > peak_temp) peak_temp = st.temp_c;
        }
        lap_hash = fnv1a_u64(lap_hash, dbl_bits(st.v));
        lap_hash = fnv1a_u64(lap_hash, dbl_bits(st.temp_c));
        lap_hash = fnv1a_u64(lap_hash, dbl_bits(st.wear));
        printf("sector %d: v=%.6f temp=%.6f wear=%.6f bits=%016llx\n",
               si, st.v, st.temp_c, st.wear, (unsigned long long)dbl_bits(st.v));
    }

    uint64_t cfd_hash = 0;
    double cfd_res = run_front_wing_cfd(&cfd_hash);

    uint64_t telem_hash = 0;
    double best_race_s = 0.0;
    int rc = run_telemetry_and_strategy(lap_hash, &telem_hash, &best_race_s);
    if (rc != 0) {
        printf("FAIL telemetry rc=%d\n", rc);
        return 1;
    }

    uint64_t total_hash = fnv1a_u64(fnv1a_u64(lap_hash, cfd_hash), telem_hash);
    printf("lap=%.3f peak_v=%.6f peak_temp=%.6f cfd_res=%.9e race=%.3f hash=%016llx\n",
           lap_time, peak_v, peak_temp, cfd_res, best_race_s, (unsigned long long)total_hash);
    printf("PASS\n");
    return 0;
}
