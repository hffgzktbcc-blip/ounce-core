/* sve-kat: known-answer test for the SVE permute, conversion and contiguous load/store instructions at a 128-bit vector length.
 *
 * Covers vector and predicate ZIP1/ZIP2/UZP1/UZP2/TRN1/TRN2 (.b .h .s .d), EXT with all 256 imm8 values,
 * one-register TBL with crafted indices (in range, count-1, count, count+1, all ones, high bits set) and
 * vector and predicate REV, SUNPKLO/SUNPKHI/UUNPKLO/UUNPKHI and PUNPKLO/PUNPKHI, and the predicated conversions SCVTF, UCVTF, FCVTZS, FCVTZU and FCVT in every
 * element-size pair (see the conversions section: FPCR RMode/FZ/FZ16/AHP/DN swept, FPSR flags digested).
 * It also covers the six SVE2 bitwise ternary instructions (EOR3, BCAX, BSL, BSL1N, BSL2N, NBSL) and the
 * SVE2 absolute-difference-and-accumulate pair SABA and UABA and the eight predicated halving add/subtract
 * instructions (SHADD, UHADD, SHSUB, UHSUB, SRHADD, URHADD, SHSUBR, UHSUBR) and the eight predicated saturating
 * add/subtract instructions (SQADD, UQADD, SQSUB, UQSUB, SUQADD, USQADD, SQSUBR, UQSUBR) and the predicated saturating absolute value / negate pair (SQABS, SQNEG) and the unpredicated saturating doubling multiply high pair (SQDMULH, SQRDMULH) in all four element sizes.
 * It also covers the predicated SVE2 saturating/rounding register shifts (SRSHL to UQRSHLR) and the shifts by
 * a fixed amount (SQSHL, UQSHL, SQSHLU, SRSHR, URSHR) at the smallest, a small, a middle and the largest amount.
 * It also covers the predicated SVE2 pairwise instructions (ADDP, SMAXP, UMAXP, SMINP, UMINP).
 * It also covers the unpredicated SVE2 widening adds (SADDLB, SADDLT, UADDLB, UADDLT) and subtracts (SSUBLB, SSUBLT, USUBLB, USUBLT) and the add and subtract wide group (SADDWB, SADDWT, UADDWB, UADDWT, SSUBWB, SSUBWT, USUBWB, USUBWT) and multiplies (SMULLB, SMULLT, UMULLB, UMULLT) and absolute differences (SABDLB, SABDLT, UABDLB, UABDLT) and absolute-difference accumulates (SABALB, SABALT, UABALB, UABALT) and multiply-accumulates and multiply-subtracts (SMLALB, SMLALT, UMLALB, UMLALT, SMLSLB, SMLSLT, UMLSLB, UMLSLT) and saturating doubling multiplies (SQDMULLB, SQDMULLT) and saturating doubling multiply-accumulates and multiply-subtracts (SQDMLALB, SQDMLALT, SQDMLSLB, SQDMLSLT) at the three wide sizes.
 * It also covers the SVE2 saturating extract narrow instructions (SQXTNB, SQXTNT, UQXTNB, UQXTNT, SQXTUNB, SQXTUNT; sizes
 * named by the wide source lane) and the SVE2 shift right narrow instructions (SHRNB to UQRSHRNT, SQSHRUNB to
 * SQRSHRUNT; amount 1, a middle one and the largest), and the SVE2 add/subtract narrow high part instructions
 * (ADDHNB, ADDHNT, RADDHNB, RADDHNT, SUBHNB, SUBHNT, RSUBHNB, RSUBHNT), and the SVE2 shift left long instructions
 * (SSHLLB, SSHLLT, USHLLB, USHLLT; amount 0, a middle one and the largest; sizes named by the wide lane), and the
 * SVE2 shift right and accumulate (SSRA, USRA, SRSRA, URSRA) and shift and insert (SRI, SLI) instructions, and the
 * SVE2 polynomial multiply long instructions (PMULLB, PMULLT; the H-from-B and D-from-S sizes that exist).
 * It also covers every contiguous LD1/LD1S and ST1 size pair, [Xn, Xm] and [Xn, #-1|#1, MUL VL].
 * It also covers the predicated integer compares (CMPEQ/NE/GE/GT/HS/HI with a vector, those and LT/LE/LO/LS
 * with an immediate) and WHILELT/LE/LO/LS (W and X operands), digesting the result predicate and NZCV.
 * The same for SVE2 WHILEWR and WHILERW, with pointers under one element apart among the inputs.
 * It also covers the immediate-operand forms: integer ADD to UQSUB, SMAX to UMIN and MUL, AND/ORR/EOR/DUPM, the
 * unpredicated shifts and ASRD, FMOV (FDUP, FCPY), the predicated FP arithmetic with a constant and the FP
 * compares with #0.0 (FPCR RMode/FZ/FZ16/AHP/DN swept, FPSR flags digested).
 * It also covers the counts by element: INC/DEC and SQINC to UQDEC on vectors (H, W, D), and SQINC to UQDEC on X and
 * W registers (B, H, W, D), with values next to the saturation limits.
 * It also covers the predicated unary instructions (extends, CLS, CLZ, CNT, CNOT, NOT, REVB/H/W, RBIT).
 * It also covers the predicated shifts by vector (ASR, LSR, LSL, their reversed and 64-bit-amount forms).
 * It also covers predicated SDIV, UDIV, their reversed forms, SUBR, SABD, UABD, SMULH and UMULH.
 * It also covers the load-and-broadcast instructions LD1R* and LD1RQ*.
 * It also covers the multi-register loads and stores LD2 to LD4 and ST2 to ST4.
 * It also covers the unpredicated MUL, SMULH, UMULH and saturating add/subtract, and two-register TBL and TBX.
 * It also covers CPY from a general or SIMD&FP register, and predicate SEL.
 * It also covers the SVE2 HISTSEG, HISTCNT, MATCH and NMATCH.
 * It also covers LASTA, LASTB, CLASTA and CLASTB.
 * It also covers the gather loads and scatter stores that are not first-faulting.
 * It also covers the non-temporal LDNT1 and STNT1 (contiguous and SVE2 vector-plus-scalar) and the PRF prefetches.
 * It also covers ORV, EORV and ANDV.
 * Every instruction is an inline-asm block; the compiler never generates SVE.
 *
 * Data moves with NEON LDR/STR Q (at VL=128 Zn is Qn) and with LDR/STR predicate (2 bytes at VL=128), so
 * the only SVE instructions executed are the ones under test, plus RDVL for the first line. The inputs come
 * from a fixed-seed xorshift64 generator: no libc rand, no time, no getauxval, no addresses in the output.
 *
 * Output: "VL=<bytes>" first (if it is not 16 the program prints only that line and exits 0, so a host with
 * another vector length shows up as a diff). Then, per (instruction, size), a FNV-1a 64-bit digest over all
 * result bytes (vectors: 16 bytes, predicates: 2 bytes), and the full hex of the inputs and the result for
 * the first iterations, so that a mismatch can be diagnosed from the diff. A conversion also prints, per
 * FPCR combination, the digest of its results and cumulative FPSR flags. Byte strings are printed in
 * memory order (byte 0 first). The last line is "done".
 *
 * Provenance: original work written for ounce-core (MIT), no third-party source.
 * Reference: the same source built natively and run on a Neoverse N2 (the ubuntu-24.04-arm runner, whose SVE
 * vector length is 128 bits), compared on stdout and exit status (scripts/verify_linux_elf.py).
 */

#include <inttypes.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>

#define SVE_DIR ".arch_extension sve\n\t"

static uint64_t rng_state = 0x9E3779B97F4A7C15ULL;

static uint64_t rng(void) {
    uint64_t x = rng_state;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    rng_state = x;
    return x;
}

static uint64_t total_cases;

typedef struct {
    uint64_t h;
} digest_t;

static void fnv_init(digest_t *d) { d->h = 0xcbf29ce484222325ULL; }

static void fnv_bytes(digest_t *d, const uint8_t *p, size_t n) {
    for (size_t i = 0; i < n; i++) {
        d->h ^= p[i];
        d->h *= 0x100000001b3ULL;
    }
}

static void print_hex(const char *label, const uint8_t *p, size_t n) {
    printf(" %s=", label);
    for (size_t i = 0; i < n; i++) printf("%02x", p[i]);
}

/* ---- instruction wrappers ------------------------------------------------------------------------- */

#define VBIN(NAME, MN, SZ)                                                                             \
    static void NAME(uint8_t *d, const uint8_t *n, const uint8_t *m) {                                 \
        __asm__ volatile(SVE_DIR "ldr q0, [%1]\n\t"                                                    \
                                 "ldr q1, [%2]\n\t" MN " z2." SZ ", z0." SZ ", z1." SZ "\n\t"          \
                                 "str q2, [%0]"                                                        \
                         :                                                                             \
                         : "r"(d), "r"(n), "r"(m)                                                      \
                         : "v0", "v1", "v2", "memory");                                                \
    }

#define PBIN(NAME, MN, SZ)                                                                             \
    static void NAME(uint8_t *d, const uint8_t *n, const uint8_t *m) {                                 \
        __asm__ volatile(SVE_DIR "ldr p0, [%1]\n\t"                                                    \
                                 "ldr p1, [%2]\n\t" MN " p2." SZ ", p0." SZ ", p1." SZ "\n\t"          \
                                 "str p2, [%0]"                                                        \
                         :                                                                             \
                         : "r"(d), "r"(n), "r"(m)                                                      \
                         : "p0", "p1", "p2", "memory");                                                \
    }

#define TBL1(NAME, SZ)                                                                                 \
    static void NAME(uint8_t *d, const uint8_t *n, const uint8_t *m) {                                 \
        __asm__ volatile(SVE_DIR "ldr q0, [%1]\n\t"                                                    \
                                 "ldr q1, [%2]\n\t"                                                    \
                                 "tbl z2." SZ ", {z0." SZ "}, z1." SZ "\n\t"                           \
                                 "str q2, [%0]"                                                        \
                         :                                                                             \
                         : "r"(d), "r"(n), "r"(m)                                                      \
                         : "v0", "v1", "v2", "memory");                                                \
    }

#define VREV(NAME, SZ)                                                                                 \
    static void NAME(uint8_t *d, const uint8_t *n) {                                                   \
        __asm__ volatile(SVE_DIR "ldr q0, [%1]\n\t"                                                    \
                                 "rev z2." SZ ", z0." SZ "\n\t"                                        \
                                 "str q2, [%0]"                                                        \
                         :                                                                             \
                         : "r"(d), "r"(n)                                                              \
                         : "v0", "v2", "memory");                                                      \
    }

#define PREV(NAME, SZ)                                                                                 \
    static void NAME(uint8_t *d, const uint8_t *n) {                                                   \
        __asm__ volatile(SVE_DIR "ldr p0, [%1]\n\t"                                                    \
                                 "rev p2." SZ ", p0." SZ "\n\t"                                        \
                                 "str p2, [%0]"                                                        \
                         :                                                                             \
                         : "r"(d), "r"(n)                                                              \
                         : "p0", "p2", "memory");                                                      \
    }

#define PERM_FUNCS(OP)                                                                                 \
    VBIN(vb_##OP, #OP, "b") VBIN(vh_##OP, #OP, "h") VBIN(vs_##OP, #OP, "s") VBIN(vd_##OP, #OP, "d")    \
    PBIN(pb_##OP, #OP, "b") PBIN(ph_##OP, #OP, "h") PBIN(ps_##OP, #OP, "s") PBIN(pd_##OP, #OP, "d")

PERM_FUNCS(zip1)
PERM_FUNCS(zip2)
PERM_FUNCS(uzp1)
PERM_FUNCS(uzp2)
PERM_FUNCS(trn1)
PERM_FUNCS(trn2)

TBL1(tbl_b, "b")
TBL1(tbl_h, "h")
TBL1(tbl_s, "s")
TBL1(tbl_d, "d")

VREV(vrev_b, "b")
VREV(vrev_h, "h")
VREV(vrev_s, "s")
VREV(vrev_d, "d")
PREV(prev_b, "b")
PREV(prev_h, "h")
PREV(prev_s, "s")
PREV(prev_d, "d")

/* SVE2 bitwise ternary: Zdn = f(Zdn, Zm, Zk). Needs FEAT_SVE2 (the Neoverse N2 has it). */
#define SVE2_DIR ".arch_extension sve2\n\t"
typedef void (*tern_fn)(uint8_t *, const uint8_t *, const uint8_t *, const uint8_t *);
#define TERN(NAME, MN)                                                                                 \
    static void NAME(uint8_t *d, const uint8_t *n, const uint8_t *m, const uint8_t *k) {               \
        __asm__ volatile(SVE2_DIR "ldr q0, [%1]\n\t"                                                   \
                                  "ldr q1, [%2]\n\t"                                                   \
                                  "ldr q2, [%3]\n\t" MN " z0.d, z0.d, z1.d, z2.d\n\t"                  \
                                  "str q0, [%0]"                                                       \
                         :                                                                             \
                         : "r"(d), "r"(n), "r"(m), "r"(k)                                              \
                         : "v0", "v1", "v2", "memory");                                                \
    }
TERN(tern_eor3, "eor3")
TERN(tern_bcax, "bcax")
TERN(tern_bsl, "bsl")
TERN(tern_bsl1n, "bsl1n")
TERN(tern_bsl2n, "bsl2n")
TERN(tern_nbsl, "nbsl")

/* SVE2 SABA / UABA: Zda += |Zn - Zm| per lane. Same harness shape as the ternary ops: Zda comes from the
 * first input array, Zn from the second and Zm from the third (the fourth array is unused). */
#define ABA(NAME, MN, T)                                                                               \
    static void NAME(uint8_t *d, const uint8_t *n, const uint8_t *m, const uint8_t *k) {               \
        (void)k;                                                                                       \
        __asm__ volatile(SVE2_DIR "ldr q0, [%1]\n\t"                                                   \
                                  "ldr q1, [%2]\n\t"                                                   \
                                  "ldr q2, [%3]\n\t" MN " z0." T ", z1." T ", z2." T "\n\t"            \
                                  "str q0, [%0]"                                                       \
                         :                                                                             \
                         : "r"(d), "r"(n), "r"(m), "r"(k)                                              \
                         : "v0", "v1", "v2", "memory");                                                \
    }
ABA(aba_saba_b, "saba", "b")
ABA(aba_saba_h, "saba", "h")
ABA(aba_saba_s, "saba", "s")
ABA(aba_saba_d, "saba", "d")
ABA(aba_uaba_b, "uaba", "b")
ABA(aba_uaba_h, "uaba", "h")
ABA(aba_uaba_s, "uaba", "s")
ABA(aba_uaba_d, "uaba", "d")

/* SVE2 predicated halving add/subtract: Zdn = (Zdn op Zm) >> 1 on active lanes. Zdn comes from the first input
 * array, Zm from the second and the 16-bit predicate (random, so lanes switch on and off) from the third. */
#define HALVE(NAME, MN, T)                                                                             \
    static void NAME(uint8_t *d, const uint8_t *n, const uint8_t *m, const uint8_t *k) {               \
        __asm__ volatile(SVE2_DIR "ldr q0, [%1]\n\t"                                                   \
                                  "ldr q1, [%2]\n\t"                                                   \
                                  "ldr p0, [%3]\n\t" MN " z0." T ", p0/m, z0." T ", z1." T "\n\t"      \
                                  "str q0, [%0]"                                                       \
                         :                                                                             \
                         : "r"(d), "r"(n), "r"(m), "r"(k)                                              \
                         : "v0", "v1", "p0", "memory");                                                \
    }
#define HALVE_ALL(OP)                                                                                  \
    HALVE(hv_##OP##_b, #OP, "b") HALVE(hv_##OP##_h, #OP, "h") HALVE(hv_##OP##_s, #OP, "s")             \
    HALVE(hv_##OP##_d, #OP, "d")
HALVE_ALL(shadd)
HALVE_ALL(uhadd)
HALVE_ALL(shsub)
HALVE_ALL(uhsub)
HALVE_ALL(srhadd)
HALVE_ALL(urhadd)
HALVE_ALL(shsubr)
HALVE_ALL(uhsubr)

/* SVE2 predicated pairwise: same shape. Even lanes come from pairs of Zdn, odd lanes from pairs of Zm. */
HALVE_ALL(addp)
HALVE_ALL(smaxp)
HALVE_ALL(umaxp)
HALVE_ALL(sminp)
HALVE_ALL(uminp)

/* SVE2 predicated saturating add/subtract: same shape as the halving block (Zdn, Zm, random predicate). */
HALVE_ALL(sqadd)
HALVE_ALL(uqadd)
HALVE_ALL(sqsub)
HALVE_ALL(uqsub)
HALVE_ALL(suqadd)
HALVE_ALL(usqadd)
HALVE_ALL(sqsubr)
HALVE_ALL(uqsubr)

/* SVE2 predicated saturating/rounding shift by a register: same shape as the halving block (Zdn, Zm, predicate). */
HALVE_ALL(srshl)
HALVE_ALL(urshl)
HALVE_ALL(srshlr)
HALVE_ALL(urshlr)
HALVE_ALL(sqshl)
HALVE_ALL(uqshl)
HALVE_ALL(sqrshl)
HALVE_ALL(uqrshl)
HALVE_ALL(sqshlr)
HALVE_ALL(uqshlr)
HALVE_ALL(sqrshlr)
HALVE_ALL(uqrshlr)

/* SVE2 predicated saturating/rounding shift by a fixed amount: Zdn from the first input array, the predicate from
 * the third. The amount is part of the instruction word, so each (op, size, amount) is its own function. */
#define IMM_LEFT(X, OP)                                                                                \
    X(OP, b, 0) X(OP, b, 1) X(OP, b, 3) X(OP, b, 7) X(OP, h, 0) X(OP, h, 1) X(OP, h, 8) X(OP, h, 15)    \
    X(OP, s, 0) X(OP, s, 1) X(OP, s, 16) X(OP, s, 31) X(OP, d, 0) X(OP, d, 1) X(OP, d, 32) X(OP, d, 63)
#define IMM_RIGHT(X, OP)                                                                               \
    X(OP, b, 1) X(OP, b, 3) X(OP, b, 8) X(OP, h, 1) X(OP, h, 8) X(OP, h, 16)                            \
    X(OP, s, 1) X(OP, s, 16) X(OP, s, 32) X(OP, d, 1) X(OP, d, 32) X(OP, d, 64)
#define IMM_ALL(X) IMM_LEFT(X, sqshl) IMM_LEFT(X, uqshl) IMM_LEFT(X, sqshlu) IMM_RIGHT(X, srshr) IMM_RIGHT(X, urshr)
#define IMM_DEF(OP, T, I)                                                                              \
    static void imm_##OP##_##T##_##I(uint8_t *d, const uint8_t *n, const uint8_t *m, const uint8_t *k) { \
        (void)m;                                                                                       \
        __asm__ volatile(SVE2_DIR "ldr q0, [%1]\n\t"                                                   \
                                  "ldr p0, [%2]\n\t" #OP " z0." #T ", p0/m, z0." #T ", #" #I "\n\t"     \
                                  "str q0, [%0]"                                                       \
                         :                                                                             \
                         : "r"(d), "r"(n), "r"(k)                                                      \
                         : "v0", "p0", "memory");                                                      \
    }
IMM_ALL(IMM_DEF)

/* SVE2 predicated saturating absolute value / negate: Zd (z0, merged) from n, Zn (z1) from m, random predicate. */
#define UNSAT(NAME, MN, T)                                                                             \
    static void NAME(uint8_t *d, const uint8_t *n, const uint8_t *m, const uint8_t *k) {               \
        __asm__ volatile(SVE2_DIR "ldr q0, [%1]\n\t"                                                   \
                                  "ldr q1, [%2]\n\t"                                                   \
                                  "ldr p0, [%3]\n\t" MN " z0." T ", p0/m, z1." T "\n\t"              \
                                  "str q0, [%0]"                                                       \
                         :                                                                             \
                         : "r"(d), "r"(n), "r"(m), "r"(k)                                              \
                         : "v0", "v1", "p0", "memory");                                                \
    }
#define UNSAT_ALL(OP)                                                                                  \
    UNSAT(un_##OP##_b, #OP, "b") UNSAT(un_##OP##_h, #OP, "h") UNSAT(un_##OP##_s, #OP, "s")             \
    UNSAT(un_##OP##_d, #OP, "d")
UNSAT_ALL(sqabs)
UNSAT_ALL(sqneg)

/* SVE2 unpredicated SQDMULH / SQRDMULH: Zd (z0) = Zn (z1) op Zm (z2); the first and fourth input arrays are unused. */
#define DMULH(NAME, MN, T)                                                                             \
    static void NAME(uint8_t *d, const uint8_t *n, const uint8_t *m, const uint8_t *k) {               \
        (void)k;                                                                                       \
        __asm__ volatile(SVE2_DIR "ldr q1, [%1]\n\t"                                                   \
                                  "ldr q2, [%2]\n\t" MN " z0." T ", z1." T ", z2." T "\n\t"            \
                                  "str q0, [%0]"                                                       \
                         :                                                                             \
                         : "r"(d), "r"(n), "r"(m), "r"(k)                                              \
                         : "v0", "v1", "v2", "memory");                                                \
    }
#define DMULH_ALL(OP)                                                                                  \
    DMULH(dm_##OP##_b, #OP, "b") DMULH(dm_##OP##_h, #OP, "h") DMULH(dm_##OP##_s, #OP, "s")             \
    DMULH(dm_##OP##_d, #OP, "d")
DMULH_ALL(sqdmulh)
DMULH_ALL(sqrdmulh)

/* SVE2 unpredicated widening add/subtract/multiply/absolute-difference: Zd (z0) = Zn (z1) op Zm (z2), wide size T from narrow size TN; the fourth input is unused. */
#define WADD(NAME, MN, T, TN)                                                                          \
    static void NAME(uint8_t *d, const uint8_t *n, const uint8_t *m, const uint8_t *k) {               \
        (void)k;                                                                                       \
        __asm__ volatile(SVE2_DIR "ldr q1, [%1]\n\t"                                                   \
                                  "ldr q2, [%2]\n\t" MN " z0." T ", z1." TN ", z2." TN "\n\t"          \
                                  "str q0, [%0]"                                                       \
                         :                                                                             \
                         : "r"(d), "r"(n), "r"(m), "r"(k)                                              \
                         : "v0", "v1", "v2", "memory");                                                \
    }
#define WADD_ALL(OP)                                                                                   \
    WADD(wa_##OP##_h, #OP, "h", "b") WADD(wa_##OP##_s, #OP, "s", "h") WADD(wa_##OP##_d, #OP, "d", "s")
WADD_ALL(saddlb)
WADD_ALL(saddlt)
WADD_ALL(uaddlb)
WADD_ALL(uaddlt)
WADD_ALL(ssublb)
WADD_ALL(ssublt)
WADD_ALL(usublb)
WADD_ALL(usublt)

/* SVE2 add/subtract wide: Zn is already at the wide size T, only Zm is narrow. */
#define ADDW(NAME, MN, T, TN)                                                                          \
    static void NAME(uint8_t *d, const uint8_t *n, const uint8_t *m, const uint8_t *k) {               \
        (void)k;                                                                                       \
        __asm__ volatile(SVE2_DIR "ldr q1, [%1]\n\t"                                                   \
                                  "ldr q2, [%2]\n\t" MN " z0." T ", z1." T ", z2." TN "\n\t"           \
                                  "str q0, [%0]"                                                       \
                         :                                                                             \
                         : "r"(d), "r"(n), "r"(m), "r"(k)                                              \
                         : "v0", "v1", "v2", "memory");                                                \
    }
#define ADDW_ALL(OP)                                                                                   \
    ADDW(aw_##OP##_h, #OP, "h", "b") ADDW(aw_##OP##_s, #OP, "s", "h") ADDW(aw_##OP##_d, #OP, "d", "s")
ADDW_ALL(saddwb)
ADDW_ALL(saddwt)
ADDW_ALL(uaddwb)
ADDW_ALL(uaddwt)
ADDW_ALL(ssubwb)
ADDW_ALL(ssubwt)
ADDW_ALL(usubwb)
ADDW_ALL(usubwt)
WADD_ALL(smullb)
WADD_ALL(smullt)
WADD_ALL(umullb)
WADD_ALL(umullt)
WADD_ALL(sabdlb)
WADD_ALL(sabdlt)
WADD_ALL(uabdlb)
WADD_ALL(uabdlt)
WADD_ALL(sqdmullb)
WADD_ALL(sqdmullt)

/* SVE2 polynomial multiply long: Zd (z0) = carryless product of Zn (z1) and Zm (z2), narrow lanes to wide. Only H
 * from B and D from S exist. */
#define WPMUL(NAME, MN, T, TN)                                                                         \
    static void NAME(uint8_t *d, const uint8_t *n, const uint8_t *m, const uint8_t *k) {               \
        (void)k;                                                                                       \
        __asm__ volatile(SVE2_DIR "ldr q1, [%1]\n\t"                                                   \
                                  "ldr q2, [%2]\n\t" MN " z0." T ", z1." TN ", z2." TN "\n\t"          \
                                  "str q0, [%0]"                                                       \
                         :                                                                             \
                         : "r"(d), "r"(n), "r"(m), "r"(k)                                              \
                         : "v0", "v1", "v2", "memory");                                                \
    }
#define WPMUL_ALL(OP) WPMUL(pm_##OP##_h, #OP, "h", "b") WPMUL(pm_##OP##_d, #OP, "d", "s")
WPMUL_ALL(pmullb)
WPMUL_ALL(pmullt)

/* SVE2 unpredicated widening absolute difference and accumulate: Zda (z0, from the first input) += |Zn (z1, second input) - Zm (z2, third input)| at wide size T from narrow size TN. */
#define WABA(NAME, MN, T, TN)                                                                          \
    static void NAME(uint8_t *d, const uint8_t *n, const uint8_t *m, const uint8_t *k) {               \
        __asm__ volatile(SVE2_DIR "ldr q0, [%1]\n\t"                                                   \
                                  "ldr q1, [%2]\n\t"                                                   \
                                  "ldr q2, [%3]\n\t" MN " z0." T ", z1." TN ", z2." TN "\n\t"          \
                                  "str q0, [%0]"                                                       \
                         :                                                                             \
                         : "r"(d), "r"(n), "r"(m), "r"(k)                                              \
                         : "v0", "v1", "v2", "memory");                                                \
    }
#define WABA_ALL(OP)                                                                                   \
    WABA(wb_##OP##_h, #OP, "h", "b") WABA(wb_##OP##_s, #OP, "s", "h") WABA(wb_##OP##_d, #OP, "d", "s")
WABA_ALL(sabalb)
WABA_ALL(sabalt)
WABA_ALL(uabalb)
WABA_ALL(uabalt)

/* SVE2 unpredicated widening multiply-accumulate/subtract: Zda (z0, from the first input) +/-= Zn (z1, second input) * Zm (z2, third input) at wide size T from narrow size TN. Same asm shape as the absolute-difference accumulate. */
WABA_ALL(smlalb)
WABA_ALL(smlalt)
WABA_ALL(umlalb)
WABA_ALL(umlalt)
WABA_ALL(smlslb)
WABA_ALL(smlslt)
WABA_ALL(umlslb)
WABA_ALL(umlslt)
WABA_ALL(sqdmlalb)
WABA_ALL(sqdmlalt)
WABA_ALL(sqdmlslb)
WABA_ALL(sqdmlslt)

/* SVE2 saturating extract narrow: Zd (z0, from the first input, which the top forms partly keep) = Zn (z1, second input) saturated from size TN to half width T. */
#define XTN(NAME, MN, T, TN)                                                                           \
    static void NAME(uint8_t *d, const uint8_t *n, const uint8_t *m, const uint8_t *k) {               \
        (void)k;                                                                                       \
        __asm__ volatile(SVE2_DIR "ldr q0, [%1]\n\t"                                                   \
                                  "ldr q1, [%2]\n\t" MN " z0." T ", z1." TN "\n\t"                     \
                                  "str q0, [%0]"                                                       \
                         :                                                                             \
                         : "r"(d), "r"(n), "r"(m)                                                      \
                         : "v0", "v1", "memory");                                                      \
    }
#define XTN_ALL(OP)                                                                                    \
    XTN(xt_##OP##_h, #OP, "b", "h") XTN(xt_##OP##_s, #OP, "h", "s") XTN(xt_##OP##_d, #OP, "s", "d")
XTN_ALL(sqxtnb)
XTN_ALL(sqxtnt)
XTN_ALL(uqxtnb)
XTN_ALL(uqxtnt)
XTN_ALL(sqxtunb)
XTN_ALL(sqxtunt)

/* SVE2 shift right narrow by immediate: as above, at amount 1, a middle amount and the largest (the narrow width). */
#define XSH_FN(OP, H, I, T, TN) XTN(xs_##OP##_##H##_##I, #OP, T, TN ", #" #I)
#define XSH_AMOUNTS(X, OP)                                                                             \
    X(OP, h, 1, "b", "h") X(OP, h, 3, "b", "h") X(OP, h, 8, "b", "h") X(OP, s, 1, "h", "s")            \
    X(OP, s, 8, "h", "s") X(OP, s, 16, "h", "s") X(OP, d, 1, "s", "d") X(OP, d, 16, "s", "d")          \
    X(OP, d, 32, "s", "d")
#define XSH_ALL(X)                                                                                     \
    XSH_AMOUNTS(X, shrnb) XSH_AMOUNTS(X, shrnt) XSH_AMOUNTS(X, rshrnb) XSH_AMOUNTS(X, rshrnt)         \
    XSH_AMOUNTS(X, sqshrnb) XSH_AMOUNTS(X, sqshrnt) XSH_AMOUNTS(X, sqrshrnb) XSH_AMOUNTS(X, sqrshrnt) \
    XSH_AMOUNTS(X, uqshrnb) XSH_AMOUNTS(X, uqshrnt) XSH_AMOUNTS(X, uqrshrnb) XSH_AMOUNTS(X, uqrshrnt) \
    XSH_AMOUNTS(X, sqshrunb) XSH_AMOUNTS(X, sqshrunt) XSH_AMOUNTS(X, sqrshrunb)                       \
    XSH_AMOUNTS(X, sqrshrunt)
XSH_ALL(XSH_FN)

/* SVE2 add/subtract narrow high part: Zd (z0, from the first input, which the top forms partly keep) = high half of
 * Zn (z1) +/- Zm (z2). Same asm shape as the absolute-difference accumulate, with the narrow size as destination. */
#define XHN_ALL(OP)                                                                                    \
    WABA(hn_##OP##_h, #OP, "b", "h") WABA(hn_##OP##_s, #OP, "h", "s") WABA(hn_##OP##_d, #OP, "s", "d")
XHN_ALL(addhnb)
XHN_ALL(addhnt)
XHN_ALL(raddhnb)
XHN_ALL(raddhnt)
XHN_ALL(subhnb)
XHN_ALL(subhnt)
XHN_ALL(rsubhnb)
XHN_ALL(rsubhnt)

/* SVE2 shift left long: the second input is the source; amount 0, a middle amount and the largest. */
#define XLL_AMOUNTS(X, OP)                                                                             \
    X(OP, h, 0, "h", "b") X(OP, h, 3, "h", "b") X(OP, h, 7, "h", "b") X(OP, s, 0, "s", "h")            \
    X(OP, s, 5, "s", "h") X(OP, s, 15, "s", "h") X(OP, d, 0, "d", "s") X(OP, d, 17, "d", "s")          \
    X(OP, d, 31, "d", "s")
#define XLL_ALL(X) XLL_AMOUNTS(X, sshllb) XLL_AMOUNTS(X, sshllt) XLL_AMOUNTS(X, ushllb) XLL_AMOUNTS(X, ushllt)
XLL_ALL(XSH_FN)

/* SVE2 shift right and accumulate, and shift and insert: z0 (from the first input) is kept in part, z1 is shifted.
 * Amounts 1, a middle one and the lane width (SLI, which shifts left: 0, a middle one and the width - 1). */
#define XAC_AMOUNTS(X, OP)                                                                             \
    X(OP, b, 1, "b", "b") X(OP, b, 3, "b", "b") X(OP, b, 8, "b", "b") X(OP, h, 1, "h", "h")            \
    X(OP, h, 7, "h", "h") X(OP, h, 16, "h", "h") X(OP, s, 1, "s", "s") X(OP, s, 13, "s", "s")          \
    X(OP, s, 32, "s", "s") X(OP, d, 1, "d", "d") X(OP, d, 29, "d", "d") X(OP, d, 64, "d", "d")
#define XLI_AMOUNTS(X, OP)                                                                             \
    X(OP, b, 0, "b", "b") X(OP, b, 3, "b", "b") X(OP, b, 7, "b", "b") X(OP, h, 0, "h", "h")            \
    X(OP, h, 7, "h", "h") X(OP, h, 15, "h", "h") X(OP, s, 0, "s", "s") X(OP, s, 13, "s", "s")          \
    X(OP, s, 31, "s", "s") X(OP, d, 0, "d", "d") X(OP, d, 29, "d", "d") X(OP, d, 63, "d", "d")
#define XAC_ALL(X)                                                                                     \
    XAC_AMOUNTS(X, ssra) XAC_AMOUNTS(X, usra) XAC_AMOUNTS(X, srsra) XAC_AMOUNTS(X, ursra)             \
    XAC_AMOUNTS(X, sri) XLI_AMOUNTS(X, sli)
XAC_ALL(XSH_FN)

/* EXT takes its position as an immediate, so every value gets its own asm statement. */
#define EXT_IMMS(X) \
    X(0) X(1) X(2) X(3) X(4) X(5) X(6) X(7) X(8) X(9) X(10) X(11) X(12) X(13) X(14) X(15) \
    X(16) X(17) X(18) X(19) X(20) X(21) X(22) X(23) X(24) X(25) X(26) X(27) X(28) X(29) X(30) X(31) \
    X(32) X(33) X(34) X(35) X(36) X(37) X(38) X(39) X(40) X(41) X(42) X(43) X(44) X(45) X(46) X(47) \
    X(48) X(49) X(50) X(51) X(52) X(53) X(54) X(55) X(56) X(57) X(58) X(59) X(60) X(61) X(62) X(63) \
    X(64) X(65) X(66) X(67) X(68) X(69) X(70) X(71) X(72) X(73) X(74) X(75) X(76) X(77) X(78) X(79) \
    X(80) X(81) X(82) X(83) X(84) X(85) X(86) X(87) X(88) X(89) X(90) X(91) X(92) X(93) X(94) X(95) \
    X(96) X(97) X(98) X(99) X(100) X(101) X(102) X(103) X(104) X(105) X(106) X(107) X(108) X(109) X(110) X(111) \
    X(112) X(113) X(114) X(115) X(116) X(117) X(118) X(119) X(120) X(121) X(122) X(123) X(124) X(125) X(126) X(127) \
    X(128) X(129) X(130) X(131) X(132) X(133) X(134) X(135) X(136) X(137) X(138) X(139) X(140) X(141) X(142) X(143) \
    X(144) X(145) X(146) X(147) X(148) X(149) X(150) X(151) X(152) X(153) X(154) X(155) X(156) X(157) X(158) X(159) \
    X(160) X(161) X(162) X(163) X(164) X(165) X(166) X(167) X(168) X(169) X(170) X(171) X(172) X(173) X(174) X(175) \
    X(176) X(177) X(178) X(179) X(180) X(181) X(182) X(183) X(184) X(185) X(186) X(187) X(188) X(189) X(190) X(191) \
    X(192) X(193) X(194) X(195) X(196) X(197) X(198) X(199) X(200) X(201) X(202) X(203) X(204) X(205) X(206) X(207) \
    X(208) X(209) X(210) X(211) X(212) X(213) X(214) X(215) X(216) X(217) X(218) X(219) X(220) X(221) X(222) X(223) \
    X(224) X(225) X(226) X(227) X(228) X(229) X(230) X(231) X(232) X(233) X(234) X(235) X(236) X(237) X(238) X(239) \
    X(240) X(241) X(242) X(243) X(244) X(245) X(246) X(247) X(248) X(249) X(250) X(251) X(252) X(253) X(254) X(255)

#define EXT_CASE(N)                                                                                    \
    case N:                                                                                            \
        __asm__ volatile(SVE_DIR "ldr q0, [%1]\n\t"                                                    \
                                 "ldr q1, [%2]\n\t"                                                    \
                                 "ext z0.b, z0.b, z1.b, #" #N "\n\t"                                   \
                                 "str q0, [%0]"                                                        \
                         :                                                                             \
                         : "r"(d), "r"(n), "r"(m)                                                      \
                         : "v0", "v1", "memory");                                                      \
        break;

static void ext_imm(unsigned imm, uint8_t *d, const uint8_t *n, const uint8_t *m) {
    switch (imm) {
        EXT_IMMS(EXT_CASE)
    default:
        break;
    }
}

/* ---- inputs ----------------------------------------------------------------------------------------- */

static void put64(uint8_t *p, uint64_t v) {
    for (int i = 0; i < 8; i++) p[i] = (uint8_t)(v >> (8 * i));
}

/* A 128-bit value: random, or one of a few edge patterns. */
static void gen_vec(uint8_t *out) {
    uint64_t lo, hi;
    switch (rng() % 12) {
    case 0: lo = hi = 0; break;
    case 1: lo = hi = ~0ULL; break;
    case 2: lo = hi = 0x8080808080808080ULL; break;
    case 3: lo = hi = 0xAAAAAAAAAAAAAAAAULL; break;
    case 4: lo = hi = 0x5555555555555555ULL; break;
    case 5: lo = hi = 0xFF00FF00FF00FF00ULL; break;
    case 6: lo = hi = 0x00000000FFFFFFFFULL; break;
    case 7: lo = rng() & rng() & rng(); hi = rng() & rng() & rng(); break;
    default: lo = rng(); hi = rng(); break;
    }
    put64(out, lo);
    put64(out + 8, hi);
}

static void gen_seq_vec(uint8_t *out, uint8_t first) {
    for (int i = 0; i < 16; i++) out[i] = (uint8_t)(first + i);
}

static const uint16_t pred_edges[] = {0x0000, 0xFFFF, 0xAAAA, 0x5555, 0x00FF, 0xFF00,
                                      0x0F0F, 0xF0F0, 0x0001, 0x8000, 0x3333, 0xCCCC};
#define N_EDGES (sizeof pred_edges / sizeof pred_edges[0])

static void put16(uint8_t *p, uint16_t v) {
    p[0] = (uint8_t)v;
    p[1] = (uint8_t)(v >> 8);
}

/* A 16-bit predicate. Random values have arbitrary bits set, including bits that are not the lowest
 * bit of their element (non-canonical for .h/.s/.d). */
static void gen_pred(uint8_t *out) {
    uint16_t v;
    if (rng() % 4 == 0)
        v = pred_edges[rng() % N_EDGES];
    else
        v = (uint16_t)rng();
    put16(out, v);
}

/* ---- drivers ---------------------------------------------------------------------------------------- */

#define ITERS 3000
#define DETAIL 4

typedef void (*bin_fn)(uint8_t *, const uint8_t *, const uint8_t *);
typedef void (*un_fn)(uint8_t *, const uint8_t *);

static void summary(const char *name, const char *sz, unsigned n, const digest_t *d) {
    printf("%s.%s n=%u fnv=%016" PRIx64 "\n", name, sz, n, d->h);
    total_cases += n;
}

static void run_vbin(const char *name, const char *sz, bin_fn fn) {
    digest_t dg;
    fnv_init(&dg);
    for (unsigned i = 0; i < ITERS; i++) {
        uint8_t n[16] __attribute__((aligned(16))), m[16] __attribute__((aligned(16))), d[16] __attribute__((aligned(16)));
        if (i == 0) {
            gen_seq_vec(n, 0x00);
            gen_seq_vec(m, 0x10);
        } else {
            gen_vec(n);
            gen_vec(m);
        }
        memset(d, 0xA5, sizeof d);
        fn(d, n, m);
        fnv_bytes(&dg, d, 16);
        if (i < DETAIL) {
            printf("  %s.%s i=%u", name, sz, i);
            print_hex("n", n, 16);
            print_hex("m", m, 16);
            print_hex("d", d, 16);
            printf("\n");
        }
    }
    summary(name, sz, ITERS, &dg);
}

static void run_tern(const char *name, const char *sz, tern_fn fn) {
    digest_t dg;
    fnv_init(&dg);
    for (unsigned i = 0; i < ITERS; i++) {
        uint8_t n[16] __attribute__((aligned(16))), m[16] __attribute__((aligned(16))),
            k[16] __attribute__((aligned(16))), d[16] __attribute__((aligned(16)));
        if (i < 8) { /* all 8 combinations of all-zero / all-one for Zdn, Zm, Zk */
            memset(n, (i & 1) ? 0xFF : 0x00, sizeof n);
            memset(m, (i & 2) ? 0xFF : 0x00, sizeof m);
            memset(k, (i & 4) ? 0xFF : 0x00, sizeof k);
        } else {
            gen_vec(n);
            gen_vec(m);
            gen_vec(k);
        }
        memset(d, 0xA5, sizeof d);
        fn(d, n, m, k);
        fnv_bytes(&dg, d, 16);
        if (i < DETAIL + 8) {
            printf("  %s.%s i=%u", name, sz, i);
            print_hex("n", n, 16);
            print_hex("m", m, 16);
            print_hex("k", k, 16);
            print_hex("d", d, 16);
            printf("\n");
        }
    }
    summary(name, sz, ITERS, &dg);
}

/* Shift-amount lanes of `bytes` bytes: mostly within two bits of the lane width (the interesting range), sometimes
 * the lane's extremes, sometimes fully random (the whole signed lane is the shift, not just its low byte). */
static void gen_shift_vec(uint8_t *out, unsigned bytes) {
    unsigned bits = bytes * 8;
    for (unsigned at = 0; at < 16; at += bytes) {
        unsigned pick = (unsigned)(rng() % 10);
        uint64_t v;
        if (pick < 7)
            v = (uint64_t)((int64_t)(rng() % (2 * bits + 5)) - (int64_t)(bits + 2));
        else if (pick == 7)
            v = (1ULL << (bits - 1)) - (rng() % 2); /* lane minimum or maximum */
        else if (pick == 8)
            v = (uint64_t)(rng() % 2 ? 256 : -255); /* low byte alone would give 0 or 1 */
        else
            v = rng();
        for (unsigned b = 0; b < bytes; b++) out[at + b] = (uint8_t)(v >> (8 * b));
    }
}

/* `swap` is for the reversed forms, where Zdn holds the shift amounts and Zm the value. */
static void run_shift(const char *name, const char *sz, tern_fn fn, unsigned bytes, int swap) {
    digest_t dg;
    fnv_init(&dg);
    for (unsigned i = 0; i < ITERS; i++) {
        uint8_t v[16] __attribute__((aligned(16))), a[16] __attribute__((aligned(16))),
            k[16] __attribute__((aligned(16))), d[16] __attribute__((aligned(16)));
        gen_vec(v);
        gen_shift_vec(a, bytes);
        gen_vec(k);
        if (i < 4) memset(k, 0xFF, sizeof k); /* every lane active */
        memset(d, 0xA5, sizeof d);
        const uint8_t *n = swap ? a : v, *m = swap ? v : a;
        fn(d, n, m, k);
        fnv_bytes(&dg, d, 16);
        if (i < DETAIL) {
            printf("  %s.%s i=%u", name, sz, i);
            print_hex("n", n, 16);
            print_hex("m", m, 16);
            print_hex("k", k, 16);
            print_hex("d", d, 16);
            printf("\n");
        }
    }
    summary(name, sz, ITERS, &dg);
}

/* Source lanes of `bytes` bytes for the narrowing instructions: mostly within two of a saturation limit of the half
 * width lane (signed or unsigned), sometimes the wide lane's own extremes, sometimes fully random. */
static void gen_narrow_vec(uint8_t *out, unsigned bytes) {
    unsigned half = bytes * 4;
    for (unsigned at = 0; at < 16; at += bytes) {
        const uint64_t edges[] = {0, 1ULL << (half - 1), 0 - (1ULL << (half - 1)), 1ULL << half,
                                  1ULL << (bytes * 8 - 1)};
        unsigned pick = (unsigned)(rng() % 7);
        uint64_t v = pick < 5 ? edges[pick] + (rng() % 5) - 2 : rng();
        for (unsigned b = 0; b < bytes; b++) out[at + b] = (uint8_t)(v >> (8 * b));
    }
}

static void run_narrow(const char *name, const char *sz, tern_fn fn, unsigned bytes) {
    digest_t dg;
    fnv_init(&dg);
    for (unsigned i = 0; i < ITERS; i++) {
        uint8_t n[16] __attribute__((aligned(16))), k[16] __attribute__((aligned(16))),
            d[16] __attribute__((aligned(16))), old[16] __attribute__((aligned(16)));
        gen_narrow_vec(n, bytes);
        gen_vec(old);
        memcpy(d, old, sizeof d);
        memset(k, 0, sizeof k);
        fn(d, old, n, k);
        fnv_bytes(&dg, d, 16);
        if (i < DETAIL) {
            printf("  %s.%s i=%u", name, sz, i);
            print_hex("old", old, 16);
            print_hex("n", n, 16);
            print_hex("d", d, 16);
            printf("\n");
        }
    }
    summary(name, sz, ITERS, &dg);
}

/* As run_narrow for a shift by `shift`: lanes mostly land near a saturation limit or a rounding halfway point after
 * the shift. Fewer iterations, because there are 144 of these groups and the harness has an instruction budget. */
static void run_shrn(const char *name, const char *sz, tern_fn fn, unsigned bytes, unsigned shift) {
    digest_t dg;
    fnv_init(&dg);
    unsigned half = bytes * 4, iters = ITERS / 10;
    for (unsigned i = 0; i < iters; i++) {
        uint8_t n[16] __attribute__((aligned(16))), k[16] __attribute__((aligned(16))),
            d[16] __attribute__((aligned(16))), old[16] __attribute__((aligned(16)));
        for (unsigned at = 0; at < 16; at += bytes) {
            const uint64_t edges[] = {0, 1ULL << (half - 1), 0 - (1ULL << (half - 1)), 1ULL << half, 0 - 1ULL};
            unsigned pick = (unsigned)(rng() % 7);
            uint64_t v = pick < 5 ? (edges[pick] << shift) + (((rng() % 5) - 2) << (shift - 1)) + (rng() % 3) - 1
                                  : rng();
            for (unsigned b = 0; b < bytes; b++) n[at + b] = (uint8_t)(v >> (8 * b));
        }
        gen_vec(old);
        memcpy(d, old, sizeof d);
        memset(k, 0, sizeof k);
        fn(d, old, n, k);
        fnv_bytes(&dg, d, 16);
        if (i < 1) {
            printf("  %s.%s i=%u", name, sz, i);
            print_hex("old", old, 16);
            print_hex("n", n, 16);
            print_hex("d", d, 16);
            printf("\n");
        }
    }
    summary(name, sz, iters, &dg);
}

static void run_pbin(const char *name, const char *sz, bin_fn fn) {
    digest_t dg;
    fnv_init(&dg);
    unsigned n_iters = 4 + (unsigned)(N_EDGES * N_EDGES) + ITERS;
    for (unsigned i = 0; i < n_iters; i++) {
        uint8_t n[16] __attribute__((aligned(16))), m[16] __attribute__((aligned(16))), d[16] __attribute__((aligned(16)));
        memset(n, 0, sizeof n);
        memset(m, 0, sizeof m);
        memset(d, 0xA5, sizeof d);
        if (i >= 4 && i < 4 + N_EDGES * N_EDGES) {
            unsigned e = i - 4;
            put16(n, pred_edges[e / N_EDGES]);
            put16(m, pred_edges[e % N_EDGES]);
        } else {
            gen_pred(n);
            gen_pred(m);
        }
        fn(d, n, m);
        fnv_bytes(&dg, d, 2);
        if (i < DETAIL) {
            printf("  p%s.%s i=%u", name, sz, i);
            print_hex("n", n, 2);
            print_hex("m", m, 2);
            print_hex("d", d, 2);
            printf("\n");
        }
    }
    printf("p%s.%s n=%u fnv=%016" PRIx64 "\n", name, sz, n_iters, dg.h);
    total_cases += n_iters;
}

static void run_vrev(const char *sz, un_fn fn) {
    digest_t dg;
    fnv_init(&dg);
    for (unsigned i = 0; i < ITERS; i++) {
        uint8_t n[16] __attribute__((aligned(16))), d[16] __attribute__((aligned(16)));
        if (i == 0)
            gen_seq_vec(n, 0x00);
        else
            gen_vec(n);
        memset(d, 0xA5, sizeof d);
        fn(d, n);
        fnv_bytes(&dg, d, 16);
        if (i < DETAIL) {
            printf("  rev.%s i=%u", sz, i);
            print_hex("n", n, 16);
            print_hex("d", d, 16);
            printf("\n");
        }
    }
    summary("rev", sz, ITERS, &dg);
}

static void run_prev(const char *sz, un_fn fn) {
    digest_t dg;
    fnv_init(&dg);
    unsigned n_iters = 4 + (unsigned)N_EDGES + ITERS;
    for (unsigned i = 0; i < n_iters; i++) {
        uint8_t n[16] __attribute__((aligned(16))), d[16] __attribute__((aligned(16)));
        memset(n, 0, sizeof n);
        memset(d, 0xA5, sizeof d);
        if (i >= 4 && i < 4 + N_EDGES)
            put16(n, pred_edges[i - 4]);
        else
            gen_pred(n);
        fn(d, n);
        fnv_bytes(&dg, d, 2);
        if (i < DETAIL) {
            printf("  prev.%s i=%u", sz, i);
            print_hex("n", n, 2);
            print_hex("d", d, 2);
            printf("\n");
        }
    }
    printf("prev.%s n=%u fnv=%016" PRIx64 "\n", sz, n_iters, dg.h);
    total_cases += n_iters;
}

/* One TBL index lane of `bits` bits for a vector of `lanes` elements, by class. */
static uint64_t idx_lane(unsigned cls, unsigned lane, unsigned bits, unsigned lanes) {
    uint64_t all = bits == 64 ? ~0ULL : ((1ULL << bits) - 1);
    uint64_t in_range = rng() % lanes;
    switch (cls) {
    case 0: return in_range;
    case 1: return lanes - 1;
    case 2: return lanes;
    case 3: return lanes + 1;
    case 4: return all;
    case 5: return (1ULL << (bits - 1)) | in_range;
    case 6: return (1ULL << (bits / 2)) | in_range; /* .d: 1<<32, .b: 1<<4 */
    case 7: return rng() & all;
    default: return lane % lanes;
    }
}

static void put_lane(uint8_t *p, unsigned lane, unsigned bits, uint64_t v) {
    for (unsigned i = 0; i < bits / 8; i++) p[lane * (bits / 8) + i] = (uint8_t)(v >> (8 * i));
}

static void run_tbl(const char *sz, unsigned esz, bin_fn fn) {
    unsigned bits = 8u << esz, lanes = 128 / bits;
    digest_t dg;
    fnv_init(&dg);
    for (unsigned i = 0; i < ITERS; i++) {
        uint8_t n[16] __attribute__((aligned(16))), m[16] __attribute__((aligned(16))), d[16] __attribute__((aligned(16)));
        if (i < 8)
            gen_seq_vec(n, 0xA0);
        else
            gen_vec(n);
        memset(m, 0, sizeof m);
        for (unsigned e = 0; e < lanes; e++) {
            uint64_t v;
            switch (i) {
            case 0: v = e; break;                   /* identity */
            case 1: v = lanes - 1 - e; break;       /* reverse */
            case 2: v = lanes; break;               /* first out-of-range index */
            case 3: v = lanes + 1; break;
            case 4: v = idx_lane(4, e, bits, lanes); break; /* all ones */
            case 5: v = lanes - 1; break;
            case 6: v = idx_lane(6, e, bits, lanes); break; /* high bits plus in-range */
            case 7: v = idx_lane(5, e, bits, lanes); break; /* top bit plus in-range */
            default: v = idx_lane((unsigned)(rng() % 9), e, bits, lanes); break;
            }
            put_lane(m, e, bits, v);
        }
        memset(d, 0xA5, sizeof d);
        fn(d, n, m);
        fnv_bytes(&dg, d, 16);
        if (i < 8) {
            printf("  tbl.%s i=%u", sz, i);
            print_hex("table", n, 16);
            print_hex("idx", m, 16);
            print_hex("d", d, 16);
            printf("\n");
        }
    }
    summary("tbl", sz, ITERS, &dg);
}

#define EXT_ITERS 16

static void run_ext(void) {
    digest_t all;
    fnv_init(&all);
    for (unsigned imm = 0; imm < 256; imm++) {
        digest_t dg;
        fnv_init(&dg);
        for (unsigned i = 0; i < EXT_ITERS; i++) {
            uint8_t n[16] __attribute__((aligned(16))), m[16] __attribute__((aligned(16))), d[16] __attribute__((aligned(16)));
            if (i == 0) {
                gen_seq_vec(n, 0x00);
                gen_seq_vec(m, 0x10);
            } else {
                gen_vec(n);
                gen_vec(m);
            }
            memset(d, 0xA5, sizeof d);
            ext_imm(imm, d, n, m);
            fnv_bytes(&dg, d, 16);
            fnv_bytes(&all, d, 16);
            if (i < DETAIL) {
                printf("  ext.b imm=%u i=%u", imm, i);
                print_hex("n", n, 16);
                print_hex("m", m, 16);
                print_hex("d", d, 16);
                printf("\n");
            }
        }
        printf("ext.b imm=%u n=%u fnv=%016" PRIx64 "\n", imm, EXT_ITERS, dg.h);
        total_cases += EXT_ITERS;
    }
    printf("ext.b all n=%u fnv=%016" PRIx64 "\n", 256 * EXT_ITERS, all.h);
}

/* ---- conversions: SCVTF UCVTF FCVTZS FCVTZU FCVT ------------------------------------------------- */

/* One wrapper per instruction and size pair. FPCR is set from `fpcr` and FPSR cleared just before the
 * instruction; FPSR is read straight after it and FPCR restored. `d` is both the merge destination (in) and
 * the result (out). */
#define CVT(MN, D, S)                                                                                  \
    static void cvt_##MN##_##D##_##S(uint8_t *d, const uint8_t *n, const uint8_t *pg, uint64_t fpcr,   \
                                     uint64_t *fpsr) {                                                 \
        uint64_t old, st;                                                                              \
        __asm__ volatile(SVE_DIR "mrs %0, fpcr\n\t"                                                    \
                                 "msr fpcr, %2\n\t"                                                    \
                                 "msr fpsr, xzr\n\t"                                                   \
                                 "ldr q0, [%3]\n\t"                                                    \
                                 "ldr q1, [%4]\n\t"                                                    \
                                 "ldr p0, [%5]\n\t" #MN " z1." #D ", p0/m, z0." #S "\n\t"              \
                                 "mrs %1, fpsr\n\t"                                                    \
                                 "msr fpcr, %0\n\t"                                                    \
                                 "str q1, [%4]"                                                        \
                         : "=&r"(old), "=&r"(st)                                                       \
                         : "r"(fpcr), "r"(n), "r"(d), "r"(pg)                                          \
                         : "v0", "v1", "p0", "memory");                                                \
        *fpsr = st & 0x9F; /* IOC DZC OFC UFC IXC (bits 0-4) and IDC (bit 7) */                        \
    }

CVT(scvtf, h, h) CVT(scvtf, h, s) CVT(scvtf, h, d) CVT(scvtf, s, s) CVT(scvtf, d, s) CVT(scvtf, s, d)
CVT(scvtf, d, d)
CVT(ucvtf, h, h) CVT(ucvtf, h, s) CVT(ucvtf, h, d) CVT(ucvtf, s, s) CVT(ucvtf, d, s) CVT(ucvtf, s, d)
CVT(ucvtf, d, d)
CVT(fcvtzs, h, h) CVT(fcvtzs, s, h) CVT(fcvtzs, d, h) CVT(fcvtzs, s, s) CVT(fcvtzs, d, s)
CVT(fcvtzs, s, d) CVT(fcvtzs, d, d)
CVT(fcvtzu, h, h) CVT(fcvtzu, s, h) CVT(fcvtzu, d, h) CVT(fcvtzu, s, s) CVT(fcvtzu, d, s)
CVT(fcvtzu, s, d) CVT(fcvtzu, d, d)
CVT(fcvt, h, s) CVT(fcvt, s, h) CVT(fcvt, h, d) CVT(fcvt, d, h) CVT(fcvt, s, d) CVT(fcvt, d, s)

/* Crafted source lanes. Floating point: zeros, +-1, halves, largest finite and just above, infinities, quiet
 * and signalling NaNs, subnormals, power-of-two and rounding-tie boundaries of the integer and narrower
 * float formats. Integers: 0, +-1, the extremes, and the points where the next wider/narrower float rounds
 * or overflows. gen_lane also perturbs these by a few raw units. */
static const uint64_t ftab_h[] = {
    0x0000, 0x8000, 0x3c00, 0xbc00, 0x3800, 0x3e00, 0xbe00, 0x4100, 0xc100, 0x7bff, 0xfbff, 0x7c00, 0xfc00,
    0x7e00, 0xfe00, 0x7d00, 0xfd01, 0x7c01, 0x7fff, 0x0001, 0x8001, 0x03ff, 0x83ff, 0x0400, 0x8400, 0x7800,
    0xf800, 0x77ff, 0xf801, 0x5640, 0x6400, 0x6bff, 0x67ff, 0x3555, 0x3bff, 0x3c01, 0x5bff, 0x4248, 0x7a00,
};
static const uint64_t ftab_s[] = {
    0x00000000, 0x80000000, 0x3f800000, 0xbf800000, 0x3f000000, 0x3fc00000, 0xbfc00000, 0x40200000,
    0xc0200000, 0x7f7fffff, 0xff7fffff, 0x7f800000, 0xff800000, 0x7fc00000, 0xffc00000, 0x7fa00000,
    0xffa00001, 0x7f800001, 0x7fffffff, 0x00000001, 0x80000001, 0x007fffff, 0x807fffff, 0x00800000,
    0x80800000, 0x4f000000, 0xcf000000, 0x4effffff, 0xcf000001, 0x4f7fffff, 0x4f800000, 0x5f000000,
    0xdf000000, 0x5effffff, 0x5f7fffff, 0x5f800000, 0xdf800000, 0x477fe000, 0x477fefff, 0x477ff000,
    0x477ff001, 0x477fffff, 0x47800000, 0xc77fe000, 0xc77ff000, 0x38800000, 0x387fc000, 0x387fe000,
    0x387fe001, 0x33800000, 0x33000000, 0x33000001, 0x32ffffff, 0x3f7fffff, 0x4b000000, 0x4b7fffff,
    0x4b800000, 0x40490fdb, 0x0fffffff, 0x7bffffff, 0x477f0000, 0x46fffe00,
};
static const uint64_t ftab_d[] = {
    0x0000000000000000ULL, 0x8000000000000000ULL, 0x3ff0000000000000ULL, 0xbff0000000000000ULL,
    0x3fe0000000000000ULL, 0x3ff8000000000000ULL, 0xbff8000000000000ULL, 0x4004000000000000ULL,
    0x7fefffffffffffffULL, 0xffefffffffffffffULL, 0x7ff0000000000000ULL, 0xfff0000000000000ULL,
    0x7ff8000000000000ULL, 0xfff8000000000000ULL, 0x7ff4000000000000ULL, 0xfff0000000000001ULL,
    0x7ff0000000000001ULL, 0x7fffffffffffffffULL, 0x0000000000000001ULL, 0x8000000000000001ULL,
    0x000fffffffffffffULL, 0x800fffffffffffffULL, 0x0010000000000000ULL, 0x41e0000000000000ULL,
    0xc1e0000000000000ULL, 0x41dfffffffc00000ULL, 0x41dfffffffffffffULL, 0xc1e0000000200000ULL,
    0x41f0000000000000ULL, 0x41efffffffe00000ULL, 0x41efffffffffffffULL, 0x43e0000000000000ULL,
    0xc3e0000000000000ULL, 0x43dfffffffffffffULL, 0xc3e0000000000001ULL, 0x43f0000000000000ULL,
    0x43efffffffffffffULL, 0x40effc0000000000ULL, 0x40effe0000000000ULL, 0x40effe0000000001ULL,
    0x40effdffffffffffULL, 0x40f0000000000000ULL, 0x47efffffe0000000ULL, 0x47effffff0000000ULL,
    0x47effffff0000001ULL, 0x47efffffefffffffULL, 0xc7effffff0000000ULL, 0x3f10000000000000ULL,
    0x3f0ff80000000000ULL, 0x3f0ffc0000000000ULL, 0x3f0ffc0000000001ULL, 0x3e70000000000000ULL,
    0x3e60000000000000ULL, 0x3e60000000000001ULL, 0x3810000000000000ULL, 0x380fffffc0000000ULL,
    0x380fffffe0000000ULL, 0x380fffffe0000001ULL, 0x36a0000000000000ULL, 0x3690000000000000ULL,
    0x3690000000000001ULL, 0x4340000000000000ULL, 0x4330000000000000ULL, 0x3ff0000000000001ULL,
    0x400921fb54442d18ULL, 0x8010000000000000ULL, 0x46d0000000000000ULL,
};
static const uint64_t itab_h[] = {
    0x0000, 0x0001, 0xffff, 0x7fff, 0x8000, 0x8001, 0xfffe, 0x7ffe, 0x0800, 0x0801, 0x0802, 0x0803,
    0x7fe0, 0xffe0, 0xffef, 0xfff0, 0xfff1, 0x7ff0, 0xf800, 0x0400, 0x0401, 0x1000, 0x1001, 0x2001,
    0x4001, 0x8003, 0xc000, 0xaaaa, 0x5555, 0x00ff, 0xff00,
};
static const uint64_t itab_s[] = {
    0x00000000, 0x00000001, 0xffffffff, 0x7fffffff, 0x80000000, 0x80000001, 0x7ffffffe, 0x01000000,
    0x01000001, 0x01000002, 0x01000003, 0xfeffffff, 0xff000001, 0x7fffffc0, 0x7fffffbf, 0x7fffffc1,
    0x80000040, 0xffffff80, 0x0000ffe0, 0x00010000, 0x0000ffef, 0x0000fff0, 0x0000fff1, 0x0000ffff,
    0xffff0001, 0xffff0010, 0xffff0011, 0x00000800, 0x00000801, 0x7fff0000, 0x80008000, 0xdeadbeef,
    0x00ffffff, 0xff000000, 0x3fffffff, 0xc0000000, 0x7fffff80, 0xffffffc0,
};
static const uint64_t itab_d[] = {
    0x0000000000000000ULL, 0x0000000000000001ULL, 0xffffffffffffffffULL, 0x7fffffffffffffffULL,
    0x8000000000000000ULL, 0x8000000000000001ULL, 0x7ffffffffffffffeULL, 0x0020000000000001ULL,
    0x0020000000000002ULL, 0x0020000000000003ULL, 0x001fffffffffffffULL, 0x0000000001000001ULL,
    0x0000000100000000ULL, 0x00000000ffffffffULL, 0x0000000080000000ULL, 0xffffffff80000000ULL,
    0x7fffffc000000000ULL, 0x7fffff8000000000ULL, 0x7fffffbfffffffffULL, 0x8000008000000000ULL,
    0x8000000000000400ULL, 0x7ffffffffffffc00ULL, 0xffffff8000000000ULL, 0x0000000100000001ULL,
    0x0000ffffffffffffULL, 0x0001000000000000ULL, 0x000000000000fff0ULL, 0x000000000000ffffULL,
    0xffffffffffff0010ULL, 0x0000000000000801ULL, 0xdeadbeefcafef00dULL, 0xfffffffffff00000ULL,
    0x0000000000ffffffULL, 0xffffffffff000001ULL, 0x4000000000000000ULL, 0xc000000000000000ULL,
    0x7ffffffffffff800ULL, 0xfffffffffffff800ULL, 0x00000000ffff0000ULL,
};
#define NTAB(T) ((unsigned)(sizeof(T) / sizeof((T)[0])))

/* A source lane of `bits` bits (floating point if is_float). */
static uint64_t gen_lane(const uint64_t *tab, unsigned ntab, unsigned bits, int is_float) {
    uint64_t m = bits == 64 ? ~0ULL : ((1ULL << bits) - 1);
    unsigned mbits = bits == 16 ? 10 : bits == 32 ? 23 : 52;
    unsigned ebits = bits - 1 - mbits;
    unsigned bias = (1u << (ebits - 1)) - 1;
    switch (rng() % 9) {
    case 0:
    case 1:
    case 2:
        return tab[rng() % ntab];
    case 3: /* a crafted value moved by up to two raw units either way (ties, just above/below) */
        return (tab[rng() % ntab] + (uint64_t)((int64_t)(rng() % 5) - 2)) & m;
    case 4:
        return rng() & m;
    case 5:
        if (is_float) { /* exponent near the range that matters, random mantissa */
            unsigned lo = bits == 16 ? 0 : bias - 30, hi = bits == 16 ? 30 : bias + 70;
            uint64_t e = lo + rng() % (hi - lo + 1);
            return ((rng() & 1) << (bits - 1)) | (e << mbits) | (rng() & ((1ULL << mbits) - 1));
        } else { /* random magnitude */
            uint64_t v = (rng() >> (rng() % 64)) & m;
            return (rng() & 1) ? (0 - v) & m : v;
        }
    case 6:
        if (is_float) { /* an exact (few-bit) mantissa, so conversions to integer are often exact */
            unsigned lo = bits == 16 ? 8 : bias, hi = bits == 16 ? 25 : bias + 66;
            uint64_t e = lo + rng() % (hi - lo + 1);
            uint64_t frac = (rng() & ((1ULL << mbits) - 1)) & ~((1ULL << (rng() % (mbits + 1))) - 1);
            return ((rng() & 1) << (bits - 1)) | (e << mbits) | frac;
        } else { /* a power of two, or one off it */
            return ((1ULL << (rng() % bits)) + (uint64_t)((int64_t)(rng() % 7) - 3)) & m;
        }
    case 7:
        if (is_float) /* a NaN or infinity of random sign and payload */
            return ((rng() & 1) << (bits - 1)) | (((1ULL << ebits) - 1) << mbits) | (rng() & ((1ULL << mbits) - 1));
        return ((~0ULL << (rng() % bits)) | (rng() & 0xFF)) & m; /* a long run of ones with a random tail */
    default: /* tiny: subnormals and the smallest normals */
        if (is_float) return ((rng() & 1) << (bits - 1)) | (rng() & ((2ULL << mbits) - 1));
        return rng() & 0xFF;
    }
}

typedef void (*cvt_fn)(uint8_t *, const uint8_t *, const uint8_t *, uint64_t, uint64_t *);

#define CVT_RAND_ITERS 3000
#define CVT_COMBOS 64

static uint64_t cvt_cases;

/* FPCR for combination c in 0..63: RMode (RN RP RM RZ), FZ, FZ16, AHP, DN. */
static uint64_t cvt_fpcr(unsigned c) {
    return ((uint64_t)(c & 3) << 22) | ((uint64_t)((c >> 2) & 1) << 24) | ((uint64_t)((c >> 3) & 1) << 19) |
           ((uint64_t)((c >> 4) & 1) << 26) | ((uint64_t)((c >> 5) & 1) << 25);
}

/* Sweep: every crafted value in every lane position under all 64 FPCR combinations, all-true predicate.
 * Then CVT_RAND_ITERS random iterations (random lanes, predicate with non-canonical bits, merge destination,
 * FPCR combination c = i mod 64). Each iteration clears FPSR first and digests the destination and the
 * cumulative flags; the digest is also kept per FPCR combination so a mismatch can be located. */
static void run_cvt(const char *name, const char *dsz, const char *ssz, cvt_fn fn, unsigned sbits, int is_float) {
    const uint64_t *tab;
    unsigned ntab;
    if (is_float) {
        tab = sbits == 16 ? ftab_h : sbits == 32 ? ftab_s : ftab_d;
        ntab = sbits == 16 ? NTAB(ftab_h) : sbits == 32 ? NTAB(ftab_s) : NTAB(ftab_d);
    } else {
        tab = sbits == 16 ? itab_h : sbits == 32 ? itab_s : itab_d;
        ntab = sbits == 16 ? NTAB(itab_h) : sbits == 32 ? NTAB(itab_s) : NTAB(itab_d);
    }
    unsigned lanes = 128 / sbits;
    digest_t all, per[CVT_COMBOS];
    fnv_init(&all);
    for (unsigned c = 0; c < CVT_COMBOS; c++) fnv_init(&per[c]);
    unsigned n_iters = ntab * CVT_COMBOS + CVT_RAND_ITERS;
    for (unsigned i = 0; i < n_iters; i++) {
        uint8_t n[16] __attribute__((aligned(16))), d[16] __attribute__((aligned(16))),
            din[16] __attribute__((aligned(16))), pg[2] __attribute__((aligned(2)));
        unsigned c;
        if (i < ntab * CVT_COMBOS) {
            unsigned v = i / CVT_COMBOS;
            c = i % CVT_COMBOS;
            for (unsigned e = 0; e < lanes; e++) put_lane(n, e, sbits, tab[(v + e * 7) % ntab]);
            put16(pg, 0xFFFF);
        } else {
            c = i % CVT_COMBOS;
            for (unsigned e = 0; e < lanes; e++) put_lane(n, e, sbits, gen_lane(tab, ntab, sbits, is_float));
            gen_pred(pg);
        }
        gen_vec(d);
        memcpy(din, d, 16);
        uint64_t fpcr = cvt_fpcr(c), fpsr = 0;
        fn(d, n, pg, fpcr, &fpsr);
        uint8_t fl = (uint8_t)fpsr;
        fnv_bytes(&all, d, 16);
        fnv_bytes(&all, &fl, 1);
        fnv_bytes(&per[c], d, 16);
        fnv_bytes(&per[c], &fl, 1);
        if (i < 4 || (i >= ntab * CVT_COMBOS && i < ntab * CVT_COMBOS + 4)) {
            printf("  %s.%s.%s i=%u fpcr=%08x", name, dsz, ssz, i, (unsigned)fpcr);
            print_hex("n", n, 16);
            print_hex("pg", pg, 2);
            print_hex("din", din, 16);
            print_hex("d", d, 16);
            printf(" fpsr=%02x\n", fl);
        }
    }
    printf("%s.%s.%s n=%u fnv=%016" PRIx64 "\n", name, dsz, ssz, n_iters, all.h);
    for (unsigned c = 0; c < CVT_COMBOS; c++)
        printf("  %s.%s.%s fpcr=%08x fnv=%016" PRIx64 "\n", name, dsz, ssz, (unsigned)cvt_fpcr(c), per[c].h);
    total_cases += n_iters;
    cvt_cases += n_iters;
}

/* ---- contiguous loads and stores, including widening LD1/LD1S and narrowing ST1 --------------------- */

#define MEM_BYTES 96
#define MEM_BASE 32
#define MEM_ITERS 3000

/* d: the 16-byte vector (loaded into for LD1, stored from for ST1); base/idx: the address operands. */
typedef void (*mem_fn)(uint8_t *d, const uint8_t *pg, uint8_t *base, uint64_t idx);

#define LD_FN(NAME, INSN)                                                                              \
    static void NAME(uint8_t *d, const uint8_t *pg, uint8_t *base, uint64_t idx) {                     \
        __asm__ volatile(SVE_DIR "ldr p0, [%1]\n\t" INSN "\n\t"                                        \
                                 "str q0, [%0]"                                                        \
                         :                                                                             \
                         : "r"(d), "r"(pg), "r"(base), "r"(idx)                                        \
                         : "v0", "p0", "memory");                                                      \
    }

#define ST_FN(NAME, INSN)                                                                              \
    static void NAME(uint8_t *d, const uint8_t *pg, uint8_t *base, uint64_t idx) {                     \
        __asm__ volatile(SVE_DIR "ldr p0, [%1]\n\t"                                                    \
                                 "ldr q0, [%0]\n\t" INSN                                               \
                         :                                                                             \
                         : "r"(d), "r"(pg), "r"(base), "r"(idx)                                        \
                         : "v0", "p0", "memory");                                                      \
    }

LD_FN(ld1b_b_r, "ld1b {z0.b}, p0/z, [%2, %3]")
LD_FN(ld1b_b_m, "ld1b {z0.b}, p0/z, [%2, #-1, mul vl]")
LD_FN(ld1b_b_p, "ld1b {z0.b}, p0/z, [%2, #1, mul vl]")
LD_FN(ld1b_h_r, "ld1b {z0.h}, p0/z, [%2, %3]")
LD_FN(ld1b_h_m, "ld1b {z0.h}, p0/z, [%2, #-1, mul vl]")
LD_FN(ld1b_h_p, "ld1b {z0.h}, p0/z, [%2, #1, mul vl]")
LD_FN(ld1b_s_r, "ld1b {z0.s}, p0/z, [%2, %3]")
LD_FN(ld1b_s_m, "ld1b {z0.s}, p0/z, [%2, #-1, mul vl]")
LD_FN(ld1b_s_p, "ld1b {z0.s}, p0/z, [%2, #1, mul vl]")
LD_FN(ld1b_d_r, "ld1b {z0.d}, p0/z, [%2, %3]")
LD_FN(ld1b_d_m, "ld1b {z0.d}, p0/z, [%2, #-1, mul vl]")
LD_FN(ld1b_d_p, "ld1b {z0.d}, p0/z, [%2, #1, mul vl]")
LD_FN(ld1sw_d_r, "ld1sw {z0.d}, p0/z, [%2, %3, lsl #2]")
LD_FN(ld1sw_d_m, "ld1sw {z0.d}, p0/z, [%2, #-1, mul vl]")
LD_FN(ld1sw_d_p, "ld1sw {z0.d}, p0/z, [%2, #1, mul vl]")
LD_FN(ld1h_h_r, "ld1h {z0.h}, p0/z, [%2, %3, lsl #1]")
LD_FN(ld1h_h_m, "ld1h {z0.h}, p0/z, [%2, #-1, mul vl]")
LD_FN(ld1h_h_p, "ld1h {z0.h}, p0/z, [%2, #1, mul vl]")
LD_FN(ld1h_s_r, "ld1h {z0.s}, p0/z, [%2, %3, lsl #1]")
LD_FN(ld1h_s_m, "ld1h {z0.s}, p0/z, [%2, #-1, mul vl]")
LD_FN(ld1h_s_p, "ld1h {z0.s}, p0/z, [%2, #1, mul vl]")
LD_FN(ld1h_d_r, "ld1h {z0.d}, p0/z, [%2, %3, lsl #1]")
LD_FN(ld1h_d_m, "ld1h {z0.d}, p0/z, [%2, #-1, mul vl]")
LD_FN(ld1h_d_p, "ld1h {z0.d}, p0/z, [%2, #1, mul vl]")
LD_FN(ld1sh_d_r, "ld1sh {z0.d}, p0/z, [%2, %3, lsl #1]")
LD_FN(ld1sh_d_m, "ld1sh {z0.d}, p0/z, [%2, #-1, mul vl]")
LD_FN(ld1sh_d_p, "ld1sh {z0.d}, p0/z, [%2, #1, mul vl]")
LD_FN(ld1sh_s_r, "ld1sh {z0.s}, p0/z, [%2, %3, lsl #1]")
LD_FN(ld1sh_s_m, "ld1sh {z0.s}, p0/z, [%2, #-1, mul vl]")
LD_FN(ld1sh_s_p, "ld1sh {z0.s}, p0/z, [%2, #1, mul vl]")
LD_FN(ld1w_s_r, "ld1w {z0.s}, p0/z, [%2, %3, lsl #2]")
LD_FN(ld1w_s_m, "ld1w {z0.s}, p0/z, [%2, #-1, mul vl]")
LD_FN(ld1w_s_p, "ld1w {z0.s}, p0/z, [%2, #1, mul vl]")
LD_FN(ld1w_d_r, "ld1w {z0.d}, p0/z, [%2, %3, lsl #2]")
LD_FN(ld1w_d_m, "ld1w {z0.d}, p0/z, [%2, #-1, mul vl]")
LD_FN(ld1w_d_p, "ld1w {z0.d}, p0/z, [%2, #1, mul vl]")
LD_FN(ld1sb_d_r, "ld1sb {z0.d}, p0/z, [%2, %3]")
LD_FN(ld1sb_d_m, "ld1sb {z0.d}, p0/z, [%2, #-1, mul vl]")
LD_FN(ld1sb_d_p, "ld1sb {z0.d}, p0/z, [%2, #1, mul vl]")
LD_FN(ld1sb_s_r, "ld1sb {z0.s}, p0/z, [%2, %3]")
LD_FN(ld1sb_s_m, "ld1sb {z0.s}, p0/z, [%2, #-1, mul vl]")
LD_FN(ld1sb_s_p, "ld1sb {z0.s}, p0/z, [%2, #1, mul vl]")
LD_FN(ld1sb_h_r, "ld1sb {z0.h}, p0/z, [%2, %3]")
LD_FN(ld1sb_h_m, "ld1sb {z0.h}, p0/z, [%2, #-1, mul vl]")
LD_FN(ld1sb_h_p, "ld1sb {z0.h}, p0/z, [%2, #1, mul vl]")
LD_FN(ld1d_d_r, "ld1d {z0.d}, p0/z, [%2, %3, lsl #3]")
LD_FN(ld1d_d_m, "ld1d {z0.d}, p0/z, [%2, #-1, mul vl]")
LD_FN(ld1d_d_p, "ld1d {z0.d}, p0/z, [%2, #1, mul vl]")
ST_FN(st1b_b_r, "st1b {z0.b}, p0, [%2, %3]")
ST_FN(st1b_b_m, "st1b {z0.b}, p0, [%2, #-1, mul vl]")
ST_FN(st1b_b_p, "st1b {z0.b}, p0, [%2, #1, mul vl]")
ST_FN(st1b_h_r, "st1b {z0.h}, p0, [%2, %3]")
ST_FN(st1b_h_m, "st1b {z0.h}, p0, [%2, #-1, mul vl]")
ST_FN(st1b_h_p, "st1b {z0.h}, p0, [%2, #1, mul vl]")
ST_FN(st1b_s_r, "st1b {z0.s}, p0, [%2, %3]")
ST_FN(st1b_s_m, "st1b {z0.s}, p0, [%2, #-1, mul vl]")
ST_FN(st1b_s_p, "st1b {z0.s}, p0, [%2, #1, mul vl]")
ST_FN(st1b_d_r, "st1b {z0.d}, p0, [%2, %3]")
ST_FN(st1b_d_m, "st1b {z0.d}, p0, [%2, #-1, mul vl]")
ST_FN(st1b_d_p, "st1b {z0.d}, p0, [%2, #1, mul vl]")
ST_FN(st1h_h_r, "st1h {z0.h}, p0, [%2, %3, lsl #1]")
ST_FN(st1h_h_m, "st1h {z0.h}, p0, [%2, #-1, mul vl]")
ST_FN(st1h_h_p, "st1h {z0.h}, p0, [%2, #1, mul vl]")
ST_FN(st1h_s_r, "st1h {z0.s}, p0, [%2, %3, lsl #1]")
ST_FN(st1h_s_m, "st1h {z0.s}, p0, [%2, #-1, mul vl]")
ST_FN(st1h_s_p, "st1h {z0.s}, p0, [%2, #1, mul vl]")
ST_FN(st1h_d_r, "st1h {z0.d}, p0, [%2, %3, lsl #1]")
ST_FN(st1h_d_m, "st1h {z0.d}, p0, [%2, #-1, mul vl]")
ST_FN(st1h_d_p, "st1h {z0.d}, p0, [%2, #1, mul vl]")
ST_FN(st1w_s_r, "st1w {z0.s}, p0, [%2, %3, lsl #2]")
ST_FN(st1w_s_m, "st1w {z0.s}, p0, [%2, #-1, mul vl]")
ST_FN(st1w_s_p, "st1w {z0.s}, p0, [%2, #1, mul vl]")
ST_FN(st1w_d_r, "st1w {z0.d}, p0, [%2, %3, lsl #2]")
ST_FN(st1w_d_m, "st1w {z0.d}, p0, [%2, #-1, mul vl]")
ST_FN(st1w_d_p, "st1w {z0.d}, p0, [%2, #1, mul vl]")
ST_FN(st1d_d_r, "st1d {z0.d}, p0, [%2, %3, lsl #3]")
ST_FN(st1d_d_m, "st1d {z0.d}, p0, [%2, #-1, mul vl]")
ST_FN(st1d_d_p, "st1d {z0.d}, p0, [%2, #1, mul vl]")

static void run_mem(const char *name, int store, mem_fn fn) {
    digest_t dg;
    fnv_init(&dg);
    for (unsigned i = 0; i < MEM_ITERS; i++) {
        uint8_t mem[MEM_BYTES], vec[16], pg[2];
        for (int b = 0; b < MEM_BYTES; b += 8) put64(mem + b, rng());
        gen_vec(vec);
        gen_pred(pg);
        uint64_t idx = rng() % 4;
        fn(vec, pg, mem + MEM_BASE, idx);
        const uint8_t *out = store ? mem : vec;
        size_t n = store ? MEM_BYTES : 16;
        fnv_bytes(&dg, out, n);
        if (i < DETAIL) {
            printf("%s i=%u idx=%u", name, i, (unsigned)idx);
            print_hex("pg", pg, 2);
            print_hex("out", out, n);
            printf("\n");
        }
    }
    printf("%s n=%u fnv=%016" PRIx64 "\n", name, (unsigned)MEM_ITERS, dg.h);
    total_cases += MEM_ITERS;
}

static int64_t read_vl(void) {
    int64_t vl;
    __asm__ volatile(SVE_DIR "rdvl %0, #1" : "=r"(vl));
    return vl;
}

/* ---- integer compares and WHILE: the result predicate and NZCV ------------------------------------- */

#define CMP_ITERS 1000
#define NZCV_OUT "str p2, [%1]\n\tmrs %0, nzcv"

typedef uint64_t (*cmp_fn)(uint8_t *pd, const uint8_t *pg, const uint8_t *n, const uint8_t *m);

#define CMPV(NAME, MN, T)                                                                              \
    static uint64_t NAME(uint8_t *pd, const uint8_t *pg, const uint8_t *n, const uint8_t *m) {         \
        uint64_t f;                                                                                    \
        __asm__ volatile(SVE_DIR "ldr p0, [%2]\n\tldr q0, [%3]\n\tldr q1, [%4]\n\t"                     \
                                 MN " p2." T ", p0/z, z0." T ", z1." T "\n\t" NZCV_OUT                 \
                         : "=&r"(f) : "r"(pd), "r"(pg), "r"(n), "r"(m)                                  \
                         : "p0", "p2", "v0", "v1", "cc", "memory");                                     \
        return f;                                                                                      \
    }
#define CMPI(NAME, MN, T, IMM)                                                                         \
    static uint64_t NAME(uint8_t *pd, const uint8_t *pg, const uint8_t *n, const uint8_t *m) {         \
        uint64_t f;                                                                                    \
        (void)m;                                                                                       \
        __asm__ volatile(SVE_DIR "ldr p0, [%2]\n\tldr q0, [%3]\n\t"                                    \
                                 MN " p2." T ", p0/z, z0." T ", #" #IMM "\n\t" NZCV_OUT                \
                         : "=&r"(f) : "r"(pd), "r"(pg), "r"(n)                                          \
                         : "p0", "p2", "v0", "cc", "memory");                                           \
        return f;                                                                                      \
    }

#define SIZES(X, A, B) X(A, B, b, "b", 1) X(A, B, h, "h", 2) X(A, B, s, "s", 4) X(A, B, d, "d", 8)
#define CMPV_DEF(OP, U, SUF, T, BYTES) CMPV(cv_##OP##_##SUF, "cmp" #OP, T)
SIZES(CMPV_DEF, eq, 0)
SIZES(CMPV_DEF, ne, 0)
SIZES(CMPV_DEF, ge, 0)
SIZES(CMPV_DEF, gt, 0)
SIZES(CMPV_DEF, hs, 0)
SIZES(CMPV_DEF, hi, 0)

/* Immediates at both ends of each field: signed imm5 (-16..15), unsigned imm7 (0..127). */
#define SIMMS(X, OP, SUF, T, BYTES)                                                                    \
    X(OP, SUF, T, BYTES, m16, -16) X(OP, SUF, T, BYTES, m1, -1) X(OP, SUF, T, BYTES, z, 0)             \
    X(OP, SUF, T, BYTES, p1, 1) X(OP, SUF, T, BYTES, p15, 15)
#define UIMMS(X, OP, SUF, T, BYTES)                                                                    \
    X(OP, SUF, T, BYTES, z, 0) X(OP, SUF, T, BYTES, p1, 1) X(OP, SUF, T, BYTES, p63, 63)               \
    X(OP, SUF, T, BYTES, p127, 127)
#define CMPI_ONE(OP, SUF, T, BYTES, TAG, IMM) CMPI(ci_##OP##_##SUF##_##TAG, "cmp" #OP, T, IMM)
#define SIGNED_DEF(OP, U, SUF, T, BYTES) SIMMS(CMPI_ONE, OP, SUF, T, BYTES)
#define UNSIGNED_DEF(OP, U, SUF, T, BYTES) UIMMS(CMPI_ONE, OP, SUF, T, BYTES)
SIZES(SIGNED_DEF, eq, 0)
SIZES(SIGNED_DEF, ne, 0)
SIZES(SIGNED_DEF, ge, 0)
SIZES(SIGNED_DEF, gt, 0)
SIZES(SIGNED_DEF, lt, 0)
SIZES(SIGNED_DEF, le, 0)
SIZES(UNSIGNED_DEF, hs, 0)
SIZES(UNSIGNED_DEF, hi, 0)
SIZES(UNSIGNED_DEF, lo, 0)
SIZES(UNSIGNED_DEF, ls, 0)

/* Lanes cluster around `pivot` so that equal, one below and one above all happen often. */
static void gen_near_vec(uint8_t *out, unsigned bytes, uint64_t pivot) {
    for (unsigned off = 0; off < 16; off += bytes) {
        uint64_t top = 1ULL << (8 * bytes - 1);
        uint64_t v;
        switch (rng() % 8) {
        case 0: v = pivot - 1; break;
        case 1: v = pivot; break;
        case 2: v = pivot + 1; break;
        case 3: v = top; break;
        case 4: v = top - 1; break;
        case 5: v = ~0ULL; break;
        default: v = rng(); break;
        }
        for (unsigned b = 0; b < bytes; b++) out[off + b] = (uint8_t)(v >> (8 * b));
    }
}

static void run_cmp(const char *name, const char *sz, cmp_fn fn, unsigned bytes, int64_t imm, int vec) {
    digest_t dg;
    fnv_init(&dg);
    for (unsigned i = 0; i < CMP_ITERS; i++) {
        uint8_t n[16] __attribute__((aligned(16))), m[16] __attribute__((aligned(16)));
        uint8_t pg[2], pd[2] = {0xA5, 0xA5}, out[3];
        gen_pred(pg);
        if (vec) {
            gen_near_vec(n, bytes, rng());
            gen_vec(m);
            for (unsigned off = 0; off < 16; off += bytes)
                if (rng() % 2 == 0) memcpy(m + off, n + off, bytes);
        } else {
            gen_near_vec(n, bytes, (uint64_t)imm);
            memset(m, 0, sizeof m);
        }
        uint64_t f = fn(pd, pg, n, m);
        out[0] = pd[0];
        out[1] = pd[1];
        out[2] = (uint8_t)(f >> 28);
        fnv_bytes(&dg, out, 3);
        if (i < 2) {
            printf("  %s.%s imm=%" PRId64 " i=%u", name, sz, imm, i);
            print_hex("pg", pg, 2);
            print_hex("n", n, 16);
            if (vec) print_hex("m", m, 16);
            print_hex("pd,nzcv", out, 3);
            printf("\n");
        }
    }
    printf("%s.%s imm=%" PRId64 " n=%u fnv=%016" PRIx64 "\n", name, sz, imm, CMP_ITERS, dg.h);
    total_cases += CMP_ITERS;
}

typedef uint64_t (*while_fn)(uint8_t *pd, uint64_t a, uint64_t b);

#define WHILE(NAME, MN, T, R)                                                                          \
    static uint64_t NAME(uint8_t *pd, uint64_t a, uint64_t b) {                                        \
        uint64_t f;                                                                                    \
        __asm__ volatile(SVE_DIR MN " p2." T ", %" R "2, %" R "3\n\t" NZCV_OUT                         \
                         : "=&r"(f) : "r"(pd), "r"(a), "r"(b) : "p2", "cc", "memory");                  \
        return f;                                                                                      \
    }
#define WHILE_DEF(OP, U, SUF, T, BYTES)                                                                \
    WHILE(ww_##OP##_##SUF, "while" #OP, T, "w") WHILE(wx_##OP##_##SUF, "while" #OP, T, "x")
SIZES(WHILE_DEF, lt, 0)
SIZES(WHILE_DEF, le, 0)
SIZES(WHILE_DEF, lo, 0)
SIZES(WHILE_DEF, ls, 0)

/* Starts sit at the signed and unsigned wrap points of both widths; the limit is usually within a few
 * lanes of the start. The 32-bit forms get random upper register halves, which they must ignore. */
static void run_while(const char *name, const char *sz, while_fn fn, int narrow) {
    static const uint64_t edges[] = {0, 1, 7, 0x7FFFFFFFULL, 0x80000000ULL, 0xFFFFFFFFULL,
                                     0x7FFFFFFFFFFFFFFFULL, 0x8000000000000000ULL, ~0ULL};
    const unsigned ne = (unsigned)(sizeof edges / sizeof edges[0]);
    digest_t dg;
    fnv_init(&dg);
    for (unsigned i = 0; i < CMP_ITERS; i++) {
        uint64_t a = rng() % 4 == 0 ? rng() : edges[rng() % ne] + (rng() % 41) - 20;
        uint64_t b;
        switch (rng() % 4) {
        case 0: b = edges[rng() % ne]; break;
        case 1: b = rng(); break;
        default: b = a + (rng() % 41) - 12; break;
        }
        if (narrow) {
            a = (a & 0xFFFFFFFFULL) | (rng() << 32);
            b = (b & 0xFFFFFFFFULL) | (rng() << 32);
        }
        uint8_t pd[2] = {0xA5, 0xA5}, out[3];
        uint64_t f = fn(pd, a, b);
        out[0] = pd[0];
        out[1] = pd[1];
        out[2] = (uint8_t)(f >> 28);
        fnv_bytes(&dg, out, 3);
        if (i < 2) {
            printf("  %s.%s i=%u a=%016" PRIx64 " b=%016" PRIx64, name, sz, i, a, b);
            print_hex("pd,nzcv", out, 3);
            printf("\n");
        }
    }
    summary(name, sz, CMP_ITERS, &dg);
}

static void run_cmp_and_while(void) {
#define RUN_CMPV(OP, U, SUF, T, BYTES) run_cmp("cmp" #OP, T, cv_##OP##_##SUF, BYTES, 0, 1);
#define RUN_ONE(OP, SUF, T, BYTES, TAG, IMM) run_cmp("cmp" #OP "-imm", T, ci_##OP##_##SUF##_##TAG, BYTES, IMM, 0);
#define RUN_SIGNED(OP, U, SUF, T, BYTES) SIMMS(RUN_ONE, OP, SUF, T, BYTES)
#define RUN_UNSIGNED(OP, U, SUF, T, BYTES) UIMMS(RUN_ONE, OP, SUF, T, BYTES)
#define RUN_WHILE(OP, U, SUF, T, BYTES)                                                                \
    run_while("while" #OP "-w", T, ww_##OP##_##SUF, 1);                                                \
    run_while("while" #OP "-x", T, wx_##OP##_##SUF, 0);
    SIZES(RUN_CMPV, eq, 0) SIZES(RUN_CMPV, ne, 0) SIZES(RUN_CMPV, ge, 0)
    SIZES(RUN_CMPV, gt, 0) SIZES(RUN_CMPV, hs, 0) SIZES(RUN_CMPV, hi, 0)
    SIZES(RUN_SIGNED, eq, 0) SIZES(RUN_SIGNED, ne, 0) SIZES(RUN_SIGNED, ge, 0)
    SIZES(RUN_SIGNED, gt, 0) SIZES(RUN_SIGNED, lt, 0) SIZES(RUN_SIGNED, le, 0)
    SIZES(RUN_UNSIGNED, hs, 0) SIZES(RUN_UNSIGNED, hi, 0) SIZES(RUN_UNSIGNED, lo, 0) SIZES(RUN_UNSIGNED, ls, 0)
    SIZES(RUN_WHILE, lt, 0) SIZES(RUN_WHILE, le, 0) SIZES(RUN_WHILE, lo, 0) SIZES(RUN_WHILE, ls, 0)
}

/* ---- SVE2 pointer overlap predicates: WHILEWR WHILERW ------------------------------------------------ */

typedef uint64_t (*hazard_fn)(uint8_t *pd, uint64_t a, uint64_t b);

#define HAZARD_DEF(NAME, MN, T)                                                                        \
    static uint64_t NAME(uint8_t *pd, uint64_t a, uint64_t b) {                                        \
        uint64_t f;                                                                                    \
        __asm__ volatile(SVE2_DIR MN " p2." T ", %2, %3\n\t" NZCV_OUT                                  \
                         : "=&r"(f) : "r"(pd), "r"(a), "r"(b) : "p2", "cc", "memory");                  \
        return f;                                                                                      \
    }
#define HAZARDS(X, MN, P) X(P##_b, MN, "b") X(P##_h, MN, "h") X(P##_s, MN, "s") X(P##_d, MN, "d")
HAZARDS(HAZARD_DEF, "whilewr", wr)
HAZARDS(HAZARD_DEF, "whilerw", rw)

/* The two pointers are a few bytes to a few elements apart, in either order: the interesting range, including
 * distances under one element. Low, high and arbitrary bases; every 16th pair is unrelated. */
static void run_hazard(const char *name, const char *sz, hazard_fn fn) {
    static const uint64_t APART[] = {0, 1, 2, 3, 4, 5, 7, 8, 9, 15, 16, 17, 31, 32, 33, 64, 100, 4096};
    digest_t dg;
    fnv_init(&dg);
    for (unsigned i = 0; i < CMP_ITERS; i++) {
        uint64_t a = rng(), d = APART[rng() % NTAB(APART)], b;
        if (i % 4 == 1) a %= 64;
        if (i % 4 == 2) a = ~0ULL - a % 64;
        b = rng() % 2 ? a + d : a - d;
        if (i % 16 == 15) b = rng();
        uint8_t pd[2];
        uint64_t f = fn(pd, a, b);
        uint8_t flags[8];
        put_lane(flags, 0, 64, f);
        fnv_bytes(&dg, pd, 2);
        fnv_bytes(&dg, flags, 8);
        if (i < DETAIL) {
            printf("  %s.%s i=%u a=%016" PRIx64 " b=%016" PRIx64 " nzcv=%08" PRIx64, name, sz, i, a, b, f);
            print_hex("pd", pd, 2);
            printf("\n");
        }
    }
    summary(name, sz, CMP_ITERS, &dg);
}

static void run_while_hazards(void) {
    run_hazard("whilewr", "b", wr_b);
    run_hazard("whilewr", "h", wr_h);
    run_hazard("whilewr", "s", wr_s);
    run_hazard("whilewr", "d", wr_d);
    run_hazard("whilerw", "b", rw_b);
    run_hazard("whilerw", "h", rw_h);
    run_hazard("whilerw", "s", rw_s);
    run_hazard("whilerw", "d", rw_d);
}

/* ---- predicate instructions: PTRUE/PTRUES, PFALSE, PTEST, predicate logic, CNTP, COMPACT, BRK ---- */

/* NZCV is cleared first, so an instruction that must leave the flags alone shows 0 and the flags of a
 * flag-setting one never depend on earlier code. Every case digests the P register and NZCV. */
typedef uint64_t (*pred0_fn)(uint8_t *pd);
#define PRED0(NAME, INSN)                                                                              \
    static uint64_t NAME(uint8_t *pd) {                                                                \
        uint64_t f;                                                                                    \
        __asm__ volatile(SVE_DIR "ldr p0, [%1]\n\t"                                                   \
                         "msr nzcv, xzr\n\t" INSN "\n\t"                                              \
                         "mrs %0, nzcv\n\t"                                                           \
                         "str p0, [%1]"                                                                \
                         : "=&r"(f)                                                                    \
                         : "r"(pd)                                                                     \
                         : "p0", "cc", "memory");                                                      \
        return f;                                                                                      \
    }
#define PATTERNS(X, OP, T)                                                                             \
    X(OP, T, 0) X(OP, T, 1) X(OP, T, 2) X(OP, T, 3) X(OP, T, 4) X(OP, T, 5) X(OP, T, 6) X(OP, T, 7)  \
    X(OP, T, 8) X(OP, T, 9) X(OP, T, 10) X(OP, T, 11) X(OP, T, 12) X(OP, T, 13) X(OP, T, 29)          \
    X(OP, T, 30) X(OP, T, 31)
#define PTRUE_DEF(OP, T, N) PRED0(OP##_##T##_##N, #OP " p0." #T ", #" #N)
#define PTRUE_PTR(OP, T, N) OP##_##T##_##N,
#define PTRUE_SIZES(OP)                                                                                \
    PATTERNS(PTRUE_DEF, OP, b) PATTERNS(PTRUE_DEF, OP, h) PATTERNS(PTRUE_DEF, OP, s)                  \
    PATTERNS(PTRUE_DEF, OP, d)                                                                         \
    static const pred0_fn OP##_b[] = {PATTERNS(PTRUE_PTR, OP, b)};                                    \
    static const pred0_fn OP##_h[] = {PATTERNS(PTRUE_PTR, OP, h)};                                    \
    static const pred0_fn OP##_s[] = {PATTERNS(PTRUE_PTR, OP, s)};                                    \
    static const pred0_fn OP##_d[] = {PATTERNS(PTRUE_PTR, OP, d)};
PTRUE_SIZES(ptrue)
PTRUE_SIZES(ptrues)
PRED0(pfalse_b, "pfalse p0.b")

static void digest_pred(digest_t *dg, const uint8_t *pd, uint64_t f) {
    uint8_t out[3] = {pd[0], pd[1], (uint8_t)(f >> 28)};
    fnv_bytes(dg, out, 3);
}

static void run_pred0(const char *name, const char *sz, const pred0_fn *fn, unsigned n) {
    digest_t dg;
    fnv_init(&dg);
    for (unsigned i = 0; i < n; i++) {
        uint8_t pd[2] = {0xA5, 0xA5};
        digest_pred(&dg, pd, fn[i](pd));
    }
    printf("%s.%s n=%u fnv=%016" PRIx64 "\n", name, sz, n, dg.h);
    total_cases += n;
}

/* PTEST, predicate logic and BRK: p1 = governing predicate, p2 and p3 = sources, p0 = destination. */
typedef uint64_t (*pred3_fn)(uint8_t *pd, const uint8_t *pg, const uint8_t *pn, const uint8_t *pm);
#define PRED3(NAME, INSN)                                                                              \
    static uint64_t NAME(uint8_t *pd, const uint8_t *pg, const uint8_t *pn, const uint8_t *pm) {      \
        uint64_t f;                                                                                    \
        __asm__ volatile(SVE_DIR "ldr p0, [%1]\n\t"                                                   \
                         "ldr p1, [%2]\n\t"                                                            \
                         "ldr p2, [%3]\n\t"                                                            \
                         "ldr p3, [%4]\n\t"                                                            \
                         "msr nzcv, xzr\n\t" INSN "\n\t"                                              \
                         "mrs %0, nzcv\n\t"                                                           \
                         "str p0, [%1]"                                                                \
                         : "=&r"(f)                                                                    \
                         : "r"(pd), "r"(pg), "r"(pn), "r"(pm)                                         \
                         : "p0", "p1", "p2", "p3", "cc", "memory");                                   \
        return f;                                                                                      \
    }
#define PRED_LOGIC(X) X(and) X(ands) X(bic) X(bics) X(eor) X(eors) X(orr) X(orrs) X(nand) X(nands)    \
    X(nor) X(nors) X(orn) X(orns)
#define LOGIC_DEF(OP) PRED3(pl_##OP, #OP " p0.b, p1/z, p2.b, p3.b")
PRED_LOGIC(LOGIC_DEF)
PRED3(ptest_b, "ptest p1, p2.b")
PRED3(brka_z, "brka p0.b, p1/z, p2.b")
PRED3(brkb_z, "brkb p0.b, p1/z, p2.b")
PRED3(brkas_z, "brkas p0.b, p1/z, p2.b")
PRED3(brkbs_z, "brkbs p0.b, p1/z, p2.b")

static void run_pred3(const char *name, pred3_fn fn) {
    digest_t dg;
    fnv_init(&dg);
    for (unsigned i = 0; i < CMP_ITERS; i++) {
        uint8_t pg[2], pn[2], pm[2], pd[2] = {0xA5, 0xA5};
        gen_pred(pg);
        gen_pred(pn);
        gen_pred(pm);
        digest_pred(&dg, pd, fn(pd, pg, pn, pm));
    }
    printf("%s n=%u fnv=%016" PRIx64 "\n", name, CMP_ITERS, dg.h);
    total_cases += CMP_ITERS;
}

typedef uint64_t (*cntp_fn)(const uint8_t *pg, const uint8_t *pn);
#define CNTP(T)                                                                                        \
    static uint64_t cntp_##T(const uint8_t *pg, const uint8_t *pn) {                                  \
        uint64_t count;                                                                                \
        __asm__ volatile(SVE_DIR "ldr p0, [%1]\n\t"                                                   \
                         "ldr p1, [%2]\n\t"                                                            \
                         "cntp %0, p0, p1." #T                                                         \
                         : "=&r"(count)                                                                \
                         : "r"(pg), "r"(pn)                                                            \
                         : "p0", "p1", "memory");                                                      \
        return count;                                                                                  \
    }
CNTP(b) CNTP(h) CNTP(s) CNTP(d)

static void run_cntp(const char *sz, cntp_fn fn) {
    digest_t dg;
    fnv_init(&dg);
    for (unsigned i = 0; i < CMP_ITERS; i++) {
        uint8_t pg[2], pn[2];
        gen_pred(pg);
        gen_pred(pn);
        uint8_t count = (uint8_t)fn(pg, pn);
        fnv_bytes(&dg, &count, 1);
    }
    printf("cntp.%s n=%u fnv=%016" PRIx64 "\n", sz, CMP_ITERS, dg.h);
    total_cases += CMP_ITERS;
}

/* COMPACT exists only for .S and .D before SVE2.2. */
typedef void (*compact_fn)(uint8_t *d, const uint8_t *pg, const uint8_t *n);
#define COMPACT(T)                                                                                     \
    static void compact_##T(uint8_t *d, const uint8_t *pg, const uint8_t *n) {                        \
        __asm__ volatile(SVE_DIR "ldr q1, [%2]\n\t"                                                   \
                         "ldr p0, [%1]\n\t"                                                            \
                         "compact z0." #T ", p0, z1." #T "\n\t"                                       \
                         "str q0, [%0]"                                                                \
                         :                                                                             \
                         : "r"(d), "r"(pg), "r"(n)                                                    \
                         : "v0", "v1", "p0", "memory");                                                \
    }
COMPACT(s) COMPACT(d)

static void run_compact(const char *sz, compact_fn fn) {
    digest_t dg;
    fnv_init(&dg);
    for (unsigned i = 0; i < CMP_ITERS; i++) {
        uint8_t n[16] __attribute__((aligned(16))), d[16] __attribute__((aligned(16))), pg[2];
        gen_vec(n);
        gen_pred(pg);
        fn(d, pg, n);
        fnv_bytes(&dg, d, 16);
    }
    printf("compact.%s n=%u fnv=%016" PRIx64 "\n", sz, CMP_ITERS, dg.h);
    total_cases += CMP_ITERS;
}

static void run_predicate_instructions(void) {
#define RUN_PTRUE(OP, T) run_pred0(#OP, #T, OP##_##T, sizeof OP##_##T / sizeof OP##_##T[0]);
    RUN_PTRUE(ptrue, b) RUN_PTRUE(ptrue, h) RUN_PTRUE(ptrue, s) RUN_PTRUE(ptrue, d)
    RUN_PTRUE(ptrues, b) RUN_PTRUE(ptrues, h) RUN_PTRUE(ptrues, s) RUN_PTRUE(ptrues, d)
    static const pred0_fn pfalse[] = {pfalse_b};
    run_pred0("pfalse", "b", pfalse, 1);
#define RUN_LOGIC(OP) run_pred3("pred_" #OP, pl_##OP);
    PRED_LOGIC(RUN_LOGIC)
    run_pred3("ptest", ptest_b);
    run_pred3("brka", brka_z);
    run_pred3("brkb", brkb_z);
    run_pred3("brkas", brkas_z);
    run_pred3("brkbs", brkbs_z);
    run_cntp("b", cntp_b);
    run_cntp("h", cntp_h);
    run_cntp("s", cntp_s);
    run_cntp("d", cntp_d);
    run_compact("s", compact_s);
    run_compact("d", compact_d);
}

/* ---- unpack ------------------------------------------------------------------------------------------ */

#define UNPK_DEF(NAME, INSN)                                                                           \
    static void NAME(uint8_t *d, const uint8_t *n) {                                                   \
        __asm__ volatile(SVE_DIR "ldr q0, [%1]\n\t" INSN "\n\tstr q1, [%0]" :: "r"(d), "r"(n)           \
                         : "v0", "v1", "memory");                                                      \
    }
#define PUNPK_DEF(NAME, INSN)                                                                          \
    static void NAME(uint8_t *d, const uint8_t *n) {                                                   \
        __asm__ volatile(SVE_DIR "ldr p0, [%1]\n\t" INSN "\n\tstr p1, [%0]" :: "r"(d), "r"(n)           \
                         : "p0", "p1", "memory");                                                      \
    }
#define UNPK_OPS(X, OP)                                                                                \
    X(OP##_h, #OP " z1.h, z0.b") X(OP##_s, #OP " z1.s, z0.h") X(OP##_d, #OP " z1.d, z0.s")
#define UNPK_DEF_OP(NAME, INSN) UNPK_DEF(NAME, INSN)
UNPK_OPS(UNPK_DEF_OP, sunpklo)
UNPK_OPS(UNPK_DEF_OP, sunpkhi)
UNPK_OPS(UNPK_DEF_OP, uunpklo)
UNPK_OPS(UNPK_DEF_OP, uunpkhi)
PUNPK_DEF(punpklo_h, "punpklo p1.h, p0.b")
PUNPK_DEF(punpkhi_h, "punpkhi p1.h, p0.b")

static void run_unpk(const char *insn, void (*fn)(uint8_t *, const uint8_t *)) {
    digest_t dg;
    fnv_init(&dg);
    for (unsigned i = 0; i < ITERS; i++) {
        uint8_t n[16] __attribute__((aligned(16))), d[16] __attribute__((aligned(16)));
        gen_vec(n);
        fn(d, n);
        fnv_bytes(&dg, d, 16);
        if (i < DETAIL) {
            printf("  %s i=%u", insn, i);
            print_hex("n", n, 16);
            print_hex("d", d, 16);
            printf("\n");
        }
    }
    printf("%s n=%u fnv=%016" PRIx64 "\n", insn, ITERS, dg.h);
    total_cases += ITERS;
}

static void run_punpk(const char *insn, void (*fn)(uint8_t *, const uint8_t *)) {
    digest_t dg;
    fnv_init(&dg);
    for (unsigned i = 0; i < ITERS; i++) {
        uint8_t n[2], d[2];
        gen_pred(n);
        fn(d, n);
        fnv_bytes(&dg, d, 2);
        if (i < DETAIL) {
            printf("  %s i=%u", insn, i);
            print_hex("n", n, 2);
            print_hex("d", d, 2);
            printf("\n");
        }
    }
    printf("%s n=%u fnv=%016" PRIx64 "\n", insn, ITERS, dg.h);
    total_cases += ITERS;
}

static void run_unpack(void) {
#define UNPK_CALL(NAME, INSN) run_unpk(INSN, NAME);
    UNPK_OPS(UNPK_CALL, sunpklo)
    UNPK_OPS(UNPK_CALL, sunpkhi)
    UNPK_OPS(UNPK_CALL, uunpklo)
    UNPK_OPS(UNPK_CALL, uunpkhi)
    run_punpk("punpklo", punpklo_h);
    run_punpk("punpkhi", punpkhi_h);
}

/* ---- immediate-operand forms ------------------------------------------------------------------------ */

typedef void (*imm_fn)(uint8_t *, const uint8_t *, const uint8_t *, uint64_t, uint64_t *);

/* %1 = result, %2 = input, %3 = predicate, %4 = FPCR. */
#define IMMF(TAG, LOAD, INSN, STORE)                                                                   \
    static void TAG(uint8_t *d, const uint8_t *n, const uint8_t *pg, uint64_t fpcr, uint64_t *fpsr) {   \
        uint64_t s;                                                                                    \
        __asm__ volatile(SVE_DIR LOAD "ldr p0, [%3]\n\t"                                               \
                         "msr fpcr, %4\n\tmsr fpsr, xzr\n\t" INSN "\n\t"                               \
                         "mrs %0, fpsr\n\tmsr fpcr, xzr\n\t" STORE                                     \
                         : "=&r"(s) : "r"(d), "r"(n), "r"(pg), "r"(fpcr)                               \
                         : "v0", "v1", "p0", "p2", "memory");                                          \
        *fpsr = s;                                                                                     \
    }
/* Destructive on z0; z1 to z0 (z0 starts as the input too); z1 to the predicate p2. */
#define ZDN(TAG, INSN) IMMF(TAG, "ldr q0, [%2]\n\t", INSN, "str q0, [%1]")
#define ZZ(TAG, INSN) IMMF(TAG, "ldr q1, [%2]\n\t", INSN, "str q0, [%1]")
#define PZ(TAG, INSN) IMMF(TAG, "ldr q1, [%2]\n\t", INSN, "str p2, [%1]")

/* X(tag, shape, lane bits, FP inputs, instruction) */
#define IMM_INT(X)                                                                                     \
    X(i01, ZDN, 8, 0, "add z0.b, z0.b, #255") X(i02, ZDN, 32, 0, "add z0.s, z0.s, #65280")            \
    X(i03, ZDN, 16, 0, "sub z0.h, z0.h, #1") X(i04, ZDN, 64, 0, "sub z0.d, z0.d, #65280")             \
    X(i05, ZDN, 64, 0, "subr z0.d, z0.d, #42") X(i06, ZDN, 8, 0, "subr z0.b, z0.b, #0")               \
    X(i07, ZDN, 8, 0, "sqadd z0.b, z0.b, #200") X(i08, ZDN, 16, 0, "uqadd z0.h, z0.h, #65280")        \
    X(i09, ZDN, 32, 0, "sqsub z0.s, z0.s, #255") X(i10, ZDN, 64, 0, "uqsub z0.d, z0.d, #4352")        \
    X(i11, ZDN, 64, 0, "sqadd z0.d, z0.d, #1") X(i12, ZDN, 32, 0, "uqsub z0.s, z0.s, #255")           \
    X(i13, ZDN, 8, 0, "smax z0.b, z0.b, #-128") X(i14, ZDN, 64, 0, "smax z0.d, z0.d, #127")           \
    X(i15, ZDN, 16, 0, "smin z0.h, z0.h, #127") X(i16, ZDN, 32, 0, "smin z0.s, z0.s, #-100")          \
    X(i17, ZDN, 32, 0, "umax z0.s, z0.s, #255") X(i18, ZDN, 8, 0, "umax z0.b, z0.b, #9")              \
    X(i19, ZDN, 64, 0, "umin z0.d, z0.d, #9") X(i20, ZDN, 16, 0, "umin z0.h, z0.h, #255")             \
    X(i21, ZDN, 8, 0, "mul z0.b, z0.b, #-3") X(i22, ZDN, 16, 0, "mul z0.h, z0.h, #127")               \
    X(i23, ZDN, 32, 0, "mul z0.s, z0.s, #-128") X(i24, ZDN, 64, 0, "mul z0.d, z0.d, #13")             \
    X(i25, ZDN, 64, 0, "and z0.d, z0.d, #0xffff") X(i26, ZDN, 8, 0, "and z0.b, z0.b, #0xf")           \
    X(i27, ZDN, 32, 0, "orr z0.s, z0.s, #0x80000000") X(i28, ZDN, 16, 0, "eor z0.h, z0.h, #0x8001")   \
    X(i29, ZZ, 32, 0, "dupm z0.s, #0x7fffffff") X(i30, ZZ, 16, 0, "dupm z0.h, #0xff0")
#define SHIFTS(X, TAG, SZ, BITS, LAST)                                                                 \
    X(TAG##a, ZZ, BITS, 0, "lsl z0." #SZ ", z1." #SZ ", #0")                                          \
    X(TAG##b, ZZ, BITS, 0, "lsl z0." #SZ ", z1." #SZ ", #" #LAST)                                     \
    X(TAG##c, ZZ, BITS, 0, "lsr z0." #SZ ", z1." #SZ ", #1")                                          \
    X(TAG##d, ZZ, BITS, 0, "lsr z0." #SZ ", z1." #SZ ", #" #BITS)                                     \
    X(TAG##e, ZZ, BITS, 0, "asr z0." #SZ ", z1." #SZ ", #1")                                          \
    X(TAG##f, ZZ, BITS, 0, "asr z0." #SZ ", z1." #SZ ", #" #BITS)                                     \
    X(TAG##g, ZDN, BITS, 0, "asrd z0." #SZ ", p0/m, z0." #SZ ", #1")                                  \
    X(TAG##h, ZDN, BITS, 0, "asrd z0." #SZ ", p0/m, z0." #SZ ", #3")                                  \
    X(TAG##i, ZDN, BITS, 0, "asrd z0." #SZ ", p0/m, z0." #SZ ", #" #BITS)
#define IMM_SHIFT(X) SHIFTS(X, sb, b, 8, 7) SHIFTS(X, sh, h, 16, 15) SHIFTS(X, ss, s, 32, 31) SHIFTS(X, sd, d, 64, 63)
#define FPI(X, TAG, OP, SZ, BITS, LOW, HIGH)                                                           \
    X(TAG##a, ZDN, BITS, 1, OP " z0." #SZ ", p0/m, z0." #SZ ", #" LOW)                                \
    X(TAG##b, ZDN, BITS, 1, OP " z0." #SZ ", p0/m, z0." #SZ ", #" HIGH)
#define FPI_SIZE(X, T, SZ, BITS)                                                                       \
    FPI(X, T##1, "fadd", SZ, BITS, "0.5", "1.0") FPI(X, T##2, "fsub", SZ, BITS, "0.5", "1.0")         \
    FPI(X, T##3, "fmul", SZ, BITS, "0.5", "2.0") FPI(X, T##4, "fsubr", SZ, BITS, "0.5", "1.0")        \
    FPI(X, T##5, "fmaxnm", SZ, BITS, "0.0", "1.0") FPI(X, T##6, "fminnm", SZ, BITS, "0.0", "1.0")     \
    FPI(X, T##7, "fmax", SZ, BITS, "0.0", "1.0") FPI(X, T##8, "fmin", SZ, BITS, "0.0", "1.0")
#define FCM0(X, TAG, SZ, BITS)                                                                         \
    X(TAG##1, PZ, BITS, 1, "fcmge p2." #SZ ", p0/z, z1." #SZ ", #0.0")                                \
    X(TAG##2, PZ, BITS, 1, "fcmgt p2." #SZ ", p0/z, z1." #SZ ", #0.0")                                \
    X(TAG##3, PZ, BITS, 1, "fcmlt p2." #SZ ", p0/z, z1." #SZ ", #0.0")                                \
    X(TAG##4, PZ, BITS, 1, "fcmle p2." #SZ ", p0/z, z1." #SZ ", #0.0")                                \
    X(TAG##5, PZ, BITS, 1, "fcmeq p2." #SZ ", p0/z, z1." #SZ ", #0.0")                                \
    X(TAG##6, PZ, BITS, 1, "fcmne p2." #SZ ", p0/z, z1." #SZ ", #0.0")
#define FMOVS(X, TAG, SZ, BITS)                                                                        \
    X(TAG##1, ZZ, BITS, 0, "fmov z0." #SZ ", #2.0") X(TAG##2, ZZ, BITS, 0, "fmov z0." #SZ ", #-0.125") \
    X(TAG##3, ZDN, BITS, 0, "fmov z0." #SZ ", p0/m, #1.5")                                            \
    X(TAG##4, ZDN, BITS, 0, "fmov z0." #SZ ", p0/m, #31.0")
#define IMM_FP(X)                                                                                      \
    FPI_SIZE(X, fh, h, 16) FPI_SIZE(X, fs, s, 32) FPI_SIZE(X, fd, d, 64)                              \
    FCM0(X, ch, h, 16) FCM0(X, cs, s, 32) FCM0(X, cd, d, 64)                                          \
    FMOVS(X, mh, h, 16) FMOVS(X, ms, s, 32) FMOVS(X, md, d, 64)

#define IMM_DEFINE(TAG, SHAPE, BITS, FP, INSN) SHAPE(TAG, INSN)
IMM_INT(IMM_DEFINE)
IMM_SHIFT(IMM_DEFINE)
IMM_FP(IMM_DEFINE)

static void run_immf(const char *insn, imm_fn fn, unsigned bits, int fp) {
    const uint64_t *tab = bits == 16 ? ftab_h : bits == 32 ? ftab_s : ftab_d;
    unsigned ntab = bits == 16 ? NTAB(ftab_h) : bits == 32 ? NTAB(ftab_s) : NTAB(ftab_d);
    digest_t dg;
    fnv_init(&dg);
    for (unsigned i = 0; i < ITERS; i++) {
        uint8_t n[16] __attribute__((aligned(16))), d[16] __attribute__((aligned(16))), pg[2] __attribute__((aligned(2)));
        if (fp)
            for (unsigned e = 0; e < 128 / bits; e++) put_lane(n, e, bits, gen_lane(tab, ntab, bits, 1));
        else
            gen_vec(n);
        gen_pred(pg);
        uint64_t fpcr = fp ? cvt_fpcr(i % CVT_COMBOS) : 0, fpsr = 0;
        memset(d, 0, sizeof d);
        fn(d, n, pg, fpcr, &fpsr);
        uint8_t fl = (uint8_t)fpsr;
        fnv_bytes(&dg, d, 16);
        fnv_bytes(&dg, &fl, 1);
        if (i < DETAIL) {
            printf("  %s i=%u fpcr=%08x", insn, i, (unsigned)fpcr);
            print_hex("n", n, 16);
            print_hex("pg", pg, 2);
            print_hex("d", d, 16);
            printf(" fpsr=%02x\n", fl);
        }
    }
    printf("%s n=%u fnv=%016" PRIx64 "\n", insn, ITERS, dg.h);
    total_cases += ITERS;
}

static void run_immediate_forms(void) {
#define IMM_CALL(TAG, SHAPE, BITS, FP, INSN) run_immf(INSN, TAG, BITS, FP);
    IMM_INT(IMM_CALL)
    IMM_SHIFT(IMM_CALL)
    IMM_FP(IMM_CALL)
}

/* ---- element counts on vectors and general registers ------------------------------------------------- */

#define COUNT_ITERS 200

typedef void (*countv_fn)(uint8_t *, const uint8_t *);
typedef uint64_t (*countx_fn)(uint64_t);

#define COUNT_VEC(X)                                                                                     \
    X(n00, 16, "inch z0.h") X(n01, 16, "inch z0.h, vl3, mul #16") X(n02, 32, "incw z0.s")                \
    X(n03, 32, "incw z0.s, pow2, mul #5") X(n04, 64, "incd z0.d")                                        \
    X(n05, 64, "incd z0.d, all, mul #16") X(n06, 16, "dech z0.h")                                        \
    X(n07, 16, "dech z0.h, mul3, mul #3") X(n08, 32, "decw z0.s")                                        \
    X(n09, 32, "decw z0.s, mul4, mul #2") X(n10, 64, "decd z0.d") X(n11, 64, "decd z0.d, #14")           \
    X(n12, 16, "sqinch z0.h") X(n13, 16, "sqinch z0.h, mul3, mul #16") X(n14, 32, "sqincw z0.s")         \
    X(n15, 32, "sqincw z0.s, vl1, mul #3") X(n16, 64, "sqincd z0.d")                                     \
    X(n17, 64, "sqincd z0.d, vl2, mul #7") X(n18, 16, "uqinch z0.h") X(n19, 16, "uqinch z0.h, vl7")      \
    X(n20, 32, "uqincw z0.s") X(n21, 32, "uqincw z0.s, all, mul #16") X(n22, 64, "uqincd z0.d")          \
    X(n23, 64, "uqincd z0.d, pow2") X(n24, 16, "sqdech z0.h") X(n25, 16, "sqdech z0.h, vl8, mul #9")     \
    X(n26, 32, "sqdecw z0.s") X(n27, 32, "sqdecw z0.s, vl32") X(n28, 64, "sqdecd z0.d")                  \
    X(n29, 64, "sqdecd z0.d, mul4, mul #16") X(n30, 16, "uqdech z0.h")                                   \
    X(n31, 16, "uqdech z0.h, pow2, mul #15") X(n32, 32, "uqdecw z0.s")                                   \
    X(n33, 32, "uqdecw z0.s, vl4, mul #11") X(n34, 64, "uqdecd z0.d")                                    \
    X(n35, 64, "uqdecd z0.d, mul3")

#define COUNT_SCALAR(X)                                                                                  \
    X(x00, "sqincb %0") X(x01, "sqincb %0, %w0, all, mul #16") X(x02, "sqinch %0, vl64")                 \
    X(x03, "sqinch %0, %w0, pow2, mul #3") X(x04, "sqincw %0, vl5, mul #2")                              \
    X(x05, "sqincw %0, %w0, #19, mul #4") X(x06, "sqincd %0, mul3") X(x07, "sqincd %0, %w0, mul4")       \
    X(x08, "uqincb %0") X(x09, "uqincb %w0, all, mul #16") X(x10, "uqinch %0, vl64")                     \
    X(x11, "uqinch %w0, pow2, mul #3") X(x12, "uqincw %0, vl5, mul #2")                                  \
    X(x13, "uqincw %w0, #19, mul #4") X(x14, "uqincd %0, mul3") X(x15, "uqincd %w0, mul4")               \
    X(x16, "sqdecb %0") X(x17, "sqdecb %0, %w0, all, mul #16") X(x18, "sqdech %0, vl64")                 \
    X(x19, "sqdech %0, %w0, pow2, mul #3") X(x20, "sqdecw %0, vl5, mul #2")                              \
    X(x21, "sqdecw %0, %w0, #19, mul #4") X(x22, "sqdecd %0, mul3") X(x23, "sqdecd %0, %w0, mul4")       \
    X(x24, "uqdecb %0") X(x25, "uqdecb %w0, all, mul #16") X(x26, "uqdech %0, vl64")                     \
    X(x27, "uqdech %w0, pow2, mul #3") X(x28, "uqdecw %0, vl5, mul #2")                                  \
    X(x29, "uqdecw %w0, #19, mul #4") X(x30, "uqdecd %0, mul3") X(x31, "uqdecd %w0, mul4")

#define COUNTV_DEF(TAG, BITS, INSN)                                                                    \
    static void TAG(uint8_t *d, const uint8_t *n) {                                                    \
        __asm__ volatile(SVE_DIR "ldr q0, [%1]\n\t" INSN "\n\tstr q0, [%0]" :: "r"(d), "r"(n)          \
                         : "v0", "memory");                                                            \
    }
/* INSN names the register as %0 (X) or %w0 (W). */
#define COUNTX_DEF(TAG, INSN)                                                                          \
    static uint64_t TAG(uint64_t x) {                                                                  \
        __asm__ volatile(SVE_DIR INSN : "+r"(x));                                                      \
        return x;                                                                                      \
    }
COUNT_VEC(COUNTV_DEF)
COUNT_SCALAR(COUNTX_DEF)

/* A lane or register within 40 of zero, of the signed limits or of the unsigned limit. */
static uint64_t count_edge(unsigned bits) {
    uint64_t half = 1ULL << (bits - 1);
    uint64_t edges[4] = {0, half - 1, half, half + (half - 1)};
    return edges[rng() % 4] + rng() % 81 - 40;
}

static void run_countv(const char *insn, countv_fn fn, unsigned bits) {
    digest_t dg;
    fnv_init(&dg);
    for (unsigned i = 0; i < COUNT_ITERS; i++) {
        uint8_t n[16] __attribute__((aligned(16))), d[16] __attribute__((aligned(16)));
        for (unsigned e = 0; e < 128 / bits; e++) put_lane(n, e, bits, rng() % 4 == 0 ? rng() : count_edge(bits));
        fn(d, n);
        fnv_bytes(&dg, d, 16);
        if (i < DETAIL) {
            printf("  %s i=%u", insn, i);
            print_hex("n", n, 16);
            print_hex("d", d, 16);
            printf("\n");
        }
    }
    printf("%s n=%u fnv=%016" PRIx64 "\n", insn, COUNT_ITERS, dg.h);
    total_cases += COUNT_ITERS;
}

static void run_countx(const char *insn, countx_fn fn) {
    digest_t dg;
    fnv_init(&dg);
    for (unsigned i = 0; i < COUNT_ITERS; i++) {
        uint64_t x = count_edge(rng() % 2 ? 32 : 64);
        if (rng() % 2) x = (rng() << 32) | (uint32_t)x; /* a W operand ignores the upper half */
        uint64_t r = fn(x);
        uint8_t out[8];
        put_lane(out, 0, 64, r);
        fnv_bytes(&dg, out, 8);
        if (i < DETAIL) printf("  %s i=%u x=%016" PRIx64 " r=%016" PRIx64 "\n", insn, i, x, r);
    }
    printf("%s n=%u fnv=%016" PRIx64 "\n", insn, COUNT_ITERS, dg.h);
    total_cases += COUNT_ITERS;
}

static void run_element_counts(void) {
#define COUNTV_CALL(TAG, BITS, INSN) run_countv(INSN, TAG, BITS);
#define COUNTX_CALL(TAG, INSN) run_countx(INSN, TAG);
    COUNT_VEC(COUNTV_CALL)
    COUNT_SCALAR(COUNTX_CALL)
}

/* ---- predicated data processing: z0 is Zdn (kept where inactive), z1 the other operand ------------- */

#define DATA_ITERS 400

typedef void (*data_fn)(uint8_t *d, const uint8_t *pg, const uint8_t *init, const uint8_t *n);

#define DATA_DEF(NAME, INSN)                                                                           \
    static void NAME(uint8_t *d, const uint8_t *pg, const uint8_t *init, const uint8_t *n) {           \
        __asm__ volatile(SVE2_DIR "ldr p0, [%1]\n\tldr q0, [%2]\n\tldr q1, [%3]\n\t" INSN               \
                         "\n\tstr q0, [%0]" :: "r"(d), "r"(pg), "r"(init), "r"(n)                      \
                         : "p0", "v0", "v1", "cc", "memory");                                          \
    }

/* `small` is a lane width in bytes: every other input then holds small values in the lanes of z1 (shift amounts,
 * divisors). */
static void run_data(const char *insn, data_fn fn, unsigned small) {
    digest_t dg;
    fnv_init(&dg);
    for (unsigned i = 0; i < DATA_ITERS; i++) {
        uint8_t init[16] __attribute__((aligned(16))), n[16] __attribute__((aligned(16))),
            d[16] __attribute__((aligned(16))), pg[2];
        gen_vec(init);
        gen_vec(n);
        if (small && i % 2)
            for (unsigned e = 0; e < 16 / small; e++) put_lane(n, e, 8 * small, rng() % (8 * small + 4));
        gen_pred(pg);
        if (i % 8 == 0) put16(pg, 0xFFFF);
        fn(d, pg, init, n);
        fnv_bytes(&dg, d, 16);
        if (i < DETAIL) {
            printf("  %s i=%u", insn, i);
            print_hex("pg", pg, 2);
            print_hex("n", n, 16);
            print_hex("d", d, 16);
            printf("\n");
        }
    }
    printf("%s n=%u fnv=%016" PRIx64 "\n", insn, DATA_ITERS, dg.h);
    total_cases += DATA_ITERS;
}

/* The lane width in bytes of the last operand of "op z0.T, p0/m, z0.T, z1.T", so that z1 holds small values too. */
static unsigned operand_lane_bytes(const char *insn) {
    switch (insn[strlen(insn) - 1]) {
    case 'b': return 1;
    case 'h': return 2;
    case 's': return 4;
    default: return 8;
    }
}

#define UN(X, OP, T) X(OP##_##T, #OP " z0." #T ", p0/m, z1." #T)
#define UNARY_ALL(X)                                                                                   \
    UN(X, sxtb, h) UN(X, sxtb, s) UN(X, sxtb, d) UN(X, uxtb, h) UN(X, uxtb, s) UN(X, uxtb, d)         \
    UN(X, sxth, s) UN(X, sxth, d) UN(X, uxth, s) UN(X, uxth, d) UN(X, sxtw, d) UN(X, uxtw, d)         \
    UN(X, cls, b) UN(X, cls, h) UN(X, cls, s) UN(X, cls, d) UN(X, clz, b) UN(X, clz, h)               \
    UN(X, clz, s) UN(X, clz, d) UN(X, cnt, b) UN(X, cnt, h) UN(X, cnt, s) UN(X, cnt, d)               \
    UN(X, cnot, b) UN(X, cnot, h) UN(X, cnot, s) UN(X, cnot, d) UN(X, not, b) UN(X, not, h)           \
    UN(X, not, s) UN(X, not, d) UN(X, revb, h) UN(X, revb, s) UN(X, revb, d) UN(X, revh, s)           \
    UN(X, revh, d) UN(X, revw, d) UN(X, rbit, b) UN(X, rbit, h) UN(X, rbit, s) UN(X, rbit, d)
UNARY_ALL(DATA_DEF)

static void run_predicated_unary(void) {
#define DATA_CALL(NAME, INSN) run_data(INSN, NAME, 0);
    UNARY_ALL(DATA_CALL)
}

#define SH(X, OP, T) X(OP##_##T, #OP " z0." #T ", p0/m, z0." #T ", z1." #T)
#define SHW(X, OP, T) X(OP##_wide_##T, #OP " z0." #T ", p0/m, z0." #T ", z1.d")
#define SHIFT_ALL(X)                                                                                   \
    SH(X, asr, b) SH(X, asr, h) SH(X, asr, s) SH(X, asr, d) SH(X, lsr, b) SH(X, lsr, h)               \
    SH(X, lsr, s) SH(X, lsr, d) SH(X, lsl, b) SH(X, lsl, h) SH(X, lsl, s) SH(X, lsl, d)               \
    SH(X, asrr, b) SH(X, asrr, h) SH(X, asrr, s) SH(X, asrr, d) SH(X, lsrr, b) SH(X, lsrr, h)         \
    SH(X, lsrr, s) SH(X, lsrr, d) SH(X, lslr, b) SH(X, lslr, h) SH(X, lslr, s) SH(X, lslr, d)
#define SHIFT_WIDE_ALL(X)                                                                              \
    SHW(X, asr, b) SHW(X, asr, h) SHW(X, asr, s) SHW(X, lsr, b) SHW(X, lsr, h) SHW(X, lsr, s)         \
    SHW(X, lsl, b) SHW(X, lsl, h) SHW(X, lsl, s)
SHIFT_ALL(DATA_DEF)
SHIFT_WIDE_ALL(DATA_DEF)

static void run_predicated_shifts(void) {
#define SHIFT_CALL(NAME, INSN) run_data(INSN, NAME, operand_lane_bytes(INSN));
    SHIFT_ALL(SHIFT_CALL)
#define SHIFT_WIDE_CALL(NAME, INSN) run_data(INSN, NAME, 8);
    SHIFT_WIDE_ALL(SHIFT_WIDE_CALL)
}

#define DIVIDE_ALL(X)                                                                                  \
    SH(X, sdiv, s) SH(X, sdiv, d) SH(X, udiv, s) SH(X, udiv, d) SH(X, sdivr, s) SH(X, sdivr, d)       \
    SH(X, udivr, s) SH(X, udivr, d) SH(X, subr, b) SH(X, subr, h) SH(X, subr, s) SH(X, subr, d)       \
    SH(X, sabd, b) SH(X, sabd, h) SH(X, sabd, s) SH(X, sabd, d) SH(X, uabd, b) SH(X, uabd, h)         \
    SH(X, uabd, s) SH(X, uabd, d) SH(X, smulh, b) SH(X, smulh, h) SH(X, smulh, s) SH(X, smulh, d)     \
    SH(X, umulh, b) SH(X, umulh, h) SH(X, umulh, s) SH(X, umulh, d)
DIVIDE_ALL(DATA_DEF)

static void run_predicated_divides(void) {
#define DIVIDE_CALL(NAME, INSN) run_data(INSN, NAME, operand_lane_bytes(INSN));
    DIVIDE_ALL(DIVIDE_CALL)
}

/* ---- load and broadcast ------------------------------------------------------------------------------ */

typedef void (*bcast_fn)(uint8_t *d, const uint8_t *pg, const uint8_t *base, int64_t index);

#define BCAST_DEF(NAME, INSN)                                                                          \
    static void NAME(uint8_t *d, const uint8_t *pg, const uint8_t *base, int64_t index) {              \
        __asm__ volatile(SVE_DIR "ldr p0, [%1]\n\t" INSN "\n\tstr q0, [%0]"                            \
                         :: "r"(d), "r"(pg), "r"(base), "r"(index) : "p0", "v0", "cc", "memory");      \
    }

static void run_bcast(const char *insn, bcast_fn fn) {
    static uint8_t src[2048] __attribute__((aligned(16)));
    digest_t dg;
    fnv_init(&dg);
    for (unsigned i = 0; i < sizeof src; i++) src[i] = (uint8_t)((i * 167 + 13) ^ (i >> 6));
    for (unsigned i = 0; i < DATA_ITERS; i++) {
        uint8_t d[16] __attribute__((aligned(16))), pg[2];
        const uint8_t *base = src + 512 + rng() % 128;
        int64_t index = (int64_t)(rng() % 64) - 32;
        gen_pred(pg);
        if (i % 8 == 0) put16(pg, 0xFFFF);
        fn(d, pg, base, index);
        fnv_bytes(&dg, d, 16);
        if (i < DETAIL) {
            printf("  %s i=%u", insn, i);
            print_hex("pg", pg, 2);
            print_hex("d", d, 16);
            printf("\n");
        }
    }
    printf("%s n=%u fnv=%016" PRIx64 "\n", insn, DATA_ITERS, dg.h);
    total_cases += DATA_ITERS;
}

#define BC(X, N, OP, T, IMM) X(N, OP " {z0." T "}, p0/z, [%2, #" IMM "]")
#define BQ(X, N, OP, T, ADDR) X(N, OP " {z0." T "}, p0/z, [" ADDR "]")
#define BCAST_ALL(X)                                                                                   \
    BC(X, ld1rb_b, "ld1rb", "b", "63") BC(X, ld1rb_h, "ld1rb", "h", "0") BC(X, ld1rb_s, "ld1rb", "s", "5") \
    BC(X, ld1rb_d, "ld1rb", "d", "1") BC(X, ld1rh_h, "ld1rh", "h", "126") BC(X, ld1rh_s, "ld1rh", "s", "2") \
    BC(X, ld1rh_d, "ld1rh", "d", "0") BC(X, ld1rw_s, "ld1rw", "s", "252") BC(X, ld1rw_d, "ld1rw", "d", "4") \
    BC(X, ld1rd_d, "ld1rd", "d", "504") BC(X, ld1rsb_h, "ld1rsb", "h", "3") BC(X, ld1rsb_s, "ld1rsb", "s", "0") \
    BC(X, ld1rsb_d, "ld1rsb", "d", "7") BC(X, ld1rsh_s, "ld1rsh", "s", "6") BC(X, ld1rsh_d, "ld1rsh", "d", "8") \
    BC(X, ld1rsw_d, "ld1rsw", "d", "12")                                                               \
    BQ(X, ld1rqb_i, "ld1rqb", "b", "%2, #-128") BQ(X, ld1rqh_i, "ld1rqh", "h", "%2, #112")             \
    BQ(X, ld1rqw_i, "ld1rqw", "s", "%2, #16") BQ(X, ld1rqd_i, "ld1rqd", "d", "%2")                     \
    BQ(X, ld1rqb_r, "ld1rqb", "b", "%2, %3") BQ(X, ld1rqh_r, "ld1rqh", "h", "%2, %3, lsl #1")          \
    BQ(X, ld1rqw_r, "ld1rqw", "s", "%2, %3, lsl #2") BQ(X, ld1rqd_r, "ld1rqd", "d", "%2, %3, lsl #3")
BCAST_ALL(BCAST_DEF)

static void run_load_broadcast(void) {
#define BCAST_CALL(NAME, INSN) run_bcast(#NAME, NAME);
    BCAST_ALL(BCAST_CALL)
}

/* ---- multi-register loads and stores: z0 to z3 --------------------------------------------------- */

/* The memory cases fill and hash their buffers a word at a time: byte at a time they would dominate the run. */
static void fill_words(uint8_t *buf, size_t n) {
    for (size_t b = 0; b < n; b += 8) {
        uint64_t w = rng();
        memcpy(buf + b, &w, 8);
    }
}

static void fnv_words(digest_t *d, const uint8_t *p, size_t n) {
    for (size_t b = 0; b < n; b += 8) {
        uint64_t w;
        memcpy(&w, p + b, 8);
        d->h ^= w;
        d->h *= 0x100000001b3ULL;
    }
}

typedef void (*multi_fn)(uint8_t *regs, const uint8_t *pg, uint8_t *base, int64_t index);

#define MULTI_DEF(NAME, INSN)                                                                          \
    static void NAME(uint8_t *regs, const uint8_t *pg, uint8_t *base, int64_t index) {                 \
        __asm__ volatile(SVE_DIR "ldr p0, [%1]\n\t"                                                    \
                         "ldr z0, [%0]\n\tldr z1, [%0, #1, mul vl]\n\tldr z2, [%0, #2, mul vl]\n\t"   \
                         "ldr z3, [%0, #3, mul vl]\n\t" INSN "\n\t"                                    \
                         "str z0, [%0]\n\tstr z1, [%0, #1, mul vl]\n\tstr z2, [%0, #2, mul vl]\n\t"   \
                         "str z3, [%0, #3, mul vl]"                                                    \
                         :: "r"(regs), "r"(pg), "r"(base), "r"(index)                                  \
                         : "p0", "v0", "v1", "v2", "v3", "cc", "memory");                              \
    }

/* Loads and stores alike: the registers and the whole buffer are hashed afterwards. */
static void run_multi(const char *insn, multi_fn fn) {
    static uint8_t buf[2048] __attribute__((aligned(16)));
    digest_t dg;
    fnv_init(&dg);
    for (unsigned i = 0; i < DATA_ITERS; i++) {
        uint8_t regs[64] __attribute__((aligned(16))), pg[2];
        uint8_t *base = buf + 1024 + rng() % 64;
        int64_t index = (int64_t)(rng() % 64) - 32;
        for (unsigned r = 0; r < 4; r++) gen_vec(regs + 16 * r);
        fill_words(buf, sizeof buf);
        gen_pred(pg);
        if (i % 8 == 0) put16(pg, 0xFFFF);
        fn(regs, pg, base, index);
        fnv_bytes(&dg, regs, sizeof regs);
        fnv_words(&dg, buf, sizeof buf);
        if (i < DETAIL) {
            printf("  %s i=%u", insn, i);
            print_hex("pg", pg, 2);
            print_hex("regs", regs, 16);
            printf("\n");
        }
    }
    printf("%s n=%u fnv=%016" PRIx64 "\n", insn, DATA_ITERS, dg.h);
    total_cases += DATA_ITERS;
}

#define M2(t) "{z0." t ", z1." t "}"
#define M3(t) "{z0." t ", z1." t ", z2." t "}"
#define M4(t) "{z0." t ", z1." t ", z2." t ", z3." t "}"
/* For each count and size: a load and a store with an immediate and with a register offset. */
#define MS(X, N, S, T, LSL, IMM)                                                                       \
    X(ld##N##S##_i, "ld" #N #S " " M##N(T) ", p0/z, [%2, #" IMM ", mul vl]")                          \
    X(ld##N##S##_r, "ld" #N #S " " M##N(T) ", p0/z, [%2, %3" LSL "]")                                 \
    X(st##N##S##_i, "st" #N #S " " M##N(T) ", p0, [%2, #" IMM ", mul vl]")                            \
    X(st##N##S##_r, "st" #N #S " " M##N(T) ", p0, [%2, %3" LSL "]")
#define MULTI_ALL(X)                                                                                   \
    MS(X, 2, b, "b", "", "-4") MS(X, 2, h, "h", ", lsl #1", "2") MS(X, 2, w, "s", ", lsl #2", "0")     \
    MS(X, 2, d, "d", ", lsl #3", "14") MS(X, 3, b, "b", "", "3") MS(X, 3, h, "h", ", lsl #1", "-24")   \
    MS(X, 3, w, "s", ", lsl #2", "0") MS(X, 3, d, "d", ", lsl #3", "-3") MS(X, 4, b, "b", "", "0")     \
    MS(X, 4, h, "h", ", lsl #1", "-32") MS(X, 4, w, "s", ", lsl #2", "4") MS(X, 4, d, "d", ", lsl #3", "8")
MULTI_ALL(MULTI_DEF)

/* The non-temporal forms move one register. The prefetches change nothing, wherever they point. */
#define NT1(X, S, T, LSL, IMM)                                                                         \
    X(ldnt1##S##_i, "ldnt1" #S " {z0." T "}, p0/z, [%2, #" IMM ", mul vl]")                            \
    X(ldnt1##S##_r, "ldnt1" #S " {z0." T "}, p0/z, [%2, %3" LSL "]")                                   \
    X(stnt1##S##_i, "stnt1" #S " {z0." T "}, p0, [%2, #" IMM ", mul vl]")                              \
    X(stnt1##S##_r, "stnt1" #S " {z0." T "}, p0, [%2, %3" LSL "]")
#define NT_ALL(X)                                                                                      \
    NT1(X, b, "b", "", "-8") NT1(X, h, "h", ", lsl #1", "7") NT1(X, w, "s", ", lsl #2", "-1")          \
    NT1(X, d, "d", ", lsl #3", "3")                                                                    \
    X(prf_then_ld1b, "prfb pldl1keep, p0, [%2]\n\tprfw pstl2strm, p0, [%2, %3, lsl #2]\n\t"            \
      "prfd pldl3keep, p0, [%2, #-1, mul vl]\n\tprfh pldl1strm, p0, [z0.s]\n\tld1b {z0.b}, p0/z, [%2]")
NT_ALL(MULTI_DEF)

static void run_multi_register(void) {
#define MULTI_CALL(NAME, INSN) run_multi(#NAME, NAME);
    MULTI_ALL(MULTI_CALL)
    NT_ALL(MULTI_CALL)
}

/* ---- unpredicated multiplies, saturating arithmetic and the SVE2 table lookups ----------------------- */

#define VB(X, OP, T) X(OP##_##T##_vectors, #OP " z0." #T ", z0." #T ", z1." #T)
#define VECTORS_ALL(X)                                                                                 \
    VB(X, mul, b) VB(X, mul, h) VB(X, mul, s) VB(X, mul, d) VB(X, smulh, b) VB(X, smulh, h)           \
    VB(X, smulh, s) VB(X, smulh, d) VB(X, umulh, b) VB(X, umulh, h) VB(X, umulh, s) VB(X, umulh, d)   \
    VB(X, sqadd, b) VB(X, sqadd, h) VB(X, sqadd, s) VB(X, sqadd, d) VB(X, uqadd, b) VB(X, uqadd, h)   \
    VB(X, uqadd, s) VB(X, uqadd, d) VB(X, sqsub, b) VB(X, sqsub, h) VB(X, sqsub, s) VB(X, sqsub, d)   \
    VB(X, uqsub, b) VB(X, uqsub, h) VB(X, uqsub, s) VB(X, uqsub, d)
#define TB(X, T)                                                                                       \
    X(tbl2_##T, "tbl z0." #T ", {z0." #T ", z1." #T "}, z1." #T)                                      \
    X(tbx_##T, "tbx z0." #T ", z1." #T ", z1." #T)
#define TABLES_ALL(X) TB(X, b) TB(X, h) TB(X, s) TB(X, d)
VECTORS_ALL(DATA_DEF)
TABLES_ALL(DATA_DEF)

static void run_vector_arithmetic(void) {
#define VECTORS_CALL(NAME, INSN) run_data(INSN, NAME, 0);
    VECTORS_ALL(VECTORS_CALL)
#define TABLES_CALL(NAME, INSN) run_data(INSN, NAME, operand_lane_bytes(INSN));
    TABLES_ALL(TABLES_CALL)
}

/* ---- copy a scalar into the active lanes, and predicate select ---------------------------------------- */

#define CP(X, T, R)                                                                                    \
    X(cpy_gpr_##T, "fmov x9, d1\n\tmov z0." #T ", p0/m, " R)                                           \
    X(cpy_fp_##T, "mov z0." #T ", p0/m, " #T "1")
#define COPIES_ALL(X) CP(X, b, "w9") CP(X, h, "w9") CP(X, s, "w9") CP(X, d, "x9")

#define COPY_DEF(NAME, INSN)                                                                           \
    static void NAME(uint8_t *d, const uint8_t *pg, const uint8_t *init, const uint8_t *n) {           \
        __asm__ volatile(SVE_DIR "ldr p0, [%1]\n\tldr q0, [%2]\n\tldr q1, [%3]\n\t" INSN               \
                         "\n\tstr q0, [%0]" :: "r"(d), "r"(pg), "r"(init), "r"(n)                      \
                         : "x9", "p0", "v0", "v1", "cc", "memory");                                    \
    }
COPIES_ALL(COPY_DEF)

static void psel(uint8_t *d, const uint8_t *pg, const uint8_t *n, const uint8_t *m) {
    __asm__ volatile(SVE_DIR "ldr p0, [%1]\n\tldr p1, [%2]\n\tldr p2, [%3]\n\tsel p3.b, p0, p1.b, p2.b\n\t"
                     "str p3, [%0]" :: "r"(d), "r"(pg), "r"(n), "r"(m) : "p0", "p1", "p2", "p3", "memory");
}

static void run_copies_and_selects(void) {
#define COPY_CALL(NAME, INSN) run_data(#NAME, NAME, 0);
    COPIES_ALL(COPY_CALL)
    digest_t dg;
    fnv_init(&dg);
    for (unsigned i = 0; i < ITERS; i++) {
        uint8_t pg[2], n[2], m[2], d[2];
        gen_pred(pg);
        gen_pred(n);
        gen_pred(m);
        psel(d, pg, n, m);
        fnv_bytes(&dg, d, 2);
    }
    printf("sel_predicate n=%u fnv=%016" PRIx64 "\n", ITERS, dg.h);
    total_cases += ITERS;
}

/* ---- SVE2 histogram and match ------------------------------------------------------------------------ */

#define HISTOGRAMS_ALL(X)                                                                              \
    X(histseg_b, "histseg z0.b, z1.b, z0.b")                                                           \
    X(histcnt_s, "histcnt z0.s, p0/z, z1.s, z0.s")                                                     \
    X(histcnt_d, "histcnt z0.d, p0/z, z1.d, z0.d")
HISTOGRAMS_ALL(DATA_DEF)

/* The predicate and the flags, over inputs with few distinct bytes so that lanes often match. */
typedef void (*match_fn)(uint8_t *d, const uint8_t *pg, const uint8_t *n, const uint8_t *m);

#define MATCH_DEF(NAME, INSN)                                                                          \
    static void NAME(uint8_t *d, const uint8_t *pg, const uint8_t *n, const uint8_t *m) {              \
        uint64_t flags;                                                                                \
        __asm__ volatile(SVE2_DIR "ldr p0, [%1]\n\tldr q0, [%2]\n\tldr q1, [%3]\n\t" INSN               \
                         "\n\tmrs %4, nzcv\n\tstr p1, [%0]" : "+r"(d), "+r"(pg), "+r"(n), "+r"(m),     \
                         "=&r"(flags) :: "p0", "p1", "v0", "v1", "cc", "memory");                      \
        d[2] = (uint8_t)(flags >> 28);                                                                 \
    }
#define MATCHES_ALL(X)                                                                                 \
    X(match_b, "match p1.b, p0/z, z0.b, z1.b") X(match_h, "match p1.h, p0/z, z0.h, z1.h")             \
    X(nmatch_b, "nmatch p1.b, p0/z, z0.b, z1.b") X(nmatch_h, "nmatch p1.h, p0/z, z0.h, z1.h")
MATCHES_ALL(MATCH_DEF)

static void gen_few(uint8_t *out) {
    static const uint8_t values[] = {0x00, 0x41, 0x82, 0x41, 0x00, 0x07};
    for (int i = 0; i < 16; i++) out[i] = values[rng() % sizeof values];
}

static void run_match(const char *insn, match_fn fn) {
    digest_t dg;
    fnv_init(&dg);
    for (unsigned i = 0; i < ITERS; i++) {
        uint8_t n[16] __attribute__((aligned(16))), m[16] __attribute__((aligned(16))), d[3], pg[2];
        gen_few(n);
        gen_few(m);
        gen_pred(pg);
        fn(d, pg, n, m);
        fnv_bytes(&dg, d, 3);
    }
    printf("%s n=%u fnv=%016" PRIx64 "\n", insn, ITERS, dg.h);
    total_cases += ITERS;
}

static void run_histograms(void) {
#define HISTOGRAM_CALL(NAME, INSN)                                                                     \
    run_data(INSN, NAME, 0);
    HISTOGRAMS_ALL(HISTOGRAM_CALL)
#define MATCH_CALL(NAME, INSN) run_match(#NAME, NAME);
    MATCHES_ALL(MATCH_CALL)
}

/* ---- the last active element ------------------------------------------------------------------------- */

#define LS(X, OP, T, R)                                                                                \
    X(OP##_gpr_##T, "fmov x9, d0\n\t" #OP " " R "9, p0, z1." #T "\n\tfmov d0, x9")                    \
    X(OP##_fp_##T, #OP " " #T "0, p0, z1." #T)
#define CLS_(X, OP, T, R)                                                                              \
    X(OP##_gpr_##T, "fmov x9, d0\n\t" #OP " " R "9, p0, " R "9, z1." #T "\n\tfmov d0, x9")            \
    X(OP##_fp_##T, #OP " " #T "0, p0, " #T "0, z1." #T)                                               \
    X(OP##_vec_##T, #OP " z0." #T ", p0, z0." #T ", z1." #T)
#define LASTS_ALL(X)                                                                                   \
    LS(X, lasta, b, "w") LS(X, lasta, h, "w") LS(X, lasta, s, "w") LS(X, lasta, d, "x")               \
    LS(X, lastb, b, "w") LS(X, lastb, h, "w") LS(X, lastb, s, "w") LS(X, lastb, d, "x")               \
    CLS_(X, clasta, b, "w") CLS_(X, clasta, h, "w") CLS_(X, clasta, s, "w") CLS_(X, clasta, d, "x")   \
    CLS_(X, clastb, b, "w") CLS_(X, clastb, h, "w") CLS_(X, clastb, s, "w") CLS_(X, clastb, d, "x")
LASTS_ALL(COPY_DEF)

static void run_last_elements(void) {
#define LAST_CALL(NAME, INSN) run_data(#NAME, NAME, 0);
    LASTS_ALL(LAST_CALL)
}

/* ---- gather loads and scatter stores ------------------------------------------------------------------ */

typedef void (*gather_fn)(uint8_t *d, const uint8_t *pg, uint8_t *base, const uint8_t *offsets);

/* z0 is loaded from, or stored to, the addresses that z1 gives. */
#define GATHER_DEF(NAME, INSN)                                                                         \
    static void NAME(uint8_t *d, const uint8_t *pg, uint8_t *base, const uint8_t *offsets) {           \
        __asm__ volatile(SVE_DIR "ldr p0, [%1]\n\tldr q0, [%0]\n\tldr q1, [%3]\n\t" INSN               \
                         "\n\tstr q0, [%0]" :: "r"(d), "r"(pg), "r"(base), "r"(offsets)                \
                         : "p0", "v0", "v1", "cc", "memory");                                          \
    }

/* What z1 holds: 32-bit offsets in 32-bit or 64-bit lanes, 64-bit offsets, or addresses in 32-bit or 64-bit lanes. */
enum gather_kind { OFFSETS32, OFFSETS32_UNSIGNED, OFFSETS32_IN_64, OFFSETS64, BASES32, BASES64 };

#define GATHER_BYTES 2048

/* A 32-bit lane holds an address only below 4 GiB, where a position-independent build's own data is not. */
static uint8_t *gather_buffer(void) {
    static uint8_t *buf;
    if (!buf) {
        void *p = mmap((void *)0x30000000, GATHER_BYTES, PROT_READ | PROT_WRITE,
                       MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED_NOREPLACE, -1, 0);
        if (p != (void *)0x30000000) {
            fprintf(stderr, "no buffer below 4 GiB for the gather cases\n");
            exit(1);
        }
        buf = p;
    }
    return buf;
}

static void run_gather(const char *insn, gather_fn fn, enum gather_kind kind) {
    uint8_t *buf = gather_buffer();
    digest_t dg;
    fnv_init(&dg);
    for (unsigned i = 0; i < DATA_ITERS; i++) {
        uint8_t d[16] __attribute__((aligned(16))), offsets[16] __attribute__((aligned(16))), pg[2];
        uint8_t *base = buf + 512 + rng() % 32;
        /* Every other input also has negative offsets, except where they are zero-extended. */
        int low = i % 2 && kind != OFFSETS32_UNSIGNED ? -48 : 0;
        fill_words(buf, GATHER_BYTES);
        for (unsigned e = 0; e < 4; e++) {
            uint32_t off = (uint32_t)(low + (int)(rng() % 96));
            if (kind == OFFSETS32 || kind == OFFSETS32_UNSIGNED) memcpy(offsets + 4 * e, &off, 4);
            if (kind == BASES32) {
                uint32_t address = (uint32_t)(uintptr_t)(base + off);
                memcpy(offsets + 4 * e, &address, 4);
            }
        }
        for (unsigned e = 0; e < 2; e++) {
            int64_t off = low + (int)(rng() % 96);
            uint64_t lane = kind == OFFSETS32_IN_64 ? (rng() << 32) | (uint32_t)off
                            : kind == BASES64       ? (uint64_t)(uintptr_t)(base + off)
                                                    : (uint64_t)off;
            if (kind == OFFSETS32_IN_64 || kind == OFFSETS64 || kind == BASES64) put64(offsets + 8 * e, lane);
        }
        gen_vec(d);
        gen_pred(pg);
        if (i % 8 == 0) put16(pg, 0xFFFF);
        fn(d, pg, base, offsets);
        fnv_bytes(&dg, d, 16);
        fnv_words(&dg, buf, GATHER_BYTES);
        if (i < DETAIL) {
            printf("  %s i=%u", insn, i);
            print_hex("pg", pg, 2);
            print_hex("d", d, 16);
            printf("\n");
        }
    }
    printf("%s n=%u fnv=%016" PRIx64 "\n", insn, DATA_ITERS, dg.h);
    total_cases += DATA_ITERS;
}

/* A negative offset would be 4 GiB away when zero-extended, so the uxtw forms are listed apart. */
#define G(X, N, OP, T, ADDR) X(N, OP " {z0." T "}, p0/z, " ADDR)
#define P_(X, N, OP, T, ADDR) X(N, OP " {z0." T "}, p0, " ADDR)
#define SIGNED_OFFSETS32(X)                                                                            \
    G(X, ld1b_s_sx, "ld1b", "s", "[%2, z1.s, sxtw]") G(X, ld1sh_s_sx, "ld1sh", "s", "[%2, z1.s, sxtw #1]") \
    G(X, ld1w_s_sx, "ld1w", "s", "[%2, z1.s, sxtw #2]") P_(X, st1h_s_sx, "st1h", "s", "[%2, z1.s, sxtw #1]") \
    P_(X, st1w_s_sx, "st1w", "s", "[%2, z1.s, sxtw]")
#define SIGNED_OFFSETS32_IN_64(X)                                                                      \
    G(X, ld1sb_d_sx, "ld1sb", "d", "[%2, z1.d, sxtw]") G(X, ld1w_d_sx, "ld1w", "d", "[%2, z1.d, sxtw #2]") \
    G(X, ld1d_d_sx, "ld1d", "d", "[%2, z1.d, sxtw #3]") P_(X, st1d_d_sx, "st1d", "d", "[%2, z1.d, sxtw #3]") \
    P_(X, st1b_d_sx, "st1b", "d", "[%2, z1.d, sxtw]")
#define OFFSETS_64(X)                                                                                  \
    G(X, ld1h_d_l, "ld1h", "d", "[%2, z1.d]") G(X, ld1sw_d_l, "ld1sw", "d", "[%2, z1.d, lsl #2]")     \
    G(X, ld1d_d_l, "ld1d", "d", "[%2, z1.d, lsl #3]") P_(X, st1w_d_l, "st1w", "d", "[%2, z1.d]")      \
    P_(X, st1d_d_l, "st1d", "d", "[%2, z1.d, lsl #3]")
#define BASES_32(X)                                                                                    \
    G(X, ld1b_s_i, "ld1b", "s", "[z1.s]") G(X, ld1sh_s_i, "ld1sh", "s", "[z1.s, #62]")                \
    G(X, ld1w_s_i, "ld1w", "s", "[z1.s, #4]") P_(X, st1b_s_i, "st1b", "s", "[z1.s, #31]")             \
    P_(X, st1w_s_i, "st1w", "s", "[z1.s]")
#define BASES_64(X)                                                                                    \
    G(X, ld1sb_d_i, "ld1sb", "d", "[z1.d, #7]") G(X, ld1d_d_i, "ld1d", "d", "[z1.d, #8]")             \
    P_(X, st1h_d_i, "st1h", "d", "[z1.d, #2]") P_(X, st1d_d_i, "st1d", "d", "[z1.d]")
#define UNSIGNED_OFFSETS(X)                                                                            \
    G(X, ld1b_s_ux, "ld1b", "s", "[%2, z1.s, uxtw]") G(X, ld1h_s_ux, "ld1h", "s", "[%2, z1.s, uxtw #1]") \
    P_(X, st1b_s_ux, "st1b", "s", "[%2, z1.s, uxtw]")
/* LDNT1 and STNT1 add a scalar to each lane of z1, so the S forms read z1 as unsigned offsets. */
#define NT_32(X)                                                                                       \
    G(X, ldnt1b_s_nt, SVE2_DIR "ldnt1b", "s", "[z1.s, %2]")                                            \
    G(X, ldnt1sh_s_nt, SVE2_DIR "ldnt1sh", "s", "[z1.s, %2]")                                          \
    G(X, ldnt1w_s_nt, SVE2_DIR "ldnt1w", "s", "[z1.s, %2]")                                            \
    P_(X, stnt1h_s_nt, SVE2_DIR "stnt1h", "s", "[z1.s, %2]")                                           \
    P_(X, stnt1w_s_nt, SVE2_DIR "stnt1w", "s", "[z1.s, %2]")
#define NT_64(X)                                                                                       \
    G(X, ldnt1sb_d_nt, SVE2_DIR "ldnt1sb", "d", "[z1.d, %2]")                                          \
    G(X, ldnt1w_d_nt, SVE2_DIR "ldnt1w", "d", "[z1.d, %2]")                                            \
    G(X, ldnt1sw_d_nt, SVE2_DIR "ldnt1sw", "d", "[z1.d, %2]")                                          \
    G(X, ldnt1d_d_nt, SVE2_DIR "ldnt1d", "d", "[z1.d, %2]")                                            \
    P_(X, stnt1b_d_nt, SVE2_DIR "stnt1b", "d", "[z1.d, %2]")                                           \
    P_(X, stnt1d_d_nt, SVE2_DIR "stnt1d", "d", "[z1.d, %2]")
NT_32(GATHER_DEF)
NT_64(GATHER_DEF)
SIGNED_OFFSETS32(GATHER_DEF)
SIGNED_OFFSETS32_IN_64(GATHER_DEF)
OFFSETS_64(GATHER_DEF)
BASES_32(GATHER_DEF)
BASES_64(GATHER_DEF)
UNSIGNED_OFFSETS(GATHER_DEF)

static void run_gathers(void) {
#define GATHER_S(NAME, INSN) run_gather(#NAME, NAME, OFFSETS32);
    SIGNED_OFFSETS32(GATHER_S)
#define GATHER_U(NAME, INSN) run_gather(#NAME, NAME, OFFSETS32_UNSIGNED);
    UNSIGNED_OFFSETS(GATHER_U)
#define GATHER_W(NAME, INSN) run_gather(#NAME, NAME, OFFSETS32_IN_64);
    SIGNED_OFFSETS32_IN_64(GATHER_W)
#define GATHER_L(NAME, INSN) run_gather(#NAME, NAME, OFFSETS64);
    OFFSETS_64(GATHER_L)
#define GATHER_B32(NAME, INSN) run_gather(#NAME, NAME, BASES32);
    BASES_32(GATHER_B32)
#define GATHER_B64(NAME, INSN) run_gather(#NAME, NAME, BASES64);
    BASES_64(GATHER_B64)
    NT_32(GATHER_U)
    NT_64(GATHER_L)
}

/* ---- bitwise reductions ------------------------------------------------------------------------------- */

#define RD(X, OP, T) X(OP##_##T##_reduce, #OP " " #T "0, p0, z1." #T)
#define REDUCTIONS_ALL(X)                                                                              \
    RD(X, orv, b) RD(X, orv, h) RD(X, orv, s) RD(X, orv, d) RD(X, eorv, b) RD(X, eorv, h)             \
    RD(X, eorv, s) RD(X, eorv, d) RD(X, andv, b) RD(X, andv, h) RD(X, andv, s) RD(X, andv, d)
REDUCTIONS_ALL(DATA_DEF)

static void run_bit_reductions(void) {
#define REDUCTION_CALL(NAME, INSN) run_data(INSN, NAME, 0);
    REDUCTIONS_ALL(REDUCTION_CALL)
}

int main(void) {
    int64_t vl = read_vl();
    printf("VL=%lld\n", (long long)vl);
    if (vl != 16) return 0;

#define RUN_PERM(OP)                                                                                   \
    run_vbin(#OP, "b", vb_##OP);                                                                       \
    run_vbin(#OP, "h", vh_##OP);                                                                       \
    run_vbin(#OP, "s", vs_##OP);                                                                       \
    run_vbin(#OP, "d", vd_##OP);                                                                       \
    run_pbin(#OP, "b", pb_##OP);                                                                       \
    run_pbin(#OP, "h", ph_##OP);                                                                       \
    run_pbin(#OP, "s", ps_##OP);                                                                       \
    run_pbin(#OP, "d", pd_##OP);
    RUN_PERM(zip1)
    RUN_PERM(zip2)
    RUN_PERM(uzp1)
    RUN_PERM(uzp2)
    RUN_PERM(trn1)
    RUN_PERM(trn2)

    run_ext();

    run_tbl("b", 0, tbl_b);
    run_tbl("h", 1, tbl_h);
    run_tbl("s", 2, tbl_s);
    run_tbl("d", 3, tbl_d);

    run_vrev("b", vrev_b);
    run_vrev("h", vrev_h);
    run_vrev("s", vrev_s);
    run_vrev("d", vrev_d);
    run_prev("b", prev_b);
    run_prev("h", prev_h);
    run_prev("s", prev_s);
    run_prev("d", prev_d);

    run_unpack();

    run_predicate_instructions();

#define RUN_CVT(MN, D, S, SB, F) run_cvt(#MN, #D, #S, cvt_##MN##_##D##_##S, SB, F);
    RUN_CVT(scvtf, h, h, 16, 0) RUN_CVT(scvtf, h, s, 32, 0) RUN_CVT(scvtf, h, d, 64, 0)
    RUN_CVT(scvtf, s, s, 32, 0) RUN_CVT(scvtf, d, s, 32, 0) RUN_CVT(scvtf, s, d, 64, 0)
    RUN_CVT(scvtf, d, d, 64, 0)
    RUN_CVT(ucvtf, h, h, 16, 0) RUN_CVT(ucvtf, h, s, 32, 0) RUN_CVT(ucvtf, h, d, 64, 0)
    RUN_CVT(ucvtf, s, s, 32, 0) RUN_CVT(ucvtf, d, s, 32, 0) RUN_CVT(ucvtf, s, d, 64, 0)
    RUN_CVT(ucvtf, d, d, 64, 0)
    RUN_CVT(fcvtzs, h, h, 16, 1) RUN_CVT(fcvtzs, s, h, 16, 1) RUN_CVT(fcvtzs, d, h, 16, 1)
    RUN_CVT(fcvtzs, s, s, 32, 1) RUN_CVT(fcvtzs, d, s, 32, 1) RUN_CVT(fcvtzs, s, d, 64, 1)
    RUN_CVT(fcvtzs, d, d, 64, 1)
    RUN_CVT(fcvtzu, h, h, 16, 1) RUN_CVT(fcvtzu, s, h, 16, 1) RUN_CVT(fcvtzu, d, h, 16, 1)
    RUN_CVT(fcvtzu, s, s, 32, 1) RUN_CVT(fcvtzu, d, s, 32, 1) RUN_CVT(fcvtzu, s, d, 64, 1)
    RUN_CVT(fcvtzu, d, d, 64, 1)
    RUN_CVT(fcvt, h, s, 32, 1) RUN_CVT(fcvt, s, h, 16, 1) RUN_CVT(fcvt, h, d, 64, 1)
    RUN_CVT(fcvt, d, h, 16, 1) RUN_CVT(fcvt, s, d, 64, 1) RUN_CVT(fcvt, d, s, 32, 1)
    printf("cvt_cases=%" PRIu64 "\n", cvt_cases);


    run_mem("ld1b.b.r", 0, ld1b_b_r);
    run_mem("ld1b.b.m", 0, ld1b_b_m);
    run_mem("ld1b.b.p", 0, ld1b_b_p);
    run_mem("ld1b.h.r", 0, ld1b_h_r);
    run_mem("ld1b.h.m", 0, ld1b_h_m);
    run_mem("ld1b.h.p", 0, ld1b_h_p);
    run_mem("ld1b.s.r", 0, ld1b_s_r);
    run_mem("ld1b.s.m", 0, ld1b_s_m);
    run_mem("ld1b.s.p", 0, ld1b_s_p);
    run_mem("ld1b.d.r", 0, ld1b_d_r);
    run_mem("ld1b.d.m", 0, ld1b_d_m);
    run_mem("ld1b.d.p", 0, ld1b_d_p);
    run_mem("ld1sw.d.r", 0, ld1sw_d_r);
    run_mem("ld1sw.d.m", 0, ld1sw_d_m);
    run_mem("ld1sw.d.p", 0, ld1sw_d_p);
    run_mem("ld1h.h.r", 0, ld1h_h_r);
    run_mem("ld1h.h.m", 0, ld1h_h_m);
    run_mem("ld1h.h.p", 0, ld1h_h_p);
    run_mem("ld1h.s.r", 0, ld1h_s_r);
    run_mem("ld1h.s.m", 0, ld1h_s_m);
    run_mem("ld1h.s.p", 0, ld1h_s_p);
    run_mem("ld1h.d.r", 0, ld1h_d_r);
    run_mem("ld1h.d.m", 0, ld1h_d_m);
    run_mem("ld1h.d.p", 0, ld1h_d_p);
    run_mem("ld1sh.d.r", 0, ld1sh_d_r);
    run_mem("ld1sh.d.m", 0, ld1sh_d_m);
    run_mem("ld1sh.d.p", 0, ld1sh_d_p);
    run_mem("ld1sh.s.r", 0, ld1sh_s_r);
    run_mem("ld1sh.s.m", 0, ld1sh_s_m);
    run_mem("ld1sh.s.p", 0, ld1sh_s_p);
    run_mem("ld1w.s.r", 0, ld1w_s_r);
    run_mem("ld1w.s.m", 0, ld1w_s_m);
    run_mem("ld1w.s.p", 0, ld1w_s_p);
    run_mem("ld1w.d.r", 0, ld1w_d_r);
    run_mem("ld1w.d.m", 0, ld1w_d_m);
    run_mem("ld1w.d.p", 0, ld1w_d_p);
    run_mem("ld1sb.d.r", 0, ld1sb_d_r);
    run_mem("ld1sb.d.m", 0, ld1sb_d_m);
    run_mem("ld1sb.d.p", 0, ld1sb_d_p);
    run_mem("ld1sb.s.r", 0, ld1sb_s_r);
    run_mem("ld1sb.s.m", 0, ld1sb_s_m);
    run_mem("ld1sb.s.p", 0, ld1sb_s_p);
    run_mem("ld1sb.h.r", 0, ld1sb_h_r);
    run_mem("ld1sb.h.m", 0, ld1sb_h_m);
    run_mem("ld1sb.h.p", 0, ld1sb_h_p);
    run_mem("ld1d.d.r", 0, ld1d_d_r);
    run_mem("ld1d.d.m", 0, ld1d_d_m);
    run_mem("ld1d.d.p", 0, ld1d_d_p);
    run_mem("st1b.b.r", 1, st1b_b_r);
    run_mem("st1b.b.m", 1, st1b_b_m);
    run_mem("st1b.b.p", 1, st1b_b_p);
    run_mem("st1b.h.r", 1, st1b_h_r);
    run_mem("st1b.h.m", 1, st1b_h_m);
    run_mem("st1b.h.p", 1, st1b_h_p);
    run_mem("st1b.s.r", 1, st1b_s_r);
    run_mem("st1b.s.m", 1, st1b_s_m);
    run_mem("st1b.s.p", 1, st1b_s_p);
    run_mem("st1b.d.r", 1, st1b_d_r);
    run_mem("st1b.d.m", 1, st1b_d_m);
    run_mem("st1b.d.p", 1, st1b_d_p);
    run_mem("st1h.h.r", 1, st1h_h_r);
    run_mem("st1h.h.m", 1, st1h_h_m);
    run_mem("st1h.h.p", 1, st1h_h_p);
    run_mem("st1h.s.r", 1, st1h_s_r);
    run_mem("st1h.s.m", 1, st1h_s_m);
    run_mem("st1h.s.p", 1, st1h_s_p);
    run_mem("st1h.d.r", 1, st1h_d_r);
    run_mem("st1h.d.m", 1, st1h_d_m);
    run_mem("st1h.d.p", 1, st1h_d_p);
    run_mem("st1w.s.r", 1, st1w_s_r);
    run_mem("st1w.s.m", 1, st1w_s_m);
    run_mem("st1w.s.p", 1, st1w_s_p);
    run_mem("st1w.d.r", 1, st1w_d_r);
    run_mem("st1w.d.m", 1, st1w_d_m);
    run_mem("st1w.d.p", 1, st1w_d_p);
    run_mem("st1d.d.r", 1, st1d_d_r);
    run_mem("st1d.d.m", 1, st1d_d_m);
    run_mem("st1d.d.p", 1, st1d_d_p);
    run_tern("eor3", "d", tern_eor3);
    run_tern("bcax", "d", tern_bcax);
    run_tern("bsl", "d", tern_bsl);
    run_tern("bsl1n", "d", tern_bsl1n);
    run_tern("bsl2n", "d", tern_bsl2n);
    run_tern("nbsl", "d", tern_nbsl);
    run_tern("saba", "b", aba_saba_b);
    run_tern("saba", "h", aba_saba_h);
    run_tern("saba", "s", aba_saba_s);
    run_tern("saba", "d", aba_saba_d);
    run_tern("uaba", "b", aba_uaba_b);
    run_tern("uaba", "h", aba_uaba_h);
    run_tern("uaba", "s", aba_uaba_s);
    run_tern("uaba", "d", aba_uaba_d);
    run_tern("shadd", "b", hv_shadd_b);
    run_tern("shadd", "h", hv_shadd_h);
    run_tern("shadd", "s", hv_shadd_s);
    run_tern("shadd", "d", hv_shadd_d);
    run_tern("uhadd", "b", hv_uhadd_b);
    run_tern("uhadd", "h", hv_uhadd_h);
    run_tern("uhadd", "s", hv_uhadd_s);
    run_tern("uhadd", "d", hv_uhadd_d);
    run_tern("shsub", "b", hv_shsub_b);
    run_tern("shsub", "h", hv_shsub_h);
    run_tern("shsub", "s", hv_shsub_s);
    run_tern("shsub", "d", hv_shsub_d);
    run_tern("uhsub", "b", hv_uhsub_b);
    run_tern("uhsub", "h", hv_uhsub_h);
    run_tern("uhsub", "s", hv_uhsub_s);
    run_tern("uhsub", "d", hv_uhsub_d);
    run_tern("srhadd", "b", hv_srhadd_b);
    run_tern("srhadd", "h", hv_srhadd_h);
    run_tern("srhadd", "s", hv_srhadd_s);
    run_tern("srhadd", "d", hv_srhadd_d);
    run_tern("urhadd", "b", hv_urhadd_b);
    run_tern("urhadd", "h", hv_urhadd_h);
    run_tern("urhadd", "s", hv_urhadd_s);
    run_tern("urhadd", "d", hv_urhadd_d);
    run_tern("shsubr", "b", hv_shsubr_b);
    run_tern("shsubr", "h", hv_shsubr_h);
    run_tern("shsubr", "s", hv_shsubr_s);
    run_tern("shsubr", "d", hv_shsubr_d);
    run_tern("uhsubr", "b", hv_uhsubr_b);
    run_tern("uhsubr", "h", hv_uhsubr_h);
    run_tern("uhsubr", "s", hv_uhsubr_s);
    run_tern("uhsubr", "d", hv_uhsubr_d);
    run_tern("sqadd", "b", hv_sqadd_b);
    run_tern("sqadd", "h", hv_sqadd_h);
    run_tern("sqadd", "s", hv_sqadd_s);
    run_tern("sqadd", "d", hv_sqadd_d);
    run_tern("uqadd", "b", hv_uqadd_b);
    run_tern("uqadd", "h", hv_uqadd_h);
    run_tern("uqadd", "s", hv_uqadd_s);
    run_tern("uqadd", "d", hv_uqadd_d);
    run_tern("sqsub", "b", hv_sqsub_b);
    run_tern("sqsub", "h", hv_sqsub_h);
    run_tern("sqsub", "s", hv_sqsub_s);
    run_tern("sqsub", "d", hv_sqsub_d);
    run_tern("uqsub", "b", hv_uqsub_b);
    run_tern("uqsub", "h", hv_uqsub_h);
    run_tern("uqsub", "s", hv_uqsub_s);
    run_tern("uqsub", "d", hv_uqsub_d);
    run_tern("suqadd", "b", hv_suqadd_b);
    run_tern("suqadd", "h", hv_suqadd_h);
    run_tern("suqadd", "s", hv_suqadd_s);
    run_tern("suqadd", "d", hv_suqadd_d);
    run_tern("usqadd", "b", hv_usqadd_b);
    run_tern("usqadd", "h", hv_usqadd_h);
    run_tern("usqadd", "s", hv_usqadd_s);
    run_tern("usqadd", "d", hv_usqadd_d);
    run_tern("sqsubr", "b", hv_sqsubr_b);
    run_tern("sqsubr", "h", hv_sqsubr_h);
    run_tern("sqsubr", "s", hv_sqsubr_s);
    run_tern("sqsubr", "d", hv_sqsubr_d);
    run_tern("uqsubr", "b", hv_uqsubr_b);
    run_tern("uqsubr", "h", hv_uqsubr_h);
    run_tern("uqsubr", "s", hv_uqsubr_s);
    run_tern("uqsubr", "d", hv_uqsubr_d);
    run_tern("sqabs", "b", un_sqabs_b);
    run_tern("sqabs", "h", un_sqabs_h);
    run_tern("sqabs", "s", un_sqabs_s);
    run_tern("sqabs", "d", un_sqabs_d);
    run_tern("sqneg", "b", un_sqneg_b);
    run_tern("sqneg", "h", un_sqneg_h);
    run_tern("sqneg", "s", un_sqneg_s);
    run_tern("sqneg", "d", un_sqneg_d);
    run_tern("sqdmulh", "b", dm_sqdmulh_b);
    run_tern("sqdmulh", "h", dm_sqdmulh_h);
    run_tern("sqdmulh", "s", dm_sqdmulh_s);
    run_tern("sqdmulh", "d", dm_sqdmulh_d);
    run_tern("sqrdmulh", "b", dm_sqrdmulh_b);
    run_tern("sqrdmulh", "h", dm_sqrdmulh_h);
    run_tern("sqrdmulh", "s", dm_sqrdmulh_s);
    run_tern("sqrdmulh", "d", dm_sqrdmulh_d);
    run_tern("saddlb", "h", wa_saddlb_h);
    run_tern("saddlb", "s", wa_saddlb_s);
    run_tern("saddlb", "d", wa_saddlb_d);
    run_tern("saddlt", "h", wa_saddlt_h);
    run_tern("saddlt", "s", wa_saddlt_s);
    run_tern("saddlt", "d", wa_saddlt_d);
    run_tern("uaddlb", "h", wa_uaddlb_h);
    run_tern("uaddlb", "s", wa_uaddlb_s);
    run_tern("uaddlb", "d", wa_uaddlb_d);
    run_tern("uaddlt", "h", wa_uaddlt_h);
    run_tern("uaddlt", "s", wa_uaddlt_s);
    run_tern("uaddlt", "d", wa_uaddlt_d);
    run_tern("ssublb", "h", wa_ssublb_h);
    run_tern("ssublb", "s", wa_ssublb_s);
    run_tern("ssublb", "d", wa_ssublb_d);
    run_tern("ssublt", "h", wa_ssublt_h);
    run_tern("ssublt", "s", wa_ssublt_s);
    run_tern("ssublt", "d", wa_ssublt_d);
    run_tern("usublb", "h", wa_usublb_h);
    run_tern("usublb", "s", wa_usublb_s);
    run_tern("usublb", "d", wa_usublb_d);
    run_tern("usublt", "h", wa_usublt_h);
    run_tern("usublt", "s", wa_usublt_s);
    run_tern("usublt", "d", wa_usublt_d);
    run_tern("saddwb", "h", aw_saddwb_h);
    run_tern("saddwb", "s", aw_saddwb_s);
    run_tern("saddwb", "d", aw_saddwb_d);
    run_tern("saddwt", "h", aw_saddwt_h);
    run_tern("saddwt", "s", aw_saddwt_s);
    run_tern("saddwt", "d", aw_saddwt_d);
    run_tern("uaddwb", "h", aw_uaddwb_h);
    run_tern("uaddwb", "s", aw_uaddwb_s);
    run_tern("uaddwb", "d", aw_uaddwb_d);
    run_tern("uaddwt", "h", aw_uaddwt_h);
    run_tern("uaddwt", "s", aw_uaddwt_s);
    run_tern("uaddwt", "d", aw_uaddwt_d);
    run_tern("ssubwb", "h", aw_ssubwb_h);
    run_tern("ssubwb", "s", aw_ssubwb_s);
    run_tern("ssubwb", "d", aw_ssubwb_d);
    run_tern("ssubwt", "h", aw_ssubwt_h);
    run_tern("ssubwt", "s", aw_ssubwt_s);
    run_tern("ssubwt", "d", aw_ssubwt_d);
    run_tern("usubwb", "h", aw_usubwb_h);
    run_tern("usubwb", "s", aw_usubwb_s);
    run_tern("usubwb", "d", aw_usubwb_d);
    run_tern("usubwt", "h", aw_usubwt_h);
    run_tern("usubwt", "s", aw_usubwt_s);
    run_tern("usubwt", "d", aw_usubwt_d);
    run_tern("smullb", "h", wa_smullb_h);
    run_tern("smullb", "s", wa_smullb_s);
    run_tern("smullb", "d", wa_smullb_d);
    run_tern("smullt", "h", wa_smullt_h);
    run_tern("smullt", "s", wa_smullt_s);
    run_tern("smullt", "d", wa_smullt_d);
    run_tern("umullb", "h", wa_umullb_h);
    run_tern("umullb", "s", wa_umullb_s);
    run_tern("umullb", "d", wa_umullb_d);
    run_tern("umullt", "h", wa_umullt_h);
    run_tern("umullt", "s", wa_umullt_s);
    run_tern("umullt", "d", wa_umullt_d);
    run_tern("sabdlb", "h", wa_sabdlb_h);
    run_tern("sabdlb", "s", wa_sabdlb_s);
    run_tern("sabdlb", "d", wa_sabdlb_d);
    run_tern("sabdlt", "h", wa_sabdlt_h);
    run_tern("sabdlt", "s", wa_sabdlt_s);
    run_tern("sabdlt", "d", wa_sabdlt_d);
    run_tern("uabdlb", "h", wa_uabdlb_h);
    run_tern("uabdlb", "s", wa_uabdlb_s);
    run_tern("uabdlb", "d", wa_uabdlb_d);
    run_tern("uabdlt", "h", wa_uabdlt_h);
    run_tern("uabdlt", "s", wa_uabdlt_s);
    run_tern("uabdlt", "d", wa_uabdlt_d);
    run_tern("sqdmullb", "h", wa_sqdmullb_h);
    run_tern("sqdmullb", "s", wa_sqdmullb_s);
    run_tern("sqdmullb", "d", wa_sqdmullb_d);
    run_tern("pmullb", "h", pm_pmullb_h);
    run_tern("pmullb", "d", pm_pmullb_d);
    run_tern("pmullt", "h", pm_pmullt_h);
    run_tern("pmullt", "d", pm_pmullt_d);
    run_tern("sqdmullt", "h", wa_sqdmullt_h);
    run_tern("sqdmullt", "s", wa_sqdmullt_s);
    run_tern("sqdmullt", "d", wa_sqdmullt_d);
    run_tern("sabalb", "h", wb_sabalb_h);
    run_tern("sabalb", "s", wb_sabalb_s);
    run_tern("sabalb", "d", wb_sabalb_d);
    run_tern("sabalt", "h", wb_sabalt_h);
    run_tern("sabalt", "s", wb_sabalt_s);
    run_tern("sabalt", "d", wb_sabalt_d);
    run_tern("uabalb", "h", wb_uabalb_h);
    run_tern("uabalb", "s", wb_uabalb_s);
    run_tern("uabalb", "d", wb_uabalb_d);
    run_tern("uabalt", "h", wb_uabalt_h);
    run_tern("uabalt", "s", wb_uabalt_s);
    run_tern("uabalt", "d", wb_uabalt_d);
    run_tern("sqdmlalb", "h", wb_sqdmlalb_h);
    run_tern("sqdmlalb", "s", wb_sqdmlalb_s);
    run_tern("sqdmlalb", "d", wb_sqdmlalb_d);
    run_tern("sqdmlalt", "h", wb_sqdmlalt_h);
    run_tern("sqdmlalt", "s", wb_sqdmlalt_s);
    run_tern("sqdmlalt", "d", wb_sqdmlalt_d);
    run_tern("sqdmlslb", "h", wb_sqdmlslb_h);
    run_tern("sqdmlslb", "s", wb_sqdmlslb_s);
    run_tern("sqdmlslb", "d", wb_sqdmlslb_d);
    run_tern("sqdmlslt", "h", wb_sqdmlslt_h);
    run_tern("sqdmlslt", "s", wb_sqdmlslt_s);
    run_tern("sqdmlslt", "d", wb_sqdmlslt_d);
    run_tern("smlalb", "h", wb_smlalb_h);
    run_tern("smlalb", "s", wb_smlalb_s);
    run_tern("smlalb", "d", wb_smlalb_d);
    run_tern("smlalt", "h", wb_smlalt_h);
    run_tern("smlalt", "s", wb_smlalt_s);
    run_tern("smlalt", "d", wb_smlalt_d);
    run_tern("umlalb", "h", wb_umlalb_h);
    run_tern("umlalb", "s", wb_umlalb_s);
    run_tern("umlalb", "d", wb_umlalb_d);
    run_tern("umlalt", "h", wb_umlalt_h);
    run_tern("umlalt", "s", wb_umlalt_s);
    run_tern("umlalt", "d", wb_umlalt_d);
    run_tern("smlslb", "h", wb_smlslb_h);
    run_tern("smlslb", "s", wb_smlslb_s);
    run_tern("smlslb", "d", wb_smlslb_d);
    run_tern("smlslt", "h", wb_smlslt_h);
    run_tern("smlslt", "s", wb_smlslt_s);
    run_tern("smlslt", "d", wb_smlslt_d);
    run_tern("umlslb", "h", wb_umlslb_h);
    run_tern("umlslb", "s", wb_umlslb_s);
    run_tern("umlslb", "d", wb_umlslb_d);
    run_tern("umlslt", "h", wb_umlslt_h);
    run_tern("umlslt", "s", wb_umlslt_s);
    run_tern("umlslt", "d", wb_umlslt_d);
    run_shift("srshl", "b", hv_srshl_b, 1, 0);
    run_shift("srshl", "h", hv_srshl_h, 2, 0);
    run_shift("srshl", "s", hv_srshl_s, 4, 0);
    run_shift("srshl", "d", hv_srshl_d, 8, 0);
    run_shift("urshl", "b", hv_urshl_b, 1, 0);
    run_shift("urshl", "h", hv_urshl_h, 2, 0);
    run_shift("urshl", "s", hv_urshl_s, 4, 0);
    run_shift("urshl", "d", hv_urshl_d, 8, 0);
    run_shift("srshlr", "b", hv_srshlr_b, 1, 1);
    run_shift("srshlr", "h", hv_srshlr_h, 2, 1);
    run_shift("srshlr", "s", hv_srshlr_s, 4, 1);
    run_shift("srshlr", "d", hv_srshlr_d, 8, 1);
    run_shift("urshlr", "b", hv_urshlr_b, 1, 1);
    run_shift("urshlr", "h", hv_urshlr_h, 2, 1);
    run_shift("urshlr", "s", hv_urshlr_s, 4, 1);
    run_shift("urshlr", "d", hv_urshlr_d, 8, 1);
    run_shift("sqshl", "b", hv_sqshl_b, 1, 0);
    run_shift("sqshl", "h", hv_sqshl_h, 2, 0);
    run_shift("sqshl", "s", hv_sqshl_s, 4, 0);
    run_shift("sqshl", "d", hv_sqshl_d, 8, 0);
    run_shift("uqshl", "b", hv_uqshl_b, 1, 0);
    run_shift("uqshl", "h", hv_uqshl_h, 2, 0);
    run_shift("uqshl", "s", hv_uqshl_s, 4, 0);
    run_shift("uqshl", "d", hv_uqshl_d, 8, 0);
    run_shift("sqrshl", "b", hv_sqrshl_b, 1, 0);
    run_shift("sqrshl", "h", hv_sqrshl_h, 2, 0);
    run_shift("sqrshl", "s", hv_sqrshl_s, 4, 0);
    run_shift("sqrshl", "d", hv_sqrshl_d, 8, 0);
    run_shift("uqrshl", "b", hv_uqrshl_b, 1, 0);
    run_shift("uqrshl", "h", hv_uqrshl_h, 2, 0);
    run_shift("uqrshl", "s", hv_uqrshl_s, 4, 0);
    run_shift("uqrshl", "d", hv_uqrshl_d, 8, 0);
    run_shift("sqshlr", "b", hv_sqshlr_b, 1, 1);
    run_shift("sqshlr", "h", hv_sqshlr_h, 2, 1);
    run_shift("sqshlr", "s", hv_sqshlr_s, 4, 1);
    run_shift("sqshlr", "d", hv_sqshlr_d, 8, 1);
    run_shift("uqshlr", "b", hv_uqshlr_b, 1, 1);
    run_shift("uqshlr", "h", hv_uqshlr_h, 2, 1);
    run_shift("uqshlr", "s", hv_uqshlr_s, 4, 1);
    run_shift("uqshlr", "d", hv_uqshlr_d, 8, 1);
    run_shift("sqrshlr", "b", hv_sqrshlr_b, 1, 1);
    run_shift("sqrshlr", "h", hv_sqrshlr_h, 2, 1);
    run_shift("sqrshlr", "s", hv_sqrshlr_s, 4, 1);
    run_shift("sqrshlr", "d", hv_sqrshlr_d, 8, 1);
    run_shift("uqrshlr", "b", hv_uqrshlr_b, 1, 1);
    run_shift("uqrshlr", "h", hv_uqrshlr_h, 2, 1);
    run_shift("uqrshlr", "s", hv_uqrshlr_s, 4, 1);
    run_shift("uqrshlr", "d", hv_uqrshlr_d, 8, 1);
    run_cmp_and_while();
    run_while_hazards();
#define IMM_RUN(OP, T, I) run_tern(#OP "_imm" #I, #T, imm_##OP##_##T##_##I);
    IMM_ALL(IMM_RUN)
#define PAIR_RUN(OP)                                                                                   \
    run_tern(#OP, "b", hv_##OP##_b);                                                                   \
    run_tern(#OP, "h", hv_##OP##_h);                                                                   \
    run_tern(#OP, "s", hv_##OP##_s);                                                                   \
    run_tern(#OP, "d", hv_##OP##_d);
    PAIR_RUN(addp)
    PAIR_RUN(smaxp)
    PAIR_RUN(umaxp)
    PAIR_RUN(sminp)
    PAIR_RUN(uminp)
    run_narrow("sqxtnb", "h", xt_sqxtnb_h, 2);
    run_narrow("sqxtnb", "s", xt_sqxtnb_s, 4);
    run_narrow("sqxtnb", "d", xt_sqxtnb_d, 8);
    run_narrow("sqxtnt", "h", xt_sqxtnt_h, 2);
    run_narrow("sqxtnt", "s", xt_sqxtnt_s, 4);
    run_narrow("sqxtnt", "d", xt_sqxtnt_d, 8);
    run_narrow("uqxtnb", "h", xt_uqxtnb_h, 2);
    run_narrow("uqxtnb", "s", xt_uqxtnb_s, 4);
    run_narrow("uqxtnb", "d", xt_uqxtnb_d, 8);
    run_narrow("uqxtnt", "h", xt_uqxtnt_h, 2);
    run_narrow("uqxtnt", "s", xt_uqxtnt_s, 4);
    run_narrow("uqxtnt", "d", xt_uqxtnt_d, 8);
    run_narrow("sqxtunb", "h", xt_sqxtunb_h, 2);
    run_narrow("sqxtunb", "s", xt_sqxtunb_s, 4);
    run_narrow("sqxtunb", "d", xt_sqxtunb_d, 8);
    run_narrow("sqxtunt", "h", xt_sqxtunt_h, 2);
    run_narrow("sqxtunt", "s", xt_sqxtunt_s, 4);
    run_narrow("sqxtunt", "d", xt_sqxtunt_d, 8);
#define XSH_RUN(OP, H, I, T, TN) run_shrn(#OP "_imm" #I, #H, xs_##OP##_##H##_##I, #H[0] == 'h' ? 2 : #H[0] == 's' ? 4 : 8, I);
    XSH_ALL(XSH_RUN)
#define XHN_RUN(OP)                                                                                    \
    run_tern(#OP, "h", hn_##OP##_h); run_tern(#OP, "s", hn_##OP##_s); run_tern(#OP, "d", hn_##OP##_d);
    XHN_RUN(addhnb) XHN_RUN(addhnt) XHN_RUN(raddhnb) XHN_RUN(raddhnt)
    XHN_RUN(subhnb) XHN_RUN(subhnt) XHN_RUN(rsubhnb) XHN_RUN(rsubhnt)
#define XLL_RUN(OP, H, I, T, TN) run_narrow(#OP "_imm" #I, #H, xs_##OP##_##H##_##I, #H[0] == 'h' ? 2 : #H[0] == 's' ? 4 : 8);
    XLL_ALL(XLL_RUN)
#define XAC_RUN(OP, H, I, T, TN) run_tern(#OP "_imm" #I, #H, xs_##OP##_##H##_##I);
    XAC_ALL(XAC_RUN)
    run_immediate_forms();
    run_element_counts();
    run_predicated_unary();
    run_predicated_shifts();
    run_predicated_divides();
    run_load_broadcast();
    run_multi_register();
    run_vector_arithmetic();
    run_copies_and_selects();
    run_histograms();
    run_last_elements();
    run_gathers();
    run_bit_reductions();
    printf("cases=%" PRIu64 "\n", total_cases);
    printf("done\n");
    return 0;
}
