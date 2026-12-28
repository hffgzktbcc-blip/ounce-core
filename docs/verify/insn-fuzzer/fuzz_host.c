// Host side of the single-instruction fuzzer: runs random A64 data-processing (scalar FP + Advanced
// SIMD) words with random register inputs on real AArch64 hardware (Apple Silicon macOS or Linux; see
// README.md) and prints a text trace that
// `ounce-core fuzz-replay` replays in the interpreter. See README.md.
// `--family mem` fuzzes loads/stores against a host data page, `--family int` integer scalar words, `--family atomic` LSE
// atomics, `--family excl` load/store-exclusives, `--family branch` conditional branches (taken or not) and `--family sve` SVE words with random predicate
// registers (README.md, "Memory and SVE predicate families").
//
//   cc -O1 -o fuzz_host fuzz_host.c && ./fuzz_host --seed 1 --count 150000 | ounce-core fuzz-replay -
//
// With `--vectors OP --rmode R` it reads Berkeley TestFloat vectors from stdin instead (README.md,
// "TestFloat vectors"): testfloat_gen -level 1 -rnear_even f32_add | ./fuzz_host --vectors f32_add --rmode near_even
//
// Trace lines (hex, space separated):
//   F missing=<csv>                            optional header when host lacks bf16 and/or i8mm
//   U <word>                                   host raised SIGILL (UNDEFINED encoding)
//   T <word> <nzcv_in> <31 x> <32 v128> => <nzcv_out> <fpsr_out> <31 x> <32 v128>
// Additive records (fuzz-replay parses older traces unchanged):
//   T ... <32 v128> [M <addr> <256 bytes>] [P <16 preds>] => ... <32 v128> [M <256 bytes>] [P <16 preds>] [B <0|1>]
//                                              data window / SVE predicates P0-P15 before and after the word
//   S <segv|bus> <word> <nzcv_in> <31 x> <32 v128> [M <addr> <256 bytes>] [P ...]   host faulted (guard page)
//   K <reason> <word>                          host did not run the word (out of scope, see README.md)
//   H sve_vl=<bytes> [skip=<reason>]           host SVE vector length (--family sve only)
#include <setjmp.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/utsname.h>
#include <unistd.h>
#ifdef __APPLE__
#include <pthread.h>
#include <libkern/OSCacheControl.h>
#include <sys/sysctl.h>
#define SYM "_"          /* Mach-O prefixes C symbols with an underscore */
#define JIT_WRITE(on) pthread_jit_write_protect_np(!(on))
#define JIT_FLAGS MAP_JIT
#define ICACHE(p, n) sys_icache_invalidate((p), (n))
static int host_has_feature(const char *sysctl_name, unsigned long hwcap2_bit) {
    (void)hwcap2_bit;
    int v = 0;
    size_t sz = sizeof(v);
    return sysctlbyname(sysctl_name, &v, &sz, NULL, 0) == 0 && v != 0;
}
static int host_sve_vl(void) { return 0; }   /* Apple Silicon has no non-streaming SVE */
#else  /* Linux aarch64: an anonymous RWX mapping is enough, no MAP_JIT or write-protect toggle */
#include <sys/auxv.h>
#ifndef AT_HWCAP2
#define AT_HWCAP2 26
#endif
#define SYM ""
#define JIT_WRITE(on) ((void)(on))
#define JIT_FLAGS 0
#define ICACHE(p, n) __builtin___clear_cache((char *)(p), (char *)(p) + (n))
static int host_has_feature(const char *sysctl_name, unsigned long hwcap2_bit) {
    (void)sysctl_name;
    return (getauxval(AT_HWCAP2) & hwcap2_bit) != 0;
}
#include <sys/prctl.h>
#ifndef PR_SVE_GET_VL
#define PR_SVE_GET_VL 51
#endif
/* SVE vector length in bytes (0 = no SVE). HWCAP_SVE is AT_HWCAP bit 22; the length comes from prctl so no SVE
 * instruction runs on a host without it. */
static int host_sve_vl(void) {
    if (!(getauxval(AT_HWCAP) & (1ul << 22))) return 0;
    int r = prctl(PR_SVE_GET_VL);
    return r < 0 ? 0 : (r & 0xffff);
}
#endif

#ifdef FUZZ_HOST_MODEL
// Built by tools/sail-oracle/build.sh: an ISA model stands in for this CPU. Same seed, same words, same input states.
int model_vl_bytes(void);
// NULL: the word ran. "undefined": UNDEFINED. Anything else: why the model gave no result (printed as a K line).
const char *model_step(uint32_t w, const uint64_t *x, uint64_t nzcv, const uint64_t *v, const uint16_t *p,
                       uint64_t *ox, uint64_t *onzcv, uint64_t *ofpsr, uint64_t *ov, uint16_t *op);
#endif

// Context layout (bytes): in.x @0, in.nzcv @248, in.v @256, out.x @768, out.nzcv @1016, out.fpsr @1024,
// out.v @1040, in.p @1552, out.p @1584 (SVE predicates P0-P15, 2 bytes each at a 128-bit vector length), taken @1616
// (the "_br" copy only: 1 when the branch word jumped, 0 when it fell through).
typedef struct {
    uint64_t x[31]; uint64_t nzcv; uint64_t v[64];
    uint64_t ox[31]; uint64_t onzcv; uint64_t ofpsr; uint64_t fpcr; uint64_t ov[64];
    uint16_t pin[16]; uint16_t pout[16]; uint64_t taken;
} __attribute__((aligned(16))) ctx_t;
_Static_assert(__builtin_offsetof(ctx_t, nzcv) == 248, "nzcv");
_Static_assert(__builtin_offsetof(ctx_t, v) == 256, "v");
_Static_assert(__builtin_offsetof(ctx_t, ox) == 768, "ox");
_Static_assert(__builtin_offsetof(ctx_t, onzcv) == 1016, "onzcv");
_Static_assert(__builtin_offsetof(ctx_t, fpcr) == 1032, "fpcr");
_Static_assert(__builtin_offsetof(ctx_t, ov) == 1040, "ov");
_Static_assert(__builtin_offsetof(ctx_t, pin) == 1552, "pin");
_Static_assert(__builtin_offsetof(ctx_t, pout) == 1584, "pout");
_Static_assert(__builtin_offsetof(ctx_t, taken) == 1616, "taken");

// Position-independent template copied into the JIT page: loads every register from the context
// (x0), runs the test word at tmpl_word, stores every register back. FPCR is left at the host default (0).
// The "_sve" copy additionally loads P0-P15 from ctx.pin before the word and stores them to ctx.pout after it
// (raw `.inst` words, so the assembler needs no SVE support and macOS builds it unchanged; it only ever runs on
// a Linux host that reports SVE at a 128-bit vector length). LDR/STR Pn, [Xm, #n, mul vl] with VL = 16 bytes
// address n * 2 bytes, so the sixteen predicates are an array of uint16_t.
void tmpl_start(void);
void tmpl_word(void);
void tmpl_end(void);
void tmpl_sve_start(void);
void tmpl_sve_word(void);
void tmpl_sve_end(void);
void tmpl_br_start(void);
void tmpl_br_word(void);
void tmpl_br_end(void);
void tmpl_x_start(void);
void tmpl_x_word(void);
void tmpl_x_end(void);
#define LDRP(n) ".inst 0x85800220 + ((" #n ">>3)<<16) + ((" #n "&7)<<10) + " #n "\n"   /* ldr pn, [x17, #n, mul vl] */
#define STRP(n) ".inst 0xe5800040 + ((" #n ">>3)<<16) + ((" #n "&7)<<10) + " #n "\n"   /* str pn, [x2, #n, mul vl] */
#define SVE_PRE "add x17, x16, #1552\n" \
    LDRP(0) LDRP(1) LDRP(2) LDRP(3) LDRP(4) LDRP(5) LDRP(6) LDRP(7) \
    LDRP(8) LDRP(9) LDRP(10) LDRP(11) LDRP(12) LDRP(13) LDRP(14) LDRP(15)
#define SVE_POST "add x2, x0, #816\n" \
    STRP(0) STRP(1) STRP(2) STRP(3) STRP(4) STRP(5) STRP(6) STRP(7) \
    STRP(8) STRP(9) STRP(10) STRP(11) STRP(12) STRP(13) STRP(14) STRP(15)
#define PUSH01 "stp x0, x1, [sp, #-16]!\n"
// The "_br" copy (--family branch): the word is followed by a fall-through path and a landing pad 4 instructions after the
// word. Both paths push x0/x1 like the plain template does, then set x1 to 0 (fell through) or 1 (jumped); x1 is saved
// in the stack frame first, so no input register changes. The verdict is stored to ctx.taken once x0 points at the
// output block. A branch word must use imm = +4 so that taken means "land on the pad".
#define BR_FIRST PUSH01 "mov x1, #0\nb 7f\n" PUSH01 "mov x1, #1\n7:\n"
#define BR_SECOND "str x1, [x0, #848]\n"
#define TMPL(sfx, pre, post, first, second, lead) \
    ".text\n.p2align 4\n" \
    ".globl " SYM "tmpl" sfx "_start\n" SYM "tmpl" sfx "_start:\n" \
    "sub sp, sp, #176\n" \
    "stp x19, x20, [sp, #0]\nstp x21, x22, [sp, #16]\nstp x23, x24, [sp, #32]\nstp x25, x26, [sp, #48]\n" \
    "stp x27, x28, [sp, #64]\nstp x29, x30, [sp, #80]\n" \
    "stp d8, d9, [sp, #96]\nstp d10, d11, [sp, #112]\nstp d12, d13, [sp, #128]\nstp d14, d15, [sp, #144]\n" \
    "str x0, [sp, #160]\n" \
    "mov x16, x0\n" \
    pre \
    "ldp q0, q1, [x16, #256]\nldp q2, q3, [x16, #288]\nldp q4, q5, [x16, #320]\nldp q6, q7, [x16, #352]\n" \
    "ldp q8, q9, [x16, #384]\nldp q10, q11, [x16, #416]\nldp q12, q13, [x16, #448]\nldp q14, q15, [x16, #480]\n" \
    "ldp q16, q17, [x16, #512]\nldp q18, q19, [x16, #544]\nldp q20, q21, [x16, #576]\nldp q22, q23, [x16, #608]\n" \
    "ldp q24, q25, [x16, #640]\nldp q26, q27, [x16, #672]\nldp q28, q29, [x16, #704]\nldp q30, q31, [x16, #736]\n" \
    "ldr x17, [x16, #1032]\nmsr fpcr, x17\nldr x17, [x16, #248]\nmsr nzcv, x17\nmsr fpsr, xzr\n" \
    "ldp x0, x1, [x16, #0]\nldp x2, x3, [x16, #16]\nldp x4, x5, [x16, #32]\nldp x6, x7, [x16, #48]\n" \
    "ldp x8, x9, [x16, #64]\nldp x10, x11, [x16, #80]\nldp x12, x13, [x16, #96]\nldp x14, x15, [x16, #112]\n" \
    "ldp x18, x19, [x16, #144]\nldp x20, x21, [x16, #160]\nldp x22, x23, [x16, #176]\nldp x24, x25, [x16, #192]\n" \
    "ldp x26, x27, [x16, #208]\nldp x28, x29, [x16, #224]\nldr x30, [x16, #240]\n" \
    "ldr x17, [x16, #136]\nldr x16, [x16, #128]\n" \
    ".globl " SYM "tmpl" sfx "_word\n" SYM "tmpl" sfx "_word:\n" lead "nop\n" \
    first \
    "ldr x0, [sp, #176]\n" \
    "add x0, x0, #768\n" \
    second \
    "stp x2, x3, [x0, #16]\nstp x4, x5, [x0, #32]\nstp x6, x7, [x0, #48]\nstp x8, x9, [x0, #64]\n" \
    "stp x10, x11, [x0, #80]\nstp x12, x13, [x0, #96]\nstp x14, x15, [x0, #112]\nstp x16, x17, [x0, #128]\n" \
    "stp x18, x19, [x0, #144]\nstp x20, x21, [x0, #160]\nstp x22, x23, [x0, #176]\nstp x24, x25, [x0, #192]\n" \
    "stp x26, x27, [x0, #208]\nstp x28, x29, [x0, #224]\nstr x30, [x0, #240]\n" \
    "mrs x2, nzcv\nstr x2, [x0, #248]\nmrs x2, fpsr\nstr x2, [x0, #256]\nmsr fpcr, xzr\n" \
    post \
    "stp q0, q1, [x0, #272]\nstp q2, q3, [x0, #304]\nstp q4, q5, [x0, #336]\nstp q6, q7, [x0, #368]\n" \
    "stp q8, q9, [x0, #400]\nstp q10, q11, [x0, #432]\nstp q12, q13, [x0, #464]\nstp q14, q15, [x0, #496]\n" \
    "stp q16, q17, [x0, #528]\nstp q18, q19, [x0, #560]\nstp q20, q21, [x0, #592]\nstp q22, q23, [x0, #624]\n" \
    "stp q24, q25, [x0, #656]\nstp q26, q27, [x0, #688]\nstp q28, q29, [x0, #720]\nstp q30, q31, [x0, #752]\n" \
    "ldp x2, x3, [sp], #16\nstp x2, x3, [x0, #0]\n" \
    "ldp x19, x20, [sp, #0]\nldp x21, x22, [sp, #16]\nldp x23, x24, [sp, #32]\nldp x25, x26, [sp, #48]\n" \
    "ldp x27, x28, [sp, #64]\nldp x29, x30, [sp, #80]\n" \
    "ldp d8, d9, [sp, #96]\nldp d10, d11, [sp, #112]\nldp d12, d13, [sp, #128]\nldp d14, d15, [sp, #144]\n" \
    "add sp, sp, #176\nret\n" \
    ".globl " SYM "tmpl" sfx "_end\n" SYM "tmpl" sfx "_end:\nnop\n"
__asm__(TMPL("", "", "", PUSH01, "", ""));
__asm__(TMPL("_sve", SVE_PRE, SVE_POST, PUSH01, "", ""));
__asm__(TMPL("_br", "", "", BR_FIRST, BR_SECOND, ""));
__asm__(TMPL("_x", "", "", PUSH01, "", "nop\n"));   // two slots, for a load-exclusive and its store-exclusive

static sigjmp_buf jb;
// 0 = SIGILL (UNDEFINED), 1 = SIGSEGV, 2 = SIGBUS. A fault outside a test word is a bug in this program: the handler
// is then removed and the access re-faults, so it is never silently reported as a result.
static volatile sig_atomic_t g_sig, in_case;
static void on_fault(int sig) {
    if (!in_case) { signal(sig, SIG_DFL); return; }
    g_sig = sig == SIGILL ? 0 : sig == SIGSEGV ? 1 : 2;
    __asm__ volatile("msr fpcr, xzr");
    siglongjmp(jb, 1);
}

// xoshiro256** seeded by splitmix64
static uint64_t st[4];
static uint64_t rotl(uint64_t x, int k) { return (x << k) | (x >> (64 - k)); }
static uint64_t rnd(void) {
    uint64_t r = rotl(st[1] * 5, 7) * 9, t = st[1] << 17;
    st[2] ^= st[0]; st[3] ^= st[1]; st[1] ^= st[2]; st[0] ^= st[3]; st[2] ^= t; st[3] = rotl(st[3], 45);
    return r;
}
static void seed(uint64_t s) {
    for (int i = 0; i < 4; i++) {
        uint64_t z = (s += 0x9E3779B97F4A7C15ull);
        z = (z ^ (z >> 30)) * 0xBF58476D1CE4E5B9ull; z = (z ^ (z >> 27)) * 0x94D049BB133111EBull;
        st[i] = z ^ (z >> 31);
    }
}

static const uint32_t F32[] = {0, 0x80000000, 0x3f800000, 0xbf800000, 0x40000000, 0x3f000000, 0x7f800000, 0xff800000,
    0x7fc00000, 0xffc00000, 0x7f800001, 0xffa00000, 0x00000001, 0x007fffff, 0x00800000, 0x80000001, 0x807fffff,
    0x7f7fffff, 0xff7fffff, 0x4b000000, 0x4b800000, 0xcf000000, 0x4f000000, 0x4effffff, 0x3effffff, 0x3f7fffff,
    0x3fc00000, 0x40490fdb, 0x33800000, 0x5f000000};
static const uint64_t F64[] = {0, 0x8000000000000000ull, 0x3ff0000000000000ull, 0xbff0000000000000ull,
    0x4000000000000000ull, 0x3fe0000000000000ull, 0x7ff0000000000000ull, 0xfff0000000000000ull,
    0x7ff8000000000000ull, 0xfff8000000000000ull, 0x7ff0000000000001ull, 0xfff4000000000000ull, 1,
    0x000fffffffffffffull, 0x0010000000000000ull, 0x8000000000000001ull, 0x7fefffffffffffffull,
    0xffefffffffffffffull, 0x4330000000000000ull, 0x43e0000000000000ull, 0xc3e0000000000000ull,
    0x41dfffffffc00000ull, 0x3ff8000000000000ull, 0x3fefffffffffffffull, 0x43dfffffffffffffull};
static const uint16_t F16[] = {0, 0x8000, 0x3c00, 0xbc00, 0x4000, 0x3800, 0x7c00, 0xfc00, 0x7e00, 0xfe00, 0x7c01,
    0xfd00, 1, 0x03ff, 0x0400, 0x8001, 0x7bff, 0xfbff, 0x6400, 0x7800};
#define N(a) (sizeof(a) / sizeof((a)[0]))

static uint64_t rand_v64(int mode) {
    switch (mode) {
    case 0: return rnd();
    case 1: return (uint64_t)F32[rnd() % N(F32)] | (uint64_t)F32[rnd() % N(F32)] << 32;
    case 2: return F64[rnd() % N(F64)];
    case 3: { uint64_t r = 0; for (int i = 0; i < 4; i++) r |= (uint64_t)F16[rnd() % N(F16)] << (16 * i); return r; }
    case 4: { // small / edge integers per lane of random width
        int w = 8 << (rnd() & 3); uint64_t r = 0;
        for (int i = 0; i < 64; i += w) {
            uint64_t m = w == 64 ? ~0ull : (1ull << w) - 1, v;
            switch (rnd() % 6) { case 0: v = 0; break; case 1: v = m; break; case 2: v = 1; break;
                case 3: v = m >> 1; break; case 4: v = (m >> 1) + 1; break; default: v = rnd() & 7; }
            r |= (v & m) << i;
        }
        return r;
    }
    default: { // random with some FP-ish exponent structure in each 32-bit lane
        uint64_t r = rnd();
        return (r & 0x807fffff807fffffull) | ((uint64_t)(0x60 + rnd() % 64) << 23) | ((uint64_t)(0x60 + rnd() % 64) << 55);
    }
    }
}
static uint64_t rand_x(void) {
    switch (rnd() % 4) {
    case 0: return rnd();
    case 1: return rnd() & 0xff;
    case 2: { uint64_t e[] = {0, ~0ull, 1, 0x7fffffffull, 0x80000000ull, 0xffffffffull, 0x7fffffffffffffffull, 0x8000000000000000ull}; return e[rnd() & 7]; }
    default: return (uint64_t)(int64_t)(int32_t)rnd();
    }
}

// Words: AdvSIMD / scalar FP data processing is bits[27:25]==111 (loads/stores have bit25==0). Branches,
// system, loads/stores and integer data processing are all outside that mask. Purely random words in
// that space are mostly UNDEFINED, so each case picks a family and fixes its top-level encoding bits.
static uint32_t fixed(uint32_t w, uint32_t mask, uint32_t val) { return (w & ~mask) | val; }
static uint32_t gen_word(void) {
    uint32_t w = (uint32_t)rnd();
    switch (rnd() % 16) {
    case 0: case 1: case 2: return fixed(w, 0x7F000000, 0x1E000000 | ((w & 1) << 24)); // scalar FP (incl. fused, int<->fp)
    case 3: case 4: case 5: return fixed(w, 0x9F200400, 0x0E200400);   // three-same
    case 6: case 7: return fixed(w, 0x9F3E0C00, 0x0E200800);          // two-reg misc
    case 8: return fixed(w, 0x9F3E0C00, 0x0E300800);                  // across lanes
    case 9: return fixed(w, 0x9F200C00, 0x0E200000);                  // three different
    case 10: return fixed(w, 0x9F000400, 0x0F000000);                 // vector by element
    case 11: return fixed(w, 0x9F800400, 0x0F000400);                 // vector shift immediate
    case 12: return fixed(w, 0x9F000000, 0x5E000000 | (w & 0x20000000)); // scalar three-same/misc/pairwise
    case 13: return fixed(w, 0x9F000000, 0x5F000000 | (w & 0x20000000)); // scalar by element / shift imm
    case 14: return fixed(w, 0x9F200000, 0x0E000000);                 // permute / extract / copy / tbl
    default: return fixed(w, 0x9FF80400, 0x0F000400);                 // modified immediate
    }
}

// ---- shared execution of one case ------------------------------------------------------------------
static uint8_t *page; static size_t woff, woff_sve, woff_br, woff_x; static void (*fn)(ctx_t *), (*fn_sve)(ctx_t *), (*fn_br)(ctx_t *), (*fn_x)(ctx_t *);
#define X_OFF 12288    /* the "_x" template copy */
#define SVE_OFF 8192   /* the "_sve" template copy sits this far into the JIT page */
#define BR_OFF 4096    /* the "_br" template copy; the plain one is under 4096 bytes */
static ctx_t c;
static uint64_t nu, nt, nf, nk;

// Host data window for load/store words: the first WIN bytes of a data page, filled with random bytes before
// every case and printed before and after. The page after it is PROT_NONE (a "guard" page): a word aimed there
// faults on the host and is reported as an S line.
#define WIN 256
static uint8_t *data_page; static size_t data_ps;
static uint8_t win_in[WIN];
static int g_mem;    // this case carries a data window (M sections)
static int g_pred;   // this case sets and reads SVE predicates (P sections, "_sve" template)
static int g_br;     // this case is a branch word (B section, "_br" template)

static void print_hex(const uint8_t *b, size_t n) { for (size_t i = 0; i < n; i++) printf("%02x", b[i]); }
static void print_preds(const uint16_t *p) { printf(" P"); for (int i = 0; i < 16; i++) printf(" %04x", p[i]); }
// <nzcv_in> <31 x> <32 v128> [M <addr> <window>] [P <16 preds>]: the input half shared by T and S lines
static void print_inputs(void) {
    printf(" %llx", (unsigned long long)(c.nzcv >> 28));
    for (int i = 0; i < 31; i++) printf(" %llx", (unsigned long long)c.x[i]);
    for (int i = 0; i < 32; i++) printf(" %016llx%016llx", (unsigned long long)c.v[2 * i + 1], (unsigned long long)c.v[2 * i]);
    if (g_mem) { printf(" M %llx ", (unsigned long long)(uintptr_t)data_page); print_hex(win_in, WIN); }
    if (g_pred) print_preds(c.pin);
}

// The output half of a T, TF or TX line: "=>", registers, sections and the newline.
static void print_outputs(void) {
    printf(" => %llx %llx", (unsigned long long)(c.onzcv >> 28), (unsigned long long)c.ofpsr);
    for (int i = 0; i < 31; i++) printf(" %llx", (unsigned long long)c.ox[i]);
    for (int i = 0; i < 32; i++) printf(" %016llx%016llx", (unsigned long long)c.ov[2 * i + 1], (unsigned long long)c.ov[2 * i]);
    if (g_mem) { printf(" M "); print_hex(data_page, WIN); }
    if (g_pred) print_preds(c.pout);
    if (g_br) printf(" B %d", (int)(c.taken & 1));
    printf("\n");
}

// The T (or TF) line of a case that ran: inputs, "=>", outputs.
static void print_result(uint32_t w, uint64_t fpcr) {
    if (fpcr) printf("TF %llx %08x", (unsigned long long)fpcr, w);
    else printf("T %08x", w);
    print_inputs();
    print_outputs();
}

// Runs word `w` under FPCR `fpcr` with the registers in `c`, prints one trace line (T, TF when fpcr != 0, U, or S).
static void run_case(uint32_t w, uint64_t fpcr) {
#ifdef FUZZ_HOST_MODEL
    const char *why = fpcr || !g_pred ? "model-not-sve" : model_step(w, c.x, c.nzcv, c.v, c.pin, c.ox, &c.onzcv, &c.ofpsr, c.ov, c.pout);
    if (!why) { nt++; print_result(w, fpcr); }
    else if (!strcmp(why, "undefined")) { printf("U %08x\n", w); nu++; }
    else { printf("K %s %08x\n", why, w); nk++; }
#else
    size_t off = g_br ? woff_br : g_pred ? woff_sve : woff;
    JIT_WRITE(1);
    memcpy(page + off, &w, 4);
    JIT_WRITE(0);
    ICACHE(page + off, 4);
    c.fpcr = fpcr;
    if (sigsetjmp(jb, 1)) {
        in_case = 0;
        if (g_sig == 0) { printf("U %08x\n", w); nu++; return; }
        printf("S %s %08x", g_sig == 1 ? "segv" : "bus", w);
        print_inputs();
        printf("\n");
        nf++;
        return;
    }
    in_case = 1;
    c.taken = 0;
    __asm__ volatile("clrex" ::: "memory");   // open monitor: a store-exclusive word must fail, whatever ran before
    (g_br ? fn_br : g_pred ? fn_sve : fn)(&c);
    in_case = 0;
    nt++;
    print_result(w, fpcr);
#endif
}

// Runs the load-exclusive `load` and the store-exclusive `store` back to back and prints a TX line. A monitor lost in
// between (an interrupt, say) fails the store, which the architecture allows, so the pair is run again from the same
// state, up to 100 times; a store that still fails is recorded as it is and compared like any other result.
static void run_excl_pair(uint32_t load, uint32_t store) {
#ifndef FUZZ_HOST_MODEL
    JIT_WRITE(1);
    memcpy(page + woff_x, &load, 4);
    memcpy(page + woff_x + 4, &store, 4);
    JIT_WRITE(0);
    ICACHE(page + woff_x, 8);
    c.fpcr = 0;
    if (sigsetjmp(jb, 1)) {
        fprintf(stderr, "fuzz_host: exclusive pair %08x %08x raised signal %d; nothing can be concluded\n", load, store, (int)g_sig);
        exit(1);
    }
    for (int tries = 0; tries < 100; tries++) {
        memcpy(data_page, win_in, WIN);
        in_case = 1;
        __asm__ volatile("clrex" ::: "memory");
        fn_x(&c);
        in_case = 0;
        if (c.ox[(store >> 16) & 31] == 0) break;
    }
    nt++;
    printf("TX %08x %08x", load, store);
    print_inputs();
    print_outputs();
#else
    (void)load; (void)store;
#endif
}

// ---- loads and stores (--family mem, or any load/store word from word_mask/word_value) -----------------------
// A load/store word needs a base register that points at memory the host owns. mem_prepare() picks the address T the
// access starts at (inside the data window, aligned or not, or in the guard page for about 1 case in 16), then sets
// X[Rn] = T - offset (mod 2^64) so base + offset lands on T whatever the addressing mode, extension or shift. For a
// register-offset form X[Rm] stays random: the 64-bit wrap-around does the rest. Accesses are at most 64 bytes, T is
// at window offset 64..191, so everything an instruction touches is inside the 256-byte window (or entirely in the
// guard page).
//
// Covered: LDR/STR (immediate unsigned offset, unscaled LDUR/STUR/LDTR/STTR, pre-index, post-index, register offset;
// byte, half, word, doubleword, signed variants, SIMD&FP B/H/S/D/Q), LDP/STP/LDNP/STNP (signed offset, pre, post;
// GPR and SIMD&FP, LDPSW), AdvSIMD LD1-LD4/ST1-ST4 multiple structures, single structure and replicate, with and
// without post-index, plus LSE atomics and CAS/CASP (--family atomic) and load/store-exclusives (--family excl). Everything else in the load/store group (literal, STLR,
// prefetch-by-literal, PAC loads, MTE, memory copy/set) is not run: the host prints `K mem-unsupported <word>`.
enum { MC_NOTMEM, MC_SKIP, MC_IMM12, MC_IMM9, MC_IMM9POST, MC_REGOFF, MC_PAIR, MC_PAIRPOST, MC_STRUCT, MC_ATOMIC, MC_EXCL };

static int mem_class(uint32_t w) {
    if (!((w >> 27) & 1) || ((w >> 25) & 1)) return MC_NOTMEM;   // load/store group: bits 28:25 = x1x0
    if ((w & 0xBE000000u) == 0x0C000000u) return MC_STRUCT;      // AdvSIMD structure, multiple or single, +- post-index
    if ((w & 0x3A000000u) == 0x38000000u) {                       // load/store register
        if ((w >> 24) & 1) return MC_IMM12;
        if ((w >> 21) & 1) return ((w >> 10) & 3) == 2 ? MC_REGOFF : ((w >> 10) & 3) == 0 ? MC_ATOMIC : MC_SKIP;   // 00 = LSE atomic, else PAC loads
        return ((w >> 10) & 3) == 1 ? MC_IMM9POST : MC_IMM9;      // 0 unscaled, 1 post, 2 unprivileged, 3 pre
    }
    if ((w & 0x3A000000u) == 0x28000000u) {                       // load/store pair
        if (!((w >> 26) & 1) && ((w >> 30) & 3) == 1 && !((w >> 22) & 1)) return MC_SKIP;   // STGP (MTE)
        return ((w >> 23) & 3) == 1 ? MC_PAIRPOST : MC_PAIR;
    }
    if ((w & 0x3FA07C00u) == 0x08A07C00u || (w & 0xBFA07C00u) == 0x08207C00u) return MC_ATOMIC;   // CAS (bit 23 set), CASP
    if ((w & 0x3F800000u) == 0x08000000u) return ((w >> 21) & 1) && !(w >> 31) ? MC_SKIP : MC_EXCL;   // LD/ST(A|L)XR, LD/ST(A|L)XP
    return MC_SKIP;
}

static uint32_t pick_reg(int avoid1, int avoid2) {   // 0..30 except x18 (macOS) and the two given registers
    for (;;) {
        uint32_t r = rnd() % 31;
        if (r != 18 && (int)r != avoid1 && (int)r != avoid2) return r;
    }
}

// Rewrites registers that would make the result UNPREDICTABLE or unreproducible, sets the base (and, with
// `guard`, aims at the guard page), and returns the word to run. The trace records this word, not the input one.
static uint32_t mem_prepare(uint32_t w, int cls, int guard) {
    uint32_t rn = (w >> 5) & 31, V = (w >> 26) & 1, rt = w & 31;
    if (rn == 31 || rn == 18) { rn = pick_reg(-1, -1); w = (w & ~(31u << 5)) | rn << 5; }   // SP is the host stack; x18 is macOS's
    if (cls == MC_REGOFF && ((w >> 16) & 31) == rn) w = (w & ~(31u << 16)) | pick_reg((int)rn, -1) << 16;   // base == index has no solution
    if (cls == MC_IMM9POST || (cls == MC_IMM9 && ((w >> 10) & 3) == 3)) {   // writeback: Rt == Rn is UNPREDICTABLE (GPR)
        if (!V && rt == rn) w = (w & ~31u) | pick_reg((int)rn, -1);
    }
    if (cls == MC_PAIR || cls == MC_PAIRPOST) {
        uint32_t idx = (w >> 23) & 3, L = (w >> 22) & 1;
        rt = w & 31;
        uint32_t rt2 = (w >> 10) & 31;
        if ((idx == 1 || idx == 3) && !V) {   // writeback: Rt or Rt2 == Rn is UNPREDICTABLE (GPR)
            if (rt == rn) { rt = pick_reg((int)rn, (int)rt2); w = (w & ~31u) | rt; }
            if (rt2 == rn) { rt2 = pick_reg((int)rn, (int)rt); w = (w & ~(31u << 10)) | rt2 << 10; }
        }
        if (L && rt == rt2) { rt2 = pick_reg((int)rn, (int)rt); w = (w & ~(31u << 10)) | rt2 << 10; }   // LDP Rt == Rt2 is UNPREDICTABLE
    }
    if (cls == MC_EXCL) {   // should-be-one fields set; CONSTRAINED UNPREDICTABLE register overlaps rewritten
        uint32_t L = (w >> 22) & 1, pair = (w >> 21) & 1;
        if (L) w |= 31u << 16;       // Rs
        if (!pair) w |= 31u << 10;   // Rt2
        rt = w & 31;
        uint32_t rt2 = (w >> 10) & 31, rs = (w >> 16) & 31;
        if (L && pair && rt == rt2) w = (w & ~(31u << 10)) | pick_reg((int)rn, (int)rt) << 10;   // LDXP Rt == Rt2
        if (!L && rs != 31 && (rs == rt || rs == rn || (pair && rs == rt2))) {
            do rs = pick_reg((int)rn, (int)rt); while (pair && rs == rt2);
            w = (w & ~(31u << 16)) | rs << 16;
        }
    }
    uint64_t t = (uintptr_t)data_page + 64 + ((rnd() & 1) ? rnd() % 64 : 16 * (rnd() % 4));
    if (guard) t = (uintptr_t)data_page + data_ps + 64 + rnd() % 64;
    uint32_t size = (w >> 30) & 3, opc = (w >> 22) & 3;
    int scale = (V && size == 0 && (opc & 2)) ? 4 : (int)size;     // Q registers scale by 16
    uint64_t off = 0;
    switch (cls) {
    case MC_IMM12: off = (uint64_t)((w >> 10) & 0xfff) << scale; break;
    case MC_IMM9: off = (uint64_t)(int64_t)(((int64_t)((w >> 12) & 0x1ff) ^ 0x100) - 0x100); break;   // sign-extended simm9
    case MC_PAIR: {
        uint32_t popc = (w >> 30) & 3;   // pairs: opc is bits 31:30 (bit 22 is L)
        int ps = V ? 2 + (int)popc : 2 + (int)(popc >> 1);
        off = (uint64_t)(((int64_t)((w >> 15) & 0x7f) ^ 0x40) - 0x40) << ps;
        break;
    }
    case MC_REGOFF: {
        uint32_t rm = (w >> 16) & 31, option = (w >> 13) & 7, S = (w >> 12) & 1;
        uint64_t xm = rm == 31 ? 0 : c.x[rm], ext = xm;
        if (option == 2) ext = (uint32_t)xm;                          // UXTW
        else if (option == 6) ext = (uint64_t)(int64_t)(int32_t)xm;   // SXTW; 3 (LSL) and 7 (SXTX) use all 64 bits
        off = ext << (S ? scale : 0);
        break;
    }
    default: break;   // post-index forms and structures access at the base itself
    }
    if (cls == MC_ATOMIC) {   // naturally aligned to the access size, except about 1 case in 8 (hardware faults or not: compared)
        int casp = (w & 0xBFA07C00u) == 0x08207C00u;
        uint64_t asz = casp ? 8u << ((w >> 30) & 1) : 1u << size;
        if (rnd() % 8 && !guard) t &= ~(asz - 1);
    }
    if (cls == MC_EXCL) {   // same alignment mix; a pair accesses twice the element size
        uint64_t asz = (uint64_t)(1u << size) << ((w >> 21) & 1);
        if (rnd() % 8 && !guard) t &= ~(asz - 1);
    }
    c.x[rn] = t - off;
    return w;
}

// ---- words ---------------------------------------------------------------------------------------------------
// --family mem: two families on top of the 16 above. Family 16: single-register and pair loads/stores. Family 17: AdvSIMD
// structure loads/stores. Register fields are random; mem_prepare() repairs the ones that cannot be run.
static uint32_t gen_mem_word(void) {
    uint32_t w = (uint32_t)rnd();
    switch (rnd() % 12) {
    case 0: case 1: return fixed(w, 0x3B000000, 0x39000000);   // unsigned immediate offset
    case 2: case 3: return fixed(w, 0x3B200000, 0x38000000);   // unscaled / post-index / unprivileged / pre-index imm9
    case 4: case 5: return fixed(w, 0x3B200C00, 0x38200800);   // register offset
    case 6: case 7: return fixed(w, 0x3A000000, 0x28000000);   // pair (no-allocate, post, offset, pre)
    case 8: w = fixed(w, 0xBFBF0000, 0x0C000000); break;       // structure, multiple, no post-index
    case 9: w = fixed(w, 0xBFA00000, 0x0C800000); break;       // structure, multiple, post-index
    case 10: return fixed(w, 0xBF9F0000, 0x0D000000);          // structure, single and replicate
    default: return fixed(w, 0xBF800000, 0x0D800000);          // structure, single and replicate, post-index
    }
    static const uint32_t opcodes[] = {0x0, 0x2, 0x4, 0x6, 0x7, 0x8, 0xa};   // LD/ST 4, 1 (4 regs), 3, 1 (3), 1, 2, 1 (2)
    return (w & ~0xF000u) | opcodes[rnd() % 7] << 12;
}

// --family atomic: LSE atomics. LDADD/LDCLR/LDEOR/LDSET/LDSMAX/LDSMIN/LDUMAX/LDUMIN/SWP and their ST aliases (Rt = XZR), LDAPR,
// CAS and CASP, every size and acquire/release form. The access address is the base register itself, aligned to the access
// size in 7 cases of 8.
static uint32_t gen_atomic_word(void) {
    uint32_t w = (uint32_t)rnd();
    switch (rnd() % 10) {
    case 0: case 1: case 2: case 3: case 4: case 5: return fixed(w, 0x3B200C00, 0x38200000);   // LD<op>, ST<op>, SWP, LDAPR
    case 6: case 7: case 8: return fixed(w, 0x3FA07C00, 0x08A07C00);                           // CAS, CASA, CASL, CASAL (B, H, W, X)
    default: return fixed(w, 0xBFA07C00, 0x08207C00);                                          // CASP, CASPA, CASPL, CASPAL
    }
}

// --family excl: LDXR/LDAXR/STXR/STLXR (B, H, W, X) and LDXP/LDAXP/STXP/STLXP, addressed like the atomics. run_case()
// clears the monitor first, so a load-exclusive is an ordinary comparison and a store-exclusive must report failure and
// leave memory alone. A store-exclusive that SUCCEEDS needs a load-exclusive just before it: excl_pair_case().
static uint32_t gen_excl_word(void) {
    uint32_t w = (uint32_t)rnd();
    if (rnd() % 4 == 0) return fixed(w, 0xBFA00000, 0x88200000);   // pairs (32- and 64-bit elements)
    return fixed(w, 0x3FA00000, 0x08000000);                       // single register
}

// A load-exclusive, then a store-exclusive of the same size to the same address, so that the store succeeds. No register
// choice that the architecture leaves CONSTRAINED UNPREDICTABLE: the loaded registers differ from the base (and from
// each other), and the status register differs from the base and from the stored registers.
static void excl_pair_case(void) {
    uint32_t pair = rnd() % 4 == 0;
    uint32_t size = pair ? 2 + (uint32_t)(rnd() & 1) : (uint32_t)(rnd() % 4);
    int rn = (int)pick_reg(-1, -1);
    int lt = (int)pick_reg(rn, -1), lt2 = (int)pick_reg(rn, lt);
    int st = rnd() % 16 ? (int)pick_reg(-1, -1) : 31, st2 = (int)pick_reg(-1, -1);   // stored registers; 31 is XZR
    int rs = (int)pick_reg(rn, st);
    while (pair && rs == st2) rs = (int)pick_reg(rn, st);
    uint32_t acquire = (uint32_t)(rnd() & 1) << 15, release = (uint32_t)(rnd() & 1) << 15;
    uint32_t load = size << 30 | acquire | (uint32_t)rn << 5 | (uint32_t)lt;
    uint32_t store = size << 30 | release | (uint32_t)rs << 16 | (uint32_t)rn << 5 | (uint32_t)st;
    load |= pair ? 0x087F0000u | (uint32_t)lt2 << 10 : 0x085F7C00u;
    store |= pair ? 0x08200000u | (uint32_t)st2 << 10 : 0x08007C00u;
    for (int i = 0; i < 31; i++) c.x[i] = rand_x();
    c.x[18] = 0;
    c.nzcv = (uint64_t)(rnd() & 0xF) << 28;
    for (int i = 0; i < 64; i++) c.v[i] = rand_v64(rnd() % 6);
    for (int i = 0; i < WIN; i += 8) { uint64_t r = rnd(); memcpy(data_page + i, &r, 8); }
    memcpy(win_in, data_page, WIN);
    uint64_t bytes = (uint64_t)(1u << size) << pair;   // exclusives must be aligned to the whole access
    c.x[rn] = (uintptr_t)data_page + rnd() % (WIN / bytes) * bytes;
    g_mem = 1;
    g_pred = g_br = 0;
    run_excl_pair(load, store);
}

// --family branch: the conditional branches with a register or flag condition (B.cond, BC.cond, CBZ, CBNZ, TBZ, TBNZ) and
// plain B, every one with the offset fixed at +4 instructions, which is where the "_br" template's landing pad sits. The
// host reports whether the branch was taken (`B 1`) or fell through (`B 0`) and the replay checks the emulator's pc the
// same way. BL, BR, BLR, RET, the pointer-authentication branches and ADR/ADRP are not generated: they write or read a
// host JIT address, which the emulator's address space does not share.
static uint32_t gen_branch_word(void) {
    uint32_t w = (uint32_t)rnd();
    switch (rnd() % 8) {
    case 0: case 1: case 2: return 0x54000080u | (w & 0x1F);                                   // B.cond (bit 4 = BC.cond), cond = w[3:0]
    case 3: case 4: return 0x34000080u | (w & 0x8100001Fu);                                    // CBZ / CBNZ, W or X
    case 5: case 6: return 0x36000080u | (w & 0x81F8001Fu);                                    // TBZ / TBNZ, any bit number
    default: return 0x14000004u;                                                               // B +16
    }
}

// --family int: integer scalar data processing, the two groups that touch only X0-X30 and NZCV: data-processing
// (immediate), bits 28:26 = 100, and data-processing (register), bits 27:25 = 101. Branches, system instructions and
// loads/stores are other groups; ADR/ADRP are skipped because the host's pc is a JIT page address, not the emulator's.
// Forms that name SP (add/sub immediate and extended register, ADDG/SUBG, logical immediate destination) would read or
// write the host's own stack pointer, so those register fields are rewritten to X0-X30 (never x18, never 31).
// Pointer-authentication words (PACGA, the one-source PAC/AUT/XPAC group) depend on per-process keys and IRG draws a
// random tag, so they are skipped as `K int-nondeterministic`, not run.
static uint32_t gen_int_word(void) {
    uint32_t w = (uint32_t)rnd();
    if (rnd() % 3 == 0) {
        w = fixed(w, 0x1C000000, 0x10000000);                              // data-processing (immediate)
        if (((w >> 24) & 3) == 0) w = (w & ~(3u << 24)) | (1 + rnd() % 3) << 24;   // bits 25:24 = 00 is ADR/ADRP
    } else {
        w = fixed(w, 0x0E000000, 0x0A000000);                              // data-processing (register)
    }
    return w;
}
static int int_skip(uint32_t w) {   // 1 when the word is nondeterministic on the host
    if ((w & 0x7FE00000u) == 0x5AC00000u && ((w >> 16) & 31) == 1) return 1;                 // one-source, PAC/AUT/XPAC
    if ((w & 0x7FE00000u) == 0x1AC00000u && ((w >> 10) & 0x37) == 0x04 && (w >> 31)) return 1;   // IRG (opcode 000100) and PACGA (001100)
    return 0;
}
static uint32_t int_prepare(uint32_t w) {   // rewrite SP-naming register fields; runs only on words from gen_int_word
    int rd_sp = 0, rn_sp = 0;
    if (((w >> 26) & 7) == 4) {                         // data-processing (immediate)
        uint32_t op = (w >> 23) & 7, S = (w >> 29) & 1, opc = (w >> 29) & 3;
        if (op == 2) { rn_sp = 1; rd_sp = !S; }          // ADD/SUB immediate
        else if (op == 3) rn_sp = rd_sp = 1;             // ADDG/SUBG
        else if (op == 4) rd_sp = opc != 3;              // logical immediate (ANDS names XZR)
    } else if ((w & 0x1F200000u) == 0x0B200000u) {      // ADD/SUB extended register
        rn_sp = 1; rd_sp = !((w >> 29) & 1);
    }
    if (rd_sp && (w & 31) == 31) w = (w & ~31u) | pick_reg(-1, -1);
    if (rn_sp && ((w >> 5) & 31) == 31) w = (w & ~(31u << 5)) | pick_reg(-1, -1) << 5;
    return w;
}

// --family sve: SVE words that do not touch memory, from the groups with predicated forms. The memory groups
// (bit 31 set) are left out; first-fault/FFR words are skipped by the caller.
static uint32_t gen_sve_word(void) {
    static const uint8_t top[] = {0x04, 0x04, 0x04, 0x05, 0x05, 0x05, 0x25, 0x25, 0x25, 0x25, 0x65, 0x65, 0x65, 0x44, 0x45, 0x64};
    return fixed((uint32_t)rnd(), 0xFF000000, (uint32_t)top[rnd() % sizeof top] << 24);
}
static int is_sve(uint32_t w) { return ((w >> 25) & 15) == 2; }
// RDFFR(S) (predicated and not), SETFFR and WRFFR read or write FFR, which the harness does not set or compare.
static int is_ffr(uint32_t w) {
    return (w & 0xFFBFFE10u) == 0x2518F000u || (w & 0xFFFFFFF0u) == 0x2519F000u || w == 0x252C9000u || (w & 0xFFFFFE1Fu) == 0x25289000u;
}
// Register 31 is SP in ADDVL/ADDPL and the SME ADDSVL/ADDSPL (source and destination) and in the scalar source of
// DUP/CPY (scalar). The host's SP is
// its own stack (writing it would break the harness, reading it gives an address no trace can reproduce), so those forms
// are skipped.
static int sve_uses_sp(uint32_t w) {
    if ((w & 0xFFA0F000u) == 0x04205000u) return ((w >> 16) & 31) == 31 || (w & 31) == 31;   // ADDVL, ADDPL, ADDSVL, ADDSPL
    if ((w & 0xFF3FFC00u) == 0x05203800u || (w & 0xFF3FE000u) == 0x0528A000u) return ((w >> 5) & 31) == 31;   // DUP, CPY (scalar)
    return 0;
}
static uint16_t rand_p(void) {
    switch (rnd() % 8) {
    case 0: return 0;
    case 1: return 0xffff;
    case 2: return 0x5555;
    case 3: return 0x1111;
    case 4: return 0x0101;
    case 5: return 0x0001;
    default: return (uint16_t)rnd();
    }
}

// ---- deterministic floating-point edge-case corpus (--corpus edge) -----------------------------------
// One fixed enumeration (no PRNG): every word below x every FPCR mode x every operand combination from the
// value tables. Operand bit patterns are listed explicitly so the corpus is identical on every host and
// every run; `--list-words` prints the word table. Scope and exclusions: docs/verify/fp-edge/README.md.
//
// Logical value ids (same meaning in f16/f32/f64): 0 +0, 1 -0, 2 +1, 3 -1, 4 +inf, 5 -inf, 6 qNaN, 7 -qNaN with
// payload, 8 sNaN, 9 -sNaN, 10 min denormal, 11 max denormal, 12 min normal, 13 -min denormal, 14 max normal,
// 15 half an ulp of 1.0 (a round-to-even tie against 1.0), 16 3.0 (inexact quotients), 17 -max denormal.
// 18..27 ("wide", used only by one-operand words) are rounding/conversion probes.
#define NCORE 18
#define NWIDE 28
static const uint16_t E16[NWIDE] = {0, 0x8000, 0x3c00, 0xbc00, 0x7c00, 0xfc00, 0x7e00, 0xfe01, 0x7d00, 0xfd01, 1, 0x03ff,
    0x0400, 0x8001, 0x7bff, 0x1000, 0x4200, 0x83ff, 0x4100, 0xc100, 0x3800, 0xb800, 0x6800, 0xe800, 0xfbff, 0x3e00, 0x5648, 0x5bff};
static const uint32_t E32[NWIDE] = {0, 0x80000000, 0x3f800000, 0xbf800000, 0x7f800000, 0xff800000, 0x7fc00000, 0xffc00001,
    0x7f800001, 0xffa00000, 1, 0x007fffff, 0x00800000, 0x80000001, 0x7f7fffff, 0x33800000, 0x40400000, 0x807fffff,
    0x40200000, 0xc0200000, 0x3f000000, 0xbf000000, 0x4f000000, 0xcf000000, 0x4f800000, 0x5f000000, 0xdf000000, 0x3fc00000};
static const uint64_t E64[NWIDE] = {0, 0x8000000000000000ull, 0x3ff0000000000000ull, 0xbff0000000000000ull,
    0x7ff0000000000000ull, 0xfff0000000000000ull, 0x7ff8000000000000ull, 0xfff8000000000001ull, 0x7ff0000000000001ull,
    0xfff4000000000000ull, 1, 0x000fffffffffffffull, 0x0010000000000000ull, 0x8000000000000001ull, 0x7fefffffffffffffull,
    0x3ca0000000000000ull, 0x4008000000000000ull, 0x800fffffffffffffull, 0x4004000000000000ull, 0xc004000000000000ull,
    0x3fe0000000000000ull, 0xbfe0000000000000ull, 0x41e0000000000000ull, 0xc1e0000000000000ull, 0x41f0000000000000ull,
    0x43e0000000000000ull, 0xc3e0000000000000ull, 0x3ff8000000000000ull};
static const int FMAI[9] = {0, 1, 2, 3, 4, 6, 8, 10, 14};
static const uint64_t EINT[12] = {0, 1, ~0ull, 0x7fffffffull, 0x80000000ull, 0xffffffffull, 0x7fffffffffffffffull,
    0x8000000000000000ull, 0x1000001ull, 0x1000003ull, 0x20000000000001ull, 0x8000008000000001ull};
// FPCR: 0, FZ, DN, FZ|DN, RMode RP/RM/RZ, FZ16, and everything at once (FZ|DN|FZ16|RZ).
static const uint64_t EFPCR[9] = {0, 1u << 24, 1u << 25, 3u << 24, 1u << 22, 2u << 22, 3u << 22, 1u << 19,
    (1u << 24) | (1u << 25) | (1u << 19) | (3u << 22)};

static uint64_t ev(int esz, int i) { return esz == 16 ? E16[i] : esz == 32 ? E32[i] : E64[i]; }

typedef struct {
    const char *name; uint32_t word;
    int vec;      // 0 scalar (lane 0, upper bits zero), 1 = 64-bit vector, 2 = 128-bit vector
    int esz;      // source lane size in bits
    int nin;      // operand count looped over: 1 (V0), 2 (V0,V1), 3 (V0,V1,+accumulator)
    int accr;     // register receiving the third operand (2 = Ra of FMADD, 3 = destination accumulator of FMLA)
    int intsrc;   // 1: V0 lanes / X0 come from the integer table (SCVTF/UCVTF)
} Op;

static Op ops[512]; static int nops;
static void add(const char *name, uint32_t word, int vec, int esz, int nin, int accr, int intsrc) {
    ops[nops++] = (Op){name, word, vec, esz, nin, accr, intsrc};
}
#define RN 0
#define RM1 (1u << 16)
#define RA2 (2u << 10)
#define RD3 3u
static void build_ops(void) {
    static char names[1024][32]; int nn = 0;
    const char *tn[4] = {"S", "D", "?", "H"}; int tesz[4] = {32, 64, 0, 16};
    #define NM(...) (snprintf(names[nn], 32, __VA_ARGS__), names[nn++])
    // scalar two-source: FMUL FDIV FADD FSUB FMAX FMIN FMAXNM FMINNM FNMUL
    const char *two[9] = {"FMUL", "FDIV", "FADD", "FSUB", "FMAX", "FMIN", "FMAXNM", "FMINNM", "FNMUL"};
    for (int t = 0; t < 4; t++) { if (t == 2) continue;
        for (int o = 0; o < 9; o++)
            add(NM("%s %s", two[o], tn[t]), 0x1E200800u | (uint32_t)t << 22 | (uint32_t)o << 12 | RM1 | RN << 5 | RD3, 0, tesz[t], 2, 0, 0);
        // scalar FMADD FMSUB FNMADD FNMSUB
        const char *f3[4] = {"FMADD", "FMSUB", "FNMADD", "FNMSUB"};
        for (int o = 0; o < 4; o++)
            add(NM("%s %s", f3[o], tn[t]), 0x1F000000u | (uint32_t)t << 22 | (uint32_t)(o >> 1) << 21 | (uint32_t)(o & 1) << 15 | RM1 | RA2 | RN << 5 | RD3, 0, tesz[t], 3, 2, 0);
        // scalar one-source: FABS FNEG FSQRT FRINT{N,P,M,Z,A,X,I}
        const char *one[] = {"FABS", "FNEG", "FSQRT", "FRINTN", "FRINTP", "FRINTM", "FRINTZ", "FRINTA", "FRINTX", "FRINTI"};
        const int oc[] = {1, 2, 3, 8, 9, 10, 11, 12, 14, 15};
        for (int o = 0; o < 10; o++)
            add(NM("%s %s", one[o], tn[t]), 0x1E204000u | (uint32_t)t << 22 | (uint32_t)oc[o] << 15 | RN << 5 | RD3, 0, tesz[t], 1, 0, 0);
        // FCMP / FCMPE register and zero forms (result is NZCV)
        for (int o = 0; o < 4; o++)
            add(NM("%s%s %s", o & 2 ? "FCMPE" : "FCMP", o & 1 ? "0" : "", tn[t]), 0x1E202000u | (uint32_t)t << 22 | (o & 1 ? 0 : RM1) | RN << 5 | (uint32_t)o << 3, 0, tesz[t], o & 1 ? 1 : 2, 0, 0);
        // FP <-> integer: FCVT{N,P,M,Z,A}{S,U} (W,X dest) and SCVTF/UCVTF (W,X source)
        const char *cv[] = {"FCVTNS", "FCVTNU", "FCVTAS", "FCVTAU", "FCVTPS", "FCVTPU", "FCVTMS", "FCVTMU", "FCVTZS", "FCVTZU"};
        const int cr[] = {0, 0, 0, 0, 1, 1, 2, 2, 3, 3}, co[] = {0, 1, 4, 5, 0, 1, 0, 1, 0, 1};
        for (int sf = 0; sf < 2; sf++) {
            for (int o = 0; o < 10; o++)
                add(NM("%s %s>%c", cv[o], tn[t], sf ? 'X' : 'W'), 0x1E200000u | (uint32_t)sf << 31 | (uint32_t)t << 22 | (uint32_t)cr[o] << 19 | (uint32_t)co[o] << 16 | RN << 5 | RD3, 0, tesz[t], 1, 0, 0);
            for (int u = 0; u < 2; u++)
                add(NM("%s %c>%s", u ? "UCVTF" : "SCVTF", sf ? 'X' : 'W', tn[t]), 0x1E200000u | (uint32_t)sf << 31 | (uint32_t)t << 22 | (uint32_t)(2 + u) << 16 | RN << 5 | RD3, 0, 64, 1, 0, 1);
        }
    }
    // FCVT between precisions (S<->D, H<->S, H<->D)
    add("FCVT D>S", 0x1E624000u | RD3, 0, 64, 1, 0, 0);
    add("FCVT S>D", 0x1E22C000u | RD3, 0, 32, 1, 0, 0);
    add("FCVT S>H", 0x1E23C000u | RD3, 0, 32, 1, 0, 0);
    add("FCVT H>S", 0x1EE24000u | RD3, 0, 16, 1, 0, 0);
    add("FCVT D>H", 0x1E63C000u | RD3, 0, 64, 1, 0, 0);
    add("FCVT H>D", 0x1EE2C000u | RD3, 0, 16, 1, 0, 0);
    // scalar estimate/step/extreme words (S and D)
    for (int d = 0; d < 2; d++) { uint32_t sz = (uint32_t)d << 22; int e = d ? 64 : 32; const char *x = d ? "D" : "S";
        add(NM("FRECPE %s", x), 0x5EA1D800u | sz | RD3, 0, e, 1, 0, 0);
        add(NM("FRSQRTE %s", x), 0x7EA1D800u | sz | RD3, 0, e, 1, 0, 0);
        add(NM("FRECPX %s", x), 0x5EA1F800u | sz | RD3, 0, e, 1, 0, 0);
        add(NM("FRECPS %s", x), 0x5E20FC00u | sz | RM1 | RD3, 0, e, 2, 0, 0);
        add(NM("FRSQRTS %s", x), 0x5EA0FC00u | sz | RM1 | RD3, 0, e, 2, 0, 0);
        add(NM("FMULX %s", x), 0x5E20DC00u | sz | RM1 | RD3, 0, e, 2, 0, 0);
    }
    // vector three-same FP: .4S (Q=1,sz=0) and .2D (Q=1,sz=1)
    struct { const char *n; uint32_t w; int acc; } v3[] = {
        {"FMAXNM", 0x0E20C400, 0}, {"FMLA", 0x0E20CC00, 1}, {"FADD", 0x0E20D400, 0}, {"FMULX", 0x0E20DC00, 0},
        {"FCMEQ", 0x0E20E400, 0}, {"FMAX", 0x0E20F400, 0}, {"FRECPS", 0x0E20FC00, 0}, {"FMINNM", 0x0EA0C400, 0},
        {"FMLS", 0x0EA0CC00, 1}, {"FSUB", 0x0EA0D400, 0}, {"FMIN", 0x0EA0F400, 0}, {"FRSQRTS", 0x0EA0FC00, 0},
        {"FMAXNMP", 0x2E20C400, 0}, {"FADDP", 0x2E20D400, 0}, {"FMUL", 0x2E20DC00, 0}, {"FCMGE", 0x2E20E400, 0},
        {"FACGE", 0x2E20EC00, 0}, {"FMAXP", 0x2E20F400, 0}, {"FDIV", 0x2E20FC00, 0}, {"FMINNMP", 0x2EA0C400, 0},
        {"FABD", 0x2EA0D400, 0}, {"FCMGT", 0x2EA0E400, 0}, {"FACGT", 0x2EA0EC00, 0}, {"FMINP", 0x2EA0F400, 0}};
    for (int d = 0; d < 2; d++) for (unsigned k = 0; k < sizeof v3 / sizeof v3[0]; k++)
        add(NM("%s V.%s", v3[k].n, d ? "2D" : "4S"), v3[k].w | 0x40000000u | (uint32_t)d << 22 | RM1 | RN << 5 | RD3,
            2, d ? 64 : 32, v3[k].acc ? 3 : 2, v3[k].acc ? 3 : 0, 0);
    // vector two-register misc FP: .4S and .2D
    struct { const char *n; uint32_t w; int is; } v2[] = {
        {"FABS", 0x0EA0F800, 0}, {"FNEG", 0x2EA0F800, 0}, {"FSQRT", 0x2EA1F800, 0}, {"FRECPE", 0x0EA1D800, 0},
        {"FRSQRTE", 0x2EA1D800, 0}, {"FRINTN", 0x0E218800, 0}, {"FRINTM", 0x0E219800, 0}, {"FRINTP", 0x0EA18800, 0},
        {"FRINTZ", 0x0EA19800, 0}, {"FRINTA", 0x2E218800, 0}, {"FRINTX", 0x2E219800, 0}, {"FRINTI", 0x2EA19800, 0},
        {"FCVTNS", 0x0E21A800, 0}, {"FCVTMS", 0x0E21B800, 0}, {"FCVTAS", 0x0E21C800, 0}, {"FCVTPS", 0x0EA1A800, 0},
        {"FCVTZS", 0x0EA1B800, 0}, {"FCVTNU", 0x2E21A800, 0}, {"FCVTMU", 0x2E21B800, 0}, {"FCVTAU", 0x2E21C800, 0},
        {"FCVTPU", 0x2EA1A800, 0}, {"FCVTZU", 0x2EA1B800, 0}, {"SCVTF", 0x0E21D800, 1}, {"UCVTF", 0x2E21D800, 1}};
    for (int d = 0; d < 2; d++) for (unsigned k = 0; k < sizeof v2 / sizeof v2[0]; k++)
        add(NM("%s V.%s", v2[k].n, d ? "2D" : "4S"), v2[k].w | 0x40000000u | (uint32_t)d << 22 | RN << 5 | RD3,
            2, d ? 64 : 32, 1, 0, v2[k].is);
    // across lanes (.4S) and scalar pairwise
    add("FMAXV S.4S", 0x6E30F800u | RD3, 2, 32, 1, 0, 0); add("FMINV S.4S", 0x6EB0F800u | RD3, 2, 32, 1, 0, 0);
    add("FMAXNMV S.4S", 0x6E30C800u | RD3, 2, 32, 1, 0, 0); add("FMINNMV S.4S", 0x6EB0C800u | RD3, 2, 32, 1, 0, 0);
    add("FADDP S.2S", 0x7E30D800u | RD3, 1, 32, 1, 0, 0); add("FADDP D.2D", 0x7E70D800u | RD3, 2, 64, 1, 0, 0);
    add("FMAXP D.2D", 0x7E70F800u | RD3, 2, 64, 1, 0, 0); add("FMINP D.2D", 0x7EF0F800u | RD3, 2, 64, 1, 0, 0);
    add("FMAXNMP D.2D", 0x7E70C800u | RD3, 2, 64, 1, 0, 0); add("FMINNMP D.2D", 0x7EF0C800u | RD3, 2, 64, 1, 0, 0);
}

static void set_lane(int reg, int k, int esz, uint64_t bits) {
    uint8_t *b = (uint8_t *)&c.v[2 * reg];
    memcpy(b + k * (esz / 8), &bits, esz / 8);
}
// Fills register `reg` for operand index `idx`: scalar words use lane 0 only; vectors rotate the value table by
// lane so every lane sees a different value while lane 0 enumerates the full table.
static void fill(const Op *o, int reg, int idx, int n, int intsrc) {
    int lanes = o->vec == 0 ? 1 : (o->vec == 2 ? 128 : 64) / o->esz;
    for (int k = 0; k < lanes; k++) {
        int j = (idx + k) % n;
        uint64_t m = o->esz == 64 ? ~0ull : (1ull << o->esz) - 1;
        set_lane(reg, k, o->esz, intsrc ? EINT[j % 12] & m : ev(o->esz, j));
    }
}
static void edge_corpus(void) {
    for (int oi = 0; oi < nops; oi++) {
        const Op *o = &ops[oi];
        int na = o->nin == 1 ? NWIDE : o->nin == 2 ? NCORE : 9;
        int nb = o->nin >= 2 ? na : 1, nc = o->nin == 3 ? 9 : 1;
        if (o->intsrc) na = 12;
        for (int f = 0; f < 9; f++)
            for (int a = 0; a < na; a++) for (int b = 0; b < nb; b++) for (int cc = 0; cc < nc; cc++) {
                memset(&c, 0, sizeof c);
                int ia = o->nin == 3 ? FMAI[a] : a, ib = o->nin == 3 ? FMAI[b] : b, ic = o->nin == 3 ? FMAI[cc] : 0;
                if (o->intsrc) { c.x[0] = EINT[a]; fill(o, 0, a, 12, 1); }
                else fill(o, 0, ia, 28, 0);
                if (o->nin >= 2) fill(o, 1, ib, 28, 0);
                // The destination starts as an unrelated value so "result not written" shows up.
                fill(o, 3, (ia + 2 * ib + 5) % NCORE, 28, 0);
                if (o->nin == 3) fill(o, o->accr, ic, 28, 0);
                run_case(o->word, EFPCR[f]);
            }
    }
}

// ---- Berkeley TestFloat vectors (--vectors OP) -------------------------------------------------------
// Reads `testfloat_gen` lines on stdin (`a [b [c]] result flags`, hex), runs the matching scalar instruction on
// THIS CPU with the operands in V0/V1/V2 (or X0), and prints the same trace lines as every other mode, so
// `fuzz-replay` replays them. The host result is the reference. TestFloat's own result column is only
// compared for information (counts and the first lines on stderr): it decides nothing, because it follows
// SoftFloat's ARM-VFPv2 rules, which can differ from this CPU (denormal flushing, NaN payloads, saturation).
typedef struct {
    uint32_t word; uint64_t fpcr;
    int nargs, esz;   // operands per line, FP lane width (32 or 64)
    int kind;         // 0 FP result in V3, 1 integer result in X3, 2 FCMP/FCMPE flags
    int cmp;          // kind 2: 0 eq (Z), 1 lt (N), 2 le (N or Z)
    int rbits;        // result width in bits
    int intsrc;       // operand 0 is an integer in X0
} VOp;

// Fills `v` for TestFloat function `op` under rounding mode `rm`. Returns 1 (after saying why) if unsupported.
static int vec_op(const char *op, const char *rm, int exact, int fz, VOp *v) {
    static const char *rms[] = {"near_even", "max", "min", "minMag", "near_maxMag"};   // FPCR.RMode 0 RN, 1 RP, 2 RM, 3 RZ
    int rmi = -1, t, sf, u, fpcr_rm = 1;
    memset(v, 0, sizeof *v);
    for (int i = 0; i < 5; i++) if (!strcmp(rm, rms[i])) rmi = i;
    if (rmi < 0) { fprintf(stderr, "unknown --rmode %s\n", rm); return 1; }
    const char *tail = strchr(op, '_') ? strchr(op, '_') + 1 : "";
    int fp_src = !strncmp(op, "f32_", 4) || !strncmp(op, "f64_", 4);
    t = !strncmp(op, "f64", 3);
    v->esz = v->rbits = t ? 64 : 32;
    if (fp_src) {
        static const char *two[] = {"mul", "div", "add", "sub"};   // FMUL FDIV FADD FSUB: opcode field 0..3
        static const char *cmps[] = {"eq", "eq_signaling", "lt", "lt_quiet", "le", "le_quiet"};
        int hit = 0;
        for (int o = 0; o < 4; o++) if (!strcmp(tail, two[o])) {
            v->word = 0x1E200800u | (uint32_t)t << 22 | (uint32_t)o << 12 | RM1 | RD3; v->nargs = 2; hit = 1;
        }
        if (!strcmp(tail, "sqrt")) { v->word = 0x1E204000u | (uint32_t)t << 22 | 3u << 15 | RD3; v->nargs = 1; hit = 1; }
        if (!strcmp(tail, "mulAdd")) {   // FMADD Sd = Sa + Sn * Sm with n = a, m = b, a = c
            v->word = 0x1F000000u | (uint32_t)t << 22 | RM1 | RA2 | RD3; v->nargs = 3; hit = 1;
        }
        if (!strcmp(tail, "roundToInt")) {   // FRINTN/P/M/Z/A, or with -exact FRINTX (uses FPCR.RMode, raises inexact)
            static const uint32_t oc[] = {8, 9, 10, 11, 12};
            if (exact && rmi == 4) { fprintf(stderr, "roundToInt -exact has no near_maxMag form (FRINTX uses FPCR.RMode)\n"); return 1; }
            v->word = 0x1E204000u | (uint32_t)t << 22 | (exact ? 14u : oc[rmi]) << 15 | RD3; v->nargs = 1; hit = 1;
            fpcr_rm = exact;
        }
        if (!strcmp(tail, "to_f64") || !strcmp(tail, "to_f32")) {   // FCVT between S and D
            int dst64 = tail[4] == '6';
            if (t == dst64) { fprintf(stderr, "unsupported op %s\n", op); return 1; }
            v->word = (t ? 0x1E624000u : 0x1E22C000u) | RD3; v->nargs = 1; v->rbits = dst64 ? 64 : 32; hit = 1;
        }
        static const char *ints[] = {"to_i32", "to_i64", "to_ui32", "to_ui64"};
        for (int k = 0; k < 4; k++) if (!strcmp(tail, ints[k])) {
            // FCVT{N,P,M,Z}{S,U}: rmode field N 0, P 1, M 2, Z 3; FCVTA{S,U}: rmode 0, opcode 4/5
            static const uint32_t rf[] = {0, 1, 2, 3, 0};
            sf = k & 1; u = k >> 1;
            v->word = 0x1E200000u | (uint32_t)sf << 31 | (uint32_t)t << 22 | rf[rmi] << 19 | ((rmi == 4 ? 4u : 0u) + (uint32_t)u) << 16 | RD3;
            v->nargs = 1; v->kind = 1; v->rbits = sf ? 64 : 32; fpcr_rm = 0; hit = 1;
        }
        for (int k = 0; k < 6; k++) if (!strcmp(tail, cmps[k])) {   // eq and *_quiet are FCMP, eq_signaling/lt/le are FCMPE
            int quiet = k == 0 || (k & 1);
            v->word = 0x1E202000u | (uint32_t)t << 22 | RM1 | (quiet ? 0u : 2u << 3); v->nargs = 2; v->kind = 2;
            v->cmp = k / 2; v->rbits = 1; fpcr_rm = 0; hit = 1;
        }
        if (!hit) { fprintf(stderr, "unsupported --vectors op %s\n", op); return 1; }
    } else if ((!strncmp(op, "i32_", 4) || !strncmp(op, "i64_", 4) || !strncmp(op, "ui32_", 5) || !strncmp(op, "ui64_", 5)) &&
               (!strcmp(tail, "to_f32") || !strcmp(tail, "to_f64"))) {   // SCVTF / UCVTF from X0
        u = op[0] == 'u'; sf = op[u + 1] == '6'; t = tail[4] == '6';
        v->rbits = t ? 64 : 32;
        v->word = 0x1E200000u | (uint32_t)sf << 31 | (uint32_t)t << 22 | (uint32_t)(2 + u) << 16 | RD3;
        v->nargs = 1; v->intsrc = 1;
        v->esz = v->rbits;
    } else { fprintf(stderr, "unsupported --vectors op %s\n", op); return 1; }
    if (rmi == 4 && !(v->kind == 1 || (!strcmp(tail, "roundToInt") && !exact))) {
        fprintf(stderr, "near_maxMag applies only to FCVTAS/FCVTAU and FRINTA (op %s)\n", op); return 1;
    }
    v->fpcr = (fpcr_rm ? (uint64_t)rmi << 22 : 0) | (fz ? 1ull << 24 : 0);
    return 0;
}

static uint64_t vmask(int bits) { return bits >= 64 ? ~0ull : (1ull << bits) - 1; }

static int run_vectors(const char *op, const char *rm, int exact, int fz) {
    VOp v;
    if (vec_op(op, rm, exact, fz, &v)) return 2;
    char line[512];
    uint64_t lines = 0, bad_val = 0, bad_flags = 0;
    while (fgets(line, sizeof line, stdin)) {
        uint64_t f[6]; int n = 0;
        for (char *p = strtok(line, " \t\r\n"); p && n < 6; p = strtok(NULL, " \t\r\n")) f[n++] = strtoull(p, 0, 16);
        if (n == 0) continue;
        if (n != v.nargs + 2) { fprintf(stderr, "vectors %s: expected %d fields, got %d on input line %llu\n", op, v.nargs + 2, n, (unsigned long long)lines + 1); return 2; }
        lines++;
        memset(&c, 0, sizeof c);
        c.v[6] = c.v[7] = UINT64_C(0xdeadbeefcafef00d);   // destination starts as a known junk value
        if (v.intsrc) c.x[0] = f[0];
        else {
            set_lane(0, 0, v.esz, f[0]);
            if (v.nargs >= 2) set_lane(1, 0, v.esz, f[1]);
            if (v.nargs == 3) set_lane(2, 0, v.esz, f[2]);
        }
        uint64_t before = nt;
        run_case(v.word, v.fpcr);
        if (nt == before) continue;   // SIGILL: already reported as a U line
        uint64_t host, want = f[v.nargs] & vmask(v.rbits), fs = c.ofpsr;
        if (v.kind == 0) host = c.ov[6] & vmask(v.rbits);
        else if (v.kind == 1) host = c.ox[3] & vmask(v.rbits);
        else {
            uint64_t nz = c.onzcv >> 28, N = (nz >> 3) & 1, Z = (nz >> 2) & 1;
            host = v.cmp == 0 ? Z : v.cmp == 1 ? N : (N | Z);
        }
        // FPSR IOC DZC OFC UFC IXC (bits 0..4) -> TestFloat invalid 16, infinite 8, overflow 4, underflow 2, inexact 1
        uint64_t hf = ((fs & 1) << 4) | ((fs >> 1 & 1) << 3) | ((fs >> 2 & 1) << 2) | ((fs >> 3 & 1) << 1) | (fs >> 4 & 1);
        int dv = host != want, df = hf != f[v.nargs + 1];
        bad_val += dv; bad_flags += df;
        if ((dv || df) && bad_val + bad_flags <= 10)
            fprintf(stderr, "X %s %s%s in=%llx,%llx,%llx testfloat=%llx/%llx host=%llx/%llx\n", op, rm, fz ? " fz" : "",
                    (unsigned long long)f[0], (unsigned long long)(v.nargs > 1 ? f[1] : 0), (unsigned long long)(v.nargs > 2 ? f[2] : 0),
                    (unsigned long long)want, (unsigned long long)f[v.nargs + 1], (unsigned long long)host, (unsigned long long)hf);
    }
    fprintf(stderr, "fuzz_host vectors op=%s rmode=%s fz=%d exact=%d vectors=%llu executed=%llu undefined(SIGILL)=%llu"
            " testfloat_result_differs=%llu testfloat_flags_differ=%llu (informational)\n", op, rm, fz, exact,
            (unsigned long long)lines, (unsigned long long)nt, (unsigned long long)nu, (unsigned long long)bad_val, (unsigned long long)bad_flags);
    return 0;
}

// Published v0.2.0 inputs: explicit register bits, no PRNG or expected outputs.
// Keep these stable so hardware captures can be reproduced by case name.
static int named_case(const char *name) {
    memset(&c, 0, sizeof c);
    uint32_t w;
    if (!strcmp(name, "default-nan-mul2d")) {
        w = 0x6e62dc20; c.v[4] = c.v[5] = UINT64_C(0x7ff0000000000000);
    } else if (!strcmp(name, "snan-add-d")) {
        w = 0x1e622820; c.v[2] = UINT64_C(0x7ff0000000000042); c.v[4] = UINT64_C(0x3ff0000000000000);
    } else if (!strcmp(name, "qnan-fmaxnm-d")) {
        w = 0x1e626820; c.v[2] = UINT64_C(0xfff8000000000042); c.v[4] = UINT64_C(0x4000000000000000);
    } else if (!strcmp(name, "frintn-tie-d")) {
        w = 0x1e644020; c.v[2] = UINT64_C(0x4004000000000000);
    } else if (!strcmp(name, "frinta-negative-tie-d")) {
        w = 0x1e664020; c.v[2] = UINT64_C(0xc004000000000000);
    } else if (!strcmp(name, "fcmp-unordered-d")) {
        w = 0x1e622020; c.v[2] = UINT64_C(0x7ff8000000000042); c.v[4] = UINT64_C(0x3ff0000000000000);
    } else if (!strcmp(name, "fcvtzs-negative-d")) {
        w = 0x9e780020; c.v[2] = UINT64_C(0xc00e000000000000);
    } else if (!strcmp(name, "sqadd-saturate-16b")) {
        w = 0x4e220c20; c.v[2] = c.v[3] = UINT64_C(0x7f807f807f807f80);
        c.v[4] = c.v[5] = UINT64_C(0x01ff01ff01ff01ff);
    } else if (!strcmp(name, "adds-signed-overflow")) {
        w = 0xab020020; c.x[1] = UINT64_C(0x7fffffffffffffff); c.x[2] = 1;
    } else if (!strcmp(name, "adcs-carry-wrap")) {
        w = 0xba020020; c.x[1] = UINT64_MAX; c.nzcv = UINT64_C(2) << 28;
    } else if (!strcmp(name, "sbfm-sign-extend")) {
        w = 0x93483c20; c.x[1] = UINT64_C(0x123456789abc8000);
    } else if (!strcmp(name, "bfm-wrap-insert")) {
        w = 0xb3781c20; c.x[0] = UINT64_C(0xaaaaaaaaaaaaaaaa); c.x[1] = UINT64_C(0x81);
    } else return 0;
    run_case(w, 0);
    return 1;
}

// Host CPU identity, printed with every run's counts so a log names the chip that produced it: uname -m, and on Linux
// the MIDR fields (/proc/cpuinfo CPU implementer/architecture/variant/part) and the model name when present. Older logs
// (traces and reports written before this line existed) do not name the CPU; only new runs are identified.
static void print_host_identity(void) {
    struct utsname u;
    fprintf(stderr, "cpu: arch=%s", uname(&u) == 0 ? u.machine : "unknown");
#ifdef __linux__
    FILE *f = fopen("/proc/cpuinfo", "r");
    if (f) {
        char line[256], impl[32] = "", arch[32] = "", var[32] = "", part[32] = "", model[128] = "";
        while (fgets(line, sizeof line, f)) {
            char *colon = strchr(line, ':');
            if (!colon) continue;
            *colon = 0;
            char *key = line, *val = colon + 1;
            while (*val == ' ' || *val == '\t') val++;
            val[strcspn(val, "\n")] = 0;   // first occurrence only: /proc/cpuinfo repeats these per core
            if (!strncmp(key, "CPU implementer", 15) && !impl[0]) snprintf(impl, sizeof impl, "%s", val);
            else if (!strncmp(key, "CPU architecture", 16) && !arch[0]) snprintf(arch, sizeof arch, "%s", val);
            else if (!strncmp(key, "CPU variant", 11) && !var[0]) snprintf(var, sizeof var, "%s", val);
            else if (!strncmp(key, "CPU part", 8) && !part[0]) snprintf(part, sizeof part, "%s", val);
            else if (!strncmp(key, "model name", 10) && !model[0]) snprintf(model, sizeof model, "%s", val);
        }
        fclose(f);
        if (impl[0]) fprintf(stderr, " implementer=%s", impl);
        if (arch[0]) fprintf(stderr, " architecture=%s", arch);
        if (var[0]) fprintf(stderr, " variant=%s", var);
        if (part[0]) fprintf(stderr, " part=%s", part);
        if (model[0]) fprintf(stderr, " model=\"%s\"", model);
    }
#endif
#ifdef __APPLE__
    {
        char brand[128];
        size_t size = sizeof brand;
        if (sysctlbyname("machdep.cpu.brand_string", brand, &size, NULL, 0) == 0) fprintf(stderr, " model=\"%s\"", brand);
    }
#endif
    fprintf(stderr, "\n");
}

int main(int argc, char **argv) {
    uint64_t sd = 1, count = 1000;
    int edge = 0, list_words = 0, fpcr_mix = 0, vexact = 0, vfz = 0;
    const char *family = "default";
    const char *vop = NULL, *vrm = "near_even";
    uint32_t wmask = 0, wval = 0;
    const char *case_name = NULL;
    for (int i = 1; i < argc; i++) {
        if (!strcmp(argv[i], "--list-words")) { list_words = 1; continue; }
        // --fpcr-mix: run each random case under one of 10 FPCR values (default, FZ, DN, FZ+DN, RP, RM, RZ, FZ+DN+RZ, FZ16, FZ+DN+FZ16+RZ)
        if (!strcmp(argv[i], "--fpcr-mix")) { fpcr_mix = 1; continue; }
        // --exact / --fz (with --vectors): roundToInt via FRINTX (inexact raised) / FPCR.FZ set
        if (!strcmp(argv[i], "--exact")) { vexact = 1; continue; }
        if (!strcmp(argv[i], "--fz")) { vfz = 1; continue; }
        if (i + 1 >= argc) { fprintf(stderr, "options require values\n"); return 2; }
        // --vectors OP --rmode near_even|minMag|min|max|near_maxMag: TestFloat function name and rounding mode
        if (!strcmp(argv[i], "--vectors")) { vop = argv[++i]; continue; }
        if (!strcmp(argv[i], "--rmode")) { vrm = argv[++i]; continue; }
        // --word-mask M --word-value V: force the bits in M to V in every generated word (target one encoding class)
        if (!strcmp(argv[i], "--word-mask")) wmask = (uint32_t)strtoull(argv[++i], 0, 0);
        else if (!strcmp(argv[i], "--word-value")) wval = (uint32_t)strtoull(argv[++i], 0, 0);
        else if (!strcmp(argv[i], "--seed")) sd = strtoull(argv[++i], 0, 0);
        else if (!strcmp(argv[i], "--count")) count = strtoull(argv[++i], 0, 0);
        else if (!strcmp(argv[i], "--case")) case_name = argv[++i];
        // --family default|mem|sve|int: the 16 data-processing families (default), loads/stores against a host data page, SVE
        // words with random predicate registers, or integer scalar words (see README.md)
        else if (!strcmp(argv[i], "--family")) family = argv[++i];
        else if (!strcmp(argv[i], "--corpus") && !strcmp(argv[i + 1], "edge")) { edge = 1; i++; }
        else { fprintf(stderr, "usage: fuzz_host [--seed N] [--count N] [--fpcr-mix] [--family default|mem|sve|int|atomic|excl|branch] [--word-mask M --word-value V] [--case NAME (see conformance/arm64-v0.2.0/README.md)] | --corpus edge [--list-words] | --vectors OP [--rmode R] [--exact] [--fz] < testfloat_gen output\n"); return 2; }
    }
    if (strcmp(family, "default") && strcmp(family, "mem") && strcmp(family, "sve") && strcmp(family, "int") && strcmp(family, "atomic") && strcmp(family, "excl") && strcmp(family, "branch")) {
        fprintf(stderr, "unknown --family %s (default, mem, sve, int, atomic, excl or branch)\n", family);
        return 2;
    }
    if (list_words) {
        build_ops();
        for (int i = 0; i < nops; i++) printf("%08x %s\n", ops[i].word, ops[i].name);
        return 0;
    }
    seed(sd);
    size_t tlen = (uintptr_t)tmpl_end - (uintptr_t)tmpl_start;
    page = mmap(0, 16384, PROT_READ | PROT_WRITE | PROT_EXEC, MAP_PRIVATE | MAP_ANON | JIT_FLAGS, -1, 0);
    if (page == MAP_FAILED) { perror("mmap"); return 1; }
    woff = (uintptr_t)tmpl_word - (uintptr_t)tmpl_start;
    struct sigaction sa; memset(&sa, 0, sizeof sa); sa.sa_handler = on_fault; sigemptyset(&sa.sa_mask);
    sa.sa_flags = SA_NODEFER;
    sigaction(SIGILL, &sa, 0);
    sigaction(SIGSEGV, &sa, 0);
    sigaction(SIGBUS, &sa, 0);
    JIT_WRITE(1);
    memcpy(page, (void *)tmpl_start, tlen);
    size_t tlen_sve = (uintptr_t)tmpl_sve_end - (uintptr_t)tmpl_sve_start;
    memcpy(page + SVE_OFF, (void *)tmpl_sve_start, tlen_sve);
    size_t tlen_br = (uintptr_t)tmpl_br_end - (uintptr_t)tmpl_br_start;
    if (tlen >= BR_OFF || BR_OFF + tlen_br >= SVE_OFF) { fprintf(stderr, "template copies overlap in the JIT page\n"); return 1; }
    memcpy(page + BR_OFF, (void *)tmpl_br_start, tlen_br);
    JIT_WRITE(0);
    ICACHE(page, tlen);
    ICACHE(page + SVE_OFF, tlen_sve);
    ICACHE(page + BR_OFF, tlen_br);
    size_t tlen_x = (uintptr_t)tmpl_x_end - (uintptr_t)tmpl_x_start;
    if (SVE_OFF + tlen_sve >= X_OFF || X_OFF + tlen_x >= 16384) { fprintf(stderr, "template copies overlap in the JIT page\n"); return 1; }
    JIT_WRITE(1);
    memcpy(page + X_OFF, (void *)tmpl_x_start, tlen_x);
    JIT_WRITE(0);
    ICACHE(page + X_OFF, tlen_x);
    fn_x = (void (*)(ctx_t *))(page + X_OFF);
    woff_x = X_OFF + ((uintptr_t)tmpl_x_word - (uintptr_t)tmpl_x_start);
    fn_br = (void (*)(ctx_t *))(page + BR_OFF);
    woff_br = BR_OFF + ((uintptr_t)tmpl_br_word - (uintptr_t)tmpl_br_start);
    fn = (void (*)(ctx_t *))page;
    fn_sve = (void (*)(ctx_t *))(page + SVE_OFF);
    woff_sve = SVE_OFF + ((uintptr_t)tmpl_sve_word - (uintptr_t)tmpl_sve_start);
    // Data page (one page of data, one PROT_NONE guard page). The address hint keeps the addresses in the trace the
    // same from run to run when the kernel honours it; the trace carries the real address either way.
    data_ps = (size_t)sysconf(_SC_PAGESIZE);
    data_page = mmap((void *)(uintptr_t)0x200000000ull, 2 * data_ps, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANON, -1, 0);
    if ((void *)data_page == MAP_FAILED || mprotect(data_page + data_ps, data_ps, PROT_NONE) != 0) { perror("data page"); return 1; }
    if (vop) {
        print_host_identity();
        int rc = run_vectors(vop, vrm, vexact, vfz);
        return rc;
    }
    if (case_name) {
        if (!named_case(case_name)) { fprintf(stderr, "unknown case: %s\n", case_name); return 2; }
        print_host_identity();
        fprintf(stderr, "fuzz_host case=%s executed=%llu undefined(SIGILL)=%llu\n", case_name,
                (unsigned long long)nt, (unsigned long long)nu);
        return nu ? 1 : 0;
    }
    if (edge) {
        build_ops();
        edge_corpus();
        print_host_identity();
        fprintf(stderr, "fuzz_host corpus=edge words=%d executed=%llu undefined(SIGILL)=%llu\n", nops,
                (unsigned long long)nt, (unsigned long long)nu);
        return 0;
    }
    {
        int missing_bf16 = !host_has_feature("hw.optional.arm.FEAT_BF16", 1ul << 14);
        int missing_i8mm = !host_has_feature("hw.optional.arm.FEAT_I8MM", 1ul << 13);
        if (missing_bf16 || missing_i8mm) {
            printf("F missing=%s%s%s\n",
                   missing_bf16 ? "bf16" : "",
                   (missing_bf16 && missing_i8mm) ? "," : "",
                   missing_i8mm ? "i8mm" : "");
        }
    }
#ifdef FUZZ_HOST_MODEL
    if (strcmp(family, "sve") || wmask) { fprintf(stderr, "model build: only --family sve is wired up\n"); return 2; }
    int sve_vl = model_vl_bytes();
#else
    int sve_vl = host_sve_vl();
#endif
    if (!strcmp(family, "sve")) {
        // Predicates are only compared at a 128-bit vector length (what Ounce-Core models); say so and stop otherwise.
        const char *why = sve_vl == 0 ? "sve-unavailable" : sve_vl != 16 ? "sve-vl-not-128" : NULL;
        if (why) {
            printf("H sve_vl=%d skip=%s\n", sve_vl, why);
            fprintf(stderr, "fuzz_host --family sve: host SVE vector length is %d bytes (need 16); nothing was run (%s)\n", sve_vl, why);
            return 0;
        }
        printf("H sve_vl=%d\n", sve_vl);
    }
    for (uint64_t n = 0; n < count; n++) {
        uint32_t w;
        g_mem = g_pred = 0;
        g_br = !strcmp(family, "branch");
        {
            w = !strcmp(family, "mem") ? gen_mem_word() : !strcmp(family, "sve") ? gen_sve_word() : !strcmp(family, "int") ? gen_int_word() : !strcmp(family, "atomic") ? gen_atomic_word() : !strcmp(family, "excl") ? gen_excl_word() : !strcmp(family, "branch") ? gen_branch_word() : gen_word();
            if (wmask) w = (w & ~wmask) | wval;
            for (int i = 0; i < 31; i++) c.x[i] = rand_x();
            c.x[18] = 0; // macOS reserves x18 (the kernel clears it on a context switch); replay does not compare it
            c.nzcv = (uint64_t)(rnd() & 0xF) << 28;
            for (int i = 0; i < 32; i++) {
                int m = rnd() % 6;
                c.v[2 * i] = rand_v64(m);
                c.v[2 * i + 1] = (rnd() & 1) ? rand_v64(m) : rand_v64(rnd() % 6);
                if (rnd() % 8 == 0) c.v[2 * i + 1] = 0; // scalar-style values with zeroed upper half
            }
            if (rnd() % 4 == 0) { // make operand registers alias in a few cases (same-register forms)
                int a = rnd() % 32, b = rnd() % 32; c.v[2 * a] = c.v[2 * b]; c.v[2 * a + 1] = c.v[2 * b + 1];
            }
        }
        static const uint64_t mixes[10] = {
            0, 1u << 24, 1u << 25, 3u << 24, 1u << 22, 2u << 22, 3u << 22,
            (3u << 24) | (3u << 22), 1u << 19, (3u << 24) | (3u << 22) | (1u << 19)
        };
        if (!strcmp(family, "int") && !wmask) {
            if (int_skip(w)) { printf("K int-nondeterministic %08x\n", w); nk++; continue; }
            w = int_prepare(w);
        }
        int cls = mem_class(w);
        if (cls == MC_SKIP) { printf("K mem-unsupported %08x\n", w); nk++; continue; }
        if (cls != MC_NOTMEM) {   // a load/store the harness can set up: window filled with random bytes, base register aimed
            for (int i = 0; i < WIN; i += 8) { uint64_t r = rnd(); memcpy(data_page + i, &r, 8); }
            w = mem_prepare(w, cls, rnd() % 16 == 0);
            memcpy(win_in, data_page, WIN);
            g_mem = 1;
        }
        if (is_sve(w)) {
            const char *why = (w >> 31) ? "sve-memory" : is_ffr(w) ? "ffr" : sve_uses_sp(w) ? "sve-sp" : sve_vl == 0 ? "sve-unavailable" : sve_vl != 16 ? "sve-vl-not-128" : NULL;
            if (why) { printf("K %s %08x\n", why, w); nk++; continue; }
            for (int i = 0; i < 16; i++) c.pin[i] = rand_p();
            if (rnd() % 4 == 0) c.pin[rnd() % 16] = c.pin[rnd() % 16];   // aliased predicates
            g_pred = 1;
        }
        run_case(w, fpcr_mix ? mixes[rnd() % 10] : 0);
    }
    // After the single words, so that their stream for a seed does not change.
    uint64_t pairs = strcmp(family, "excl") || wmask ? 0 : count / 4;
    for (uint64_t n = 0; n < pairs; n++) excl_pair_case();
    print_host_identity();
    fprintf(stderr, "fuzz_host seed=%llu words=%llu executed=%llu undefined(SIGILL)=%llu", (unsigned long long)sd,
            (unsigned long long)count, (unsigned long long)nt, (unsigned long long)nu);
    if (nf || nk) fprintf(stderr, " faulted(SIGSEGV/SIGBUS)=%llu skipped(K)=%llu", (unsigned long long)nf, (unsigned long long)nk);
    if (pairs) fprintf(stderr, " exclusive-pairs=%llu", (unsigned long long)pairs);
    fprintf(stderr, "\n");
    return 0;
}
