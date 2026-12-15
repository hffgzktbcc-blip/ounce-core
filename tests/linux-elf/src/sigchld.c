/* MIT: a forked child exiting raises SIGCHLD in the parent, with the child's pid and exit code in
 * siginfo (CLD_EXITED), as Linux does. A blocked SIGCHLD stays pending until unblocked; with the
 * default disposition or SIG_IGN it is dropped and wait4 still reaps the child. Each failed check
 * exits with its own status. Syscalls: clone 220 (flags = SIGCHLD, as glibc fork passes),
 * rt_sigaction 134, rt_sigprocmask 135, rt_sigpending 136, wait4 260, exit_group 94. */
#include "common.h"
#define CLD_EXITED 1
#define SIG_BLOCK 0
#define SIG_UNBLOCK 1
#define SA_SIGINFO 4UL
#define BIT(s) (1UL << ((s) - 1))
#define CHECK(ok, status) do { if (!(ok)) quit(status); } while (0)

static volatile u64 seen, got_pid, got_status, got_code;

static void handler(u64 sig, u64 *info, unsigned char *uc) {
    (void)sig;
    (void)uc;
    got_code = (u64)(long)((int *)info)[2];
    got_pid = ((unsigned int *)info)[4];
    got_status = (u64)(long)((int *)info)[6];
    seen = 1;
}

static void install(u64 handler_addr) {
    u64 action[4] = {handler_addr, SA_SIGINFO, 0, 0};
    CHECK(sys6(134, 17, (u64)action, 0, 8, 0, 0) == 0, 1);
}

/* clone(SIGCHLD); the child exits with `code`, the parent blocks in wait4 and reaps it. */
static u64 fork_and_reap(u64 code, u64 *status_out) {
    i64 child = sys6(220, 17, 0, 0, 0, 0, 0);
    if (child == 0) {
        sys3(94, code, 0, 0); /* exit_group */
        for (;;) {}
    }
    CHECK(child > 0, 2);
    u64 status = 0;
    i64 got = sys6(260, (u64)child, (u64)&status, 0, 0, 0, 0); /* wait4 */
    CHECK(got == child, 3);
    *status_out = status;
    return (u64)child;
}

void _start(void) {
    /* 1: a SA_SIGINFO handler runs on child exit, after the blocking wait4 returns */
    install((u64)handler);
    u64 status = 0;
    u64 child = fork_and_reap(42, &status);
    CHECK(status == (42 << 8), 10);
    CHECK(seen == 1, 11);
    CHECK(got_pid == child, 12);
    CHECK(got_status == 42, 13);
    CHECK(got_code == CLD_EXITED, 14);
    put("handler pid=");
    putdec(got_pid);
    put(" status=");
    putdec(got_status);
    put(" code=");
    putdec(got_code);
    put("\n");

    /* 2: blocked SIGCHLD stays pending; unblocking runs the handler */
    seen = 0;
    got_pid = got_status = got_code = 0;
    u64 bit = BIT(17);
    CHECK(sys6(135, SIG_BLOCK, (u64)&bit, 0, 8, 0, 0) == 0, 20);
    child = fork_and_reap(7, &status);
    CHECK(status == (7 << 8), 21);
    CHECK(seen == 0, 22);
    u64 pending = 0;
    CHECK(sys6(136, (u64)&pending, 8, 0, 0, 0, 0) == 0, 23);
    CHECK(pending & BIT(17), 24);
    CHECK(sys6(135, SIG_UNBLOCK, (u64)&bit, 0, 8, 0, 0) == 0, 25);
    CHECK(seen == 1, 26);
    CHECK(got_pid == child && got_status == 7 && got_code == CLD_EXITED, 27);
    put("blocked then unblocked: pid=");
    putdec(got_pid);
    put(" status=");
    putdec(got_status);
    put("\n");

    /* 3: default disposition drops SIGCHLD; wait4 still reaps */
    seen = 0;
    install(0); /* SIG_DFL (handler 0), SA_SIGINFO flag is ignored by the kernel for DFL */
    fork_and_reap(9, &status);
    CHECK(status == (9 << 8), 30);
    CHECK(seen == 0, 31);

    /* 4: SIG_IGN drops SIGCHLD; wait4 still reaps */
    install(1); /* SIG_IGN */
    fork_and_reap(5, &status);
    CHECK(status == (5 << 8), 40);
    CHECK(seen == 0, 41);
    put("default and ignored SIGCHLD dropped, wait4 reaped\n");

    put("sigchld: ok\n");
    quit(0);
}
