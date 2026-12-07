/* sve-kat: known-answer test for the SVE permute instructions at a 128-bit vector length.
 *
 * Covers vector and predicate ZIP1/ZIP2/UZP1/UZP2/TRN1/TRN2 (.b .h .s .d), EXT with all 256 imm8 values,
 * one-register TBL with crafted indices (in range, count-1, count, count+1, all ones, high bits set) and
 * vector and predicate REV. Every instruction is an inline-asm block; the compiler never generates SVE.
 *
 * Data moves with NEON LDR/STR Q (at VL=128 Zn is Qn) and with LDR/STR predicate (2 bytes at VL=128), so
 * the only SVE instructions executed are the ones under test, plus RDVL for the first line. The inputs come
 * from a fixed-seed xorshift64 generator: no libc rand, no time, no getauxval, no addresses in the output.
 *
 * Output: "VL=<bytes>" first (if it is not 16 the program prints only that line and exits 0, so a host with
 * another vector length shows up as a diff). Then, per (instruction, size), a FNV-1a 64-bit digest over all
 * result bytes (vectors: 16 bytes, predicates: 2 bytes), and the full hex of the inputs and the result for
 * the first iterations, so that a mismatch can be diagnosed from the diff. Byte strings are printed in
 * memory order (byte 0 first). The last line is "done".
 *
 * Provenance: original work written for ounce-core (MIT), no third-party source.
 * Reference: the same source built natively and run on a Neoverse N2 (the ubuntu-24.04-arm runner, whose SVE
 * vector length is 128 bits), compared on stdout and exit status (scripts/verify_linux_elf.py).
 */

#include <inttypes.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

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

static int64_t read_vl(void) {
    int64_t vl;
    __asm__ volatile(SVE_DIR "rdvl %0, #1" : "=r"(vl));
    return vl;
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

    printf("cases=%" PRIu64 "\n", total_cases);
    printf("done\n");
    return 0;
}
