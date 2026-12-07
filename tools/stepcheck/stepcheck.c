// stepcheck: run a static AArch64 Linux ELF on this CPU one instruction at a time under ptrace and write what each
// instruction did as `ounce.trace.v1` (docs/OUNCE_TRACE_V1_SCHEMA.md), so `ounce-core trace-diff` can compare it with
// the emulator's trace of the same program. AArch64 Linux only.
//
//   stepcheck --emu-sp0 HEX --window SKIP:LEN:OUT.json [--window ...] [--max-steps N] program.elf [args...]
//
// Every instruction of the run is stepped; each --window writes steps SKIP..SKIP+LEN-1 to OUT.json (indices
// relative to the window start, like OUNCE_TRACE_SKIP) and the state hash at step SKIP to OUT.json.state
// (the format of OUNCE_TRACE_STATE_FILE). Normalisation: see stepcheck_core.h and docs/verify/stepcheck/README.md.
// Exit status: 0 the program ran to exit and every window was written, 2 unsupported program or bad usage, 1 error.
// The program's own stdout/stderr are inherited; this tool reports on stderr only.
#if !defined(__aarch64__) || !defined(__linux__)
#include <stdio.h>
int main(void) {
    fprintf(stderr, "stepcheck needs an AArch64 Linux host\n");
    return 2;
}
#else

#define _GNU_SOURCE
#include "stepcheck_core.h"

#include <elf.h>
#include <errno.h>
#include <signal.h>
#include <stdarg.h>
#include <stdlib.h>
#include <sys/personality.h>
#include <sys/ptrace.h>
#include <sys/uio.h>
#include <sys/wait.h>
#include <unistd.h>

#ifndef ADDR_NO_RANDOMIZE
#define ADDR_NO_RANDOMIZE 0x0040000
#endif

// What NT_PRSTATUS and NT_PRFPREG return on arm64 (struct user_pt_regs, struct user_fpsimd_state).
struct sc_prstatus {
    uint64_t regs[31], sp, pc, pstate;
};
struct sc_fpregs {
    unsigned char v[32][16];
    uint32_t fpsr, fpcr, reserved[2];
};
_Static_assert(sizeof(struct sc_prstatus) == 272, "user_pt_regs");
_Static_assert(sizeof(struct sc_fpregs) == 528, "user_fpsimd_state");

typedef struct {
    uint64_t skip, len, recorded;
    const char *path;
    FILE *f;
} Window;

#define MAX_WINDOWS 64
static Window windows[MAX_WINDOWS];
static int nwindows;
static pid_t child;

static void kill_child(void) {
    if (child > 0) {
        kill(child, SIGKILL);
        waitpid(child, NULL, 0);
        child = 0;
    }
}

static int fail(int code, const char *fmt, ...) __attribute__((format(printf, 2, 3)));
static int fail(int code, const char *fmt, ...) {
    va_list ap;
    va_start(ap, fmt);
    fprintf(stderr, "stepcheck: ");
    vfprintf(stderr, fmt, ap);
    fputc('\n', stderr);
    va_end(ap);
    kill_child();
    return code;
}

static int read_raw(struct sc_prstatus *pr, struct sc_fpregs *fp) {
    struct iovec iov = {pr, sizeof *pr};
    if (ptrace(PTRACE_GETREGSET, child, (void *)(uintptr_t)NT_PRSTATUS, &iov) < 0) return -1;
    iov.iov_base = fp;
    iov.iov_len = sizeof *fp;
    if (ptrace(PTRACE_GETREGSET, child, (void *)(uintptr_t)NT_PRFPREG, &iov) < 0) return -1;
    return 0;
}

static void to_state(ScState *s, const struct sc_prstatus *pr, const struct sc_fpregs *fp, const ScNorm *n) {
    sc_make_state(s, pr->regs, pr->sp, pr->pstate, fp->v, fp->fpsr, fp->fpcr, n);
}

static int read_opcode(uint64_t pc, uint32_t *op) {
    errno = 0;
    long w = ptrace(PTRACE_PEEKTEXT, child, (void *)(uintptr_t)(pc & ~7ull), NULL);
    if (errno) return -1;
    *op = (uint32_t)((uint64_t)w >> ((pc & 4) ? 32 : 0));
    return 0;
}

static int parse_window(const char *arg, Window *w) {
    char *end;
    w->skip = strtoull(arg, &end, 0);
    if (*end != ':') return -1;
    w->len = strtoull(end + 1, &end, 0);
    if (*end != ':' || w->len == 0 || w->len > 65536 || end[1] == 0) return -1;
    w->path = end + 1;
    return 0;
}

static void open_window(Window *w, uint64_t pc, const ScState *pre) {
    w->f = fopen(w->path, "w");
    if (!w->f) {
        fprintf(stderr, "stepcheck: cannot write %s: %s\n", w->path, strerror(errno));
        kill_child();
        exit(1);
    }
    sc_trace_begin(w->f);
    char state_path[4096];
    snprintf(state_path, sizeof state_path, "%s.state", w->path);
    FILE *sf = fopen(state_path, "w");
    if (!sf) {
        fprintf(stderr, "stepcheck: cannot write %s: %s\n", state_path, strerror(errno));
        kill_child();
        exit(1);
    }
    fprintf(sf, "%016" PRIx64 "\n", sc_hash(pc, pre));
    fclose(sf);
}

static void close_window(Window *w, uint64_t executed) {
    if (!w->f) return;
    sc_trace_end(w->f, w->len, w->recorded, executed);
    fclose(w->f);
    w->f = NULL;
}

int main(int argc, char **argv) {
    uint64_t emu_sp0 = 0, max_steps = 200000000ull;
    int have_sp0 = 0, i = 1;
    for (; i < argc && !strncmp(argv[i], "--", 2); i++) {
        if (!strcmp(argv[i], "--emu-sp0") && i + 1 < argc) {
            emu_sp0 = strtoull(argv[++i], NULL, 16);
            have_sp0 = 1;
        } else if (!strcmp(argv[i], "--max-steps") && i + 1 < argc) {
            max_steps = strtoull(argv[++i], NULL, 0);
        } else if (!strcmp(argv[i], "--window") && i + 1 < argc && nwindows < MAX_WINDOWS) {
            if (parse_window(argv[++i], &windows[nwindows++]) < 0) {
                fprintf(stderr, "stepcheck: bad --window %s (want SKIP:LEN:OUT, LEN 1..65536)\n", argv[i]);
                return 2;
            }
        } else {
            break;
        }
    }
    if (i >= argc || nwindows == 0) {
        fprintf(stderr,
                "usage: stepcheck [--emu-sp0 HEX] --window SKIP:LEN:OUT.json [--window ...] [--max-steps N] program.elf [args...]\n");
        return 2;
    }
    char **prog_argv = &argv[i];
    const char *path = argv[i];

    // Only a static, non-PIE ELF starts at e_entry with no interpreter in front of it.
    FILE *ef = fopen(path, "rb");
    Elf64_Ehdr eh;
    if (!ef || fread(&eh, sizeof eh, 1, ef) != 1) return fail(2, "cannot read %s", path);
    fclose(ef);
    if (memcmp(eh.e_ident, ELFMAG, SELFMAG) || eh.e_ident[EI_CLASS] != ELFCLASS64 || eh.e_machine != EM_AARCH64 ||
        eh.e_type != ET_EXEC)
        return fail(2, "unsupported: %s is not a static non-PIE AArch64 ELF (e_type must be ET_EXEC)", path);

    fflush(NULL);
    child = fork();
    if (child < 0) return fail(1, "fork: %s", strerror(errno));
    if (child == 0) {
        // Same layout on every run: no ASLR for the stack/brk/mmap (the static image is not randomised anyway).
        int persona = personality(0xffffffff);
        if (persona == -1 || personality((unsigned long)persona | ADDR_NO_RANDOMIZE) == -1)
            fprintf(stderr, "stepcheck: warning: cannot disable ASLR (%s); stack addresses are still rebased\n",
                    strerror(errno));
        if (ptrace(PTRACE_TRACEME, 0, NULL, NULL) < 0) _exit(126);
        char *envp[] = {NULL};
        execve(path, prog_argv, envp);
        _exit(127);
    }
    atexit(kill_child);

    int status;
    if (waitpid(child, &status, 0) < 0 || !WIFSTOPPED(status))
        return fail(1, "the child did not stop after exec (status 0x%x)", status);
    if (ptrace(PTRACE_SETOPTIONS, child, NULL, (void *)(uintptr_t)PTRACE_O_EXITKILL) < 0)
        return fail(1, "PTRACE_SETOPTIONS: %s", strerror(errno));

    struct sc_prstatus pr;
    struct sc_fpregs fp;
    if (read_raw(&pr, &fp) < 0) return fail(1, "PTRACE_GETREGSET: %s", strerror(errno));
    if (pr.pc != eh.e_entry) return fail(2, "unsupported: stopped at pc 0x%" PRIx64 " but e_entry is 0x%" PRIx64, pr.pc, (uint64_t)eh.e_entry);

    ScNorm norm;
    memset(&norm, 0, sizeof norm);
    if (have_sp0) sc_norm_init(&norm, pr.sp, emu_sp0);
    ScState prev, cur;
    to_state(&prev, &pr, &fp, &norm);
    uint64_t prev_pc = pr.pc;

    // Report the starting state, so a mismatch of the step-0 hash can be explained.
    fprintf(stderr, "stepcheck: start pc=0x%" PRIx64 " native_sp=0x%" PRIx64 " emu_sp=0x%" PRIx64 " pstate=0x%" PRIx64 " nonzero:", pr.pc, pr.sp,
            have_sp0 ? emu_sp0 : pr.sp, pr.pstate);
    for (int r = 0; r < 31; r++)
        if (prev.x[r]) fprintf(stderr, " x%d=0x%" PRIx64, r, prev.x[r]);
    for (int r = 0; r < 64; r++)
        if (prev.v[r]) fprintf(stderr, " v%d.%s=0x%" PRIx64, r / 2, r & 1 ? "hi" : "lo", prev.v[r]);
    if (prev.fpsr || prev.fpcr) fprintf(stderr, " fpsr=0x%x fpcr=0x%x", prev.fpsr, prev.fpcr);
    fputc('\n', stderr);

    uint64_t step = 0;
    int exited = 0, exit_code = 0, after_svc = 0;
    for (;;) {
        uint32_t op;
        if (read_opcode(prev_pc, &op) < 0) return fail(1, "cannot read the instruction at 0x%" PRIx64, prev_pc);
        if (sc_is_exclusive(op))
            return fail(2, "unsupported: load/store exclusive at step %" PRIu64 " pc=0x%" PRIx64 " opcode=0x%08x (single-stepping breaks the exclusive monitor)", step, prev_pc, op);
        if (sc_is_unsupported_sysreg(op))
            return fail(2, "unsupported: system register access at step %" PRIu64 " pc=0x%" PRIx64 " opcode=0x%08x (its value differs between CPU and emulator by design)", step, prev_pc, op);
        int svc = sc_is_svc(op);
        if (svc && !sc_syscall_supported(prev.x[8]))
            return fail(2, "unsupported: syscall %" PRIu64 " at step %" PRIu64 " pc=0x%" PRIx64 " (v1 compares only write, exit and exit_group: their results are the same on both sides)", prev.x[8], step, prev_pc);
        if (step >= max_steps) return fail(2, "unsupported: more than %" PRIu64 " steps (--max-steps)", max_steps);

        for (int w = 0; w < nwindows; w++)
            if (!windows[w].f && step == windows[w].skip) open_window(&windows[w], prev_pc, &prev);

        if (ptrace(PTRACE_SINGLESTEP, child, NULL, NULL) < 0) return fail(1, "PTRACE_SINGLESTEP: %s", strerror(errno));
        if (waitpid(child, &status, 0) < 0) return fail(1, "waitpid: %s", strerror(errno));

        const ScState *shown;
        if (WIFEXITED(status) || WIFSIGNALED(status)) {
            child = 0;
            if (!svc) return fail(1, "the program ended (status 0x%x) at step %" PRIu64 " pc=0x%" PRIx64 " opcode=0x%08x, which is not a syscall", status, step, prev_pc, op);
            exited = 1;
            exit_code = WIFEXITED(status) ? WEXITSTATUS(status) : 128 + WTERMSIG(status);
            shown = &prev; // the svc retires; the emulator records it before the host handles the call
        } else if (WIFSTOPPED(status) && WSTOPSIG(status) == SIGTRAP) {
            if (read_raw(&pr, &fp) < 0) return fail(1, "PTRACE_GETREGSET: %s", strerror(errno));
            to_state(&cur, &pr, &fp, &norm);
            // arm64 reports a stepped svc twice: once when the syscall returns (that stop is the svc step), and once more
            // at the same pc before the next instruction has run. The second stop retires nothing: skip it.
            if (after_svc && pr.pc == prev_pc && !memcmp(&cur, &prev, sizeof cur)) {
                after_svc = 0;
                continue;
            }
            after_svc = 0;
            if (svc) {
                // The kernel's result is not part of this step (src/trace_summary.rs): it shows when a later step reads it.
                if (pr.pc != prev_pc + 4)
                    return fail(1, "after the svc at 0x%" PRIx64 " the stop is at pc=0x%" PRIx64 ", not pc+4", prev_pc, pr.pc);
                shown = &prev;
                after_svc = 1;
            } else {
                shown = &cur;
            }
        } else {
            return fail(2, "unsupported: the program stopped with signal %d at step %" PRIu64 " pc=0x%" PRIx64 " opcode=0x%08x", WIFSTOPPED(status) ? WSTOPSIG(status) : -1, step, prev_pc, op);
        }

        for (int w = 0; w < nwindows; w++) {
            Window *win = &windows[w];
            if (win->f && step < win->skip + win->len) {
                sc_trace_step(win->f, step - win->skip, prev_pc, op, &prev, shown);
                win->recorded++;
            }
        }
        step++;
        if (exited) break;
        prev = cur;
        prev_pc = pr.pc;
    }

    int missing = 0;
    for (int w = 0; w < nwindows; w++) {
        if (!windows[w].f) {
            fprintf(stderr, "stepcheck: window %" PRIu64 ":%" PRIu64 " starts after the run ended (%" PRIu64 " steps)\n", windows[w].skip, windows[w].len, step);
            missing = 1;
        }
        close_window(&windows[w], step);
    }
    fprintf(stderr, "stepcheck: steps=%" PRIu64 " exit=%d\n", step, exit_code);
    return missing ? 2 : 0;
}
#endif
