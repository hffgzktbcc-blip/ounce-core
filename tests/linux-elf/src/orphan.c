/* MIT: orphaned children are reparented to the main process (init, pid 1) when their parent
 * exits, as Linux reparents them to init: a living grandchild sees getppid() == 1, an
 * already-exited grandchild (a zombie in its parent's child list) moves to init too, so the main
 * process reaps both, and the exit signal the grandchild was cloned with becomes SIGCHLD so it
 * cannot kill init. Each failed check exits with its own status.
 *
 * On real Linux this only holds when the program is pid 1 of a PID namespace: as an ordinary
 * process the orphans reparent to the real init, not to the test process, and case 1 fails at its
 * reap (exit 4). Compare on hardware with: sudo unshare -pf --mount-proc ./orphan.elf
 *
 * Syscalls: clone 220 (flags = exit signal), getppid 173, sched_yield 124, nanosleep 101,
 * wait4 260, waitid 95, rt_sigprocmask 135, rt_sigpending 136, exit_group 94. */
#include "common.h"

#define SYS_clone 220
#define SYS_wait4 260
#define SYS_waitid 95
#define SYS_getppid 173
#define SYS_sched_yield 124
#define SYS_nanosleep 101
#define SYS_rt_sigprocmask 135
#define SYS_rt_sigpending 136
#define SIG_BLOCK 0
#define SIG_UNBLOCK 1
#define SIGUSR1 10
#define SIGCHLD 17
#define BIT(sig) (1UL << ((sig) - 1))
#define CHECK(ok, status) do { if (!(ok)) quit(status); } while (0)

static i64 fork_signal(u64 sig) { return sys6(SYS_clone, sig, 0, 0, 0, 0, 0); }
static i64 fork_child(void) { return fork_signal(SIGCHLD); }
static i64 getppid(void) { return sys6(SYS_getppid, 0, 0, 0, 0, 0, 0); }
static i64 wait_pid(i64 pid, u64 *status) { return sys6(SYS_wait4, (u64)pid, (u64)status, 0, 0, 0, 0); }
static i64 reap(u64 *status) { return sys6(SYS_wait4, -1ULL, (u64)status, 0, 0, 0, 0); }
static i64 sigmask(u64 how, u64 *set) { return sys6(SYS_rt_sigprocmask, how, (u64)set, 0, 8, 0, 0); }
/* the pending set, or -1 if rt_sigpending fails */
static i64 pending(void) {
    u64 set = 0;
    return sys6(SYS_rt_sigpending, (u64)&set, 8, 0, 0, 0, 0) == 0 ? (i64)set : -1;
}
static void mark(const char *what, i64 a) { put(what); putdec((u64)a); put("\n"); }

void _start(void) {
    u64 status = 0;

    /* 1: the middle process exits before its child: the living grandchild is reparented to
     * init, so getppid() there is 1, and init reaps it after the middle process. */
    i64 middle = fork_child();
    if (middle == 0) {
        i64 grand = fork_child();
        if (grand == 0) {
            for (int i = 0; i < 1000 && getppid() != 1; i++) sys3(SYS_sched_yield, 0, 0, 0);
            sys3(94, getppid() == 1 ? 42 : 43, 0, 0); /* 43: never reparented */
        }
        sys3(94, 7, 0, 0); /* the middle process exits; the grandchild is reparented */
    }
    CHECK(middle > 0, 1);
    CHECK(wait_pid(middle, &status) == middle, 2);
    CHECK(status == (7 << 8), 3);
    status = 0;
    CHECK(reap(&status) > 0, 4);
    CHECK(status == (42 << 8), 5);
    put("living grandchild reparented: ");
    putdec(status);
    put("\n");

    /* 2: the grandchild has already exited when its parent does: init inherits the zombie
     * (it was unreapable before) and reaps it with its status. */
    middle = fork_child();
    if (middle == 0) {
        i64 grand = fork_child();
        if (grand == 0) sys3(94, 55, 0, 0);
        u64 ts[2] = {0, 1000000}; /* 1 ms: block so the grandchild runs and exits first */
        sys3(SYS_nanosleep, (u64)ts, 0, 0);
        sys3(94, 8, 0, 0);
    }
    CHECK(middle > 0, 6);
    u64 first = 0, second = 0;
    CHECK(reap(&first) > 0, 7);
    CHECK(reap(&second) > 0, 8);
    /* two zombies are reaped in child-list order: the middle process, then the adopted one */
    CHECK(first == (8 << 8), 9);
    CHECK(second == (55 << 8), 10);
    put("adopted zombie reaped: ");
    putdec(first);
    put(" ");
    putdec(second);
    put("\n");

    /* 3: the grandchild was cloned with SIGUSR1 as its exit signal. Linux's reparent_leader
     * resets an orphan's exit signal to SIGCHLD ("we don't want people slaying init"), so init
     * gets SIGCHLD, not SIGUSR1. Both are blocked so a wrong signal stays pending and is
     * reported here instead of killing init (as pid 1 of a namespace it would be ignored). */
    u64 set = BIT(SIGCHLD) | BIT(SIGUSR1);
    CHECK(sigmask(SIG_BLOCK, &set) == 0, 11);
    middle = fork_child();
    if (middle == 0) {
        i64 grand = fork_signal(SIGUSR1);
        if (grand == 0) {
            for (int i = 0; i < 1000 && getppid() != 1; i++) sys3(SYS_sched_yield, 0, 0, 0);
            sys3(94, 44, 0, 0);
        }
        sys3(94, 7, 0, 0);
    }
    CHECK(middle > 0, 12);
    CHECK(wait_pid(middle, &status) == middle, 13);
    CHECK(status == (7 << 8), 14);
    status = 0;
    CHECK(reap(&status) > 0, 15);
    CHECK(status == (44 << 8), 16);
    i64 pend = pending();
    CHECK(pend == (i64)BIT(SIGCHLD), 17); /* SIGCHLD only: no SIGUSR1 from the grandchild */
    CHECK(sigmask(SIG_UNBLOCK, &set) == 0, 18);
    mark("non-SIGCHLD grandchild: pending ", pend);

    /* 4: the grandchild has already exited when its parent does: Linux's reparent_leader
     * notifies init, so a SIGCHLD is pending for the adopted zombie, which init reaps with
     * its status. The middle process is cloned with exit signal 0, so any SIGCHLD can only
     * be the adopted zombie's. Linux treats that middle as a "clone child" (wait4 without
     * __WCLONE never reports it) while ounce-core keeps it a normal zombie: poll, accepting
     * either, but only the statuses the two may have. */
    set = BIT(SIGCHLD);
    CHECK(sigmask(SIG_BLOCK, &set) == 0, 20);
    middle = fork_signal(0);
    if (middle == 0) {
        i64 grand = fork_child();
        if (grand == 0) sys3(94, 55, 0, 0);
        /* waitid(WNOWAIT) returns once the grandchild is a zombie, without reaping it */
        CHECK(sys6(SYS_waitid, 1 /* P_PID */, (u64)grand, 0, 4 /* WEXITED */ | 0x1000000 /* WNOWAIT */, 0, 0) == 0, 30);
        sys3(94, 8, 0, 0);
    }
    CHECK(middle > 0, 21);
    u64 zombie = 0;
    for (int i = 0; i < 100000 && zombie != (55 << 8); i++) {
        status = 0;
        i64 got = sys6(SYS_wait4, -1ULL, (u64)&status, 0, 0, 0, 0);
        if (got > 0) {
            CHECK(status == (8 << 8) || status == (55 << 8), 22);
            zombie = status;
        } else {
            CHECK(got == -10 /* ECHILD: no eligible child yet */, 23);
        }
    }
    CHECK(zombie == (55 << 8), 24);
    pend = pending();
    CHECK(pend == (i64)BIT(SIGCHLD), 25);
    CHECK(sigmask(SIG_UNBLOCK, &set) == 0, 26);
    put("adopted zombie queued SIGCHLD: pending ");
    putdec((u64)pend);
    put(" status ");
    putdec(zombie);
    put("\n");

    put("orphan: ok\n");
    quit(0);
}
