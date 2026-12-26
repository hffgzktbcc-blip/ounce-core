/* A process that only computes does not keep the CPU: its parent gets it back after a `wait4` with `WNOHANG`, a
 * `sched_yield` or a `kill(pid, 0)`, and when the child's write to a pipe wakes the parent's `read`. Every line is
 * what Linux and qemu-aarch64 8.2.2 print. */
#include "common.h"

#define SYS_pipe2 59
#define SYS_read 63
#define SYS_sched_yield 124
#define SYS_kill 129
#define SYS_clone 220
#define SYS_wait4 260
#define SIGKILL 9
#define SIGCHLD 17
#define WNOHANG 1

static int fds[2];

static void line(const char *name, i64 v) {
    put(name);
    put("=");
    putdec((u64)v);
    put("\n");
}
/* a child that may write one byte to the pipe first, and then only computes */
static i64 computing_child(int writes) {
    i64 pid = sys6(SYS_clone, SIGCHLD, 0, 0, 0, 0, 0);
    if (pid == 0) {
        if (writes) {
            sys3(SYS_write, fds[1], "x", 1);
        }
        for (;;) {
            __asm__ volatile("" ::: "memory");
        }
    }
    return pid;
}
static void end(const char *name, i64 pid) {
    sys3(SYS_kill, pid, SIGKILL, 0);
    line(name, sys6(SYS_wait4, (u64)pid, 0, 0, 0, 0, 0) == pid);
}

void __attribute__((naked)) _start(void) { __asm__ volatile("bl cmain"); }

void cmain(void) {
    i64 pid = computing_child(0);
    line("wait_found_it_running", sys6(SYS_wait4, (u64)pid, 0, WNOHANG, 0, 0, 0) == 0);
    end("killed_after_the_wait", pid);

    pid = computing_child(0);
    sys6(SYS_sched_yield, 0, 0, 0, 0, 0, 0);
    end("killed_after_a_yield", pid);

    pid = computing_child(0);
    line("kill_found_it", sys3(SYS_kill, pid, 0, 0) == 0);
    end("killed_after_the_look", pid);

    sys3(SYS_pipe2, fds, 0, 0);
    pid = computing_child(1);
    char byte = 0;
    line("read_woke", sys3(SYS_read, fds[0], &byte, 1) == 1 && byte == 'x');
    end("killed_after_the_read", pid);
    quit(0);
}
