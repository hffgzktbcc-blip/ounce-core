/* A thread whose wait is over runs again though another thread of its process is busy. A time limit ends a futex
 * wait, ppoll, pselect6 and epoll_pwait in the main thread beside a computing thread, and a futex wait in a thread
 * beside a computing main thread. A busy thread that keeps making system calls does not hold the CPU either: not from
 * a wait whose time is up, and not from a new thread. Every line is what Linux and qemu-aarch64 8.2.2 print. */
#include "common.h"

#define SYS_epoll_create1 20
#define SYS_epoll_pwait 22
#define SYS_pipe2 59
#define SYS_pselect6 72
#define SYS_ppoll 73
#define SYS_futex 98
#define SYS_clock_gettime 113
#define SYS_gettid 178
#define SYS_clone 220
#define FUTEX_WAIT_PRIVATE 128
#define ETIMEDOUT 110
/* VM FS FILES SIGHAND THREAD SYSVSEM */
#define THREAD_FLAGS (0x100 | 0x200 | 0x400 | 0x800 | 0x10000 | 0x40000)
#define LIMIT_MS 10

struct timespec {
    i64 sec, nsec;
};
struct pollfd {
    int fd;
    short events, revents;
};

static char stacks[4][16384] __attribute__((aligned(16)));
static volatile int stop, done, never, ran;
static volatile i64 thread_result, thread_took;

static void line(const char *name, i64 v) {
    put(name);
    put("=");
    if (v < 0) {
        put("-");
    }
    putdec(v < 0 ? (u64)-v : (u64)v);
    put("\n");
}
static i64 now_ms(void) {
    struct timespec t;
    sys3(SYS_clock_gettime, 1, &t, 0);
    return t.sec * 1000 + t.nsec / 1000000;
}
static i64 wait_never(void) {
    struct timespec t = {0, LIMIT_MS * 1000000};
    return sys6(SYS_futex, (u64)&never, FUTEX_WAIT_PRIVATE, 0, (u64)&t, 0, 0);
}
static void compute(void) {
    while (!stop) {
    }
}
static void wait_in_a_thread(void) {
    i64 start = now_ms();
    thread_result = wait_never();
    thread_took = now_ms() - start;
    done = 1;
}

static void compute_and_call(void) {
    while (!stop) {
        sys6(SYS_gettid, 0, 0, 0, 0, 0, 0);
    }
}
static void note_that_it_ran(void) { ran = 1; }

/* clone(flags, stack); the new thread calls fn() on its own stack, then exit(0) */
static void spawn(void (*fn)(void), char *top) {
    register u64 x8 __asm__("x8") = SYS_clone;
    register u64 x0 __asm__("x0") = THREAD_FLAGS;
    register u64 x1 __asm__("x1") = (u64)top;
    register u64 x2 __asm__("x2") = 0;
    register u64 x3 __asm__("x3") = 0;
    register u64 x4 __asm__("x4") = 0;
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

void __attribute__((naked)) _start(void) { __asm__ volatile("bl cmain"); }

void cmain(void) {
    int fds[2];
    sys3(SYS_pipe2, fds, 0, 0);
    i64 ep = sys6(SYS_epoll_create1, 0, 0, 0, 0, 0, 0);
    spawn(compute, stacks[0] + sizeof stacks[0]);

    i64 start = now_ms();
    line("futex_timed_out", wait_never() == -ETIMEDOUT);
    line("futex_took_its_time", now_ms() - start >= LIMIT_MS);

    struct pollfd p = {fds[0], 1, 0};
    struct timespec t = {0, LIMIT_MS * 1000000};
    start = now_ms();
    line("ppoll", sys6(SYS_ppoll, (u64)&p, 1, (u64)&t, 0, 8, 0));
    line("ppoll_took_its_time", now_ms() - start >= LIMIT_MS);

    u64 readable = 1UL << fds[0];
    struct timespec u = {0, LIMIT_MS * 1000000};
    start = now_ms();
    line("pselect", sys6(SYS_pselect6, (u64)fds[0] + 1, (u64)&readable, 0, 0, (u64)&u, 0));
    line("pselect_took_its_time", now_ms() - start >= LIMIT_MS);

    u64 events[4];
    start = now_ms();
    line("epoll", sys6(SYS_epoll_pwait, (u64)ep, (u64)events, 1, LIMIT_MS, 0, 8));
    line("epoll_took_its_time", now_ms() - start >= LIMIT_MS);

    stop = 1;
    spawn(wait_in_a_thread, stacks[1] + sizeof stacks[1]);
    while (!done) {
    }
    line("thread_futex_timed_out", thread_result == -ETIMEDOUT);
    line("thread_futex_took_its_time", thread_took >= LIMIT_MS);

    stop = 0;
    spawn(compute_and_call, stacks[2] + sizeof stacks[2]);
    line("beside_calls_timed_out", wait_never() == -ETIMEDOUT);
    stop = 1;
    spawn(note_that_it_ran, stacks[3] + sizeof stacks[3]);
    while (!ran) {
        sys6(SYS_gettid, 0, 0, 0, 0, 0, 0);
    }
    line("new_thread_ran_beside_calls", ran);
    quit(0);
}
