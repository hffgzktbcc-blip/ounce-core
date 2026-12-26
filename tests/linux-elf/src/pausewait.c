/* pause(), which on AArch64 is a ppoll of nothing with no timeout: it waits until a handled signal and returns
 * EINTR, whether the signal comes from another process, a child's exit or a thread. Every line is what Linux and
 * qemu-aarch64 8.2.2 print. */
#include "common.h"

#define SYS_ppoll 73
#define SYS_nanosleep 101
#define SYS_kill 129
#define SYS_tgkill 131
#define SYS_rt_sigaction 134
#define SYS_rt_sigprocmask 135
#define SYS_getpid 172
#define SYS_gettid 178
#define SYS_clone 220
#define SYS_wait4 260

#define THREAD_FLAGS (0x100 | 0x200 | 0x400 | 0x800 | 0x10000 | 0x40000)

#define SIGUSR1 10
#define SIGUSR2 12
#define SIGCHLD 17
#define SIG_SETMASK 2
#define SA_RESTART 0x10000000UL
#define SA_RESTORER 0x04000000UL
#define BIT(s) (1UL << ((s) - 1))

struct ksigaction {
    u64 handler, flags, restorer, mask;
};
struct timespec {
    i64 sec, nsec;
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
static void act(int sig, u64 handler_, u64 flags) {
    struct ksigaction a = {handler_, flags | SA_RESTORER, (u64)restorer, 0};
    sys6(SYS_rt_sigaction, (u64)sig, (u64)&a, 0, 8, 0, 0);
}

/* a child that sleeps, sends `first` and then `second` to the parent (0 sends nothing), and exits */
static i64 child_after(i64 ms, int first, int second) {
    i64 parent = getpid_();
    i64 child = sys6(SYS_clone, SIGCHLD, 0, 0, 0, 0, 0);
    if (child == 0) {
        msleep(ms);
        if (first) {
            kill_(parent, first);
        }
        if (second) {
            msleep(ms);
            kill_(parent, second);
        }
        quit(0);
    }
    return child;
}
static void reap(i64 child) {
    while (sys6(SYS_wait4, (u64)child, 0, 0, 0, 0, 0) != child) {
    }
}

static char stack[16384] __attribute__((aligned(16)));
static i64 main_tid;
static void kill_the_first_thread(void) {
    msleep(20);
    sys3(SYS_tgkill, getpid_(), main_tid, SIGUSR1);
}
static void spawn(void (*fn)(void)) {
    register u64 x8 __asm__("x8") = SYS_clone;
    register u64 x0 __asm__("x0") = THREAD_FLAGS;
    register u64 x1 __asm__("x1") = (u64)(stack + sizeof stack);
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
        : "r"(x8), "r"(x1), "r"(x9)
        : "memory", "x30");
}

static void report(const char *name, i64 r) {
    put(name);
    line(" returned", r);
    line("  handlers", runs);
    line("  mask_after", (i64)getmask());
}
static i64 pause_(void) { return sys6(SYS_ppoll, 0, 0, 0, 0, 8, 0); }

void _start(void) {
    act(SIGUSR1, (u64)handler, 0);

    i64 child = child_after(20, SIGUSR1, 0);
    report("from_a_child", pause_());
    reap(child);

    act(SIGUSR2, 1 /* SIG_IGN */, 0);
    child = child_after(20, SIGUSR2, SIGUSR1);
    report("ignored_then_handled", pause_());
    reap(child);

    act(SIGUSR1, (u64)handler, SA_RESTART);
    child = child_after(20, SIGUSR1, 0);
    report("restart_flag", pause_());
    reap(child);

    act(SIGCHLD, (u64)handler, 0);
    child = child_after(20, 0, 0);
    report("a_child_exits", pause_());
    reap(child);
    act(SIGCHLD, 0, 0);

    u64 none = 0;
    setmask(BIT(SIGUSR1));
    kill_(getpid_(), SIGUSR1);
    report("pending_before_under_a_mask", sys6(SYS_ppoll, 0, 0, 0, (u64)&none, 8, 0));
    setmask(0);

    main_tid = sys6(SYS_gettid, 0, 0, 0, 0, 0, 0);
    spawn(kill_the_first_thread);
    report("from_a_thread", pause_());
    quit(0);
}
