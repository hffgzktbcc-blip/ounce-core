/* A blocking read of a timerfd holds up only the thread that makes it: another thread's work goes on at its own speed
 * while the reader waits for each tick, as a Haskell program's runtime does with a 10 ms timer. Every line is what
 * Linux and qemu-aarch64 8.2.2 print. */
#include "common.h"

#define SYS_read 63
#define SYS_timerfd_create 85
#define SYS_timerfd_settime 86
#define SYS_futex 98
#define SYS_sched_yield 124
#define SYS_clone 220

#define THREAD_FLAGS (0x100 | 0x200 | 0x400 | 0x800 | 0x10000 | 0x40000 | 0x80000 | 0x100000 | 0x200000 | 0x1000000)

struct timespec {
    i64 sec, nsec;
};
struct itimerspec {
    struct timespec interval, value;
};

static void line(const char *name, i64 v) {
    put(name);
    put("=");
    putdec((u64)v);
    put("\n");
}

static char stack[16384] __attribute__((aligned(16)));
static volatile int ctid;
static int timer;
static volatile u64 ticks;
static volatile int work_done;
static volatile int stop;

static void reader(void) {
    while (!stop) {
        u64 n = 0;
        if (sys3(SYS_read, timer, &n, 8) != 8) {
            quit(2);
        }
        ticks += n;
        /* five seconds of ticks and the work still not done: it is running at the timer's speed */
        if (!work_done && ticks > 500) {
            line("work_held_to_the_timer", 1);
            quit(1);
        }
    }
}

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

void _start(void) {
    struct itimerspec every = {{0, 10000000}, {0, 10000000}};
    timer = (int)sys3(SYS_timerfd_create, 1, 0, 0);
    sys6(SYS_timerfd_settime, (u64)timer, 0, (u64)&every, 0, 0, 0);
    spawn(reader);

    /* some twenty million instructions */
    volatile u64 sum = 0;
    for (u64 i = 0; i < 3000000; i++) {
        sum = sum * 31 + i;
    }
    work_done = 1;
    line("work_held_to_the_timer", 0);

    while (ticks == 0) {
        sys3(SYS_sched_yield, 0, 0, 0);
    }
    line("ticked", 1);
    stop = 1;
    join();
    line("reader_left", 1);
    quit(0);
}
