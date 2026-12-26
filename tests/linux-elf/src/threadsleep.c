/* A thread that sleeps does not stop the other threads of its process: they run meanwhile, a time limit of theirs
 * runs out during the sleep, and sleeps of several threads run side by side. Every line is what Linux and
 * qemu-aarch64 8.2.2 print. */
#include "common.h"

#define SYS_futex 98
#define SYS_nanosleep 101
#define SYS_clock_gettime 113
#define SYS_sched_yield 124
#define SYS_clone 220
#define FUTEX_WAIT_PRIVATE 128
/* VM FS FILES SIGHAND THREAD SYSVSEM */
#define THREAD_FLAGS (0x100 | 0x200 | 0x400 | 0x800 | 0x10000 | 0x40000)

struct timespec {
    i64 sec, nsec;
};

static char stacks[4][16384] __attribute__((aligned(16)));
static volatile int started, slept, never, done;
static volatile i64 waited;

static void line(const char *name, i64 v) {
    put(name);
    put("=");
    putdec((u64)v);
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
static void yield(void) { sys6(SYS_sched_yield, 0, 0, 0, 0, 0, 0); }
static void sleep_and_say_so(void) {
    started = 1;
    nap(100);
    slept = 1;
}
static void wait_a_short_time(void) {
    struct timespec t = {0, 20 * 1000000};
    i64 start = now_ms();
    started = 1;
    sys6(SYS_futex, (u64)&never, FUTEX_WAIT_PRIVATE, 0, (u64)&t, 0, 0);
    waited = now_ms() - start;
    done = 1;
}
static void sleep_once(void) {
    nap(200);
    __atomic_add_fetch(&done, 1, __ATOMIC_SEQ_CST);
}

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
    /* this thread runs while another sleeps */
    spawn(sleep_and_say_so, stacks[0] + sizeof stacks[0]);
    while (!started) {
        yield();
    }
    u64 turns = 0;
    while (!slept) {
        turns++;
        yield();
    }
    line("ran_during_a_sleep", turns > 100);

    /* a time limit of another thread runs out during a long sleep of this one */
    started = 0;
    spawn(wait_a_short_time, stacks[1] + sizeof stacks[1]);
    while (!started) {
        yield();
    }
    nap(300);
    while (!done) {
        yield();
    }
    line("limit_ran_out_during_a_sleep", waited >= 20 && waited < 200);

    /* three threads sleeping 200 ms each are done well before 600 ms */
    done = 0;
    i64 start = now_ms();
    spawn(sleep_once, stacks[2] + sizeof stacks[2]);
    spawn(sleep_once, stacks[3] + sizeof stacks[3]);
    nap(200);
    while (done < 2) {
        yield();
    }
    i64 took = now_ms() - start;
    line("sleeps_lasted_their_time", took >= 200);
    line("sleeps_ran_side_by_side", took < 500);
    quit(0);
}
