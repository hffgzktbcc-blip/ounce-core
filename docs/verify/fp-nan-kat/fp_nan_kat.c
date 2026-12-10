/* fp-nan-kat: which "not a number" (NaN) comes out of the Advanced SIMD floating-point instructions.
 *
 * Arm and x86 disagree here. Arm picks a signalling NaN first, then the first operand's quiet NaN, and an
 * invalid operation (inf - inf, 0 * inf, 0 / 0) makes the positive default NaN; x86 picks differently and makes
 * a negative one. An emulator that lets the host's arithmetic decide is right on an Arm host and wrong on x86.
 * This program feeds two different quiet NaNs, signalling NaNs and invalid operations to the 2-lane and 4-lane
 * vector forms (.2s, .4s, .2d) and prints every result and the FPSR flags in hex, with FPCR.DN clear and set.
 *
 * The reference is the Arm chip: the same ELF run natively on an AArch64 Linux host. On any other host it is
 * qemu-aarch64 (scripts/verify_linux_elf.py, "elf_reference": "aarch64"), and the host build below is a stub.
 *
 * Provenance: original work written for ounce-core (MIT), no third-party source.
 */

#include <inttypes.h>
#include <stdint.h>
#include <stdio.h>

#ifndef __aarch64__
int main(void) {
    puts("fp-nan-kat needs an AArch64 target");
    return 0;
}
#else

typedef struct __attribute__((aligned(16))) {
    uint64_t lo, hi;
} v128;

typedef struct {
    uint32_t a32, b32;
    uint64_t a64, b64;
} pair;

#define CASES 12
static const pair cases[CASES] = {
    /* two different quiet NaNs, both orders of sign */
    {0x7fc00011, 0x7fc00022, 0x7ff8000000000011ULL, 0x7ff8000000000022ULL},
    {0xffc00033, 0x7fc00044, 0xfff8000000000033ULL, 0x7ff8000000000044ULL},
    {0x7fc00055, 0xffc00066, 0x7ff8000000000055ULL, 0xfff8000000000066ULL},
    /* quiet against signalling, signalling against quiet */
    {0x7fc00077, 0x7f800088, 0x7ff8000000000077ULL, 0x7ff0000000000088ULL},
    {0xff800099, 0x7fc000aa, 0xfff0000000000099ULL, 0x7ff80000000000aaULL},
    /* one NaN against a number */
    {0x3f800000, 0xffc000bb, 0x3ff0000000000000ULL, 0xfff80000000000bbULL},
    {0xffc000cc, 0x40000000, 0xfff80000000000ccULL, 0x4000000000000000ULL},
    /* invalid operations: inf + -inf, inf - inf, 0 * inf, 0 / 0, inf / inf, root of a negative */
    {0x7f800000, 0xff800000, 0x7ff0000000000000ULL, 0xfff0000000000000ULL},
    {0xff800000, 0xff800000, 0xfff0000000000000ULL, 0xfff0000000000000ULL},
    {0x00000000, 0x7f800000, 0x0000000000000000ULL, 0x7ff0000000000000ULL},
    {0x80000000, 0x00000000, 0x8000000000000000ULL, 0x0000000000000000ULL},
    {0xbf800000, 0x7f800000, 0xbff0000000000000ULL, 0x7ff0000000000000ULL},
};

/* accumulators for FMLA/FMLS: a quiet NaN, a signalling NaN, a number, an infinity */
#define ACCS 4
static const uint32_t acc32[ACCS] = {0x7fc000dd, 0xff8000ee, 0x3f800000, 0xff800000};
static const uint64_t acc64[ACCS] = {0x7ff80000000000ddULL, 0xfff00000000000eeULL, 0x3ff0000000000000ULL,
                                     0xfff0000000000000ULL};

static void set_fpcr(uint64_t v) { __asm__ volatile("msr fpcr, %0" ::"r"(v)); }

/* lanes 0..3 take consecutive cases, so a .2s result shows two cases and a .4s result four */
static v128 in32(int i, int second) {
    uint32_t l[4];
    for (int k = 0; k < 4; k++) {
        const pair *c = &cases[(i + k) % CASES];
        l[k] = second ? c->b32 : c->a32;
    }
    v128 v = {l[0] | (uint64_t)l[1] << 32, l[2] | (uint64_t)l[3] << 32};
    return v;
}

static v128 in64(int i, int second) {
    const pair *c = &cases[i % CASES], *d = &cases[(i + 1) % CASES];
    v128 v = {second ? c->b64 : c->a64, second ? d->b64 : d->a64};
    return v;
}

static void show(const char *op, int i, int j, v128 r, uint64_t fpsr) {
    printf("%-22s %2d %d %016" PRIx64 "%016" PRIx64 " fpsr=%02" PRIx64 "\n", op, i, j, r.hi, r.lo, fpsr);
}

/* Each instruction is one inline-asm block with FPSR cleared before and read after; q0 starts as `d`. */
#define RUN(text, label, i, j, d, n, m)                                                                       \
    do {                                                                                                       \
        v128 r_ = (d), n_ = (n), m_ = (m);                                                                     \
        uint64_t f_;                                                                                           \
        __asm__ volatile("ldr q0, %1\n\tldr q1, %2\n\tldr q2, %3\n\tmsr fpsr, xzr\n\t" text                   \
                         "\n\tmrs %0, fpsr\n\tstr q0, %1"                                                      \
                         : "=&r"(f_), "+m"(r_)                                                                 \
                         : "m"(n_), "m"(m_)                                                                    \
                         : "v0", "v1", "v2");                                                                  \
        show(label, i, j, r_, f_);                                                                             \
    } while (0)

#define THREE(op)                                                                                             \
    do {                                                                                                       \
        RUN(op " v0.2s, v1.2s, v2.2s", op ".2s", i, 0, zero, in32(i, 0), in32(i, 1));                          \
        RUN(op " v0.4s, v1.4s, v2.4s", op ".4s", i, 0, zero, in32(i, 0), in32(i, 1));                          \
        RUN(op " v0.2d, v1.2d, v2.2d", op ".2d", i, 0, zero, in64(i, 0), in64(i, 1));                          \
    } while (0)

/* pairwise forms read neighbouring lanes of one vector, so put a and b side by side */
#define PAIRWISE(op)                                                                                          \
    do {                                                                                                       \
        v128 w32 = {cases[i].a32 | (uint64_t)cases[i].b32 << 32, cases[i].b32 | (uint64_t)cases[i].a32 << 32}; \
        v128 w64 = {cases[i].a64, cases[i].b64}, x64 = {cases[i].b64, cases[i].a64};                           \
        RUN(op " v0.2s, v1.2s, v2.2s", op ".2s", i, 0, zero, w32, w32);                                        \
        RUN(op " v0.4s, v1.4s, v2.4s", op ".4s", i, 0, zero, w32, in32(i, 1));                                 \
        RUN(op " v0.2d, v1.2d, v2.2d", op ".2d", i, 0, zero, w64, x64);                                        \
    } while (0)

#define FUSED(op)                                                                                             \
    do {                                                                                                       \
        for (int j = 0; j < ACCS; j++) {                                                                       \
            v128 d32 = {acc32[j] | (uint64_t)acc32[j] << 32, acc32[j] | (uint64_t)acc32[j] << 32};             \
            v128 d64 = {acc64[j], acc64[j]};                                                                   \
            RUN(op " v0.2s, v1.2s, v2.2s", op ".2s", i, j, d32, in32(i, 0), in32(i, 1));                       \
            RUN(op " v0.4s, v1.4s, v2.4s", op ".4s", i, j, d32, in32(i, 0), in32(i, 1));                       \
            RUN(op " v0.2d, v1.2d, v2.2d", op ".2d", i, j, d64, in64(i, 0), in64(i, 1));                       \
            RUN(op " v0.2s, v1.2s, v2.s[1]", op ".2s[1]", i, j, d32, in32(i, 0), in32(i, 1));                  \
            RUN(op " v0.4s, v1.4s, v2.s[1]", op ".4s[1]", i, j, d32, in32(i, 0), in32(i, 1));                  \
            RUN(op " v0.2d, v1.2d, v2.d[1]", op ".2d[1]", i, j, d64, in64(i, 0), in64(i, 1));                  \
        }                                                                                                      \
    } while (0)

#define BY_ELEMENT(op)                                                                                        \
    do {                                                                                                       \
        RUN(op " v0.2s, v1.2s, v2.s[1]", op ".2s[1]", i, 0, zero, in32(i, 0), in32(i, 1));                     \
        RUN(op " v0.4s, v1.4s, v2.s[1]", op ".4s[1]", i, 0, zero, in32(i, 0), in32(i, 1));                     \
        RUN(op " v0.2d, v1.2d, v2.d[1]", op ".2d[1]", i, 0, zero, in64(i, 0), in64(i, 1));                     \
    } while (0)

#define UNARY(op)                                                                                             \
    do {                                                                                                       \
        for (int j = 0; j < 2; j++) {                                                                          \
            RUN(op " v0.2s, v1.2s", op ".2s", i, j, zero, in32(i, j), zero);                                   \
            RUN(op " v0.4s, v1.4s", op ".4s", i, j, zero, in32(i, j), zero);                                   \
            RUN(op " v0.2d, v1.2d", op ".2d", i, j, zero, in64(i, j), zero);                                   \
        }                                                                                                      \
    } while (0)

int main(void) {
    const v128 zero = {0, 0};
    static const uint64_t fpcrs[2] = {0, 1ULL << 25}; /* default NaN off, then on */

    for (int mode = 0; mode < 2; mode++) {
        set_fpcr(fpcrs[mode]);
        printf("FPCR.DN=%d\n", mode);
        for (int i = 0; i < CASES; i++) {
            THREE("fadd");
            THREE("fsub");
            THREE("fmul");
            THREE("fdiv");
            THREE("fmulx");
            THREE("fabd");
            THREE("fmax");
            THREE("fmin");
            THREE("fmaxnm");
            THREE("fminnm");
            THREE("frecps");
            THREE("frsqrts");
            PAIRWISE("faddp");
            PAIRWISE("fmaxp");
            PAIRWISE("fminp");
            PAIRWISE("fmaxnmp");
            PAIRWISE("fminnmp");
            FUSED("fmla");
            FUSED("fmls");
            BY_ELEMENT("fmul");
            BY_ELEMENT("fmulx");
            UNARY("fsqrt");
            UNARY("frintn");
            UNARY("frintx");
            UNARY("frinti");
            UNARY("frecpe");
            UNARY("frsqrte");
            UNARY("fabs");
            UNARY("fneg");
            for (int j = 0; j < 2; j++) {
                RUN("fcvtn v0.2s, v1.2d", "fcvtn.2s<-2d", i, j, zero, in64(i, j), zero);
                RUN("fcvtxn v0.2s, v1.2d", "fcvtxn.2s<-2d", i, j, zero, in64(i, j), zero);
                RUN("fcvtl v0.2d, v1.2s", "fcvtl.2d<-2s", i, j, zero, in32(i, j), zero);
                RUN("fcvtl2 v0.2d, v1.4s", "fcvtl2.2d<-4s", i, j, zero, in32(i, j), zero);
                RUN("fmaxv s0, v1.4s", "fmaxv.4s", i, j, zero, in32(i, j), zero);
                RUN("fminv s0, v1.4s", "fminv.4s", i, j, zero, in32(i, j), zero);
                RUN("fmaxnmv s0, v1.4s", "fmaxnmv.4s", i, j, zero, in32(i, j), zero);
                RUN("fminnmv s0, v1.4s", "fminnmv.4s", i, j, zero, in32(i, j), zero);
            }
        }
    }
    set_fpcr(0);
    puts("done");
    return 0;
}
#endif
