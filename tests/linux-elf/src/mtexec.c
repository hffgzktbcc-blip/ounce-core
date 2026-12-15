/* execve from a multi-threaded process, as Linux defines it: the calling thread survives as the
 * process leader and every other thread is killed. Modes (argv[1]):
 *   main:     spawn a futex-blocked worker and a pipe-read-blocked worker, then execve "/mtexec"
 *             in mode "after" with the futex worker's tid.
 *   worker:   spawn a worker that execve's "/mtexec" itself, in mode "after" with its own tid;
 *             the main thread spins on sched_yield while the image is replaced under it.
 *   badexec:  spawn the futex-blocked worker, execve a missing path (must fail with ENOENT and
 *             leave the worker alive), then release and join the worker.
 *   after <tid>: the new image. Prints "tid==pid" if gettid is the pid again and "old tid gone"
 *             if kill(<tid>, 0) is ESRCH, then "after ok" and exits 0. "/mtexec" is the file the
 *             test harness placed under --root. */
#include "common.h"

#define SYS_read 63
#define SYS_pipe2 59
#define SYS_futex 98
#define SYS_sched_yield 124
#define SYS_kill 129
#define SYS_getpid 172
#define SYS_gettid 178
#define SYS_clone 220
#define SYS_execve 221
#define FUTEX_WAIT 0
#define FUTEX_WAIT_PRIVATE 128
#define FUTEX_WAKE_PRIVATE 129
#define THREAD_FLAGS (0x100 | 0x200 | 0x400 | 0x800 | 0x10000 | 0x40000 | 0x80000 | 0x100000 | 0x200000 | 0x1000000)
#define ESRCH 3
#define ENOENT 2

struct worker {
    volatile int ptid, ctid, ready;
    u64 id;
    i64 tid;
};
static struct worker w[2];
static char stacks[2][16384] __attribute__((aligned(16)));
static volatile int never;
static int pipefd[2];

static int eq(const char *a, const char *b) {
    while (*a && *a == *b) { a++; b++; }
    return *a == *b;
}
static void itoa(i64 v, char *buf) {
    char rev[24];
    int n = 0;
    u64 u = (u64)v;
    do { rev[n++] = (char)('0' + u % 10); u /= 10; } while (u);
    for (int i = 0; i < n; i++) buf[i] = rev[n - 1 - i];
    buf[n] = 0;
}
static i64 atoi(const char *s) {
    i64 v = 0;
    while (*s >= '0' && *s <= '9') { v = v * 10 + (*s - '0'); s++; }
    return v;
}
static i64 futex(volatile int *addr, u64 op, int val) { return sys6(SYS_futex, (u64)addr, op, (u64)val, 0, 0, 0); }
static void yield_now(void) { sys6(SYS_sched_yield, 0, 0, 0, 0, 0, 0); }
static void wait_ready(struct worker *me, int want) {
    for (int i = 0; i < 1000000; i++) {
        if (me->ready >= want) return;
        yield_now();
    }
    put("worker never ready\n");
    quit(46);
}

/* After ready = 2 and one main-thread yield, this thread is inside the futex wait. */
static void futex_worker(struct worker *me) {
    me->ready = 1;
    yield_now();
    me->ready = 2;
    yield_now();
    while (!never) futex(&never, FUTEX_WAIT_PRIVATE, 0);
}
/* After ready = 2 and one main-thread yield, this thread is blocked reading the empty pipe. */
static void pipe_worker(struct worker *me) {
    char c;
    me->ready = 1;
    yield_now();
    me->ready = 2;
    yield_now();
    sys3(SYS_read, pipefd[0], &c, 1);
}
static void exec_worker(struct worker *me) {
    char tidbuf[24];
    me->tid = sys6(SYS_gettid, 0, 0, 0, 0, 0, 0);
    itoa(me->tid, tidbuf);
    char *argv[] = {"mtexec", "after", tidbuf, 0};
    sys3(SYS_execve, "/mtexec", argv, 0);
    put("exec returned\n");
    quit(45);
}

/* clone(flags, stack, ptid, tls, ctid); the child calls entry(me) on its own stack, then exit(0) */
static i64 spawn(struct worker *me, void (*entry)(struct worker *)) {
    register u64 x8 __asm__("x8") = SYS_clone;
    register u64 x0 __asm__("x0") = THREAD_FLAGS;
    register u64 x1 __asm__("x1") = (u64)(stacks[me->id] + sizeof stacks[0]);
    register u64 x2 __asm__("x2") = (u64)&me->ptid;
    register u64 x3 __asm__("x3") = 0x1000 + me->id;
    register u64 x4 __asm__("x4") = (u64)&me->ctid;
    register u64 x9 __asm__("x9") = (u64)me;
    register u64 x10 __asm__("x10") = (u64)entry;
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

static void after_mode(char **argv) {
    i64 pid = sys6(SYS_getpid, 0, 0, 0, 0, 0, 0);
    i64 tid = sys6(SYS_gettid, 0, 0, 0, 0, 0, 0);
    i64 old = argv[2] ? atoi(argv[2]) : -1;
    if (tid == pid) put("tid==pid\n");
    else { put("tid!=pid\n"); quit(50); }
    if (sys6(SYS_kill, (u64)old, 0, 0, 0, 0, 0) == -ESRCH) put("old tid gone\n");
    else { put("old tid still there\n"); quit(51); }
    put("after ok\n");
    quit(0);
}

void __attribute__((naked)) _start(void) { __asm__ volatile("mov x0, sp\n bl cmain"); }

void cmain(u64 *sp) {
    u64 argc = sp[0];
    char **argv = (char **)(sp + 1);
    const char *mode = argc > 1 ? argv[1] : "main";
    if (eq(mode, "after")) after_mode(argv);
    w[0].id = 0;
    w[1].id = 1;
    if (eq(mode, "worker")) {
        spawn(&w[0], exec_worker);
        /* the worker replaces the image; this thread never runs again */
        for (int i = 0; i < 1000000; i++) yield_now();
        put("worker did not exec\n");
        quit(47);
    }
    if (sys6(SYS_pipe2, (u64)pipefd, 0, 0, 0, 0, 0) < 0) { put("pipe2 failed\n"); quit(48); }
    w[0].tid = spawn(&w[0], futex_worker);
    if (eq(mode, "badexec")) {
        wait_ready(&w[0], 2);
        yield_now();
        yield_now();
        char *bad_argv[] = {"mtexec", "after", 0};
        i64 r = sys3(SYS_execve, "/missing", bad_argv, 0);
        if (r != -ENOENT) { put("missing exec not ENOENT\n"); quit(52); }
        if (sys6(SYS_kill, (u64)w[0].tid, 0, 0, 0, 0, 0) != 0) { put("worker gone after failed exec\n"); quit(53); }
        never = 1;
        futex(&never, FUTEX_WAKE_PRIVATE, 1);
        int t;
        while ((t = w[0].ctid) != 0) futex(&w[0].ctid, FUTEX_WAIT, t);
        put("badexec ok\n");
        quit(0);
    }
    w[1].tid = spawn(&w[1], pipe_worker);
    wait_ready(&w[0], 2);
    wait_ready(&w[1], 2);
    /* one yield each lets both workers reach their blocking call */
    yield_now();
    yield_now();
    char tidbuf[24];
    itoa(w[0].tid, tidbuf);
    char *new_argv[] = {"mtexec", "after", tidbuf, 0};
    sys3(SYS_execve, "/mtexec", new_argv, 0);
    put("exec returned\n");
    quit(49);
}
