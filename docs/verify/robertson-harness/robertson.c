/* robertson: Robertson's stiff chemical-kinetics ODE (1966), integrated with an L-stable TR-BDF2 scheme.
 *
 *   dy1/dt = -0.04*y1 + 1e4*y2*y3
 *   dy2/dt =  0.04*y1 - 1e4*y2*y3 - 3e7*y2^2
 *   dy3/dt =  3e7*y2^2
 *   y(0) = (1, 0, 0), t in [0, 1e11]
 *
 * The integrator uses the exact 3x3 Jacobian, Gaussian elimination with partial pivoting and an embedded
 * error estimate for step-size control. It calls no libm function (the cube root is a local Newton
 * iteration), reads no input, and prints the solution at 13 checkpoints as decimal text and as IEEE-754
 * hex bit patterns, then a FNV-1a hash of those bit patterns and a PASS/FAIL line (exit 0 only on PASS).
 * Every operation is a basic IEEE-754 double operation, so the output is bit-exact only when the compiler
 * does not fuse multiply-adds: build with -ffp-contract=off (set in differential.json).
 *
 * Provenance: original work written for ounce-core (MIT), no third-party source. Citations only:
 *   H. H. Robertson, "The solution of a set of reaction rate equations", in Numerical Analysis: An
 *   Introduction (Academic Press, 1966); R. E. Bank et al., "Transient simulation of silicon devices and
 *   circuits", IEEE Trans. CAD 4(4), 1985 (TR-BDF2).
 * Reference: the same source built natively for the host, compared on stdout and exit status
 * (scripts/verify_linux_elf.py). A hash from another architecture is not a reference for AArch64.
 */

#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/* ============================================================================
 * 1. Zero-libm IEEE-754 Utilities
 * ============================================================================ */

static inline uint64_t double_to_bits(double x) {
    uint64_t u;
    memcpy(&u, &x, sizeof(u));
    return u;
}

static inline double bits_to_double(uint64_t u) {
    double x;
    memcpy(&x, &u, sizeof(x));
    return x;
}

static inline double dabs(double x) {
    return (x < 0.0) ? -x : x;
}

static inline int is_finite_f64(double x) {
    uint64_t u = double_to_bits(x);
    return ((u >> 52) & 0x7FFULL) != 0x7FFULL;
}

/*
 * Pure-arithmetic cube root cbrt(x) for x > 0 (zero libm dependency).
 * Uses IEEE-754 exponent scaling + 6 Newton-Raphson iterations.
 */
static double cbrt_pos(double x) {
    if (x <= 0.0 || !is_finite_f64(x)) {
        return 0.0;
    }

    uint64_t bits = double_to_bits(x);
    int exp = (int)((bits >> 52) & 0x7FFULL) - 1023;
    int exp3 = (exp >= 0) ? (exp / 3) : -((-exp + 2) / 3);
    uint64_t guess_bits = (uint64_t)(exp3 + 1023) << 52;
    double c = bits_to_double(guess_bits);

    for (int i = 0; i < 6; ++i) {
        c = (2.0 * c + x / (c * c)) / 3.0;
    }
    return c;
}

/* 64-bit FNV-1a hash update over a 64-bit IEEE-754 word. */
static inline uint64_t fnv1a_update_u64(uint64_t hash, uint64_t word) {
    for (int i = 0; i < 8; ++i) {
        uint8_t byte = (uint8_t)((word >> (i * 8)) & 0xFFU);
        hash ^= (uint64_t)byte;
        hash *= 1099511628211ULL;
    }
    return hash;
}

/* ============================================================================
 * 2. Robertson Chemical Kinetics ODE & Analytical Jacobian
 * ============================================================================ */

static const double K1 = 0.04;
static const double K2 = 1.0e4;
static const double K3 = 3.0e7;

static void robertson_rhs(const double y[3], double f[3]) {
    double r1 = K1 * y[0];
    double r2 = K2 * y[1] * y[2];
    double r3 = K3 * y[1] * y[1];

    f[0] = -r1 + r2;
    f[1] =  r1 - r2 - r3;
    f[2] =  r3;
}

static void robertson_jac(const double y[3], double J[3][3]) {
    double k2_y2 = K2 * y[2];
    double k2_y1 = K2 * y[1];
    double two_k3_y1 = 2.0 * K3 * y[1];

    J[0][0] = -K1;
    J[0][1] =  k2_y2;
    J[0][2] =  k2_y1;

    J[1][0] =  K1;
    J[1][1] = -k2_y2 - two_k3_y1;
    J[1][2] = -k2_y1;

    J[2][0] =  0.0;
    J[2][1] =  two_k3_y1;
    J[2][2] =  0.0;
}

/* ============================================================================
 * 3. 3x3 Linear Solver (Gaussian Elimination with Partial Pivoting)
 * ============================================================================ */

static int solve_3x3(const double A_in[3][3], const double b_in[3], double x[3]) {
    double A[3][3];
    double b[3];

    for (int i = 0; i < 3; ++i) {
        b[i] = b_in[i];
        for (int j = 0; j < 3; ++j) {
            A[i][j] = A_in[i][j];
        }
    }

    for (int col = 0; col < 3; ++col) {
        int pivot = col;
        double max_val = dabs(A[col][col]);
        for (int row = col + 1; row < 3; ++row) {
            double v = dabs(A[row][col]);
            if (v > max_val) {
                max_val = v;
                pivot = row;
            }
        }

        if (max_val < 1.0e-300 || !is_finite_f64(max_val)) {
            return -1;
        }

        if (pivot != col) {
            for (int j = col; j < 3; ++j) {
                double tmp = A[col][j];
                A[col][j] = A[pivot][j];
                A[pivot][j] = tmp;
            }
            double tmp_b = b[col];
            b[col] = b[pivot];
            b[pivot] = tmp_b;
        }

        double diag = A[col][col];
        for (int row = col + 1; row < 3; ++row) {
            double factor = A[row][col] / diag;
            A[row][col] = 0.0;
            for (int j = col + 1; j < 3; ++j) {
                A[row][j] -= factor * A[col][j];
            }
            b[row] -= factor * b[col];
        }
    }

    for (int i = 2; i >= 0; --i) {
        double sum = b[i];
        for (int j = i + 1; j < 3; ++j) {
            sum -= A[i][j] * x[j];
        }
        x[i] = sum / A[i][i];
        if (!is_finite_f64(x[i])) {
            return -1;
        }
    }

    return 0;
}

/* ============================================================================
 * 4. TR-BDF2 Implicit Step with Newton-Raphson & Filtered Error Estimator
 * ============================================================================ */

static const double GAMMA      = 0.58578643762690495119831127579030;
static const double D_COEFF    = 0.29289321881345247559915563789515;
static const double BDF_A      = 1.20710678118654752440084436210485;
static const double BDF_B      = 0.20710678118654752440084436210485;
static const double ERR_CONST  = 0.08088022905469504853328725084343;

static const double RTOL = 1.0e-7;
static const double ATOL[3] = { 1.0e-11, 1.0e-15, 1.0e-11 };

typedef struct {
    uint64_t accepted_steps;
    uint64_t rejected_steps;
    uint64_t newton_iters;
    double   max_mass_error;
    double   min_component;
} RunStats;

static double weighted_norm(const double v[3], const double y_ref[3]) {
    double max_ratio = 0.0;
    for (int i = 0; i < 3; ++i) {
        double scale = ATOL[i] + RTOL * dabs(y_ref[i]);
        double r = dabs(v[i]) / scale;
        if (r > max_ratio) {
            max_ratio = r;
        }
    }
    return max_ratio;
}

static int solve_implicit_stage(
    double d_h,
    const double rhs[3],
    const double y_guess[3],
    double y_out[3],
    double f_out[3],
    double M_out[3][3],
    uint64_t *newton_counter
) {
    double y[3] = { y_guess[0], y_guess[1], y_guess[2] };
    double J[3][3];
    double res[3];
    double delta[3];

    for (int iter = 0; iter < 12; ++iter) {
        (*newton_counter)++;
        robertson_rhs(y, f_out);
        robertson_jac(y, J);

        for (int i = 0; i < 3; ++i) {
            res[i] = -(y[i] - d_h * f_out[i] - rhs[i]);
            for (int j = 0; j < 3; ++j) {
                M_out[i][j] = ((i == j) ? 1.0 : 0.0) - d_h * J[i][j];
            }
        }

        if (solve_3x3(M_out, res, delta) != 0) {
            return -1;
        }

        for (int i = 0; i < 3; ++i) {
            y[i] += delta[i];
            if (!is_finite_f64(y[i])) {
                return -1;
            }
        }

        if (weighted_norm(delta, y) < 1.0e-3) {
            robertson_rhs(y, f_out);
            for (int i = 0; i < 3; ++i) {
                y_out[i] = y[i];
            }
            return 0;
        }
    }

    return -1;
}

static int trbdf2_step(
    const double y_n[3],
    const double f_n[3],
    double h,
    double y_next[3],
    double f_next[3],
    double *err_norm,
    uint64_t *newton_counter
) {
    double d_h = D_COEFF * h;
    double rhs1[3], rhs2[3];
    double y_gam[3], f_gam[3];
    double M[3][3];

    for (int i = 0; i < 3; ++i) {
        rhs1[i] = y_n[i] + d_h * f_n[i];
    }
    if (solve_implicit_stage(d_h, rhs1, y_n, y_gam, f_gam, M, newton_counter) != 0) {
        return -1;
    }

    for (int i = 0; i < 3; ++i) {
        rhs2[i] = BDF_A * y_gam[i] - BDF_B * y_n[i];
    }
    if (solve_implicit_stage(d_h, rhs2, y_gam, y_next, f_next, M, newton_counter) != 0) {
        return -1;
    }

    double e_raw[3];
    double e_filt[3];
    double inv_g    = 1.0 / GAMMA;
    double inv_1mg  = 1.0 / (1.0 - GAMMA);
    double inv_g1mg = inv_g * inv_1mg;

    for (int i = 0; i < 3; ++i) {
        e_raw[i] = -ERR_CONST * h * (
            inv_g * f_n[i] - inv_g1mg * f_gam[i] + inv_1mg * f_next[i]
        );
    }

    if (solve_3x3(M, e_raw, e_filt) != 0) {
        return -1;
    }

    *err_norm = weighted_norm(e_filt, y_next);
    return 0;
}

/* ============================================================================
 * 5. Main Benchmark Driver & Oracle Verification
 * ============================================================================ */

int main(void) {
    static const double CHECKPOINTS[] = {
        4.0e-1, 4.0e0, 4.0e1, 4.0e2, 4.0e3, 4.0e4, 4.0e5,
        4.0e6,  4.0e7, 4.0e8, 4.0e9, 4.0e10, 1.0e11
    };
    const int num_checkpoints = (int)(sizeof(CHECKPOINTS) / sizeof(CHECKPOINTS[0]));

    double t = 0.0;
    double h = 1.0e-6;
    double y[3] = { 1.0, 0.0, 0.0 };
    double f[3];
    robertson_rhs(y, f);

    RunStats stats = { 0, 0, 0, 0.0, 0.0 };
    uint64_t state_hash = 14695981039346656037ULL;
    int oracle_failed = 0;

    printf("# ounce-core benchmark: robertson_stiff_ode (TR-BDF2, zero-libm)\n");
    printf("# t, y1, y2, y3, hex_y1, hex_y2, hex_y3, mass_err\n");

    for (int cp = 0; cp < num_checkpoints; ++cp) {
        double t_target = CHECKPOINTS[cp];

        while (t < t_target) {
            double h_step = h;
            int hitting_target = 0;
            if (t + h_step >= t_target) {
                h_step = t_target - t;
                hitting_target = 1;
            }

            double y_next[3], f_next[3];
            double err_norm = 0.0;

            int ok = trbdf2_step(
                y, f, h_step, y_next, f_next, &err_norm, &stats.newton_iters
            );

            if (ok == 0 && err_norm <= 1.0) {
                t = hitting_target ? t_target : (t + h_step);
                for (int i = 0; i < 3; ++i) {
                    y[i] = y_next[i];
                    f[i] = f_next[i];
                    if (y[i] < stats.min_component) {
                        stats.min_component = y[i];
                    }
                }
                stats.accepted_steps++;

                double mass_err = dabs((y[0] + y[1] + y[2]) - 1.0);
                if (mass_err > stats.max_mass_error) {
                    stats.max_mass_error = mass_err;
                }

                if (!hitting_target) {
                    double factor = (err_norm > 1.0e-12)
                        ? (0.9 / cbrt_pos(err_norm))
                        : 4.0;
                    if (factor < 0.2) factor = 0.2;
                    if (factor > 4.0) factor = 4.0;
                    h = h_step * factor;
                }
            } else {
                stats.rejected_steps++;
                double factor = (ok == 0 && err_norm > 1.0)
                    ? (0.8 / cbrt_pos(err_norm))
                    : 0.25;
                if (factor < 0.1) factor = 0.1;
                if (factor > 0.5) factor = 0.5;
                h = h_step * factor;

                if (h < 1.0e-18) {
                    fprintf(stderr, "FATAL: step size underflow at t=%.17e\n", t);
                    return 2;
                }
            }
        }

        uint64_t b0 = double_to_bits(y[0]);
        uint64_t b1 = double_to_bits(y[1]);
        uint64_t b2 = double_to_bits(y[2]);
        state_hash = fnv1a_update_u64(state_hash, b0);
        state_hash = fnv1a_update_u64(state_hash, b1);
        state_hash = fnv1a_update_u64(state_hash, b2);

        double mass_err = dabs((y[0] + y[1] + y[2]) - 1.0);
        if (mass_err > 1.0e-12 || y[0] < -1.0e-15 || y[1] < -1.0e-15 || y[2] < -1.0e-15) {
            oracle_failed = 1;
        }

        printf("%.1e, %.16e, %.16e, %.16e, 0x%016llx, 0x%016llx, 0x%016llx, %.3e\n",
               t_target,
               y[0], y[1], y[2],
               (unsigned long long)b0,
               (unsigned long long)b1,
               (unsigned long long)b2,
               mass_err);
    }

    printf("# SUMMARY accepted=%llu rejected=%llu newton_iters=%llu "
           "max_mass_err=%.3e min_y=%.3e fnv1a=0x%016llx status=%s\n",
           (unsigned long long)stats.accepted_steps,
           (unsigned long long)stats.rejected_steps,
           (unsigned long long)stats.newton_iters,
           stats.max_mass_error,
           stats.min_component,
           (unsigned long long)state_hash,
           oracle_failed ? "FAIL" : "PASS");

    return oracle_failed ? 1 : 0;
}
