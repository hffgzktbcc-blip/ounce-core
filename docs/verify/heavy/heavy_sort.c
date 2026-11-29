/* Heavyweight workload: sort N Mi 64-bit keys (first-party driver, MIT).
 * Usage: heavy_sort [Mi keys] (default 32, i.e. 256 MiB of keys). Sorts with the C library's qsort and
 * with a first-party LSD radix sort into a second buffer, checks both orders agree, prints digests. */
#include "heavy_common.h"

static int cmp(const void *x, const void *y) {
    uint64_t a = *(const uint64_t *)x, b = *(const uint64_t *)y;
    return a < b ? -1 : a > b;
}

int main(int argc, char **argv) {
    size_t n = heavy_arg_mb(argc, argv, 32) << 20;
    uint64_t *k = malloc(n * 8), *r = malloc(n * 8), *t = malloc(n * 8);
    if (!k || !r || !t) { puts("alloc failed"); return 1; }
    for (size_t i = 0; i < n; i++) r[i] = k[i] = heavy_next();
    printf("keys %zu fnv %016llx\n", n, (unsigned long long)heavy_fnv(HEAVY_FNV_INIT, k, n * 8));
    qsort(k, n, 8, cmp);
    for (int pass = 0; pass < 8; pass++) { /* radix sort r, 8 bits a pass */
        size_t cnt[257] = {0};
        int sh = pass * 8;
        for (size_t i = 0; i < n; i++) cnt[((r[i] >> sh) & 255) + 1]++;
        for (int b = 0; b < 256; b++) cnt[b + 1] += cnt[b];
        for (size_t i = 0; i < n; i++) t[cnt[(r[i] >> sh) & 255]++] = r[i];
        uint64_t *s = r; r = t; t = s;
    }
    if (memcmp(k, r, n * 8)) { puts("qsort and radix sort DISAGREE"); return 1; }
    printf("sorted fnv %016llx min %016llx median %016llx max %016llx\n",
           (unsigned long long)heavy_fnv(HEAVY_FNV_INIT, k, n * 8), (unsigned long long)k[0],
           (unsigned long long)k[n / 2], (unsigned long long)k[n - 1]);
    return 0;
}
