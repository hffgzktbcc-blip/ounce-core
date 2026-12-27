/* Private and shared futex keys (#1091): a wake, a requeue or FUTEX_WAKE_OP reaches only the waiters of its own
 * kind, the kernel's own wakes (CLONE_CHILD_CLEARTID and the robust list) are shared ones, and the address checks
 * that come with building a key. Every line is what real Linux prints; qemu-aarch64 8.2.2 agrees except for the
 * robust list, which it answers with ENOSYS. */
#include "common.h"

#define SYS_futex 98
#define SYS_set_robust_list 99
#define SYS_nanosleep 101
#define SYS_gettid 178
#define SYS_clone 220

#define WAIT 0
#define WAKE 1
#define REQUEUE 3
#define CMP_REQUEUE 4
#define WAKE_OP 5
#define LOCK_PI 6
#define UNLOCK_PI 7
#define WAIT_BITSET 9
#define WAKE_BITSET 10
#define PRIVATE 128
#define WAITERS 0x80000000u
#define OWNER_DIED 0x40000000u

/* VM FS FILES SIGHAND THREAD SYSVSEM PARENT_SETTID CHILD_CLEARTID */
#define THREAD_FLAGS (0x100 | 0x200 | 0x400 | 0x800 | 0x10000 | 0x40000 | 0x100000 | 0x200000)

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

static i64 futex(volatile unsigned *addr, u64 op, u64 val, u64 timeout, volatile unsigned *addr2, u64 val3) {
    return sys6(SYS_futex, (u64)addr, op, val, timeout, (u64)addr2, val3);
}
static i64 wake(volatile unsigned *addr, u64 flag) { return futex(addr, WAKE | flag, 10, 0, 0, 0); }

/* 30 ms in short sleeps, so the other threads reach their waits under any scheduler: each sleep is a turn */
static void settle(void) {
    struct timespec t = {0, 1000000L};
    for (int i = 0; i < 30; i++) {
        sys6(SYS_nanosleep, (u64)&t, 0, 0, 0, 0, 0);
    }
}

/* clone(flags, stack, ptid, tls, ctid); the child calls fn(arg) on its stack and then exits */
static i64 spawn(u64 flags, void (*fn)(u64), u64 arg, char *stack_top, volatile unsigned *tid) {
    register u64 x8 __asm__("x8") = SYS_clone;
    register u64 x0 __asm__("x0") = flags;
    register u64 x1 __asm__("x1") = (u64)stack_top;
    register u64 x2 __asm__("x2") = (u64)tid;
    register u64 x3 __asm__("x3") = 0;
    register u64 x4 __asm__("x4") = (u64)tid;
    register u64 x9 __asm__("x9") = arg;
    register u64 x10 __asm__("x10") = (u64)fn;
    __asm__ volatile("svc #0\n"
                     "cbnz x0, 1f\n"
                     "mov x0, x9\n"
                     "blr x10\n"
                     "mov x8, #93\n"
                     "mov x0, #0\n"
                     "svc #0\n"
                     "1:\n"
                     : "+r"(x0)
                     : "r"(x8), "r"(x1), "r"(x2), "r"(x3), "r"(x4), "r"(x9), "r"(x10)
                     : "memory", "x30");
    return (i64)x0;
}

static char stacks[2][8192] __attribute__((aligned(16)));
static volatile unsigned tids[2];
static void thread(int i, void (*fn)(u64), u64 arg) {
    spawn(THREAD_FLAGS, fn, arg, stacks[i] + sizeof stacks[i], &tids[i]);
}
static void join(int i) {
    unsigned t;
    while ((t = tids[i]) != 0) {
        futex(&tids[i], WAIT, t, 0, 0, 0);
    }
}

static volatile unsigned word, other;
static volatile char bytes[16] __attribute__((aligned(8)));
static volatile unsigned lock;
static struct timespec long_wait = {5, 0}, short_wait = {0, 500000000};

/* waits on `word`; `op` carries the flag. A FUTEX_WAIT_BITSET timeout is a time of day, so it has none */
static i64 result[2];
static void waiter(u64 op) {
    int i = (op >> 32) != 0;
    u64 timeout = (op & 127) == WAIT ? (u64)&long_wait : 0;
    result[i] = futex(&word, op & 0xffffffff, 0, timeout, 0, ~0u);
}
static void wait_in_thread(int i, u64 op) {
    thread(i, waiter, op | (u64)i << 32);
    settle();
}
static void joined(int i) {
    join(i);
    line("  waiter", result[i]);
}

static void pi_waiter(u64 flag) {
    result[0] = futex(&lock, LOCK_PI | flag, 0, 0, 0, 0);
    futex(&lock, UNLOCK_PI | flag, 0, 0, 0, 0);
}

static void sleeper(u64 unused) {
    (void)unused;
    settle();
}

static struct {
    u64 next;
    i64 offset;
    u64 pending;
} head;
static u64 entry;
static void dies_holding(u64 unused) {
    (void)unused;
    head.next = (u64)&entry;
    head.offset = (char *)&word - (char *)&entry;
    entry = (u64)&head;
    sys6(SYS_set_robust_list, (u64)&head, sizeof head, 0, 0, 0, 0);
    word = (unsigned)sys6(SYS_gettid, 0, 0, 0, 0, 0, 0) | WAITERS;
    /* long enough for the parent to see the word and start its wait */
    settle();
    settle();
}

void _start(void) {
    put("shared waiter\n");
    wait_in_thread(0, WAIT);
    line("  wake_private", wake(&word, PRIVATE));
    line("  wake_shared", wake(&word, 0));
    joined(0);

    put("private waiter\n");
    wait_in_thread(0, WAIT | PRIVATE);
    line("  wake_shared", wake(&word, 0));
    line("  wake_private", wake(&word, PRIVATE));
    joined(0);

    put("private bitset waiter\n");
    wait_in_thread(0, WAIT_BITSET | PRIVATE);
    line("  wake_shared", futex(&word, WAKE_BITSET, 10, 0, 0, ~0u));
    line("  wake_private", futex(&word, WAKE_BITSET | PRIVATE, 10, 0, 0, ~0u));
    joined(0);

    put("one of each\n");
    wait_in_thread(0, WAIT);
    wait_in_thread(1, WAIT | PRIVATE);
    line("  wake_private", wake(&word, PRIVATE));
    line("  wake_shared", wake(&word, 0));
    joined(0);
    joined(1);

    put("requeue\n");
    wait_in_thread(0, WAIT);
    wait_in_thread(1, WAIT | PRIVATE);
    line("  cmp_requeue_private", futex(&word, CMP_REQUEUE | PRIVATE, 0, 10, &other, 0));
    line("  wake_other_shared", wake(&other, 0));
    line("  requeue_private_again", futex(&word, REQUEUE | PRIVATE, 0, 10, &other, 0));
    line("  wake_word_shared", wake(&word, 0));
    line("  wake_other_private", wake(&other, PRIVATE));
    joined(0);
    joined(1);

    put("wake_op\n");
    wait_in_thread(0, WAIT | PRIVATE);
    wait_in_thread(1, WAIT);
    /* other = 0; if it was 0, wake it too */
    line("  wake_op_private", futex(&word, WAKE_OP | PRIVATE, 10, 10, &other, 0));
    line("  wake_shared", wake(&word, 0));
    joined(0);
    joined(1);

    /* a thread's exit clears its tid word and wakes it as a shared futex. A private wait is not woken, so it runs
     * out; a shared one is woken, and its long limit only stops a missing wake from hanging the program. A slow host
     * may not have run the thread to its exit when the private wait runs out, so join it before looking */
    for (u64 flag = PRIVATE;; flag = 0) {
        thread(0, sleeper, 0);
        unsigned tid = tids[0];
        put(flag ? "exit, private wait on the tid\n" : "exit, shared wait on the tid\n");
        line("  wait", futex(&tids[0], WAIT | flag, tid, (u64)(flag ? &short_wait : &long_wait), 0, 0));
        if (flag) {
            join(0);
        }
        line("  cleared", tids[0] == 0);
        if (!flag) {
            break;
        }
    }

    /* and the robust list walk wakes a shared futex too */
    for (u64 flag = PRIVATE;; flag = 0) {
        word = 0;
        thread(0, dies_holding, 0);
        while (word == 0) {
            struct timespec t = {0, 1000000L};
            sys6(SYS_nanosleep, (u64)&t, 0, 0, 0, 0, 0);
        }
        unsigned seen = word;
        put(flag ? "owner exits, private wait\n" : "owner exits, shared wait\n");
        line("  wait", futex(&word, WAIT | flag, seen, (u64)(flag ? &short_wait : &long_wait), 0, 0));
        if (flag) {
            join(0);
        }
        line("  owner_died", (word & OWNER_DIED) != 0);
        join(0);
        if (!flag) {
            break;
        }
    }

    /* a PI futex has the same two keys, so only a plain wake of its own kind finds its waiter */
    for (u64 flag = PRIVATE;; flag = 0) {
        put(flag ? "private pi waiter\n" : "shared pi waiter\n");
        futex(&lock, LOCK_PI | flag, 0, 0, 0, 0);
        thread(0, pi_waiter, flag);
        settle();
        line("  wake_private", wake(&lock, PRIVATE));
        line("  wake_shared", wake(&lock, 0));
        line("  unlock", futex(&lock, UNLOCK_PI | flag, 0, 0, 0, 0));
        joined(0);
        if (!flag) {
            break;
        }
    }

    put("addresses\n");
    volatile unsigned *unmapped = (volatile unsigned *)8;
    volatile unsigned *odd = (volatile unsigned *)(bytes + 2);
    word = 0;
    line("  wake_unmapped_shared", wake(unmapped, 0));
    line("  wake_unmapped_private", wake(unmapped, PRIVATE));
    line("  wake_misaligned_shared", wake(odd, 0));
    line("  wake_misaligned_private", wake(odd, PRIVATE));
    line("  wait_misaligned", futex(odd, WAIT | PRIVATE, 0, (u64)&short_wait, 0, 0));
    line("  requeue_to_unmapped_shared", futex(&word, REQUEUE, 1, 1, unmapped, 0));
    line("  requeue_to_unmapped_private", futex(&word, REQUEUE | PRIVATE, 1, 1, unmapped, 0));
    line("  requeue_to_misaligned", futex(&word, REQUEUE | PRIVATE, 1, 1, odd, 0));
    line("  wake_op_from_unmapped_shared", futex(unmapped, WAKE_OP, 1, 1, &other, 0));
    line("  wake_op_from_unmapped_private", futex(unmapped, WAKE_OP | PRIVATE, 1, 1, &other, 0));
    quit(0);
}
