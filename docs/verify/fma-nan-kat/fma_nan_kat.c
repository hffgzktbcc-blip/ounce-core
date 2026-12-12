/* fma-nan-kat: which "not a number" (NaN) comes out of the scalar fused multiply-add instructions.
 *
 * fmadd/fmsub/fnmadd/fnmsub compute Rn*Rm (+/-) Ra with one rounding, and when operands are NaN the
 * chosen result NaN says what the silicon really does: a signalling NaN is quieted and wins over quiet
 * NaNs, several NaNs pick by operand order, and an invalid multiply (inf * 0) makes the default NaN.
 * None of that is pinned by an arithmetic result alone, and TestFloat's own mulAdd column already
 * disagreed with real chips on NaN selection, so the chip is the only reference worth quoting.
 *
 * This program walks every (Rn, Rm, Ra) triple over 14 operands - 8 NaNs (4 quiet, 4 signalling,
 * mixed signs and payloads) plus +inf, -inf, +0, -0, 1.0 and the largest finite value - where at
 * least one operand is NaN (14^3 - 6^3 = 2,528 triples per instruction), and the 16 invalid-multiply
 * triples inf*0 with addends 1, +0, +inf and -inf (2,528 + 16 = 2,544 per instruction, 10,176 per
 * precision, 20,352 per FPCR.DN pass, 40,704 result lines in total). Every line prints the three
 * operands, the result and FPSR in hex, with FPSR cleared before each instruction, under FPCR.DN
 * clear and then set.
 *
 * The reference is the Arm chip: the host build run natively on an AArch64 host (an Apple-silicon
 * Mac here; on an AArch64 Linux host scripts/verify_linux_elf.py runs the exact ELF natively). On
 * any other host it is qemu-aarch64 ("elf_reference": "aarch64"), and the host build below is a stub.
 *
 * This replaces the unverifiable "656 FMA NaN-priority cases" number (measured on a218bc4, scripts
 * never committed) with a committed method and a real count.
 *
 * Not covered: half-precision scalar FMA, the vector FMLA/FMLS forms (fp-nan-kat covers a slice of
 * those), FPCR.FZ flushing, and the single-rounding arithmetic of FMA (this is a NaN-priority test).
 *
 * Provenance: original work written for ounce-core (MIT), no third-party source.
 */

#include <inttypes.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

#ifndef __aarch64__
int main(void) {
    puts("fma-nan-kat needs an AArch64 target");
    return 0;
}
#else

/* 4 quiet NaNs, 4 signalling NaNs, then +inf, -inf, +0, -0, 1.0, max finite */
#define NVAL 14
#define NNAN 8
static const uint32_t v32[NVAL] = {
    0x7fc00000, 0xffc00000, 0x7fc00123, 0xffc00456,
    0x7f800001, 0xff800001, 0x7f800abc, 0xff801234,
    0x7f800000, 0xff800000, 0x00000000, 0x80000000,
    0x3f800000, 0x7f7fffff,
};
static const uint64_t v64[NVAL] = {
    0x7ff8000000000000ULL, 0xfff8000000000000ULL, 0x7ff8000000000123ULL, 0xfff8000000000456ULL,
    0x7ff0000000000001ULL, 0xfff0000000000001ULL, 0x7ff0000000000abcULL, 0xfff000000001234ULL,
    0x7ff0000000000000ULL, 0xfff0000000000000ULL, 0x0000000000000000ULL, 0x8000000000000000ULL,
    0x3ff0000000000000ULL, 0x7fefffffffffffffULL,
};

static void set_fpcr(uint64_t v) { __asm__ volatile("msr fpcr, %0" ::"r"(v)); }

/* One instruction between a cleared and a read FPSR; the compiler cannot fold or reorder it.
 * Operands: %0/%d0 is the "w" result, %1 the FPSR word, %2..%4 the "w" inputs. */
#define FMA32(ins, a, b, c, r, f)                                                                        \
    __asm__ volatile("msr fpsr, xzr\n\t" ins " %s0, %s2, %s3, %s4\n\tmrs %1, fpsr"                       \
                     : "=w"(r), "=r"(f)                                                                  \
                     : "w"(a), "w"(b), "w"(c))
#define FMA64(ins, a, b, c, r, f)                                                                        \
    __asm__ volatile("msr fpsr, xzr\n\t" ins " %d0, %d2, %d3, %d4\n\tmrs %1, fpsr"                       \
                     : "=w"(r), "=r"(f)                                                                  \
                     : "w"(a), "w"(b), "w"(c))

static const char *const insns[4] = {"fmadd", "fmsub", "fnmadd", "fnmsub"};

static void run32(int n, uint32_t a, uint32_t b, uint32_t c) {
    float x, y, z, r;
    uint64_t f;
    memcpy(&x, &a, 4);
    memcpy(&y, &b, 4);
    memcpy(&z, &c, 4);
    switch (n) {
    case 0: FMA32("fmadd", x, y, z, r, f); break;
    case 1: FMA32("fmsub", x, y, z, r, f); break;
    case 2: FMA32("fnmadd", x, y, z, r, f); break;
    default: FMA32("fnmsub", x, y, z, r, f); break;
    }
    uint32_t rr;
    memcpy(&rr, &r, 4);
    printf("%s.f32 %08x %08x %08x -> %08x fpsr=%02llx\n", insns[n], a, b, c, rr,
           (unsigned long long)(f & 0xff));
}

static void run64(int n, uint64_t a, uint64_t b, uint64_t c) {
    double x, y, z, r;
    uint64_t f;
    memcpy(&x, &a, 8);
    memcpy(&y, &b, 8);
    memcpy(&z, &c, 8);
    switch (n) {
    case 0: FMA64("fmadd", x, y, z, r, f); break;
    case 1: FMA64("fmsub", x, y, z, r, f); break;
    case 2: FMA64("fnmadd", x, y, z, r, f); break;
    default: FMA64("fnmsub", x, y, z, r, f); break;
    }
    uint64_t rr;
    memcpy(&rr, &r, 8);
    printf("%s.f64 %016llx %016llx %016llx -> %016llx fpsr=%02llx\n", insns[n],
           (unsigned long long)a, (unsigned long long)b, (unsigned long long)c,
           (unsigned long long)rr, (unsigned long long)(f & 0xff));
}

/* inf * 0 is invalid with no NaN operand: the 16 triples over {+inf,-inf} x {+0,-0} x {1,+0,+inf,-inf}. */
static const int invalid[16][3] = {
    {8, 10, 12}, {8, 10, 10}, {8, 10, 8}, {8, 10, 9},
    {8, 11, 12}, {8, 11, 10}, {8, 11, 8}, {8, 11, 9},
    {9, 10, 12}, {9, 10, 10}, {9, 10, 8}, {9, 10, 9},
    {9, 11, 12}, {9, 11, 10}, {9, 11, 8}, {9, 11, 9},
};

int main(void) {
    static const uint64_t fpcrs[2] = {0, 1ULL << 25}; /* default NaN off, then on */

    for (int mode = 0; mode < 2; mode++) {
        set_fpcr(fpcrs[mode]);
        printf("FPCR.DN=%d\n", mode);
        for (int i = 0; i < NVAL; i++) {
            for (int j = 0; j < NVAL; j++) {
                for (int k = 0; k < NVAL; k++) {
                    if (i >= NNAN && j >= NNAN && k >= NNAN)
                        continue; /* no NaN operand: the invalid block below covers inf*0 */
                    for (int n = 0; n < 4; n++) {
                        run32(n, v32[i], v32[j], v32[k]);
                        run64(n, v64[i], v64[j], v64[k]);
                    }
                }
            }
        }
        for (int t = 0; t < 16; t++) {
            for (int n = 0; n < 4; n++) {
                run32(n, v32[invalid[t][0]], v32[invalid[t][1]], v32[invalid[t][2]]);
                run64(n, v64[invalid[t][0]], v64[invalid[t][1]], v64[invalid[t][2]]);
            }
        }
    }
    set_fpcr(0);
    puts("done");
    return 0;
}
#endif
