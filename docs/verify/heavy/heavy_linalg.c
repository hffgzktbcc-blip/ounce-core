/* Heavyweight workload: dense double-precision linear algebra (first-party driver, MIT).
 * Usage: heavy_linalg [n] (default 1024). C = A*B with a blocked loop (fused multiply-add order is
 * fixed by the source), then LU factorisation of C with partial pivoting; prints exact bit digests of
 * C and of the LU factors plus the pivot sequence, so any rounding difference shows. */
#include "heavy_common.h"

static double frand(void) { return (double)(heavy_next() >> 11) * (1.0 / 9007199254740992.0) - 0.5; }

int main(int argc, char **argv) {
    size_t n = argc > 1 ? (size_t)strtoull(argv[1], NULL, 10) : 1024;
    double *a = malloc(n * n * sizeof *a), *b = malloc(n * n * sizeof *b), *c = calloc(n * n, sizeof *c);
    int *piv = malloc(n * sizeof *piv);
    if (!a || !b || !c || !piv) { puts("alloc failed"); return 1; }
    for (size_t i = 0; i < n * n; i++) { a[i] = frand(); b[i] = frand(); }
    const size_t bs = 64;
    for (size_t ii = 0; ii < n; ii += bs)
        for (size_t kk = 0; kk < n; kk += bs)
            for (size_t jj = 0; jj < n; jj += bs)
                for (size_t i = ii; i < ii + bs && i < n; i++)
                    for (size_t k = kk; k < kk + bs && k < n; k++) {
                        double aik = a[i * n + k];
                        for (size_t j = jj; j < jj + bs && j < n; j++) c[i * n + j] += aik * b[k * n + j];
                    }
    printf("matmul n=%zu C fnv %016llx C[0]=%.17g C[last]=%.17g\n", n,
           (unsigned long long)heavy_fnv(HEAVY_FNV_INIT, c, n * n * sizeof *c), c[0], c[n * n - 1]);
    for (size_t k = 0; k < n; k++) { /* LU with partial pivoting, in place */
        size_t p = k;
        for (size_t i = k + 1; i < n; i++) if (__builtin_fabs(c[i * n + k]) > __builtin_fabs(c[p * n + k])) p = i;
        piv[k] = (int)p;
        if (p != k) for (size_t j = 0; j < n; j++) { double t = c[k * n + j]; c[k * n + j] = c[p * n + j]; c[p * n + j] = t; }
        double d = c[k * n + k];
        for (size_t i = k + 1; i < n; i++) {
            double l = c[i * n + k] / d;
            c[i * n + k] = l;
            for (size_t j = k + 1; j < n; j++) c[i * n + j] -= l * c[k * n + j];
        }
    }
    double logdet = 0;
    for (size_t k = 0; k < n; k++) logdet += __builtin_log(__builtin_fabs(c[k * n + k]));
    printf("lu fnv %016llx pivots fnv %016llx log|det|=%.17g\n",
           (unsigned long long)heavy_fnv(HEAVY_FNV_INIT, c, n * n * sizeof *c),
           (unsigned long long)heavy_fnv(HEAVY_FNV_INIT, piv, n * sizeof *piv), logdet);
    return 0;
}
