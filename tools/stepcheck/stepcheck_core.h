// stepcheck_core.h: the parts of stepcheck that do not need ptrace, so they build and test on any host.
//
// Snapshot layout, FNV-1a state hash and the `ounce.trace.v1` writer match src/trace.rs (State, 784 bytes)
// and src/trace_summary.rs (state_hash, Step::to_json). See docs/verify/stepcheck/README.md.
#ifndef STEPCHECK_CORE_H
#define STEPCHECK_CORE_H

#include <inttypes.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

#if !defined(__BYTE_ORDER__) || __BYTE_ORDER__ != __ORDER_LITTLE_ENDIAN__
#error "stepcheck assumes a little-endian host (the state hash is defined over little-endian bytes)"
#endif

// x0..x30, sp, v0..v31 as (lo, hi) pairs, then NZCV, FPSR, FPCR. Same bytes as `State` in hwcheck.c.
typedef struct {
    uint64_t x[31];
    uint64_t sp;
    uint64_t v[64];
    uint32_t nzcv, fpsr, fpcr, pad;
} ScState;
_Static_assert(sizeof(ScState) == 784, "ScState layout");

#define SC_NZCV_MASK 0xF0000000u

// ---- state hash (src/trace_summary.rs state_hash: FNV-1a over pc then the 784 state bytes) ----

static inline uint64_t sc_hash(uint64_t pc, const ScState *s) {
    uint64_t h = 0xcbf29ce484222325ull;
    unsigned char pcb[8];
    memcpy(pcb, &pc, 8);
    const unsigned char *b = (const unsigned char *)s;
    for (size_t i = 0; i < 8 + sizeof *s; i++) {
        h ^= i < 8 ? pcb[i] : b[i - 8];
        h *= 0x100000001b3ull;
    }
    return h;
}

// ---- normalisation ----

// Values inside the native stack window [lo, hi) are shifted by `delta` so they equal the emulator's.
typedef struct {
    int enabled;
    uint64_t lo, hi, delta;
} ScNorm;

static inline uint64_t sc_rebase(const ScNorm *n, uint64_t v) {
    return n->enabled && v >= n->lo && v < n->hi ? v + n->delta : v;
}

#define SC_STACK_BELOW (8ull << 20)
#define SC_STACK_ABOVE (64ull << 10)

static inline void sc_norm_init(ScNorm *n, uint64_t native_sp0, uint64_t emu_sp0) {
    n->enabled = 1;
    n->lo = native_sp0 - SC_STACK_BELOW;
    n->hi = native_sp0 + SC_STACK_ABOVE;
    n->delta = emu_sp0 - native_sp0;
}

// Raw kernel registers -> comparable state: x0..x30 and sp rebased, NZCV only from pstate.
// `vregs` is 32 x 16 bytes little-endian (as NT_PRFPREG returns them).
static inline void sc_make_state(ScState *s, const uint64_t x[31], uint64_t sp, uint64_t pstate,
                                 const unsigned char vregs[32][16], uint32_t fpsr, uint32_t fpcr,
                                 const ScNorm *n) {
    memset(s, 0, sizeof *s);
    for (int i = 0; i < 31; i++) s->x[i] = sc_rebase(n, x[i]);
    s->sp = sc_rebase(n, sp);
    for (int i = 0; i < 32; i++) memcpy(&s->v[2 * i], vregs[i], 16);
    s->nzcv = (uint32_t)pstate & SC_NZCV_MASK;
    s->fpsr = fpsr;
    s->fpcr = fpcr;
}

// ---- instruction guards ----

// Load/store exclusive (LDXR/LDAXR/STXR/STLXR and the pair forms): o2 = 0 in the exclusive/ordered group.
// A single-stepped exclusive pair never succeeds, so the program cannot be checked this way.
static inline int sc_is_exclusive(uint32_t op) { return (op & 0x3F800000u) == 0x08000000u; }

// System register id = bits 19:5 of MRS/MSR (register).
#define SC_SYSREG(op) (((op) >> 5) & 0x7FFFu)
#define SC_SYSREG_NZCV 0x5A10u
#define SC_SYSREG_FPCR 0x5A20u
#define SC_SYSREG_FPSR 0x5A21u
#define SC_SYSREG_TPIDR_EL0 0x5E82u

static inline int sc_is_sysreg_access(uint32_t op) {
    return (op & 0xFFD00000u) == 0xD5100000u; // MSR (register) and MRS: 1101 0101 00L1 ....
}

// 1 if `op` is an MRS/MSR (register) of a system register whose value differs between the CPU and the emulator
// by design (counters, ID registers, ...). NZCV, FPCR, FPSR and TPIDR_EL0 are allowed: both sides treat them as plain state.
static inline int sc_is_unsupported_sysreg(uint32_t op) {
    if (!sc_is_sysreg_access(op)) return 0;
    switch (SC_SYSREG(op)) {
    case SC_SYSREG_NZCV:
    case SC_SYSREG_FPCR:
    case SC_SYSREG_FPSR:
    case SC_SYSREG_TPIDR_EL0:
        return 0;
    default:
        return 1;
    }
}

static inline int sc_is_svc(uint32_t op) { return (op & 0xFFE0001Fu) == 0xD4000001u; }

// Syscalls whose results do not depend on the host: write, exit, exit_group. Anything else is refused,
// because its result is not injected into the emulator side in v1 (see docs/verify/stepcheck/README.md).
static inline int sc_syscall_supported(uint64_t nr) { return nr == 64 || nr == 93 || nr == 94; }

// ---- ounce.trace.v1 writer ----

static inline void sc_hex128(FILE *f, uint64_t lo, uint64_t hi) { fprintf(f, "\"0x%016" PRIx64 "%016" PRIx64 "\"", hi, lo); }

// Opens a document; the counts follow the steps (sc_trace_end) because JSON object order is free.
static inline void sc_trace_begin(FILE *f) {
    fputs("{\"schema\":\"ounce.trace.v1\",\"kind\":\"trace\",\"engine\":\"native-ptrace\",\"engine_version\":\"0.1.0\",\"steps\":[", f);
}

// One step: pc, opcode and every register whose value differs between `before` and `after`, in canonical order
// (x0..x30, sp, nzcv, fpsr, fpcr, v0..v31). Returns the number of changed registers.
static inline int sc_trace_step(FILE *f, uint64_t index, uint64_t pc, uint32_t opcode, const ScState *before,
                                const ScState *after) {
    int n = 0;
    fprintf(f, "%s\n{\"i\":%" PRIu64 ",\"pc\":\"0x%016" PRIx64 "\",\"opcode\":\"0x%08" PRIx32 "\",\"regs\":{",
            index ? "," : "", index, pc, opcode);
#define SC_REG64(name, a, b)                                                                                 \
    if ((a) != (b)) fprintf(f, "%s\"%s\":\"0x%016" PRIx64 "\"", n++ ? "," : "", name, (uint64_t)(b))
#define SC_REG32(name, a, b)                                                                                 \
    if ((a) != (b)) fprintf(f, "%s\"%s\":\"0x%08" PRIx32 "\"", n++ ? "," : "", name, (uint32_t)(b))
    for (int i = 0; i < 31; i++) {
        char name[8];
        snprintf(name, sizeof name, "x%d", i);
        SC_REG64(name, before->x[i], after->x[i]);
    }
    SC_REG64("sp", before->sp, after->sp);
    SC_REG32("nzcv", before->nzcv, after->nzcv);
    SC_REG32("fpsr", before->fpsr, after->fpsr);
    SC_REG32("fpcr", before->fpcr, after->fpcr);
#undef SC_REG64
#undef SC_REG32
    for (int i = 0; i < 32; i++) {
        if (before->v[2 * i] != after->v[2 * i] || before->v[2 * i + 1] != after->v[2 * i + 1]) {
            fprintf(f, "%s\"v%d\":", n++ ? "," : "", i);
            sc_hex128(f, after->v[2 * i], after->v[2 * i + 1]);
        }
    }
    fputs("}}", f);
    return n;
}

// Closes a document. `limit` is the window length (step_limit), `recorded` the steps written, `executed` the
// instructions the whole run retired. truncated = more retired than written, as the emulator defines it.
static inline void sc_trace_end(FILE *f, uint64_t limit, uint64_t recorded, uint64_t executed) {
    fprintf(f, "\n],\"step_limit\":%" PRIu64 ",\"steps_recorded\":%" PRIu64 ",\"steps_executed\":%" PRIu64 ",\"truncated\":%s}\n",
            limit, recorded, executed, executed > recorded ? "true" : "false");
}

#endif
