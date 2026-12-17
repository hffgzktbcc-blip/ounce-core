/* MIT: a parent that polls for its forked child lets the child run. The scheduler used to switch tasks
 * only when one blocked or exited, so a parent looping on wait4(WNOHANG), sched_yield or a short sleep
 * spun until the instruction budget ran out and the child never got a turn. Here the parent polls three
 * ways, each bounded so a missed turn fails the test instead of hanging it: wait4(WNOHANG) until the
 * child exits, sched_yield until a byte arrives on a non-blocking pipe the child writes to, and
 * nanosleep until wait4(WNOHANG) reaps the next child; then waitid(WNOHANG) until the child exits and
 * kill(pid, 0) liveness probes until a byte arrives on a non-blocking pipe. Runs unchanged on Linux AArch64 hardware.
 * Sources: man 2 wait4, man 2 sched_yield, man 2 nanosleep, man 2 pipe2. */
#include "common.h"
#define WNOHANG 1
#define O_NONBLOCK 04000
#define EAGAIN 11
#define POLLS 100000
#define CHECK(ok, status) do { if (!(ok)) quit(status); } while (0)
#define WIFEXITED(st) (((st) & 0x7f) == 0)
#define WEXITSTATUS(st) (((st) >> 8) & 0xff)

/* clone(SIGCHLD): fork. The child continues with x0 = 0 on its copy of the address space. */
static i64 fork_(void) {
    register u64 x8 __asm__("x8") = 220;
    register u64 x0 __asm__("x0") = 0x11;
    register u64 x1 __asm__("x1") = 0;
    register u64 x2 __asm__("x2") = 0;
    register u64 x3 __asm__("x3") = 0;
    register u64 x4 __asm__("x4") = 0;
    __asm__ volatile("svc #0" : "+r"(x0) : "r"(x8), "r"(x1), "r"(x2), "r"(x3), "r"(x4) : "memory");
    return (i64)x0;
}

static i64 wait4_(i64 pid, u64 *st, u64 options) { return sys6(260, (u64)pid, (u64)st, options, 0, 0, 0); }

void _start(void) {
    /* 1. wait4(WNOHANG) in a loop reaps a child that never blocks or sleeps. */
    i64 child = fork_();
    CHECK(child >= 0, 1);
    if (child == 0) quit(7);
    u64 st = 0xdead;
    i64 r = 0;
    u64 polls = 0;
    while (polls < POLLS && (r = wait4_(child, &st, WNOHANG)) == 0) polls++;
    CHECK(r == child, 2);
    CHECK(WIFEXITED(st) && WEXITSTATUS(st) == 7, 3);
    put("wnohang ok\n");

    /* 2. sched_yield in a loop lets the child write to a non-blocking pipe. */
    int fds[2];
    CHECK(sys6(59, (u64)fds, O_NONBLOCK, 0, 0, 0, 0) == 0, 4); /* pipe2 */
    child = fork_();
    CHECK(child >= 0, 5);
    if (child == 0) {
        sys3(64, fds[1], "y", 1);
        quit(0);
    }
    char c = 0;
    polls = 0;
    while (polls < POLLS && (r = sys3(63, fds[0], &c, 1)) == -EAGAIN) {
        sys6(124, 0, 0, 0, 0, 0, 0); /* sched_yield */
        polls++;
    }
    CHECK(r == 1 && c == 'y', 6);
    CHECK(wait4_(child, &st, 0) == child, 7);
    put("yield ok\n");

    /* 3. a short sleep between wait4(WNOHANG) polls lets the child run. */
    child = fork_();
    CHECK(child >= 0, 8);
    if (child == 0) quit(9);
    u64 ts[2] = { 0, 1000000 };
    polls = 0;
    while (polls < POLLS && (r = wait4_(child, &st, WNOHANG)) == 0) {
        sys6(101, (u64)ts, 0, 0, 0, 0, 0);
        polls++;
    }
    CHECK(r == child, 9);
    CHECK(WIFEXITED(st) && WEXITSTATUS(st) == 9, 10);
    put("sleep ok\n");

    /* 4. waitid(WNOHANG) in a loop: si_pid stays 0 until the child exits, then names the reaped child. */
    child = fork_();
    CHECK(child >= 0, 11);
    if (child == 0) quit(11);
    u64 info[16];
    polls = 0;
    for (;;) {
        for (int i = 0; i < 16; i++) info[i] = 0;
        r = sys6(95, 1 /* P_PID */, (u64)child, (u64)info, WNOHANG | 4 /* WEXITED */, 0, 0);
        if (r != 0 || ((unsigned *)info)[4] != 0 || ++polls >= POLLS) break;
    }
    CHECK(r == 0, 12);
    CHECK(((unsigned *)info)[4] == (unsigned)child, 13);
    put("waitid ok\n");

    /* 5. kill(pid, 0) probes of a live process let it run: the child writes a byte, then waits. */
    CHECK(sys6(59, (u64)fds, O_NONBLOCK, 0, 0, 0, 0) == 0, 14);
    child = fork_();
    CHECK(child >= 0, 15);
    if (child == 0) {
        sys3(64, fds[1], "k", 1);
        quit(0);
    }
    c = 0;
    polls = 0;
    while (polls < POLLS && (r = sys3(63, fds[0], &c, 1)) == -EAGAIN) {
        CHECK(sys6(129, (u64)child, 0, 0, 0, 0, 0) == 0, 16); /* kill(child, 0): alive or zombie */
        polls++;
    }
    CHECK(r == 1 && c == 'k', 17);
    CHECK(wait4_(child, &st, 0) == child, 18);
    put("kill0 ok\n");

    put("pollchild: ok\n");
    quit(0);
}
