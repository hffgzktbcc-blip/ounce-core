/* PI futexes (#1091): FUTEX_LOCK_PI, LOCK_PI2, TRYLOCK_PI and UNLOCK_PI, their error codes, the hand-over to the
 * longest waiter, and what an owner that exits leaves behind. Every line is what qemu-aarch64 8.2.2 prints, which
 * passes these calls to the Linux kernel. */
#include "common.h"

#define SYS_futex 98
#define SYS_set_robust_list 99
#define SYS_nanosleep 101
#define SYS_clock_gettime 113
#define SYS_gettid 178
#define SYS_clone 220

#define FUTEX_WAIT 0
#define FUTEX_WAKE 1
#define LOCK_PI 6
#define UNLOCK_PI 7
#define TRYLOCK_PI 8
#define LOCK_PI2 13
#define PRIVATE 128
#define CLOCK_REALTIME_FLAG 256
#define WAITERS 0x80000000u
#define OWNER_DIED 0x40000000u
#define TID_MASK 0x3fffffffu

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

static i64 gettid_(void) { return sys6(SYS_gettid, 0, 0, 0, 0, 0, 0); }
static i64 futex(volatile unsigned *addr, u64 op, unsigned val, const struct timespec *timeout) {
    return sys6(SYS_futex, (u64)addr, op, val, (u64)timeout, 0, 0);
}
static i64 pi(volatile unsigned *addr, u64 op) { return futex(addr, op, 0, 0); }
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

static char stacks[3][8192] __attribute__((aligned(16)));
static volatile unsigned tids[3];
static unsigned spawned[3];
static void thread(int i, void (*fn)(u64), u64 arg) {
    spawned[i] = (unsigned)spawn(THREAD_FLAGS, fn, arg, stacks[i] + sizeof stacks[i], &tids[i]);
}
static void join(int i) {
    unsigned t;
    while ((t = tids[i]) != 0) {
        futex(&tids[i], FUTEX_WAIT, t, 0);
    }
}
static void open_gate(volatile unsigned *gate) {
    *gate = 1;
    futex(gate, FUTEX_WAKE, 1, 0);
}
static void pass_gate(volatile unsigned *gate) {
    while (!*gate) {
        futex(gate, FUTEX_WAIT, 0, 0);
    }
}

static unsigned me;
/* a futex word, told by who owns it (tids differ between systems) */
static void word(const char *name, unsigned v) {
    unsigned tid = v & TID_MASK;
    put(name);
    put(tid == 0 ? "=nobody"
        : tid == me ? "=main"
        : tid == spawned[0] ? "=first"
        : tid == spawned[1] ? "=second"
                            : "=other");
    put(v & WAITERS ? "+waiters" : "");
    put(v & OWNER_DIED ? "+died\n" : "\n");
}

static volatile unsigned lock, other_lock, gate[2], got;
static i64 result[3];
static unsigned seen[2], order[2];

/* takes `lock`, notes the word and its place in the queue, and unlocks when told to */
static void queued(u64 i) {
    result[i] = pi(&lock, LOCK_PI);
    seen[i] = lock;
    order[got++] = (unsigned)i;
    pass_gate(&gate[i]);
    result[i] = pi(&lock, UNLOCK_PI);
}
/* one call from another thread */
static struct timespec deadline;
static void one_call(u64 op) { result[2] = futex(&lock, op, 0, &deadline); }
static i64 from_a_thread(u64 op) {
    thread(2, one_call, op);
    join(2);
    return result[2];
}
static void plain_waiter(u64 value) { result[0] = futex(&lock, FUTEX_WAIT, (unsigned)value, 0); }
/* holds `other_lock` and waits for `lock` */
static void crossed(u64 unused) {
    (void)unused;
    pi(&other_lock, LOCK_PI);
    result[0] = pi(&lock, LOCK_PI);
    pi(&lock, UNLOCK_PI);
    pi(&other_lock, UNLOCK_PI);
}
/* takes `lock` and exits with it, once told to; with `robust` set it lists the lock first */
static struct {
    u64 next;
    i64 offset;
    u64 pending;
} head;
static u64 entry;
static void dies_holding(u64 robust) {
    if (robust) {
        head.next = (u64)&entry | 1; /* bit 0: a PI futex */
        head.offset = (char *)&lock - (char *)&entry;
        entry = (u64)&head;
        sys6(SYS_set_robust_list, (u64)&head, sizeof head, 0, 0, 0, 0);
    }
    pi(&lock, LOCK_PI);
    pass_gate(&gate[0]);
}
static void heir(u64 unused) {
    (void)unused;
    result[1] = pi(&lock, LOCK_PI);
    seen[1] = lock;
    pi(&lock, UNLOCK_PI);
}

static volatile char bytes[16] __attribute__((aligned(8)));

void _start(void) {
    me = (unsigned)gettid_();

    line("lock", pi(&lock, LOCK_PI));
    word("  word", lock);
    line("lock_again", pi(&lock, LOCK_PI));
    line("trylock_own", pi(&lock, TRYLOCK_PI));
    line("unlock", pi(&lock, UNLOCK_PI));
    word("  word", lock);
    line("unlock_free", pi(&lock, UNLOCK_PI));
    lock = me + 1000;
    line("unlock_not_owner", pi(&lock, UNLOCK_PI));

    volatile unsigned *odd = (volatile unsigned *)(bytes + 2);
    *odd = 0;
    line("lock_misaligned", pi(odd, LOCK_PI));
    *odd = me;
    line("unlock_misaligned", pi(odd, UNLOCK_PI));
    line("lock_unmapped", pi((volatile unsigned *)8, LOCK_PI));
    line("unlock_unmapped", pi((volatile unsigned *)8, UNLOCK_PI));

    lock = 0x3ffffff0;
    line("lock_no_such_owner", pi(&lock, LOCK_PI));
    put((lock == (0x3ffffff0 | WAITERS)) ? "  waiters bit set\n" : "  word unchanged\n");
    lock = OWNER_DIED;
    line("lock_owner_died", pi(&lock, LOCK_PI));
    word("  word", lock);
    line("unlock", pi(&lock, UNLOCK_PI));
    word("  word", lock);
    lock = OWNER_DIED | WAITERS;
    line("trylock_owner_died_waiters", pi(&lock, TRYLOCK_PI));
    word("  word", lock);
    pi(&lock, UNLOCK_PI);

    deadline.sec = 0;
    deadline.nsec = 1000000000;
    line("lock_bad_timeout", futex(&lock, LOCK_PI, 0, &deadline));
    line("lock_unmapped_timeout", futex(&lock, LOCK_PI, 0, (const struct timespec *)8));
    line("lock_clock_flag", pi(&lock, LOCK_PI | CLOCK_REALTIME_FLAG));
    line("trylock_clock_flag", pi(&lock, TRYLOCK_PI | CLOCK_REALTIME_FLAG));
    line("unlock_clock_flag", pi(&lock, UNLOCK_PI | CLOCK_REALTIME_FLAG));
    line("lock2_private", pi(&lock, LOCK_PI2 | PRIVATE));
    line("unlock_private", pi(&lock, UNLOCK_PI | PRIVATE));
    line("lock2_clock_flag", pi(&lock, LOCK_PI2 | CLOCK_REALTIME_FLAG));
    pi(&lock, UNLOCK_PI);

    /* held by main: another thread cannot take it */
    pi(&lock, LOCK_PI);
    deadline.sec = 0;
    deadline.nsec = 0;
    line("trylock_held", from_a_thread(TRYLOCK_PI));
    word("  word", lock);
    sys6(SYS_clock_gettime, 0, (u64)&deadline, 0, 0, 0, 0);
    deadline.sec += 1;
    line("lock_timed_out", from_a_thread(LOCK_PI));
    line("unlock_after_both", pi(&lock, UNLOCK_PI));
    word("  word", lock);

    /* two waiters: the longest waiting gets the lock first */
    pi(&lock, LOCK_PI);
    thread(0, queued, 0);
    settle();
    thread(1, queued, 1);
    settle();
    word("contended", lock);
    line("wake_pi_futex", futex(&lock, FUTEX_WAKE, 1, 0));
    lock = (me + 1000) | WAITERS;
    deadline.sec = 0;
    deadline.nsec = 0;
    line("lock_wrong_owner_in_word", from_a_thread(TRYLOCK_PI));
    line("unlock_wrong_owner_in_word", pi(&lock, UNLOCK_PI));
    lock = me | WAITERS;
    line("unlock_to_waiters", pi(&lock, UNLOCK_PI));
    word("  word", lock);
    line("unlock_not_owner_now", pi(&lock, UNLOCK_PI));
    open_gate(&gate[0]);
    join(0);
    word("  after_first", lock);
    open_gate(&gate[1]);
    join(1);
    word("  after_second", lock);
    line("  order_first", order[0]);
    line("  first", result[0]);
    word("  first_saw", seen[0]);
    line("  second", result[1]);
    word("  second_saw", seen[1]);

    /* a FUTEX_WAIT waiter: the word is not a PI futex */
    lock = me;
    thread(0, plain_waiter, me);
    settle();
    deadline.sec = 0;
    line("lock_beside_plain_waiter", from_a_thread(TRYLOCK_PI));
    line("unlock_beside_plain_waiter", pi(&lock, UNLOCK_PI));
    line("wake_plain_waiter", futex(&lock, FUTEX_WAKE, 1, 0));
    join(0);
    lock = 0;

    /* main holds `lock`, the other holds `other_lock` and waits for `lock` */
    pi(&lock, LOCK_PI);
    thread(0, crossed, 0);
    settle();
    line("lock_deadlock", pi(&other_lock, LOCK_PI));
    pi(&lock, UNLOCK_PI);
    join(0);
    line("  other_thread", result[0]);
    word("  other_lock", other_lock);

    /* an owner exits while another waits, without and with a robust list */
    for (u64 robust = 0; robust < 2; robust++) {
        lock = 0;
        gate[0] = 0;
        thread(0, dies_holding, robust);
        settle();
        thread(1, heir, 0);
        settle();
        open_gate(&gate[0]);
        join(1);
        join(0);
        put(robust ? "robust_owner_exits\n" : "owner_exits\n");
        line("  waiter", result[1]);
        word("  waiter_saw", seen[1]);
    }

    /* an owner exits with nobody waiting: the word still names it */
    lock = 0;
    gate[0] = 1;
    thread(0, dies_holding, 0);
    join(0);
    settle();
    line("lock_dead_owner", pi(&lock, LOCK_PI));
    word("  word", lock);
    quit(0);
}
