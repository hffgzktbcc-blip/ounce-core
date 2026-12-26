/* `ITIMER_VIRTUAL` and `ITIMER_PROF` count the CPU time of their own process: they send `SIGVTALRM` and `SIGPROF`
 * once or periodically while it computes, stand still while it sleeps or waits for a child, are not inherited across
 * `fork`, and by default end the process. Every line is what qemu-aarch64 8.2.2 prints. */
#include "common.h"

#define SYS_nanosleep 101
#define SYS_getitimer 102
#define SYS_setitimer 103
#define SYS_rt_sigaction 134
#define SYS_clone 220
#define SYS_wait4 260

#define SIGVTALRM 26
#define SIGPROF 27
#define SIGCHLD 17
#define VIRTUAL 1
#define PROF 2

struct action {
    void (*handler)(int);
    u64 flags;
    void *restorer;
    u64 mask;
};

static volatile u64 virtual_signals, prof_signals;

static void on_virtual(int sig) { (void)sig; virtual_signals++; }
static void on_prof(int sig) { (void)sig; prof_signals++; }

static void on(int sig, void (*handler)(int)) {
    struct action act = {handler, 0, 0, 0};
    sys6(SYS_rt_sigaction, sig, (u64)&act, 0, 8, 0, 0);
}
static i64 arm(int which, u64 first_us, u64 every_us) {
    u64 timer[4] = {0, every_us, 0, first_us};
    return sys3(SYS_setitimer, which, timer, 0);
}
/* microseconds left, up to a second */
static u64 left(int which) {
    u64 timer[4] = {9, 9, 9, 9};
    sys3(SYS_getitimer, which, timer, 0);
    return timer[2] * 1000000 + timer[3];
}
static void line(const char *name, u64 v) {
    put(name);
    put("=");
    putdec(v);
    put("\n");
}
static void compute(u64 rounds) {
    for (volatile u64 i = 0; i < rounds; i++) {
    }
}
/* computes until `*count` reaches `want`, for long enough that only a timer that never fires gives up */
static u64 compute_until(volatile u64 *count, u64 want) {
    for (u64 i = 0; i < 2000 && *count < want; i++) {
        compute(100000);
    }
    return *count >= want;
}

void __attribute__((naked)) _start(void) { __asm__ volatile("bl cmain"); }

void cmain(void) {
    on(SIGVTALRM, on_virtual);
    on(SIGPROF, on_prof);

    /* Linux adds one clock tick to what was asked for */
    line("virtual_armed", arm(VIRTUAL, 10000, 0) == 0 && left(VIRTUAL) > 0 && left(VIRTUAL) <= 20000);
    line("virtual_fired", compute_until(&virtual_signals, 1));
    line("virtual_once", virtual_signals == 1 && left(VIRTUAL) == 0);

    arm(PROF, 5000, 5000);
    line("prof_repeats", compute_until(&prof_signals, 3));
    arm(PROF, 0, 0);
    line("prof_disarmed", left(PROF) == 0);

    /* a sleep uses no CPU time */
    virtual_signals = 0;
    arm(VIRTUAL, 100000, 0);
    u64 nap[2] = {0, 200000000};
    sys3(SYS_nanosleep, nap, 0, 0);
    line("sleep_used_none", virtual_signals == 0 && left(VIRTUAL) > 50000);

    /* nor does a child's computing, which is more than the 20 ms armed here, and the child starts with no timer */
    arm(VIRTUAL, 20000, 0);
    i64 status = 0;
    if (sys6(SYS_clone, SIGCHLD, 0, 0, 0, 0, 0) == 0) {
        int none = left(VIRTUAL) == 0;
        compute(8000000);
        quit(none ? 0 : 1);
    }
    sys6(SYS_wait4, -1, (u64)&status, 0, 0, 0, 0);
    line("child_has_no_timer", (status & 0xff7f) == 0);
    line("child_time_not_counted", virtual_signals == 0 && left(VIRTUAL) > 5000);
    arm(VIRTUAL, 0, 0);

    /* with no handler the signal ends the process */
    if (sys6(SYS_clone, SIGCHLD, 0, 0, 0, 0, 0) == 0) {
        on(SIGPROF, 0);
        arm(PROF, 5000, 0);
        for (u64 i = 0; i < 2000; i++) {
            compute(100000);
        }
        quit(0);
    }
    sys6(SYS_wait4, -1, (u64)&status, 0, 0, 0, 0);
    line("default_kills", (status & 0x7f) == SIGPROF);
    quit(0);
}
