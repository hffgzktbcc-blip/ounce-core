/* ppoll, which is poll on AArch64, waits in one case only: for signalfds alone, with no timeout, until one is readable
 * or a handled signal ends it, under the call's mask (#1091). The first two lines are calls it answers at once: a poll
 * that runs out before a process or thread beside it is done, as busybox's `read -t 1` in a pipeline beside `sleep 2`
 * does. Every line is what Linux and qemu-aarch64 8.2.2 print. The argument "timed" stops after those two. */
#include "common.h"

typedef unsigned int u32;

#define SYS_close 57
#define SYS_pipe2 59
#define SYS_read 63
#define SYS_pselect6 72
#define SYS_ppoll 73
#define SYS_signalfd4 74
#define SYS_nanosleep 101
#define SYS_futex 98
#define SYS_kill 129
#define SYS_tgkill 131
#define SYS_rt_sigaction 134
#define SYS_rt_sigprocmask 135
#define SYS_getpid 172
#define SYS_clone 220
#define SYS_wait4 260

#define THREAD_FLAGS (0x100 | 0x200 | 0x400 | 0x800 | 0x10000 | 0x40000 | 0x80000 | 0x100000 | 0x200000 | 0x1000000)

#define SIGUSR1 10
#define SIGUSR2 12
#define SIGCHLD 17
#define SIG_SETMASK 2
#define SA_RESTORER 0x04000000UL
#define BIT(s) (1UL << ((s) - 1))
#define POLLIN 1

struct ksigaction {
    u64 handler, flags, restorer, mask;
};
struct timespec {
    i64 sec, nsec;
};
struct pollfd {
    int fd;
    short events, revents;
};

static void line(const char *name, i64 v) {
    put(name);
    put("=");
    if (v < 0) {
        put("-");
    }
    putdec(v < 0 ? (u64)-v : (u64)v);
    put("\n");
}

static void msleep(i64 ms) {
    struct timespec t = {0, ms * 1000000L};
    sys6(SYS_nanosleep, (u64)&t, 0, 0, 0, 0, 0);
}
static i64 getpid_(void) { return sys6(SYS_getpid, 0, 0, 0, 0, 0, 0); }
static void kill_(i64 pid, int sig) { sys6(SYS_kill, (u64)pid, (u64)sig, 0, 0, 0, 0); }
static void close_(i64 fd) { sys6(SYS_close, (u64)fd, 0, 0, 0, 0, 0); }
static u64 getmask(void) {
    u64 mask = 0;
    sys6(SYS_rt_sigprocmask, 0, 0, (u64)&mask, 8, 0, 0);
    return mask;
}
static void setmask(u64 mask) { sys6(SYS_rt_sigprocmask, SIG_SETMASK, (u64)&mask, 0, 8, 0, 0); }

static volatile int runs;
static void __attribute__((naked)) restorer(void) { __asm__ volatile("mov x8, #139\nsvc #0\n"); }
static void handler(int sig) {
    (void)sig;
    runs++;
}

static i64 fork_(void) { return sys6(SYS_clone, SIGCHLD, 0, 0, 0, 0, 0); }
static void reap(i64 child) {
    while (sys6(SYS_wait4, (u64)child, 0, 0, 0, 0, 0) != child) {
    }
}

static char stack[16384] __attribute__((aligned(16)));
static volatile int ctid;

/* The tid is stored before clone returns (parent-tid), so join cannot pass a thread that has not run yet. */
static void spawn(void (*fn)(void)) {
    register u64 x8 __asm__("x8") = SYS_clone;
    register u64 x0 __asm__("x0") = THREAD_FLAGS;
    register u64 x1 __asm__("x1") = (u64)(stack + sizeof stack);
    register u64 x2 __asm__("x2") = (u64)&ctid;
    register u64 x3 __asm__("x3") = 0;
    register u64 x4 __asm__("x4") = (u64)&ctid;
    register u64 x9 __asm__("x9") = (u64)fn;
    __asm__ volatile(
        "svc #0\n"
        "cbnz x0, 1f\n"
        "blr x9\n"
        "mov x8, #93\n"
        "mov x0, #0\n"
        "svc #0\n"
        "1:\n"
        : "+r"(x0)
        : "r"(x8), "r"(x1), "r"(x2), "r"(x3), "r"(x4), "r"(x9)
        : "memory", "x30");
}
static void join(void) {
    int t;
    while ((t = __atomic_load_n(&ctid, __ATOMIC_ACQUIRE)) != 0) {
        sys6(SYS_futex, (u64)&ctid, 0, (u64)t, 0, 0, 0);
    }
}

static int fds[2];
static i64 first_thread, thread_read;

static void select_200ms(void) {
    struct timespec t = {0, 200000000};
    sys6(SYS_pselect6, 0, 0, 0, 0, (u64)&t, 0);
}
static void kill_the_process(void) {
    msleep(20);
    kill_(getpid_(), SIGUSR1);
}
static void signal_the_first_thread(void) {
    msleep(20);
    sys6(SYS_tgkill, (u64)getpid_(), (u64)first_thread, SIGUSR2, 0, 0, 0);
}
static void read_the_pipe(void) {
    char c;
    thread_read = sys3(SYS_read, fds[0], &c, 1);
}

/* a child that sleeps, then writes to the pipe, sends `sig` to its parent, and exits */
static i64 child_after(i64 ms, int write_it, int sig) {
    i64 parent = getpid_();
    i64 child = fork_();
    if (child == 0) {
        msleep(ms);
        if (write_it) {
            sys3(SYS_write, fds[1], "x", 1);
        }
        if (sig) {
            kill_(parent, sig);
        }
        quit(0);
    }
    return child;
}

static i64 poll50(i64 fd) {
    struct pollfd p = {(int)fd, POLLIN, 0};
    struct timespec t = {0, 50000000};
    u64 mask = 0;
    return sys6(SYS_ppoll, (u64)&p, 1, (u64)&t, (u64)&mask, 8, 0);
}

/* a ppoll of the signalfd with no timeout; then the signal it read, if it is readable */
static void wait_for(const char *name, i64 sfd, const u64 *mask) {
    struct pollfd p = {(int)sfd, POLLIN, 0};
    i64 r = sys6(SYS_ppoll, (u64)&p, 1, 0, (u64)mask, 8, 0);
    put(name);
    put(r < 0 ? " error=" : " ready=");
    putdec(r < 0 ? (u64)-r : (u64)r);
    if (r == 1) {
        u32 info[32];
        sys3(SYS_read, sfd, info, sizeof info);
        line(" signal", info[0]);
    } else {
        put("\n");
    }
}

static void timed(void) {
    sys6(SYS_pipe2, (u64)fds, 0, 0, 0, 0, 0);
    i64 child = child_after(300, 1, 0);
    line("poll_times_out_beside_a_sleeping_process", poll50(fds[0]));
    reap(child);
    close_(fds[0]);
    close_(fds[1]);

    sys6(SYS_pipe2, (u64)fds, 0, 0, 0, 0, 0);
    spawn(select_200ms);
    line("poll_times_out_beside_a_timed_select", poll50(fds[0]));
    join();
}

static void waits(void) {
    u64 set = BIT(SIGUSR1) | BIT(SIGCHLD);
    setmask(set);
    i64 sfd = sys6(SYS_signalfd4, (u64)-1, (u64)&set, 8, 0, 0, 0);

    spawn(kill_the_process);
    wait_for("from_a_thread", sfd, 0);
    join();

    i64 child = child_after(20, 0, 0);
    wait_for("a_child_exits", sfd, 0);
    reap(child);

    child = child_after(20, 0, SIGUSR1);
    wait_for("from_a_child", sfd, 0);
    reap(child);
    struct pollfd p = {(int)sfd, POLLIN, 0};
    struct timespec zero = {0, 0};
    if (sys6(SYS_ppoll, (u64)&p, 1, (u64)&zero, 0, 8, 0) == 1) {
        u32 info[32];
        sys3(SYS_read, sfd, info, sizeof info); /* the child's exit */
    }

    /* SIGUSR2 is blocked but in the call's mask, so it ends the wait whether it comes before or during it */
    struct ksigaction a = {(u64)handler, SA_RESTORER, (u64)restorer, 0};
    sys6(SYS_rt_sigaction, SIGUSR2, (u64)&a, 0, 8, 0, 0);
    setmask(set | BIT(SIGUSR2));
    u64 open = set;
    first_thread = sys6(178 /* gettid */, 0, 0, 0, 0, 0, 0);
    spawn(signal_the_first_thread);
    wait_for("handled_signal", sfd, &open);
    join();
    line("handler_runs", runs);
    line("mask_restored", getmask() == (set | BIT(SIGUSR2)));

    kill_(getpid_(), SIGUSR2);
    wait_for("pending_and_unblocked_by_the_mask", sfd, &open);
    line("handler_runs", runs);

    /* a second thread blocked in read meanwhile: the two waits must not keep waking each other */
    spawn(read_the_pipe);
    msleep(1);
    child = child_after(20, 1, 0);
    wait_for("beside_a_blocked_read", sfd, 0);
    join();
    line("thread_read", thread_read);
    reap(child);
}

void __attribute__((used)) cmain(u64 *sp) {
    timed();
    if (sp[0] < 2) {
        waits();
    }
    quit(0);
}

void __attribute__((naked)) _start(void) { __asm__ volatile("mov x0, sp\nbl cmain"); }
