// Reproduction of Fawzi et al. (2022):
//   "Discovering faster matrix multiplication algorithms with reinforcement learning",
//   Nature 610, 47-53 (DOI: 10.1038/s41586-022-05172-4)
//   Algorithm factor tables from google-deepmind/alphatensor (CC BY 4.0).
//
// Written for ounce-core in freestanding C (zero libm):
//   1. Embeds AlphaTensor's rank-47 4x4 matrix multiplication factorization over F_2 (beating Strassen's 49)
//      and proves all 4,096 entries of the 16x16x16 matmul tensor T_{4,4,4} mod 2.
//   2. Embeds AlphaTensor's rank-23 3x3 matrix multiplication factorization over Z (beating naive 27)
//      and proves all 729 entries of the 9x9x9 matmul tensor T_{3,3,3} exactly over integers.
//   3. Runs 1,000 deterministic 4x4 F_2 matrix products and 1,000 deterministic 3x3 int64_t + IEEE-754 double
//      matrix products comparing AlphaTensor against naive O(n^3) multiplication.
//
// Build (aarch64, freestanding): clang --target=aarch64-linux-gnu -O1 -ffreestanding -fno-builtin -ffp-contract=off ...
// Build (host, bit-for-bit comparison): clang -O1 -ffp-contract=off -DHOST alphatensor.c -lm

typedef unsigned short u16;
typedef unsigned int u32;
typedef unsigned long long u64;
typedef signed char i8;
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
    if (v == 0) { put("0", 1); return; }
    while (v > 0) { b[i++] = (char)('0' + (v % 10)); v /= 10; }
    while (i > 0) { put(&b[--i], 1); }
}

static void hex64(u64 v) {
    static const char H[] = "0123456789abcdef";
    char b[16];
    for (int i = 15; i >= 0; i--) { b[i] = H[v & 0xf]; v >>= 4; }
    put(b, 16);
}

static u64 dbl_bits(double x) {
    u64 u;
    memcpy(&u, &x, sizeof(u));
    return u;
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

static u32 parity16(u16 x) {
    x ^= (u16)(x >> 8);
    x ^= (u16)(x >> 4);
    x ^= (u16)(x >> 2);
    x ^= (u16)(x >> 1);
    return (u32)(x & 1U);
}

/* AlphaTensor 4x4 over F_2 (rank 47, transposed W convention: C[m,p] -> index p*4 + m) */
static const u16 kF2U[47] = { 0x0004U, 0x0064U, 0x0054U, 0x0044U, 0x0001U, 0x0101U, 0x0501U, 0x0367U, 0x3002U, 0x6002U, 0x2002U, 0x3057U, 0x6507U, 0x1000U, 0x9008U, 0x8008U, 0x0301U, 0x9a08U, 0x0a08U, 0x0808U, 0x0020U, 0x00a8U, 0xc008U, 0xc058U, 0x4828U, 0x0400U, 0x0088U, 0x0098U, 0x6a08U, 0xc0a8U, 0x0008U, 0x0c08U, 0x1110U, 0x30a8U, 0x8880U, 0x0c68U, 0x4440U, 0x2220U, 0x0002U, 0x0c98U, 0x4000U, 0x0010U, 0x0398U, 0x1288U, 0x0200U, 0x8418U, 0x9508U };
static const u16 kF2V[47] = { 0x0100U, 0x0890U, 0x0405U, 0x0d95U, 0x0001U, 0x039bU, 0x0302U, 0x0090U, 0x0045U, 0x0320U, 0x0375U, 0x0005U, 0x0300U, 0x3046U, 0x3002U, 0x7402U, 0x0098U, 0x3000U, 0x3020U, 0xb820U, 0x58c0U, 0x5040U, 0x5400U, 0x0400U, 0x5820U, 0x9a02U, 0xd048U, 0x9008U, 0x0020U, 0x5000U, 0x1000U, 0x9800U, 0x000eU, 0x0040U, 0xe000U, 0x0800U, 0x0e00U, 0x00e0U, 0x0010U, 0x9000U, 0x5620U, 0x940cU, 0x0008U, 0x3048U, 0x30a8U, 0x9402U, 0x0002U };
static const u16 kF2W[47] = { 0x0013U, 0x1002U, 0x0102U, 0x0002U, 0x0105U, 0x0004U, 0x0014U, 0x1000U, 0x0108U, 0x0018U, 0x0008U, 0x0100U, 0x0010U, 0x0c08U, 0x0cd8U, 0x0ca8U, 0x1004U, 0x84d0U, 0xc0d4U, 0xc064U, 0xa002U, 0xab02U, 0x0ba8U, 0x0320U, 0x8020U, 0x0064U, 0xa602U, 0x7602U, 0x8090U, 0x8b20U, 0x7bdfU, 0x7064U, 0x0400U, 0x8900U, 0x8420U, 0x3020U, 0x0020U, 0x8000U, 0x1009U, 0x7420U, 0x00a8U, 0x0602U, 0x5400U, 0x8400U, 0xc004U, 0x0420U, 0x0450U };

/* AlphaTensor 3x3 over Z (rank 23, transposed W convention: C[m,p] -> index p*3 + m) */
static const i8 kR3U[23][9] = {
    {  0,  0,  0,  0,  0,  0,  0,  1,  0 },
    {  1,  0,  0,  0,  0,  0, -1,  1,  0 },
    {  0,  0,  0,  0,  1, -1,  0, -1,  0 },
    {  0,  1,  0,  0,  0,  0,  0,  0,  0 },
    {  0,  1,  0,  0,  1, -1,  0,  0,  0 },
    {  0,  0,  0,  0,  1, -1,  0, -1,  1 },
    {  0,  0,  0,  0,  0,  0,  0,  0,  1 },
    {  1,  0,  0,  0,  0,  0, -1,  0, -1 },
    {  0,  1, -1,  0,  1, -1,  0,  0,  0 },
    {  0,  0,  0,  0,  0,  0,  1, -1,  0 },
    {  0,  0,  0,  0,  0,  0,  1,  0,  1 },
    {  1, -1,  0,  0,  0,  0, -1,  1,  0 },
    {  1,  0,  1,  0,  0,  0, -1,  0, -1 },
    {  1,  0,  0,  0,  0,  0,  0,  0,  0 },
    {  0,  1,  0,  0,  1,  0,  0,  0,  0 },
    {  0,  0,  0,  0,  1, -1,  0,  0,  0 },
    {  0,  0,  0,  1,  1,  0, -1, -1,  0 },
    {  0,  0,  0,  1,  0,  0,  2,  0,  2 },
    {  0,  0,  0,  0,  1,  0,  0, -1,  0 },
    {  1,  0,  0,  0,  0,  0, -1,  0,  0 },
    {  0,  1,  0, -1,  1,  0,  0,  0,  0 },
    {  0,  0,  1,  0,  0,  0,  0,  0,  0 },
    {  0,  0,  0,  1,  0,  1,  2,  0,  2 }
};
static const i8 kR3V[23][9] = {
    {  0,  1,  0, -1,  1,  0,  0,  0,  0 },
    {  0,  1,  0, -2,  1,  1,  0,  0,  0 },
    {  0,  0,  0,  1,  0,  0,  0,  1,  0 },
    {  0,  0,  0,  1,  0, -1,  0,  0,  0 },
    {  0,  0,  0,  1,  0,  0,  0,  0,  1 },
    {  0,  0,  0,  0,  0,  0,  0,  1,  0 },
    {  1,  0,  0,  0,  0,  0, -1,  1,  0 },
    {  1,  0,  0,  0,  0,  0, -1,  0,  1 },
    {  0,  0,  0,  0,  0,  0,  0,  0,  1 },
    {  0,  1,  0,  0,  0,  0,  0,  0,  0 },
    {  1,  0,  0,  0,  0,  0,  0,  0,  0 },
    {  0,  0,  0,  2, -1, -1,  0,  0,  0 },
    {  0,  0,  0,  0,  0,  0,  1,  0, -1 },
    {  0,  0,  1,  0,  0,  0,  0,  0,  0 },
    {  0,  0,  1,  0,  0,  1,  0,  0,  1 },
    {  0,  0,  0,  1,  0,  0,  0,  0,  0 },
    {  0,  1,  0,  0,  0,  0,  0,  0,  0 },
    {  1,  0,  0, -1,  0,  0, -1,  0,  0 },
    {  0,  1,  0,  0, -1,  0,  0, -1,  0 },
    {  1, -1, -1,  2, -1, -1, -1,  0,  1 },
    {  0,  0,  1,  0,  0,  0,  0,  0,  0 },
    {  0,  0,  0,  0,  0,  0,  0,  1, -1 },
    {  0,  0,  0,  1,  0,  0,  1,  0,  0 }
};
static const i8 kR3W[23][9] = {
    {  0,  0,  0,  0,  1,  1,  0,  0, -1 },
    {  0,  0,  0,  1,  0,  0,  0,  0,  1 },
    {  0,  0, -1,  0, -1, -1,  0,  0, -1 },
    {  0,  0,  0,  1,  0,  0, -1,  1,  0 },
    {  1,  0,  0,  1,  0,  0,  1, -1,  0 },
    {  0,  0,  1,  0,  0,  1,  0,  0,  1 },
    {  0,  0, -1,  0,  0,  0,  0,  0, -1 },
    {  1,  0,  0,  0,  0,  0,  0,  0, -1 },
    { -1,  0,  0, -1,  0,  0, -1,  0,  0 },
    {  0,  0,  0,  1,  1,  1,  0,  0,  0 },
    {  1, -2,  1,  0,  0,  0,  0,  0,  0 },
    {  0,  0,  0,  1,  0,  0,  0,  0,  0 },
    {  1,  0,  0,  0,  0,  0,  0,  0,  0 },
    {  0,  0,  0,  0,  0,  0,  1,  0,  1 },
    {  0,  0,  0,  0,  0,  0,  0,  1,  0 },
    { -1,  1,  1, -1,  1,  1, -1,  1,  1 },
    {  0,  0,  0,  0,  1,  0,  0,  0,  0 },
    {  0,  1,  0,  0,  0,  0,  0,  0,  0 },
    {  0,  0,  0,  0, -1,  0,  0,  0,  0 },
    {  0,  0,  0,  0,  0,  0,  0,  0,  1 },
    {  0,  0,  0,  0,  0,  0,  0, -1,  0 },
    {  0,  0,  0,  1,  0,  0,  0,  0,  0 },
    {  0,  1,  0,  0,  0,  0,  0,  0,  0 }
};

static void run_main(void) {
    u64 digest = 14695981039346656037ULL;

    /* 1. Complete tensor identity proof for 4x4 rank-47 over F_2 (4,096 entries) */
    u32 f2_entries = 0;
    for (int i = 0; i < 4; i++) {
        for (int j = 0; j < 4; j++) {
            int a = i * 4 + j;
            for (int k = 0; k < 4; k++) {
                for (int l = 0; l < 4; l++) {
                    int b = k * 4 + l;
                    for (int m = 0; m < 4; m++) {
                        for (int p = 0; p < 4; p++) {
                            int c = p * 4 + m;
                            u32 expected = (m == i && j == k && p == l) ? 1U : 0U;
                            u32 sum = 0U;
                            for (int r = 0; r < 47; r++) {
                                u32 ua = (kF2U[r] >> a) & 1U;
                                u32 vb = (kF2V[r] >> b) & 1U;
                                u32 wc = (kF2W[r] >> c) & 1U;
                                sum ^= (ua & vb & wc);
                            }
                            if (sum != expected) {
                                str("FAIL: F2 tensor mismatch\n");
                                quit(1);
                            }
                            f2_entries++;
                        }
                    }
                }
            }
        }
    }

    /* 2. Complete tensor identity proof for 3x3 rank-23 over Z (729 entries) */
    u32 r3_entries = 0;
    for (int i = 0; i < 3; i++) {
        for (int j = 0; j < 3; j++) {
            int a = i * 3 + j;
            for (int k = 0; k < 3; k++) {
                for (int l = 0; l < 3; l++) {
                    int b = k * 3 + l;
                    for (int m = 0; m < 3; m++) {
                        for (int p = 0; p < 3; p++) {
                            int c = p * 3 + m;
                            int expected = (m == i && j == k && p == l) ? 1 : 0;
                            int sum = 0;
                            for (int r = 0; r < 23; r++) {
                                sum += (int)kR3U[r][a] * (int)kR3V[r][b] * (int)kR3W[r][c];
                            }
                            if (sum != expected) {
                                str("FAIL: R3 tensor mismatch\n");
                                quit(1);
                            }
                            r3_entries++;
                        }
                    }
                }
            }
        }
    }

    /* 3. 1,000 random 4x4 F_2 matrix multiplications (47-mul vs 64-mul naive) */
    u64 rng = 0x20221005a1fa7e50ULL;
    u32 f2_tests = 1000;
    for (u32 t = 0; t < f2_tests; t++) {
        u16 a_mask = (u16)(splitmix64(&rng) & 0xffffU);
        u16 b_mask = (u16)(splitmix64(&rng) & 0xffffU);

        u16 c_at = 0;
        for (int r = 0; r < 47; r++) {
            u32 ma = parity16((u16)(a_mask & kF2U[r]));
            u32 mb = parity16((u16)(b_mask & kF2V[r]));
            if (ma & mb) {
                c_at ^= kF2W[r];
            }
        }

        u16 c_naive = 0;
        for (int m = 0; m < 4; m++) {
            for (int p = 0; p < 4; p++) {
                u32 bit = 0;
                for (int k = 0; k < 4; k++) {
                    u32 av = (a_mask >> (m * 4 + k)) & 1U;
                    u32 bv = (b_mask >> (k * 4 + p)) & 1U;
                    bit ^= (av & bv);
                }
                if (bit) {
                    c_naive |= (u16)(1U << (p * 4 + m));
                }
            }
        }
        if (c_at != c_naive) {
            str("FAIL: F2 matmul mismatch\n");
            quit(1);
        }
        digest = fnv1a_u64(digest, (u64)c_at);
    }

    /* 4. 1,000 random 3x3 int64_t + exact integer double matmuls (23-mul vs 27-mul naive) */
    u32 r3_tests = 1000;
    for (u32 t = 0; t < r3_tests; t++) {
        i64 A[9], B[9];
        double Ad[9], Bd[9];
        for (int idx = 0; idx < 9; idx++) {
            i64 v1 = (i64)(splitmix64(&rng) % 2001ULL) - 1000;
            i64 v2 = (i64)(splitmix64(&rng) % 2001ULL) - 1000;
            A[idx] = v1;
            B[idx] = v2;
            Ad[idx] = (double)v1;
            Bd[idx] = (double)v2;
        }

        i64 C_at[9];
        double Cd_at[9];
        for (int c = 0; c < 9; c++) { C_at[c] = 0; Cd_at[c] = 0.0; }
        for (int r = 0; r < 23; r++) {
            i64 sa = 0, sb = 0;
            double sad = 0.0, sbd = 0.0;
            for (int idx = 0; idx < 9; idx++) {
                if (kR3U[r][idx] != 0) {
                    sa += (i64)kR3U[r][idx] * A[idx];
                    sad += (double)kR3U[r][idx] * Ad[idx];
                }
                if (kR3V[r][idx] != 0) {
                    sb += (i64)kR3V[r][idx] * B[idx];
                    sbd += (double)kR3V[r][idx] * Bd[idx];
                }
            }
            i64 prod = sa * sb;
            double prodd = sad * sbd;
            for (int c = 0; c < 9; c++) {
                if (kR3W[r][c] != 0) {
                    C_at[c] += (i64)kR3W[r][c] * prod;
                    Cd_at[c] += (double)kR3W[r][c] * prodd;
                }
            }
        }

        for (int m = 0; m < 3; m++) {
            for (int p = 0; p < 3; p++) {
                i64 ref = 0;
                for (int k = 0; k < 3; k++) {
                    ref += A[m * 3 + k] * B[k * 3 + p];
                }
                int c = p * 3 + m;
                if (C_at[c] != ref || Cd_at[c] != (double)ref) {
                    str("FAIL: R3 matmul mismatch\n");
                    quit(1);
                }
                digest = fnv1a_u64(digest, (u64)C_at[c]);
                digest = fnv1a_u64(digest, dbl_bits(Cd_at[c]));
            }
        }
    }

    str("alphatensor_f2_4x4_r47="); dec_u64(f2_entries);
    str("/4096 r3_3x3_r23="); dec_u64(r3_entries);
    str("/729 matmul_tests="); dec_u64(f2_tests + r3_tests);
    str("\nalphatensor_ok=1 fnv1a="); hex64(digest); str("\n");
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
