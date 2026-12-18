/* MIT: end-to-end fork + execve + pipe pipeline (`a | b`) and wait4 exit-status collection.
 * Exercises cross-process pipe I/O with O_CLOEXEC + dup3, execve replacement of both ends,
 * EOF after the producer exits, and reaping both child exit codes in the parent.
 *
 * Modes (argv[1]):
 *   (none) or "self" <path>: runs `<self> producer | <self> upper` (defaults to argv[0]).
 *   "ext" <prog_a> <prog_b>: runs `<prog_a> | <prog_b> upper`.
 *   "producer":              writes two lines to stdout and exits 7.
 *   "upper":                 reads stdin to EOF, uppercases ASCII a-z, writes stdout, exits 11.
 *
 * Runs unchanged on real AArch64 Linux. Sources: man 2 clone, pipe2, dup3, execve, wait4. */
#include "common.h"

#define SYS_dup3 24
#define SYS_close 57
#define SYS_pipe2 59
#define SYS_read 63
#define SYS_clone 220
#define SYS_execve 221
#define SYS_wait4 260
#define O_CLOEXEC 02000000
#define SIGCHLD 17

static int eq(const char *a, const char *b) {
    while (*a && *a == *b) {
        a++;
        b++;
    }
    return *a == *b;
}

static i64 fork_(void) {
    register u64 x0 __asm__("x0") = SIGCHLD;
    register u64 x1 __asm__("x1") = 0;
    register u64 x2 __asm__("x2") = 0;
    register u64 x3 __asm__("x3") = 0;
    register u64 x4 __asm__("x4") = 0;
    register u64 x8 __asm__("x8") = SYS_clone;
    __asm__ volatile("svc #0" : "+r"(x0) : "r"(x1), "r"(x2), "r"(x3), "r"(x4), "r"(x8) : "memory");
    return (i64)x0;
}

static void write_all(int fd, const char *buf, u64 len, int err_code) {
    u64 off = 0;
    while (off < len) {
        i64 w = sys3(SYS_write, fd, buf + off, len - off);
        if (w <= 0) quit(err_code);
        off += (u64)w;
    }
}

static void run_producer(void) {
    write_all(1, "alpha beta\n", 11, 91);
    write_all(1, "gamma delta\n", 12, 92);
    quit(7);
}

static void run_upper(void) {
    char buf[128];
    i64 n;
    while ((n = sys3(SYS_read, 0, buf, sizeof buf)) > 0) {
        for (i64 i = 0; i < n; i++) {
            if (buf[i] >= 'a' && buf[i] <= 'z') buf[i] -= ('a' - 'A');
        }
        write_all(1, buf, (u64)n, 93);
    }
    if (n < 0) quit(94);
    quit(11);
}

static int wait_exit(i64 pid, int err_base) {
    int st = 0;
    if (sys6(SYS_wait4, (u64)pid, (u64)&st, 0, 0, 0, 0) != pid) quit(err_base);
    if ((st & 0x7f) != 0) quit(err_base + 1);
    return (st >> 8) & 0xff;
}

static void run_pipeline(char *prog_a, char *arg_a, char *prog_b, char *arg_b) {
    int p[2];
    if (sys3(SYS_pipe2, p, O_CLOEXEC, 0) != 0) quit(80);

    i64 pid_a = fork_();
    if (pid_a < 0) quit(81);
    if (pid_a == 0) {
        if (p[1] != 1 && sys3(SYS_dup3, p[1], 1, 0) < 0) sys3(SYS_exit, 82, 0, 0);
        char *argv_a[] = {prog_a, arg_a, 0};
        char *envp[] = {0};
        sys3(SYS_execve, prog_a, argv_a, envp);
        sys3(SYS_exit, 82, 0, 0);
        for (;;) {}
    }

    i64 pid_b = fork_();
    if (pid_b < 0) quit(83);
    if (pid_b == 0) {
        if (p[0] != 0 && sys3(SYS_dup3, p[0], 0, 0) < 0) sys3(SYS_exit, 84, 0, 0);
        char *argv_b[] = {prog_b, arg_b, 0};
        char *envp[] = {0};
        sys3(SYS_execve, prog_b, argv_b, envp);
        sys3(SYS_exit, 84, 0, 0);
        for (;;) {}
    }

    if (sys3(SYS_close, p[0], 0, 0) != 0) quit(85);
    if (sys3(SYS_close, p[1], 0, 0) != 0) quit(85);

    int ex_a = wait_exit(pid_a, 86);
    int ex_b = wait_exit(pid_b, 88);
    put("pipeline: a=");
    putdec((u64)ex_a);
    put(" b=");
    putdec((u64)ex_b);
    put(" ok\n");
    quit(0);
}

void __attribute__((naked)) _start(void) { __asm__ volatile("mov x0, sp\n bl cmain"); }

void cmain(u64 *sp) {
    u64 argc = sp[0];
    char **argv = (char **)(sp + 1);
    if (argc >= 2 && eq(argv[1], "producer")) run_producer();
    if (argc >= 2 && eq(argv[1], "upper")) run_upper();
    if (argc >= 4 && eq(argv[1], "ext")) run_pipeline(argv[2], 0, argv[3], "upper");
    char *self = (argc >= 3 && eq(argv[1], "self")) ? argv[2] : argv[0];
    run_pipeline(self, "producer", self, "upper");
}
