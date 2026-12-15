/* MIT: kill(2) aimed at another guest process: a forked child is signalled by its parent, and the
 * parent reaps Linux's signalled wait status (WIFSIGNALED/WTERMSIG), not an exit. Also covered:
 * kill(pid, 0) existence checks, ESRCH for a pid that never existed, SIGKILL beating a handler, a
 * handler signal that stays pending until the child's next syscall boundary, and a blocked signal
 * that stays pending until it is unblocked. The scheduler gives a task the CPU only when the
 * running one blocks or exits, so each parent kills before its blocking wait4 and the children of
 * the first two phases never run; the other children loop on short nanosleeps (a syscall boundary,
 * where a raised signal is delivered). The SIGUSR1 handler is installed before every fork - fork
 * copies the handlers - so there is no race with the parent's kill. It also runs unchanged on
 * Linux AArch64 hardware, which is the reference.
 * Sources: man 2 kill, man 3 sigaction, man 2 wait (the wait-status encoding). */
#include "common.h"
#define SIGKILL 9
#define SIGUSR1 10
#define SIGTERM 15
#define ESRCH 3
#define WNOHANG 1
#define CHECK(ok, status) do { if (!(ok)) quit(status); } while (0)
/* the wait(2) decoding of the raw status word */
#define WIFEXITED(st) (((st) & 0x7f) == 0)
#define WEXITSTATUS(st) (((st) >> 8) & 0xff)
#define WIFSIGNALED(st) ((((st) & 0x7f) != 0) && (((st) & 0x7f) != 0x7f))
#define WTERMSIG(st) ((st) & 0x7f)

static volatile u64 got_usr1; /* this process received SIGUSR1 and ran the handler */
static u64 my_pid;

static void usr1_handler(void) { got_usr1 = 1; }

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

/* nanosleep 1 ms: a syscall boundary at which a raised signal is delivered. */
static void nap(void) {
    u64 ts[2] = { 0, 1000000 };
    sys6(101, (u64)ts, 0, 0, 0, 0, 0);
}

static i64 wait4_(i64 pid, u64 *st, u64 options) { return sys6(260, (u64)pid, (u64)st, options, 0, 0, 0); }

static i64 kill_(i64 pid, i64 sig) { return sys6(129, (u64)pid, (u64)sig, 0, 0, 0, 0); }

static i64 unblock_sigterm(void) {
    u64 mask = 1UL << (SIGTERM - 1);
    return sys6(135, 1, (u64)&mask, 0, 8, 0, 0); /* SIG_UNBLOCK */
}

/* fork; the child loops on nanosleeps until the parent's SIGUSR1 sets the flag in its handler,
 * then unblocks SIGTERM - in the blocked phase a SIGTERM is pending and ends the child at that
 * boundary - and exits 0 otherwise. The children of the first two phases are killed by the parent
 * before they ever run. */
static i64 fork_looper(void) {
    i64 pid = fork_();
    if (pid == 0) {
        while (!got_usr1) nap();
        unblock_sigterm();
        quit(0);
    }
    return pid;
}

void _start(void) {
    my_pid = sys3(172, 0, 0, 0); /* getpid */
    u64 action[4] = { (u64)usr1_handler, 0, 0, 0 };
    CHECK(sys6(134, SIGUSR1, (u64)action, 0, 8, 0, 0) == 0, 1);

    /* 1. SIGTERM to a child: wait4 reports the signal death, as on Linux. */
    i64 child = fork_looper();
    CHECK(child > 0, 2);
    CHECK(kill_(child, 0) == 0, 3);     /* the child exists */
    CHECK(kill_(my_pid, 0) == 0, 4);    /* and so does the parent */
    CHECK(kill_(9999, 0) == -ESRCH, 5); /* a pid that never existed */
    CHECK(kill_(child, SIGTERM) == 0, 6);
    u64 st = 0xdead;
    CHECK(wait4_(child, &st, 0) == child, 7);
    CHECK(WIFSIGNALED(st) && WTERMSIG(st) == SIGTERM, 8);
    put("signalled 15\n");

    /* 2. SIGKILL beats everything: the child inherited the SIGUSR1 handler, and SIGKILL has none. */
    child = fork_looper();
    CHECK(child > 0, 9);
    CHECK(kill_(child, SIGKILL) == 0, 10);
    CHECK(wait4_(child, &st, 0) == child, 11);
    CHECK(WIFSIGNALED(st) && WTERMSIG(st) == SIGKILL, 12);
    put("sigkill 9\n");

    /* 3. A handler signal stays pending until the child's next syscall, then the child exits on it. */
    child = fork_looper();
    CHECK(child > 0, 13);
    CHECK(kill_(child, SIGUSR1) == 0, 14);
    CHECK(wait4_(child, &st, 0) == child, 15);
    CHECK(WIFEXITED(st) && WEXITSTATUS(st) == 0, 16); /* the child ran the handler, then exited 0 */
    put("handler ok\n");

    /* 4. A blocked signal stays pending: wait4(WNOHANG) says the child still runs; SIGUSR1 makes it
     * unblock SIGTERM, and the pending SIGTERM ends it at that boundary. */
    u64 mask = 1UL << (SIGTERM - 1);
    CHECK(sys6(135, 0, (u64)&mask, 0, 8, 0, 0) == 0, 17); /* SIG_BLOCK */
    child = fork_looper();                                /* the child inherits SIGTERM blocked */
    CHECK(child > 0, 18);
    CHECK(unblock_sigterm() == 0, 19); /* the parent unblocks its own copy */
    CHECK(kill_(child, SIGTERM) == 0, 20);
    CHECK(wait4_(child, &st, WNOHANG) == 0, 21); /* still running: the signal is pending, blocked */
    CHECK(kill_(child, SIGUSR1) == 0, 22);
    CHECK(wait4_(child, &st, 0) == child, 23);
    CHECK(WIFSIGNALED(st) && WTERMSIG(st) == SIGTERM, 24);
    put("blocked then delivered 15\n");

    put("killother: ok\n");
    quit(0);
}