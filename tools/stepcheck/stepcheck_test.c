// stepcheck_test: tests for stepcheck_core.h that run on any host (no ptrace).
//
//   stepcheck_test selftest              assertions on the guards, the hash, the rebasing and the JSON writer
//   stepcheck_test hash PC SP            print the state hash of an all-zero state with that pc and sp
//   stepcheck_test emit MODE OUT         write a small native-format trace (rebased | unrebased | badflag)
//
// tests/stepcheck_core.rs builds this file and runs `trace-diff` on what `emit` writes.
#include "stepcheck_core.h"

#include <stdlib.h>

static int failures;
#define CHECK(cond)                                                                                          \
    do {                                                                                                     \
        if (!(cond)) {                                                                                       \
            fprintf(stderr, "stepcheck_test: FAILED %s:%d: %s\n", __FILE__, __LINE__, #cond);                \
            failures++;                                                                                      \
        }                                                                                                    \
    } while (0)

static void selftest(void) {
    // Hash: independent FNV-1a computed with a Python one-liner over pc (LE) + the 784 bytes.
    ScState s;
    memset(&s, 0, sizeof s);
    s.sp = 0x7ffeffffee50ull;
    s.nzcv = 0x60000000u;
    CHECK(sc_hash(0x1000, &s) == 0x875e6f713c58bd76ull);

    // Guards.
    CHECK(sc_is_exclusive(0xC85F7C20u));  // ldxr x0, [x1]
    CHECK(sc_is_exclusive(0xC8027C20u));  // stxr w2, x0, [x1]
    CHECK(sc_is_exclusive(0xC85FFC20u));  // ldaxr x0, [x1]
    CHECK(sc_is_exclusive(0xC8227C20u));  // stxp-class (o1 = 1)
    CHECK(!sc_is_exclusive(0xC8DFFC20u)); // ldar x0, [x1]
    CHECK(!sc_is_exclusive(0xC8A07C22u)); // cas x0, x2, [x1]
    CHECK(!sc_is_exclusive(0xF9400020u)); // ldr x0, [x1]
    CHECK(!sc_is_exclusive(0x8B020020u)); // add x0, x1, x2
    CHECK(sc_is_svc(0xD4000001u));        // svc #0
    CHECK(!sc_is_svc(0xD4200000u));       // brk #0
    CHECK(sc_is_sysreg_access(0xD53BE040u)); // mrs x0, cntvct_el0
    CHECK(sc_is_unsupported_sysreg(0xD53BE040u));
    CHECK(sc_is_unsupported_sysreg(0xD5380000u)); // mrs x0, midr_el1
    CHECK(sc_is_unsupported_sysreg(0xD53BE000u)); // mrs x0, cntfrq_el0
    CHECK(sc_is_unsupported_sysreg(0xD53B0020u)); // mrs x0, ctr_el0
    CHECK(!sc_is_unsupported_sysreg(0xD53B4200u)); // mrs x0, nzcv
    CHECK(!sc_is_unsupported_sysreg(0xD51B4200u)); // msr nzcv, x0
    CHECK(!sc_is_unsupported_sysreg(0xD53B4420u)); // mrs x0, fpcr
    CHECK(!sc_is_unsupported_sysreg(0xD53B4421u)); // mrs x0, fpsr
    CHECK(!sc_is_unsupported_sysreg(0xD53BD040u)); // mrs x0, tpidr_el0
    CHECK(!sc_is_sysreg_access(0xD503201Fu));     // nop
    CHECK(!sc_is_sysreg_access(0xD50343DFu));     // msr daifset, #3 (immediate form, not a register access)
    CHECK(!sc_is_unsupported_sysreg(0x8B020020u));
    CHECK(sc_syscall_supported(64) && sc_syscall_supported(93) && sc_syscall_supported(94));
    CHECK(!sc_syscall_supported(214) && !sc_syscall_supported(222) && !sc_syscall_supported(113));

    // Rebasing: only the native stack window moves.
    ScNorm n;
    sc_norm_init(&n, 0xfffffffff6d0ull, 0x7ffeffffee50ull);
    CHECK(sc_rebase(&n, 0xfffffffff6d0ull) == 0x7ffeffffee50ull);
    CHECK(sc_rebase(&n, 0xfffffffff6d0ull - 32) == 0x7ffeffffee50ull - 32);
    CHECK(sc_rebase(&n, 0xfffffffff6d0ull + 16) == 0x7ffeffffee50ull + 16);
    CHECK(sc_rebase(&n, 0x200120) == 0x200120);                               // a data address
    CHECK(sc_rebase(&n, 42) == 42);
    CHECK(sc_rebase(&n, 0xfffffffff6d0ull - SC_STACK_BELOW - 1) == 0xfffffffff6d0ull - SC_STACK_BELOW - 1);
    CHECK(sc_rebase(&n, 0xfffffffff6d0ull + SC_STACK_ABOVE) == 0xfffffffff6d0ull + SC_STACK_ABOVE);

    // sc_make_state: pstate keeps NZCV only (SS bit 21 and the mode bits are dropped); the FP side is copied.
    uint64_t x[31] = {0};
    x[1] = 0xfffffffff6d0ull;
    unsigned char v[32][16];
    memset(v, 0, sizeof v);
    v[3][0] = 0xAB;
    v[3][15] = 0xCD;
    ScState t;
    sc_make_state(&t, x, 0xfffffffff6d0ull, 0x60200000u | 0x3C5u, v, 0x8u, 0x400000u, &n);
    CHECK(t.x[1] == 0x7ffeffffee50ull && t.sp == 0x7ffeffffee50ull);
    CHECK(t.nzcv == 0x60000000u && t.fpsr == 8 && t.fpcr == 0x400000u);
    CHECK(t.v[6] == 0xABull && t.v[7] == 0xCD00000000000000ull);

    // Writer: only changed registers, canonical order, fixed width.
    // tmpfile, not open_memstream: the latter is POSIX only and this file also builds on Windows.
    char buf[1024];
    FILE *f = tmpfile(); // binary mode, so "\n" stays one byte on Windows
    CHECK(f != NULL);
    if (!f) return;
    ScState a = t, b = t;
    b.x[0] = 5;
    b.sp += 16;
    b.nzcv = 0x80000000u;
    b.v[6] = 1;
    b.v[7] = 2;
    CHECK(sc_trace_step(f, 3, 0x200010, 0xD10043FFu, &a, &b) == 4);
    CHECK(sc_trace_step(f, 4, 0x200014, 0xD503201Fu, &b, &b) == 0);
    rewind(f);
    buf[fread(buf, 1, sizeof buf - 1, f)] = '\0';
    fclose(f);
    const char *want =
        ",\n{\"i\":3,\"pc\":\"0x0000000000200010\",\"opcode\":\"0xd10043ff\",\"regs\":{\"x0\":\"0x0000000000000005\","
        "\"sp\":\"0x00007ffeffffee60\",\"nzcv\":\"0x80000000\","
        "\"v3\":\"0x00000000000000020000000000000001\"}},"
        "\n{\"i\":4,\"pc\":\"0x0000000000200014\",\"opcode\":\"0xd503201f\",\"regs\":{}}";
    CHECK(strcmp(buf, want) == 0);
    if (strcmp(buf, want) != 0) fprintf(stderr, "got:  %s\nwant: %s\n", buf, want);
}

// A tiny program as the kernel would show it. Native stack pointer 0x0000fffffffff6d0, emulator 0x00007ffeffffee50.
// tests/stepcheck_core.rs holds the same program with the emulator's values and expects `trace-diff` exit 0
// for "rebased", 1 at step 0 (sp) for "unrebased", and 1 at step 3 (nzcv) for "badflag".
static int emit(const char *mode, const char *path) {
    const uint64_t native_sp0 = 0x0000fffffffff6d0ull, emu_sp0 = 0x00007ffeffffee50ull;
    ScNorm n;
    if (!strcmp(mode, "unrebased")) memset(&n, 0, sizeof n);
    else if (!strcmp(mode, "rebased") || !strcmp(mode, "badflag")) sc_norm_init(&n, native_sp0, emu_sp0);
    else return 2;
    uint64_t x[31] = {0}, sp = native_sp0;
    unsigned char v[32][16];
    memset(v, 0, sizeof v);
    uint64_t pstate = 0x1000; // EL0t-style bits only
    uint32_t fpsr = 0, fpcr = 0;
    struct { uint64_t pc; uint32_t op; } prog[] = {
        {0x200000, 0xD10083FF}, // sub sp, sp, #32
        {0x200004, 0x910003E1}, // add x1, sp, #0
        {0x200008, 0xD28000E2}, // movz x2, #7
        {0x20000C, 0xF1001C5F}, // cmp x2, #7: Z and C set; the kernel also shows SS (bit 21)
        {0x200010, 0x4F000400}, // a vector write
        {0x200014, 0xD4000001}, // svc #0
    };
    FILE *f = fopen(path, "w");
    if (!f) return 2;
    sc_trace_begin(f);
    ScState prev;
    sc_make_state(&prev, x, sp, pstate, v, fpsr, fpcr, &n);
    for (int i = 0; i < 6; i++) {
        switch (i) {
        case 0: sp -= 32; break;
        case 1: x[1] = sp; break;
        case 2: x[2] = 7; break;
        case 3: pstate |= 0x60000000u | (1u << 21); if (!strcmp(mode, "badflag")) pstate |= 0x10000000u; break;
        case 4: v[0][0] = 0x11; v[0][8] = 0x22; break;
        default: break;
        }
        ScState cur;
        sc_make_state(&cur, x, sp, pstate, v, fpsr, fpcr, &n);
        sc_trace_step(f, (uint64_t)i, prog[i].pc, prog[i].op, &prev, &cur);
        prev = cur;
    }
    sc_trace_end(f, 1024, 6, 6);
    fclose(f);
    return 0;
}

int main(int argc, char **argv) {
    if (argc == 2 && !strcmp(argv[1], "selftest")) {
        selftest();
        if (!failures) puts("stepcheck_test: ok");
        return failures ? 1 : 0;
    }
    if (argc == 4 && !strcmp(argv[1], "hash")) {
        ScState s;
        memset(&s, 0, sizeof s);
        s.sp = strtoull(argv[3], NULL, 0);
        printf("%016" PRIx64 "\n", sc_hash(strtoull(argv[2], NULL, 0), &s));
        return 0;
    }
    if (argc == 4 && !strcmp(argv[1], "emit")) return emit(argv[2], argv[3]);
    fprintf(stderr, "usage: stepcheck_test selftest | hash PC SP | emit MODE OUT\n");
    return 2;
}
