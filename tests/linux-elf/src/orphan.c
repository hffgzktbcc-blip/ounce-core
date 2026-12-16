/* MIT: orphaned children are reparented to the main process (init, pid 1) when their parent
 * exits, as Linux reparents them to init: a living grandchild sees getppid() == 1, and an
 * already-exited grandchild (a zombie in its parent's child list) moves to init too, so the main
 * process reaps both. Each failed check exits with its own status. Syscalls: clone 220
 * (flags = SIGCHLD, as glibc fork passes), getppid 173, sched_yield 124, nanosleep 101,
 * wait4 260, exit_group 94. */
#include "common.h"

#define SYS_clone 220
#define SYS_wait4 260
#define SYS_getppid 173
#define SYS_sched_yield 124
#define SYS_nanosleep 101
#define CHECK(ok, status) do { if (!(ok)) quit(status); } while (0)

static i64 fork_child(void) { return sys6(SYS_clone, 17, 0, 0, 0, 0, 0); }
static i64 getppid(void) { return sys6(SYS_getppid, 0, 0, 0, 0, 0, 0); }
static i64 reap(u64 *status) { return sys6(SYS_wait4, -1ULL, (u64)status, 0, 0, 0, 0); }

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
    CHECK(sys6(SYS_wait4, (u64)middle, (u64)&status, 0, 0, 0, 0) == middle, 2);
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

    put("orphan: ok\n");
    quit(0);
}
