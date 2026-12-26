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
#define SYS_clone 220
#define SYS_wait4 260

#define SIGKILL 9
#define SIGUSR1 10
#define SIGALRM 14
#define SIGCHLD 17
#define WNOHANG 1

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
    quit(0);
}
