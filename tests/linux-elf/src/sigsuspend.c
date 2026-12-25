/* rt_sigsuspend, which a shell's `wait` uses: it waits under the call's mask until a handled signal, returns EINTR,
 * and gives the thread its own mask back once the handler returns (#1091). An ignored signal does not end it. Every
 * line is what qemu-aarch64 8.2.2 prints. */
#include "common.h"

#define SYS_nanosleep 101
#define SYS_setitimer 103
#define SYS_kill 129
#define SYS_rt_sigsuspend 133
#define SYS_rt_sigaction 134
#define SYS_rt_sigprocmask 135
#define SYS_getpid 172
#define SYS_clone 220
#define SYS_wait4 260

#define THREAD_FLAGS (0x100 | 0x200 | 0x400 | 0x800 | 0x10000 | 0x40000 | 0x80000 | 0x100000 | 0x200000 | 0x1000000)

#define SIGUSR1 10
#define SIGALRM 14
#define SIGCHLD 17
#define SIG_SETMASK 2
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
static volatile u64 inside;
static void __attribute__((naked)) restorer(void) { __asm__ volatile("mov x8, #139\nsvc #0\n"); }
static void handler(int sig) {
    (void)sig;
    runs++;
    inside = getmask();
}
static void catch(int sig) {
    struct ksigaction a = {(u64)handler, SA_RESTORER, (u64)restorer, 0};
    sys6(SYS_rt_sigaction, (u64)sig, (u64)&a, 0, 8, 0, 0);
}

static i64 child_after(i64 ms, int sig) {
    i64 parent = getpid_();
    i64 child = sys6(SYS_clone, SIGCHLD, 0, 0, 0, 0, 0);
    if (child == 0) {
        msleep(ms);
        if (sig) {
            kill_(parent, sig);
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
static void kill_the_process(void) {
    msleep(20);
    kill_(getpid_(), SIGUSR1);
}
static void spawn(void (*fn)(void)) {
    register u64 x8 __asm__("x8") = SYS_clone;
    register u64 x0 __asm__("x0") = THREAD_FLAGS & ~(u64)0x1300000;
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

/* waits under `mask`, then says what the call returned, the handlers run so far and the masks seen */
static void suspend(const char *name, u64 mask) {
    i64 r = sys6(SYS_rt_sigsuspend, (u64)&mask, 8, 0, 0, 0, 0);
    put(name);
    line(" returned", r);
    line("  handlers", runs);
    line("  mask_in_handler", (i64)inside);
    line("  mask_after", (i64)getmask());
}

void _start(void) {
    u64 blocked = BIT(SIGUSR1) | BIT(SIGALRM) | BIT(SIGCHLD);
    setmask(blocked);
    catch(SIGUSR1);
    catch(SIGALRM);

    u64 none = 0;
    line("bad_size", sys6(SYS_rt_sigsuspend, (u64)&none, 16, 0, 0, 0, 0));
    line("bad_pointer", sys6(SYS_rt_sigsuspend, 1, 8, 0, 0, 0, 0));

    kill_(getpid_(), SIGUSR1);
    suspend("pending_before", 0);

    spawn(kill_the_process);
    suspend("from_a_thread", 0);

    /* SIGCHLD is ignored by default: the child's exit does not end the wait, the other child's signal does */
    i64 quiet = child_after(1, 0);
    i64 loud = child_after(100, SIGUSR1);
    suspend("ignored_then_from_a_child", 0);
    reap(quiet);
    reap(loud);
    /* the second child's SIGCHLD may be pending: the default action discards it */
    struct ksigaction dfl = {0, 0, 0, 0};
    sys6(SYS_rt_sigaction, SIGCHLD, (u64)&dfl, 0, 8, 0, 0);

    catch(SIGCHLD);
    i64 child = child_after(20, 0);
    suspend("a_child_exits", 0);
    reap(child);

    i64 timer[4] = {0, 0, 0, 20000};
    sys6(SYS_setitimer, 0, (u64)timer, 0, 0, 0, 0);
    suspend("an_interval_timer", 0);
    quit(0);
}
