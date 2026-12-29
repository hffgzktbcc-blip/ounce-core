/* A thread that keeps taking a futex lock again must not shut another thread out of it for good. The holder keeps
 * the lock for longer than one scheduler turn and takes it again straight after waking the waiter, so every turn
 * the waiter gets finds the lock taken. With several CPUs the waiter usually gets in (qemu-aarch64 did in 94 of
 * 100 runs); the line is what the program prints then. */
#include "common.h"

#define SYS_futex 98
#define SYS_clone 220

#define WAIT 0
#define WAKE 1
#define PRIVATE 128

/* VM FS FILES SIGHAND THREAD SYSVSEM PARENT_SETTID CHILD_CLEARTID */
#define THREAD_FLAGS (0x100 | 0x200 | 0x400 | 0x800 | 0x10000 | 0x40000 | 0x100000 | 0x200000)

/* 0 free, 1 taken, 2 taken with a waiter */
static unsigned lock_word;
static volatile unsigned got_in, waiting;

static i64 futex(volatile unsigned *addr, u64 op, u64 val) {
    return sys6(SYS_futex, (u64)addr, op | PRIVATE, val, 0, 0, 0);
}

static void lock(void) {
    unsigned free = 0;
    if (__atomic_compare_exchange_n(&lock_word, &free, 1, 0, __ATOMIC_ACQUIRE, __ATOMIC_RELAXED)) {
        return;
    }
    while (__atomic_exchange_n(&lock_word, 2, __ATOMIC_ACQUIRE) != 0) {
        waiting = 1;
        futex(&lock_word, WAIT, 2);
    }
}

static void unlock(void) {
    if (__atomic_exchange_n(&lock_word, 0, __ATOMIC_RELEASE) == 2) {
        futex(&lock_word, WAKE, 1);
    }
}

/* two instructions a round: longer than the 20,000-instruction turn */
static void busy(u64 rounds) {
    __asm__ volatile("1: subs %0, %0, #1\n"
                     "b.ne 1b\n"
                     : "+r"(rounds)::"cc");
}

/* clone(flags, stack, ptid, tls, ctid); the child calls fn() on its stack and then exits */
static i64 spawn(void (*fn)(void), char *stack_top, volatile unsigned *tid) {
    register u64 x8 __asm__("x8") = SYS_clone;
    register u64 x0 __asm__("x0") = THREAD_FLAGS;
    register u64 x1 __asm__("x1") = (u64)stack_top;
    register u64 x2 __asm__("x2") = (u64)tid;
    register u64 x3 __asm__("x3") = 0;
    register u64 x4 __asm__("x4") = (u64)tid;
    register u64 x9 __asm__("x9") = (u64)fn;
    __asm__ volatile("svc #0\n"
                     "cbnz x0, 1f\n"
                     "blr x9\n"
                     "mov x8, #93\n"
                     "mov x0, #0\n"
                     "svc #0\n"
                     "1:\n"
                     : "+r"(x0)
                     : "r"(x8), "r"(x1), "r"(x2), "r"(x3), "r"(x4), "r"(x9)
                     : "memory", "x30");
    return (i64)x0;
}

static char stack[8192] __attribute__((aligned(16)));
static volatile unsigned tid;

static void waiter(void) {
    lock();
    got_in = 1;
    unlock();
}

void _start(void) {
    lock();
    spawn(waiter, stack + sizeof stack, &tid);
    /* until the waiter is asleep on the lock */
    while (!waiting) {
        busy(1000);
    }
    int holds = 0;
    while (!got_in && holds < 2000) {
        busy(15000);
        unlock();
        lock();
        holds++;
    }
    put(got_in ? "the waiter got the lock\n" : "the waiter was shut out\n");
    unlock();
    quit(got_in ? 0 : 1);
}
