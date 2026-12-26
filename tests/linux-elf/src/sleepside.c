/* The sleeps of different processes run side by side, a signal wakes a sleeper, and a busy process does not hold a
 * sleeper up for ever. Every line is what Linux and qemu-aarch64 8.2.2 print. */
#include "common.h"

#define SYS_close 57
#define SYS_pipe2 59
#define SYS_read 63
#define SYS_nanosleep 101
#define SYS_clock_gettime 113
#define SYS_clock_nanosleep 115
#define SYS_kill 129
#define SYS_rt_sigsuspend 133
#define SYS_rt_sigaction 134
#define SYS_rt_sigprocmask 135
#define SYS_setitimer 103
#define SYS_futex 98
#define SYS_sched_yield 124
#define SYS_clone 220
#define SYS_wait4 260

#define SIGKILL 9
#define SIGUSR1 10
#define SIGALRM 14
#define SIGCHLD 17
#define WNOHANG 1
#define FUTEX_WAIT 0
#define THREAD_FLAGS (0x100 | 0x200 | 0x400 | 0x800 | 0x10000 | 0x40000 | 0x100000 | 0x200000)

struct timespec {
    i64 sec, nsec;
};
struct action {
    void (*handler)(int);
    u64 flags;
    void *restorer;
    u64 mask;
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
static void nap(i64 ms) {
    struct timespec t = {ms / 1000, (ms % 1000) * 1000000};
    sys3(SYS_nanosleep, &t, 0, 0);
}
static i64 now_ms(void) {
    struct timespec t;
    sys3(SYS_clock_gettime, 1, &t, 0);
    return t.sec * 1000 + t.nsec / 1000000;
}
static void nothing(int sig) { (void)sig; }
static void handle(int sig) {
    struct action act = {nothing, 0, 0, 0};
    sys6(SYS_rt_sigaction, sig, (u64)&act, 0, 8, 0, 0);
}
static i64 child(void) { return sys6(SYS_clone, SIGCHLD, 0, 0, 0, 0, 0); }
static void reap(i64 pid) { sys6(SYS_wait4, (u64)pid, 0, 0, 0, 0, 0); }
static int fds[2];
static void say(char c) { sys3(SYS_write, fds[1], &c, 1); }

/* three processes sleeping 200 ms each are done after 200 ms, not 600 */
static void side_by_side(void) {
    i64 start = now_ms();
    for (int i = 0; i < 3; i++) {
        if (child() == 0) {
            nap(200);
            quit(0);
        }
    }
    for (int i = 0; i < 3; i++) {
        reap(-1);
    }
    i64 took = now_ms() - start;
    line("three_sleeps_took_at_least_one", took >= 200);
    line("three_sleeps_took_less_than_two", took < 400);
}

/* the shorter sleep ends first, whichever process started first */
static void shorter_first(void) {
    char got[2];
    if (child() == 0) {
        nap(200);
        say('A');
        quit(0);
    }
    if (child() == 0) {
        nap(50);
        say('B');
        quit(0);
    }
    sys3(SYS_read, fds[0], &got[0], 1);
    sys3(SYS_read, fds[0], &got[1], 1);
    put("order=");
    sys3(SYS_write, 1, got, 2);
    put("\n");
    reap(-1);
    reap(-1);
}

/* what coreutils `timeout` does: an alarm ends the wait for a child that sleeps far longer */
static void time_out(void) {
    u64 mask = 1ull << (SIGALRM - 1) | 1ull << (SIGCHLD - 1), old = 0, empty = 0;
    handle(SIGALRM);
    handle(SIGCHLD);
    sys6(SYS_rt_sigprocmask, 0, (u64)&mask, (u64)&old, 8, 0, 0);
    i64 start = now_ms();
    i64 pid = child();
    if (pid == 0) {
        nap(3000);
        quit(0);
    }
    u64 timer[4] = {0, 0, 0, 100000};
    sys3(SYS_setitimer, 0, timer, 0);
    sys3(SYS_rt_sigsuspend, &empty, 8, 0);
    line("alarm_ran_before_the_child_ended", sys3(SYS_wait4, pid, 0, WNOHANG) == 0);
    sys3(SYS_kill, pid, SIGKILL, 0);
    reap(pid);
    line("timeout_cut_the_sleep", now_ms() - start < 1000);
    sys6(SYS_rt_sigprocmask, 2, (u64)&old, 0, 8, 0, 0);
}

/* the parent asks over and over whether the child is gone: the child's sleep still ends */
static void busy_parent(void) {
    i64 pid = child();
    if (pid == 0) {
        nap(5);
        quit(0);
    }
    while (sys3(SYS_wait4, pid, 0, WNOHANG) == 0) {
    }
    line("sleeper_ended_beside_a_busy_parent", 1);
}

/* a child that sleeps once and then only computes hands the CPU back to a parent whose sleep has ended */
static void busy_child(void) {
    i64 pid = child();
    if (pid == 0) {
        nap(1);
        volatile u64 spins = 0;
        for (;;) {
            spins++;
        }
    }
    nap(20);
    sys3(SYS_kill, pid, SIGKILL, 0);
    reap(pid);
    line("stopped_a_busy_child", 1);
}

/* the sleep lasts its time, no longer, when the only other process ends in the middle of it */
static void outlives_the_only_child(void) {
    i64 pid = child();
    if (pid == 0) {
        nap(300);
        quit(0);
    }
    i64 start = now_ms();
    nap(1000);
    i64 took = now_ms() - start;
    line("sleep_lasted_its_time_after_the_child_ended", took >= 1000 && took < 1250);
    reap(pid);
}

/* and a handled SIGCHLD from that child ends it */
static void child_exit_cuts_the_sleep(void) {
    struct action standard = {0, 0, 0, 0};
    handle(SIGCHLD);
    i64 pid = child();
    if (pid == 0) {
        nap(100);
        quit(0);
    }
    struct timespec t = {2, 0}, rem = {0, 0};
    i64 r = sys3(SYS_nanosleep, &t, &rem, 0);
    line("child_exit_cut_the_sleep", r == -4 && rem.sec >= 1);
    reap(pid);
    sys6(SYS_rt_sigaction, SIGCHLD, (u64)&standard, 0, 8, 0, 0);
}

/* an absolute sleep does not end before its time, whatever other processes did meanwhile */
static void absolute_reaches_its_time(void) {
    i64 pid = child();
    if (pid == 0) {
        nap(10);
        volatile u64 spins = 0;
        while (spins < 4000000) {
            spins++;
        }
        quit(0);
    }
    struct timespec until, now;
    sys3(SYS_clock_gettime, 1, &until, 0);
    until.nsec += 30000000;
    if (until.nsec >= 1000000000) {
        until.sec++;
        until.nsec -= 1000000000;
    }
    sys6(SYS_clock_nanosleep, 1, 1, (u64)&until, 0, 0, 0);
    sys3(SYS_clock_gettime, 1, &now, 0);
    line("absolute_sleep_reached_its_time", now.sec > until.sec || (now.sec == until.sec && now.nsec >= until.nsec));
    reap(pid);
}

static char stack[16384] __attribute__((aligned(16)));
static volatile unsigned thread_id;
static volatile int stop;

/* sleeps once, then stays runnable */
static void sleep_then_yield(void) {
    nap(100);
    while (!stop) {
        sys3(SYS_sched_yield, 0, 0, 0);
    }
}
/* clone(flags, stack, ptid, tls, ctid); the new thread runs fn and exits */
static void spawn(void (*fn)(void)) {
    register u64 x8 __asm__("x8") = SYS_clone;
    register u64 x0 __asm__("x0") = THREAD_FLAGS;
    register u64 x1 __asm__("x1") = (u64)(stack + sizeof stack);
    register u64 x2 __asm__("x2") = (u64)&thread_id;
    register u64 x3 __asm__("x3") = 0;
    register u64 x4 __asm__("x4") = (u64)&thread_id;
    register u64 x10 __asm__("x10") = (u64)fn;
    __asm__ volatile("svc #0\n"
                     "cbnz x0, 1f\n"
                     "blr x10\n"
                     "mov x8, #93\n"
                     "mov x0, #0\n"
                     "svc #0\n"
                     "1:\n"
                     : "+r"(x0)
                     : "r"(x8), "r"(x1), "r"(x2), "r"(x3), "r"(x4), "r"(x10)
                     : "memory", "x30");
}

/* two threads asleep beside another process: the one that wakes while the other can run still slept its time, and its
 * next sleep lasts too */
static void two_threads_sleep(void) {
    char got;
    i64 other = child();
    if (other == 0) {
        nap(3000);
        quit(0);
    }
    i64 writer = child();
    if (writer == 0) {
        nap(50);
        say('w');
        quit(0);
    }
    spawn(sleep_then_yield);
    sys3(SYS_read, fds[0], &got, 1); /* the thread goes to sleep while this one waits here */
    nap(150);
    stop = 1;
    unsigned t;
    while ((t = thread_id) != 0) {
        sys6(SYS_futex, (u64)&thread_id, FUTEX_WAIT, t, 0, 0, 0);
    }
    i64 start = now_ms();
    nap(200);
    line("sleep_after_two_threads_slept_lasted", now_ms() - start >= 200);
    reap(writer);
    sys3(SYS_kill, other, SIGKILL, 0);
    reap(other);
}

/* a child that sleeps once and then only computes does not keep the CPU from a parent that computes */
static void busy_child_and_parent(void) {
    i64 pid = child();
    if (pid == 0) {
        nap(10);
        volatile u64 spins = 0;
        for (;;) {
            spins++;
        }
    }
    nap(1); /* the child goes to sleep meanwhile, and wakes while this one computes */
    volatile u64 spins = 0;
    while (spins < 8000000) {
        spins++;
    }
    sys3(SYS_kill, pid, SIGKILL, 0);
    reap(pid);
    line("parent_that_computes_got_the_cpu_back", 1);
}

void _start(void) {
    sys3(SYS_pipe2, fds, 0, 0);
    side_by_side();
    shorter_first();
    time_out();
    /* a signal from another process ends a sleep, with the time left; an absolute one writes none */
    for (int absolute = 0; absolute < 2; absolute++) {
        char ready;
        i64 pid = child();
        if (pid == 0) {
            handle(SIGUSR1);
            struct timespec t = {2, 0}, rem = {0, 0};
            if (absolute) {
                sys3(SYS_clock_gettime, 1, &t, 0);
                t.sec += 2;
            }
            say('r');
            i64 r = absolute ? sys6(SYS_clock_nanosleep, 1, 1, (u64)&t, (u64)&rem, 0, 0)
                             : sys3(SYS_nanosleep, &t, &rem, 0);
            line(absolute ? "woken_until" : "woken", r);
            line("left_over_a_second", rem.sec >= 1);
            quit(0);
        }
        sys3(SYS_read, fds[0], &ready, 1);
        nap(100);
        sys3(SYS_kill, pid, SIGUSR1, 0);
        reap(pid);
    }
    busy_parent();
    busy_child();
    child_exit_cuts_the_sleep(); /* leaves SIGCHLD at its default, which ends no sleep */
    outlives_the_only_child();
    absolute_reaches_its_time();
    two_threads_sleep();
    busy_child_and_parent();
    quit(0);
}
