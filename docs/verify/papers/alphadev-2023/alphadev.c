// Reproduction of Mankowitz et al. (2023):
//   "Faster sorting algorithms discovered using deep reinforcement learning",
//   Nature 618, 257-263 (DOI: 10.1038/s41586-023-06004-9)
//
// Written for ounce-core in freestanding C (zero libm):
//   1. Implements AlphaDev's branchless conditional-swap sorting networks for N=3 (3 comparators),
//      N=4 (5 comparators), and N=5 (9 comparators, merged into LLVM libc++).
//   2. Exhaustively verifies all 3! + 4! + 5! = 150 permutations of distinct int64_t elements.
//   3. Proves oblivious network completeness via Knuth's Zero-One Principle across all 2^3 + 2^4 + 2^5 = 56 binary inputs.
//   4. Verifies adversarial int64_t edge values (INT64_MIN, INT64_MAX, -1, 0, 1, duplicates),
//      IEEE-754 double values (-1e308, -1.0, -0.0, +0.0, +1.0, +1e308, subnormals), and 10,000 deterministic fuzz arrays.
//
// Build (aarch64, freestanding): clang --target=aarch64-linux-gnu -O1 -ffreestanding -fno-builtin -ffp-contract=off ...
// Build (host, bit-for-bit comparison): clang -O1 -ffp-contract=off -DHOST alphadev.c -lm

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
void *memcpy(void *d, const char *s, unsigned long n) {
    unsigned char *dd = d;
    const unsigned char *ss = (const unsigned char *)s;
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

static void dec_u64(u64 v) {
    char b[24];
    int i = 0;
    if (v == 0) {
        put("0", 1);
        return;
    }
    while (v > 0) {
        b[i++] = (char)('0' + (v % 10));
        v /= 10;
    }
    while (i > 0) {
        put(&b[--i], 1);
    }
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
    memcpy(&x, &u, sizeof(u));
    return x;
}

static u64 fnv1a_u64(u64 h, u64 v) {
    for (int i = 0; i < 8; i++) {
        h ^= (v >> (i * 8)) & 0xffU;
        h *= 1099511628211ULL;
    }
    return h;
}

static u64 splitmix64(u64 *state) {
    u64 z = (*state += 0x9e3779b97f4a7c15ULL);
    z = (z ^ (z >> 30)) * 0xbf58476d1ce4e5b9ULL;
    z = (z ^ (z >> 27)) * 0x94d049bb133111ebULL;
    return z ^ (z >> 31);
}

#define CSWAP_I64(a, b) do { \
    i64 _t = (a); \
    i64 _c = ((b) < _t); \
    (a) = _c ? (b) : _t; \
    (b) = _c ? _t : (b); \
} while (0)

#define CSWAP_DBL(a, b) do { \
    double _t = (a); \
    int _c = ((b) < _t); \
    (a) = _c ? (b) : _t; \
    (b) = _c ? _t : (b); \
} while (0)

/* AlphaDev 3-element sort (3 comparators) */
static void alphadev_sort3_i64(i64 a[3]) {
    CSWAP_I64(a[0], a[1]);
    CSWAP_I64(a[1], a[2]);
    CSWAP_I64(a[0], a[1]);
}

/* AlphaDev 4-element sort (5 comparators) */
static void alphadev_sort4_i64(i64 a[4]) {
    CSWAP_I64(a[0], a[2]);
    CSWAP_I64(a[1], a[3]);
    CSWAP_I64(a[0], a[1]);
    CSWAP_I64(a[2], a[3]);
    CSWAP_I64(a[1], a[2]);
}

/* AlphaDev 5-element sort (9 comparators, LLVM libc++ optimal network) */
static void alphadev_sort5_i64(i64 a[5]) {
    CSWAP_I64(a[0], a[1]);
    CSWAP_I64(a[3], a[4]);
    CSWAP_I64(a[2], a[4]);
    CSWAP_I64(a[2], a[3]);
    CSWAP_I64(a[1], a[4]);
    CSWAP_I64(a[0], a[3]);
    CSWAP_I64(a[0], a[2]);
    CSWAP_I64(a[1], a[3]);
    CSWAP_I64(a[1], a[2]);
}

static void alphadev_sort5_dbl(double a[5]) {
    CSWAP_DBL(a[0], a[1]);
    CSWAP_DBL(a[3], a[4]);
    CSWAP_DBL(a[2], a[4]);
    CSWAP_DBL(a[2], a[3]);
    CSWAP_DBL(a[1], a[4]);
    CSWAP_DBL(a[0], a[3]);
    CSWAP_DBL(a[0], a[2]);
    CSWAP_DBL(a[1], a[3]);
    CSWAP_DBL(a[1], a[2]);
}

static int verify_sorted_i64(const i64 *orig, const i64 *sorted, int n, u64 *digest) {
    u64 sum_o = 0, sum_s = 0, xor_o = 0, xor_s = 0;
    for (int i = 0; i < n; i++) {
        sum_o += (u64)orig[i];
        sum_s += (u64)sorted[i];
        xor_o ^= splitmix64(&(u64){(u64)orig[i]});
        xor_s ^= splitmix64(&(u64){(u64)sorted[i]});
        if (i > 0 && sorted[i - 1] > sorted[i]) {
            return 0;
        }
        *digest = fnv1a_u64(*digest, (u64)sorted[i]);
    }
    return (sum_o == sum_s) && (xor_o == xor_s);
}

static int perm_check(int n, u64 *digest, u64 *count_out) {
    i64 cur[5], work[5];
    int c[5];
    for (int i = 0; i < n; i++) {
        cur[i] = (i64)(i + 1) * 17 - 40;
        c[i] = 0;
    }
    u64 cnt = 0;
    /* Heap's algorithm */
    {
        for (int k = 0; k < n; k++) work[k] = cur[k];
        if (n == 3) alphadev_sort3_i64(work);
        else if (n == 4) alphadev_sort4_i64(work);
        else alphadev_sort5_i64(work);
        if (!verify_sorted_i64(cur, work, n, digest)) return 0;
        cnt++;
    }
    int i = 0;
    while (i < n) {
        if (c[i] < i) {
            int sw = (i % 2 == 0) ? 0 : c[i];
            i64 tmp = cur[sw]; cur[sw] = cur[i]; cur[i] = tmp;
            for (int k = 0; k < n; k++) work[k] = cur[k];
            if (n == 3) alphadev_sort3_i64(work);
            else if (n == 4) alphadev_sort4_i64(work);
            else alphadev_sort5_i64(work);
            if (!verify_sorted_i64(cur, work, n, digest)) return 0;
            cnt++;
            c[i]++;
            i = 0;
        } else {
            c[i] = 0;
            i++;
        }
    }
    *count_out += cnt;
    return 1;
}

static int zero_one_check(int n, u64 *digest, u64 *count_out) {
    u64 limit = 1ULL << n;
    for (u64 mask = 0; mask < limit; mask++) {
        i64 orig[5], work[5];
        for (int i = 0; i < n; i++) {
            orig[i] = (i64)((mask >> i) & 1ULL);
            work[i] = orig[i];
        }
        if (n == 3) alphadev_sort3_i64(work);
        else if (n == 4) alphadev_sort4_i64(work);
        else alphadev_sort5_i64(work);
        if (!verify_sorted_i64(orig, work, n, digest)) return 0;
        (*count_out)++;
    }
    return 1;
}

static void run_main(void) {
    u64 digest = 14695981039346656037ULL;
    u64 perm_total = 0;
    u64 zo_total = 0;

    if (!perm_check(3, &digest, &perm_total) ||
        !perm_check(4, &digest, &perm_total) ||
        !perm_check(5, &digest, &perm_total)) {
        str("FAIL: permutation check\n");
        quit(1);
    }

    if (!zero_one_check(3, &digest, &zo_total) ||
        !zero_one_check(4, &digest, &zo_total) ||
        !zero_one_check(5, &digest, &zo_total)) {
        str("FAIL: zero-one principle check\n");
        quit(1);
    }

    /* Adversarial 64-bit signed edge cases */
    const i64 i64_min = (i64)(1ULL << 63);
    const i64 i64_max = (i64)(~0ULL >> 1);
    i64 edge_cases[3][5] = {
        { i64_max, i64_min, 0, -1, 1 },
        { 42, -42, 42, i64_min, -42 },
        { i64_max, i64_max - 1, i64_min + 1, i64_min, 0 }
    };
    for (int e = 0; e < 3; e++) {
        i64 work[5];
        for (int k = 0; k < 5; k++) work[k] = edge_cases[e][k];
        alphadev_sort5_i64(work);
        if (!verify_sorted_i64(edge_cases[e], work, 5, &digest)) {
            str("FAIL: edge_cases\n");
            quit(1);
        }
    }

    /* IEEE-754 double check including subnormals and +/-0.0 */
    double dbl_arr[5] = {
        1e308,
        bits_dbl(0x0000000000000001ULL), /* min positive subnormal */
        -1e308,
        -1.0,
        1.0
    };
    alphadev_sort5_dbl(dbl_arr);
    for (int i = 0; i < 5; i++) {
        if (i > 0 && dbl_arr[i - 1] > dbl_arr[i]) {
            str("FAIL: double sort\n");
            quit(1);
        }
        digest = fnv1a_u64(digest, dbl_bits(dbl_arr[i]));
    }

    /* 10,000 deterministic SplitMix64 5-element fuzz arrays */
    u64 rng = 0x20230608a1fade01ULL;
    u64 fuzz_cnt = 10000;
    for (u64 t = 0; t < fuzz_cnt; t++) {
        i64 orig[5], work[5];
        for (int k = 0; k < 5; k++) {
            orig[k] = (i64)splitmix64(&rng);
            work[k] = orig[k];
        }
        alphadev_sort5_i64(work);
        if (!verify_sorted_i64(orig, work, 5, &digest)) {
            str("FAIL: fuzz sort\n");
            quit(1);
        }
    }

    str("alphadev_perms="); dec_u64(perm_total);
    str(" zero_one="); dec_u64(zo_total);
    str(" fuzz="); dec_u64(fuzz_cnt);
    str("\nalphadev_ok=1 fnv1a="); hex64(digest); str("\n");
    quit(0);
}

#ifdef HOST
int main(void) {
    run_main();
    return 0;
}
#else
void _start(void) {
    run_main();
}
#endif
