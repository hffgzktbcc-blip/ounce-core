// Reproduction of W. Kabsch (1976, 1978):
//   "A solution for the best rotation to relate two sets of vectors", Acta Cryst. A32(5), 922-923 (DOI: 10.1107/s0567739476001873)
//   "A discussion of the solution for the best rotation to relate two sets of vectors", Acta Cryst. A34(5), 827-828 (DOI: 10.1107/s0567739478001680)
//
// Written for ounce-core in freestanding C (zero libm):
//   1. Computes the optimal proper rotation U (det(U) = +1, U^T U = I) minimizing sum w_k |U x_k - y_k|^2
//      via 3x3 symmetric Jacobi eigendecomposition of R^T R and Kabsch (1978) reflection correction.
//   2. Verifies exact recovery of 90-deg, 120-deg, 180-deg, and general Rodrigues 3D rotations (RMSD < 1e-12).
//   3. Verifies the Kabsch (1978) mirror-reflection case where unconstrained SVD yields det = -1,
//      confirming det(U) = +1 and optimality against local 3D axis perturbations.
//
// Build (aarch64, freestanding): clang --target=aarch64-linux-gnu -O1 -ffreestanding -fno-builtin -ffp-contract=off ...
// Build (host, bit-for-bit comparison): clang -O1 -ffp-contract=off -DHOST kabsch.c -lm

typedef unsigned int u32;
typedef unsigned long long u64;
typedef long long i64;

#ifdef HOST
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
static void put(const char *s, long n) { fwrite(s, 1, (size_t)n, stdout); }
static void quit(int code) { fflush(stdout); exit(code); }
#else
static void put(const char *s, long n) {
    register long x0 __asm__("x0") = 1;
    register const char *x1 __asm__("x1") = s;
    register long x2 __asm__("x2") = n;
    register long x8 __asm__("x8") = 64;
    __asm__ volatile("svc #0" : "+r"(x0) : "r"(x1), "r"(x2), "r"(x8) : "memory");
}
void *memcpy(void *d, const void *s, unsigned long n) {
    unsigned char *dd = d;
    const unsigned char *ss = s;
    while (n--) *dd++ = *ss++;
    return d;
}
static void quit(int code) {
    register long x0 __asm__("x0") = code;
    register long x8 __asm__("x8") = 93;
    __asm__ volatile("svc #0" : : "r"(x0), "r"(x8));
    for (;;) {}
}
#endif

static void str(const char *s) {
    long n = 0;
    while (s[n]) n++;
    put(s, n);
}

static void hex64(u64 v) {
    static const char H[] = "0123456789abcdef";
    char b[16];
    for (int i = 15; i >= 0; i--) {
        b[i] = H[v & 0xf];
        v >>= 4;
    }
    put(b, 16);
}

static u64 dbl_bits(double x) {
    u64 u;
    memcpy(&u, &x, sizeof(u));
    return u;
}

static double bits_dbl(u64 u) {
    double x;
    memcpy(&x, &u, sizeof(x));
    return x;
}

static u64 fnv1a_u64(u64 h, u64 v) {
    for (int i = 0; i < 8; i++) {
        h ^= (v >> (i * 8)) & 0xffU;
        h *= 1099511628211ULL;
    }
    return h;
}

static double dabs(double x) { return x < 0.0 ? -x : x; }

static double ieee_sqrt(double x) {
    if (x <= 0.0) return 0.0;
    u64 u = dbl_bits(x);
    double y = bits_dbl((u >> 1) + 0x1ff8000000000000ULL);
    for (int i = 0; i < 8; i++) {
        y = 0.5 * (y + x / y);
    }
    return y;
}

static double det3(const double M[3][3]) {
    return M[0][0] * (M[1][1] * M[2][2] - M[1][2] * M[2][1])
         - M[0][1] * (M[1][0] * M[2][2] - M[1][2] * M[2][0])
         + M[0][2] * (M[1][0] * M[2][1] - M[1][1] * M[2][0]);
}

static void cross3(const double a[3], const double b[3], double c[3]) {
    c[0] = a[1] * b[2] - a[2] * b[1];
    c[1] = a[2] * b[0] - a[0] * b[2];
    c[2] = a[0] * b[1] - a[1] * b[0];
}

static void normalize3(double v[3]) {
    double n = ieee_sqrt(v[0] * v[0] + v[1] * v[1] + v[2] * v[2]);
    if (n > 0.0) {
        v[0] /= n;
        v[1] /= n;
        v[2] /= n;
    }
}

// Symmetric 3x3 Jacobi eigendecomposition: A = V diag(eval) V^T, sorted descending.
static void jacobi3(const double Ain[3][3], double eval[3], double V[3][3]) {
    double A[3][3];
    for (int i = 0; i < 3; i++) {
        for (int j = 0; j < 3; j++) {
            A[i][j] = Ain[i][j];
            V[i][j] = (i == j) ? 1.0 : 0.0;
        }
    }
    for (int sweep = 0; sweep < 40; sweep++) {
        int p = 0, q = 1;
        double mx = dabs(A[0][1]);
        if (dabs(A[0][2]) > mx) { mx = dabs(A[0][2]); p = 0; q = 2; }
        if (dabs(A[1][2]) > mx) { mx = dabs(A[1][2]); p = 1; q = 2; }
        if (mx < 1e-16) break;

        double app = A[p][p], aqq = A[q][q], apq = A[p][q];
        double tau = (aqq - app) / (2.0 * apq);
        double t = (tau >= 0.0)
            ? 1.0 / (tau + ieee_sqrt(1.0 + tau * tau))
            : -1.0 / (-tau + ieee_sqrt(1.0 + tau * tau));
        double c = 1.0 / ieee_sqrt(1.0 + t * t);
        double s = t * c;

        A[p][p] = app - t * apq;
        A[q][q] = aqq + t * apq;
        A[p][q] = 0.0;
        A[q][p] = 0.0;
        for (int r = 0; r < 3; r++) {
            if (r == p || r == q) continue;
            double arp = A[r][p], arq = A[r][q];
            A[r][p] = c * arp - s * arq;
            A[p][r] = A[r][p];
            A[r][q] = s * arp + c * arq;
            A[q][r] = A[r][q];
        }
        for (int r = 0; r < 3; r++) {
            double vrp = V[r][p], vrq = V[r][q];
            V[r][p] = c * vrp - s * vrq;
            V[r][q] = s * vrp + c * vrq;
        }
    }
    eval[0] = A[0][0];
    eval[1] = A[1][1];
    eval[2] = A[2][2];
    for (int i = 0; i < 2; i++) {
        int best = i;
        for (int j = i + 1; j < 3; j++) {
            if (eval[j] > eval[best]) best = j;
        }
        if (best != i) {
            double tmp = eval[i]; eval[i] = eval[best]; eval[best] = tmp;
            for (int r = 0; r < 3; r++) {
                double tv = V[r][i]; V[r][i] = V[r][best]; V[r][best] = tv;
            }
        }
    }
    // Enforce right-handed eigenvector basis det(V) = +1.
    if (det3(V) < 0.0) {
        for (int r = 0; r < 3; r++) V[r][2] = -V[r][2];
    }
}

// Kabsch (1976, 1978): find proper rotation U (det(U) = +1) mapping X -> Y.
static void kabsch(const double X[][3], const double Y[][3], int n, double U[3][3]) {
    double cx[3] = {0.0, 0.0, 0.0};
    double cy[3] = {0.0, 0.0, 0.0};
    for (int k = 0; k < n; k++) {
        for (int j = 0; j < 3; j++) {
            cx[j] += X[k][j];
            cy[j] += Y[k][j];
        }
    }
    for (int j = 0; j < 3; j++) {
        cx[j] /= (double)n;
        cy[j] /= (double)n;
    }

    // R[i][j] = sum_k (Y[k][i] - cy[i]) * (X[k][j] - cx[j])
    double R[3][3] = {{0}};
    for (int k = 0; k < n; k++) {
        for (int i = 0; i < 3; i++) {
            double dy = Y[k][i] - cy[i];
            for (int j = 0; j < 3; j++) {
                R[i][j] += dy * (X[k][j] - cx[j]);
            }
        }
    }

    // R^T R = A diag(eval) A^T
    double RtR[3][3] = {{0}};
    for (int i = 0; i < 3; i++) {
        for (int j = 0; j < 3; j++) {
            double s = 0.0;
            for (int m = 0; m < 3; m++) s += R[m][i] * R[m][j];
            RtR[i][j] = s;
        }
    }

    double eval[3], A[3][3];
    jacobi3(RtR, eval, A);

    // B_k = (R a_k) / sqrt(mu_k) for k = 0, 1; B_2 = B_0 x B_1 guarantees det(B) = +1.
    double B[3][3] = {{0}};
    double b0[3], b1[3], b2[3];
    for (int i = 0; i < 3; i++) {
        double s0 = 0.0, s1 = 0.0;
        for (int j = 0; j < 3; j++) {
            s0 += R[i][j] * A[j][0];
            s1 += R[i][j] * A[j][1];
        }
        b0[i] = s0;
        b1[i] = s1;
    }
    normalize3(b0);
    // Orthogonalize b1 against b0 in case of near-degeneracy, then normalize.
    double proj = b0[0] * b1[0] + b0[1] * b1[1] + b0[2] * b1[2];
    for (int i = 0; i < 3; i++) b1[i] -= proj * b0[i];
    normalize3(b1);
    cross3(b0, b1, b2);
    for (int i = 0; i < 3; i++) {
        B[i][0] = b0[i];
        B[i][1] = b1[i];
        B[i][2] = b2[i];
    }

    // Kabsch (1978) sign factor: if (R a_2) . b_2 < 0, U = B diag(1, 1, -1) A^T flips sign?
    // Since det(A) = +1 and det(B) = +1, det(B A^T) = +1 already!
    // Check whether R a_2 aligns with +b_2 or -b_2: if > 0, det(R) > 0 and U = B A^T is exact;
    // if < 0, det(R) < 0 (reflection case) and U = B A^T STILL has det(U) = +1 (with sigma_3 = -1)!
    // That is Kabsch (1978): b_2 = b_0 x b_1 directly enforces det(U) = +1 without flipping a_2.
    for (int i = 0; i < 3; i++) {
        for (int j = 0; j < 3; j++) {
            double s = 0.0;
            for (int k = 0; k < 3; k++) s += B[i][k] * A[j][k];
            U[i][j] = s;
        }
    }
}

static double centered_rmsd(const double X[][3], const double Y[][3], int n, const double U[3][3]) {
    double cx[3] = {0}, cy[3] = {0};
    for (int k = 0; k < n; k++) {
        for (int j = 0; j < 3; j++) {
            cx[j] += X[k][j];
            cy[j] += Y[k][j];
        }
    }
    for (int j = 0; j < 3; j++) {
        cx[j] /= (double)n;
        cy[j] /= (double)n;
    }
    double ss = 0.0;
    for (int k = 0; k < n; k++) {
        double dx[3] = {X[k][0] - cx[0], X[k][1] - cx[1], X[k][2] - cx[2]};
        double dy[3] = {Y[k][0] - cy[0], Y[k][1] - cy[1], Y[k][2] - cy[2]};
        for (int i = 0; i < 3; i++) {
            double ux = U[i][0] * dx[0] + U[i][1] * dx[1] + U[i][2] * dx[2];
            double d = ux - dy[i];
            ss += d * d;
        }
    }
    return ieee_sqrt(ss / (double)n);
}

static double ortho_err(const double U[3][3]) {
    double err = 0.0;
    for (int i = 0; i < 3; i++) {
        for (int j = 0; j < 3; j++) {
            double s = 0.0;
            for (int k = 0; k < 3; k++) s += U[k][i] * U[k][j];
            double d = s - ((i == j) ? 1.0 : 0.0);
            err += d * d;
        }
    }
    return ieee_sqrt(err);
}

static int failures = 0;
static u64 digest = 14695981039346656037ULL;

static void check_case(const char *label, const double X[][3], const double Y[][3], int n, double max_rmsd) {
    double U[3][3];
    kabsch(X, Y, n, U);
    double rmsd = centered_rmsd(X, Y, n, U);
    double det = det3(U);
    double oerr = ortho_err(U);
    int ok = (rmsd <= max_rmsd) && (dabs(det - 1.0) < 1e-12) && (oerr < 1e-12);
    if (!ok) failures++;
    digest = fnv1a_u64(digest, dbl_bits(rmsd));
    digest = fnv1a_u64(digest, dbl_bits(det));
    str(ok ? "PASS " : "FAIL ");
    str(label);
    str(" rmsd_bits=");
    hex64(dbl_bits(rmsd));
    str(" det_bits=");
    hex64(dbl_bits(det));
    str("\n");
}

static void run(void) {
    // Base 6-point asymmetric 3D peptide-like geometry.
    static const double X[6][3] = {
        {0.0, 0.0, 0.0},
        {1.458, 0.0, 0.0},
        {2.009, 1.420, 0.0},
        {3.210, 1.680, 0.420},
        {1.150, 2.510, -0.780},
        {-0.410, 1.120, 1.630},
    };

    // Case 1: exact 90-degree rotation around Z + translation (3, -2, 5).
    double Y90[6][3];
    for (int i = 0; i < 6; i++) {
        Y90[i][0] = -X[i][1] + 3.0;
        Y90[i][1] =  X[i][0] - 2.0;
        Y90[i][2] =  X[i][2] + 5.0;
    }
    check_case("rot90_z", X, Y90, 6, 1e-12);

    // Case 2: exact 120-degree axis permutation (x,y,z) -> (y,z,x).
    double Y120[6][3];
    for (int i = 0; i < 6; i++) {
        Y120[i][0] = X[i][1] - 1.5;
        Y120[i][1] = X[i][2] + 0.75;
        Y120[i][2] = X[i][0] - 4.0;
    }
    check_case("rot120_xyz", X, Y120, 6, 1e-12);

    // Case 3: exact 180-degree rotation around X + translation.
    double Y180[6][3];
    for (int i = 0; i < 6; i++) {
        Y180[i][0] =  X[i][0] + 10.0;
        Y180[i][1] = -X[i][1] - 10.0;
        Y180[i][2] = -X[i][2] + 2.0;
    }
    check_case("rot180_x", X, Y180, 6, 1e-12);

    // Case 4: general Rodrigues rotation (axis (1, 2, -2)/3, cos=0.6, sin=0.8).
    const double u[3] = {1.0 / 3.0, 2.0 / 3.0, -2.0 / 3.0};
    const double c = 0.6, s = 0.8, omc = 0.4;
    double Rgen[3][3];
    for (int i = 0; i < 3; i++) {
        for (int j = 0; j < 3; j++) {
            double k = (i == j) ? 0.0 : ((i == 0 && j == 1) ? -u[2] : (i == 0 && j == 2) ? u[1] : (i == 1 && j == 0) ? u[2] : (i == 1 && j == 2) ? -u[0] : (i == 2 && j == 0) ? -u[1] : u[0]);
            Rgen[i][j] = ((i == j) ? c : 0.0) + s * k + omc * u[i] * u[j];
        }
    }
    double Ygen[6][3];
    for (int k = 0; k < 6; k++) {
        for (int i = 0; i < 3; i++) {
            Ygen[k][i] = Rgen[i][0] * X[k][0] + Rgen[i][1] * X[k][1] + Rgen[i][2] * X[k][2] + 1.25;
        }
    }
    check_case("rot_rodrigues", X, Ygen, 6, 1e-12);

    // Case 5: Kabsch (1978) mirror reflection case Y = (x, y, -z) -> det(R) < 0.
    // Optimal proper rotation must keep det(U) = +1 and beat small perturbations.
    double Yref[6][3];
    for (int i = 0; i < 6; i++) {
        Yref[i][0] =  X[i][0];
        Yref[i][1] =  X[i][1];
        Yref[i][2] = -X[i][2];
    }
    double Uref[3][3];
    kabsch(X, Yref, 6, Uref);
    double r_opt = centered_rmsd(X, Yref, 6, Uref);
    // Perturb Uref by a small 0.05 rad rotation around Z: U_pert = Rz(0.05) * Uref.
    const double cp = 0.9987502603949663, sp = 0.04997916927067833;
    double Upert[3][3];
    for (int j = 0; j < 3; j++) {
        Upert[0][j] = cp * Uref[0][j] - sp * Uref[1][j];
        Upert[1][j] = sp * Uref[0][j] + cp * Uref[1][j];
        Upert[2][j] = Uref[2][j];
    }
    double r_pert = centered_rmsd(X, Yref, 6, Upert);
    int ok_ref = (dabs(det3(Uref) - 1.0) < 1e-12) && (ortho_err(Uref) < 1e-12) && (r_opt < r_pert);
    if (!ok_ref) failures++;
    digest = fnv1a_u64(digest, dbl_bits(r_opt));
    str(ok_ref ? "PASS " : "FAIL ");
    str("kabsch1978_reflection rmsd_bits=");
    hex64(dbl_bits(r_opt));
    str(" det_bits=");
    hex64(dbl_bits(det3(Uref)));
    str("\n");

    str("fnv1a=");
    hex64(digest);
    str("\n");
    str(failures ? "FAIL\n" : "PASS\n");
    quit(failures != 0);
}

#ifdef HOST
int main(void) { run(); return 0; }
#else
void _start(void) { run(); }
#endif
