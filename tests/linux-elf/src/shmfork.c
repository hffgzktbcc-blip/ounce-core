/* MAP_SHARED memory across fork: what one process stores in a shared page the others see (anonymous and file
 * pages, also a file mapped again or closed), a shared futex on it wakes their waiters, and private memory and
 * private futexes stay apart. Every line is what real Linux prints; qemu-aarch64 8.2.2 agrees except for the robust
 * list, which it answers with ENOSYS. */
#include "common.h"

#define SYS_ftruncate 46
#define SYS_pread64 67
#define SYS_pwrite64 68
#define SYS_close 57
#define SYS_futex 98
#define SYS_set_robust_list 99
#define SYS_nanosleep 101
#define SYS_kill 129
#define SYS_getpid 172
#define SYS_gettid 178
#define SYS_clone 220
#define SYS_mprotect 226
#define SYS_wait4 260
#define SYS_memfd_create 279

#define WAIT 0
#define WAKE 1
#define PRIVATE 128
#define WAITERS 0x80000000u
#define OWNER_DIED 0x40000000u

#define NONE 0
#define RW 3
#define RWX 7
#define SHARED 1
#define ANON 0x20

struct timespec {
    i64 sec, nsec;
};
static struct timespec long_wait = {5, 0}, short_wait = {0, 200000000};

static void line(const char *name, i64 v) {
    put(name);
    put("=");
    if (v < 0) {
        put("-");
    }
    putdec(v < 0 ? (u64)-v : (u64)v);
    put("\n");
}

static void *map(u64 len, u64 prot, u64 flags, i64 fd) {
    return (void *)sys6(SYS_mmap, 0, len, prot, flags, (u64)fd, 0);
}
static i64 fork(void) { return sys6(SYS_clone, 17 /* SIGCHLD */, 0, 0, 0, 0, 0); }
static int reap(i64 pid) {
    int status = 0;
    sys6(SYS_wait4, (u64)pid, (u64)&status, 0, 0, 0, 0);
    return status;
}
static i64 futex(volatile unsigned *addr, u64 op, u64 val, struct timespec *timeout) {
    return sys6(SYS_futex, (u64)addr, op, val, (u64)timeout, 0, 0);
}
static i64 wake(volatile unsigned *addr, u64 count) { return futex(addr, WAKE, count, 0); }
static unsigned load(volatile unsigned *p) { return __atomic_load_n(p, __ATOMIC_ACQUIRE); }
static void store(volatile unsigned *p, unsigned v) { __atomic_store_n(p, v, __ATOMIC_RELEASE); }
/* sleeps until another process has stored a value other than 0 */
static void await(volatile unsigned *p) {
    while (load(p) == 0) {
        if (futex(p, WAIT, 0, &long_wait) == -110) {
            return;
        }
    }
}
static void post(volatile unsigned *p) {
    store(p, 1);
    wake(p, 10);
}

/* 30 ms in short sleeps, so the other processes reach their waits under any scheduler: each sleep is a turn */
static void settle(void) {
    struct timespec t = {0, 1000000L};
    for (int i = 0; i < 30; i++) {
        sys6(SYS_nanosleep, (u64)&t, 0, 0, 0, 0, 0);
    }
}

struct shared {
    volatile unsigned go, back, word, ready, flag, ack, counter, mutex, locked_adds, value, grand, lock;
};

static void memory(struct shared *s) {
    volatile unsigned *private = map(4096, RW, 2 | ANON, -1);
    s->value = 1;
    private[0] = 1;
    i64 pid = fork();
    if (pid == 0) {
        s->value = s->value + 1;
        private[0] = 2;
        quit(0);
    }
    line("child_status", reap(pid));
    line("shared", s->value);
    line("private", private[0]);
}

static void futexes(struct shared *s) {
    i64 pid = fork();
    if (pid == 0) {
        await(&s->go);
        post(&s->back);
        quit(0);
    }
    settle();
    line("wake_private", futex(&s->go, WAKE | PRIVATE, 10, 0));
    store(&s->go, 1);
    line("wake_shared", wake(&s->go, 10));
    await(&s->back);
    line("back", s->back);
    reap(pid);

    i64 a = fork();
    if (a == 0) {
        quit(futex(&s->word, WAIT, 0, &long_wait) != 0);
    }
    i64 b = fork();
    if (b == 0) {
        quit(futex(&s->word, WAIT, 0, &long_wait) != 0);
    }
    settle();
    line("wake_one", wake(&s->word, 1));
    line("wake_rest", wake(&s->word, 10));
    line("waiter_status", reap(a) | reap(b));

    /* a private mapping is each process's own after the fork, so its futex is too */
    volatile unsigned *private = map(4096, RW, 2 | ANON, -1);
    private[0] = 0;
    pid = fork();
    if (pid == 0) {
        quit(futex(private, WAIT, 0, &short_wait) == -110);
    }
    settle();
    line("wake_private_mapping", wake(private, 10));
    line("child_timed_out", reap(pid) >> 8);
}

/* neither side makes a system call while it waits */
static void spin(struct shared *s) {
    i64 pid = fork();
    if (pid == 0) {
        while (load(&s->flag) != 1) {
        }
        store(&s->ack, 1);
        while (load(&s->flag) != 2) {
        }
        quit(0);
    }
    store(&s->flag, 1);
    while (load(&s->ack) != 1) {
    }
    store(&s->flag, 2);
    line("spin_status", reap(pid));
}

static void lock(volatile unsigned *m) {
    unsigned c = 0;
    if (__atomic_compare_exchange_n(m, &c, 1, 0, __ATOMIC_ACQUIRE, __ATOMIC_RELAXED)) {
        return;
    }
    while (__atomic_exchange_n(m, 2, __ATOMIC_ACQUIRE) != 0) {
        futex(m, WAIT, 2, &long_wait);
    }
}
static void unlock(volatile unsigned *m) {
    if (__atomic_exchange_n(m, 0, __ATOMIC_RELEASE) == 2) {
        wake(m, 1);
    }
}

static void count(struct shared *s) {
    for (int i = 0; i < 300000; i++) {
        __atomic_fetch_add(&s->counter, 1, __ATOMIC_SEQ_CST);
    }
    for (int i = 0; i < 100000; i++) {
        lock(&s->mutex);
        s->locked_adds = s->locked_adds + 1;
        unlock(&s->mutex);
    }
}
static void atomics(struct shared *s) {
    i64 pid = fork();
    if (pid == 0) {
        count(s);
        quit(0);
    }
    count(s);
    reap(pid);
    line("counter", s->counter);
    line("locked_adds", s->locked_adds);
}

static void files(void) {
    i64 fd = sys3(SYS_memfd_create, "shm", 0, 0);
    sys3(SYS_ftruncate, fd, 8192, 0);
    volatile char *f = map(8192, RW, SHARED, fd);
    volatile unsigned *word = (volatile unsigned *)(f + 64);
    f[0] = 1;
    i64 pid = fork();
    if (pid == 0) {
        f[1] = f[0] + 1;
        char three = 3;
        sys6(SYS_pwrite64, (u64)fd, (u64)&three, 1, 2, 0, 0);
        int seen = f[2] == 3;
        /* the same file page, mapped again */
        sys3(SYS_munmap, f, 8192, 0);
        volatile char *g = map(8192, RW, SHARED, fd);
        g[3] = 4;
        i64 woken = futex((volatile unsigned *)(g + 64), WAIT, 0, &long_wait);
        quit(seen && g[1] == 2 && woken == 0 && g[5000] == 0 ? 0 : 1);
    }
    settle();
    line("file_wake", wake(word, 10));
    line("file_child_status", reap(pid));
    char bytes[4] = {0};
    sys6(SYS_pread64, (u64)fd, (u64)bytes, 4, 0, 0, 0);
    line("file_mapping", f[1] * 100 + f[2] * 10 + f[3]);
    line("file_contents", bytes[1] * 100 + bytes[2] * 10 + bytes[3]);
    sys3(SYS_munmap, f, 8192, 0);

    /* a mapping outlives its descriptor */
    volatile unsigned *c = map(4096, RW, SHARED, fd);
    sys3(SYS_close, fd, 0, 0);
    pid = fork();
    if (pid == 0) {
        c[8] = 7;
        quit(0);
    }
    reap(pid);
    line("closed_file", c[8]);
}

static void lifetimes(struct shared *s) {
    i64 pid = fork();
    if (pid == 0) {
        i64 inner = fork();
        if (inner == 0) {
            s->grand = 5;
            quit(0);
        }
        reap(inner);
        s->grand = s->grand + 1;
        quit(0);
    }
    reap(pid);
    line("grandchild", s->grand);

    pid = fork();
    if (pid == 0) {
        s->value = 40;
        sys3(SYS_munmap, s, 4096, 0);
        quit(0);
    }
    reap(pid);
    line("after_munmap", s->value);

    pid = fork();
    if (pid == 0) {
        s->value = 41;
        sys3(SYS_kill, sys3(SYS_getpid, 0, 0, 0), 9, 0);
        quit(1);
    }
    line("killed_status", reap(pid));
    line("after_kill", s->value);

    volatile unsigned *none = map(4096, NONE, SHARED | ANON, -1);
    pid = fork();
    if (pid == 0) {
        sys3(SYS_mprotect, none, 4096, RW);
        none[3] = 9;
        quit(0);
    }
    reap(pid);
    sys3(SYS_mprotect, none, 4096, RW);
    line("after_mprotect", none[3]);
}

/* `mov w0, #n; ret`, with what a processor needs to run new instructions */
static void emit(volatile unsigned *code, unsigned n) {
    code[0] = 0x52800000u | n << 5;
    code[1] = 0xd65f03c0u;
    __asm__ volatile("dc cvau, %0\n dsb ish\n ic ivau, %0\n dsb ish\n isb" : : "r"(code) : "memory");
}
static void code(struct shared *s) {
    volatile unsigned *page = map(4096, RWX, SHARED | ANON, -1);
    int (*f)(void) = (int (*)(void))(u64)page;
    emit(page, 1);
    u64 sum = 0;
    for (int i = 0; i < 1000; i++) {
        sum += (u64)f();
    }
    line("code_before", (i64)sum);
    s->flag = 0;
    i64 pid = fork();
    if (pid == 0) {
        settle();
        emit(page, 2);
        store(&s->flag, 1);
        quit(0);
    }
    /* runs the old code until the child has replaced it */
    while (load(&s->flag) == 0) {
        sum += (u64)f();
    }
    __asm__ volatile("isb");
    line("code_after", f());
    reap(pid);
}

struct robust_list_head {
    void *next;
    long futex_offset;
    void *pending;
};
static struct robust_list_head head;
static void *entry;

/* the child exits, or is killed, while it holds a robust lock in shared memory that the parent waits for */
static void robust(struct shared *s, int killed) {
    s->lock = 0;
    s->ready = 0;
    s->go = 0;
    i64 pid = fork();
    if (pid == 0) {
        entry = &head;
        head.next = &entry;
        head.futex_offset = (char *)&s->lock - (char *)&entry;
        sys3(SYS_set_robust_list, &head, sizeof head, 0);
        store(&s->lock, (unsigned)sys3(SYS_gettid, 0, 0, 0) | WAITERS);
        post(&s->ready);
        await(&s->go);
        quit(0);
    }
    await(&s->ready);
    unsigned held = load(&s->lock);
    if (killed) {
        sys3(SYS_kill, pid, 9, 0);
    } else {
        post(&s->go);
    }
    while (load(&s->lock) == held && futex(&s->lock, WAIT, held, &short_wait) != -110) {
    }
    line(killed ? "robust_after_kill" : "robust_after_exit", load(&s->lock) == (WAITERS | OWNER_DIED));
    reap(pid);
}

void _start(void) {
    struct shared *s = map(4096, RW, SHARED | ANON, -1);
    memory(s);
    futexes(s);
    spin(s);
    atomics(s);
    files();
    lifetimes(s);
    code(s);
    robust(s, 0);
    robust(s, 1);
    quit(0);
}
