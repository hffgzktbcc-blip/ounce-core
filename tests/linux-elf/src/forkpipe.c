/* Fork shares open file descriptions. Case 1: a pipe written by the child after fork is read by the
 * parent to EOF once both write ends close, and the child's exit status is 7. Case 2: parent and child
 * share one file offset, so their writes land in one file as ABCD. Case 3: once the last read end in
 * any sharing process closes, a write answers EPIPE. Prints one line per case and exits 0. */
#include "common.h"

#define SYS_pipe2 59
#define SYS_close 57
#define SYS_read 63
#define SYS_lseek 62
#define SYS_openat 56
#define SYS_clone 220
#define SYS_wait4 260
#define SYS_rt_sigaction 134
#define AT_FDCWD (-100)
#define SIGCHLD 17

static i64 fork_(void) {
    /* clone(SIGCHLD, stack=0, ptid=0, tls=0, ctid=0): 0 in the child, the child's pid in the parent */
    register u64 x0 __asm__("x0") = SIGCHLD;
    register u64 x1 __asm__("x1") = 0;
    register u64 x2 __asm__("x2") = 0;
    register u64 x3 __asm__("x3") = 0;
    register u64 x4 __asm__("x4") = 0;
    register u64 x8 __asm__("x8") = SYS_clone;
    __asm__ volatile("svc #0" : "+r"(x0) : "r"(x1), "r"(x2), "r"(x3), "r"(x4), "r"(x8) : "memory");
    return (i64)x0;
}

static void fail(const char *s) {
    put("FAIL ");
    put(s);
    put("\n");
    quit(1);
}

static void reap(i64 pid, int want_status) {
    int status = 0;
    i64 r = sys6(SYS_wait4, (u64)pid, (u64)&status, 0, 0, 0, 0);
    if (r != pid || status != want_status) fail("wait4");
}

static void put_bytes(const char *s, u64 n) { sys3(SYS_write, 1, s, n); }

void _start(void) {
    char buf[16];

    /* Case 1: pipe data crosses the fork; EOF only after the last write end closes. */
    int p[2];
    if (sys3(SYS_pipe2, p, 0, 0) != 0) fail("pipe2");
    i64 pid = fork_();
    if (pid < 0) fail("fork");
    if (pid == 0) {
        if (sys3(SYS_write, p[1], "hi\n", 3) != 3) sys3(SYS_exit, 9, 0, 0);
        sys3(SYS_close, p[1], 0, 0);
        sys3(SYS_exit, 7, 0, 0);
        for (;;) {}
    }
    sys3(SYS_close, p[1], 0, 0);
    put("pipe ");
    i64 n;
    while ((n = sys3(SYS_read, p[0], buf, sizeof buf)) > 0) put_bytes(buf, (u64)n);
    if (n != 0) fail("read");
    int status = 0;
    if (sys6(SYS_wait4, (u64)pid, (u64)&status, 0, 0, 0, 0) != pid) fail("wait4");
    put("status ");
    putdec((u64)status);
    put("\n");
    if (status != 7 << 8) fail("status");

    /* Case 2: one shared offset, so AB (parent) then CD (child) make one file ABCD. */
    i64 fd = sys6(SYS_openat, AT_FDCWD, (u64)"/tmp/forkpipe", 0102, 0644, 0, 0);
    if (fd < 0) fail("openat");
    if (sys3(SYS_write, fd, "AB", 2) != 2) fail("write AB");
    pid = fork_();
    if (pid < 0) fail("fork2");
    if (pid == 0) {
        if (sys3(SYS_write, fd, "CD", 2) != 2) sys3(SYS_exit, 9, 0, 0);
        sys3(SYS_exit, 0, 0, 0);
        for (;;) {}
    }
    reap(pid, 0);
    if (sys3(SYS_lseek, fd, 0, 0) != 0) fail("lseek");
    if (sys3(SYS_read, fd, buf, 4) != 4) fail("read file");
    put("file ");
    put_bytes(buf, 4);
    put("\n");
    if (buf[0] != 'A' || buf[1] != 'B' || buf[2] != 'C' || buf[3] != 'D') fail("file contents");

    /* Case 3: with every read end closed (the child's by its exit, the parent's by the close
     * after reaping it), a write answers EPIPE. SIGPIPE is ignored: by default it would end the process. */
    u64 ignore[4] = {1, 0, 0, 0};
    sys6(SYS_rt_sigaction, 13, (u64)ignore, 0, 8, 0, 0);
    int q[2];
    if (sys3(SYS_pipe2, q, 0, 0) != 0) fail("pipe2 again");
    pid = fork_();
    if (pid < 0) fail("fork3");
    if (pid == 0) {
        sys3(SYS_close, q[0], 0, 0);
        sys3(SYS_exit, 0, 0, 0);
        for (;;) {}
    }
    reap(pid, 0);
    sys3(SYS_close, q[0], 0, 0);
    i64 r = sys3(SYS_write, q[1], "x", 1);
    put("epipe ");
    putdec((u64)(-r));
    put("\n");
    if (r != -32) fail("epipe result");

    quit(0);
}
