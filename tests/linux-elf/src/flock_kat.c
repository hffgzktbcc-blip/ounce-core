/* flock: shared and exclusive locks between open file descriptions, dup and close, a refused upgrade, bad
 * arguments, pipes and sockets, and a second thread that waits for the lock. Prints each result (a negative
 * number is -errno). `flock_kat.expected` is what this same ELF printed on real Linux 7.0 on arm64. */
#include "common.h"

#define SYS_dup 23
#define SYS_flock 32
#define SYS_unlinkat 35
#define SYS_openat 56
#define SYS_close 57
#define SYS_pipe2 59
#define SYS_futex 98
#define SYS_nanosleep 101
#define SYS_socketpair 199
#define SYS_clone 220
#define FUTEX_WAIT 0
#define SH 1
#define EX 2
#define NB 4
#define UN 8
#define O_RDWR 2
#define O_CREAT 0100
#define O_DIRECTORY 040000
#define O_PATH 010000000
/* VM FS FILES SIGHAND THREAD SYSVSEM SETTLS PARENT_SETTID CHILD_CLEARTID CHILD_SETTID */
#define THREAD_FLAGS (0x100 | 0x200 | 0x400 | 0x800 | 0x10000 | 0x40000 | 0x80000 | 0x100000 | 0x200000 | 0x1000000)

struct worker {
    volatile int ptid, ctid;
    int fd;
    u64 id;
};
static struct worker w[2];
static char stacks[2][16384] __attribute__((aligned(16)));
static volatile int released;

static void say(const char *what, i64 r) {
    put(what);
    put(": ");
    if (r < 0) { put("-"); r = -r; }
    putdec((u64)r);
    put("\n");
}
static i64 fl(i64 fd, u64 op) { return sys3(SYS_flock, fd, op, 0); }
#define T(fd, op) say(#fd " " #op, fl(fd, op))
static i64 openf(const char *path, u64 flags) { return sys6(SYS_openat, (u64)-100, (u64)path, flags, 0600, 0, 0); }
static void shut(i64 fd) { sys3(SYS_close, fd, 0, 0); }

static void worker_main(struct worker *me) {
    i64 r = fl(me->fd, EX);
    say("waiter got the lock", r);
    say("waiter saw the release first", released);
}

/* clone(flags, stack, ptid, tls, ctid); the child calls worker_main(me) on its own stack, then exit(0) */
static i64 spawn(struct worker *me) {
    register u64 x8 __asm__("x8") = SYS_clone;
    register u64 x0 __asm__("x0") = THREAD_FLAGS;
    register u64 x1 __asm__("x1") = (u64)(stacks[me->id] + sizeof stacks[0]);
    register u64 x2 __asm__("x2") = (u64)&me->ptid;
    register u64 x3 __asm__("x3") = 0x1000 + me->id;
    register u64 x4 __asm__("x4") = (u64)&me->ctid;
    register u64 x9 __asm__("x9") = (u64)me;
    register u64 x10 __asm__("x10") = (u64)worker_main;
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

static const char *F = "/tmp/flock_kat", *G = "/tmp/flock_kat_other";

static void block_case(int id, int use_close) {
    i64 a = openf(F, O_RDWR), b = openf(F, O_RDWR);
    u64 nap[2] = {0, 50000000};
    released = 0;
    say("holder locks", fl(a, EX));
    w[id].id = id;
    w[id].fd = (int)b;
    spawn(&w[id]);
    sys3(SYS_nanosleep, nap, 0, 0);
    put(use_close ? "closing\n" : "unlocking\n");
    released = 1;
    if (use_close) shut(a); else fl(a, UN);
    int t;
    while ((t = w[id].ctid) != 0) sys6(SYS_futex, (u64)&w[id].ctid, FUTEX_WAIT, (u64)t, 0, 0, 0);
    if (!use_close) shut(a);
    shut(b);
}

void __attribute__((naked)) _start(void) { __asm__ volatile("bl cmain"); }

void cmain(void) {
    i64 a = openf(F, O_RDWR | O_CREAT), b = openf(F, 0), o = openf(G, O_RDWR | O_CREAT);
    T(a, SH); T(b, SH | NB); T(a, SH);
    T(o, EX | NB);
    T(a, EX | NB); /* refused: b shares */
    T(b, EX | NB); /* granted: the refused upgrade dropped a's lock */
    T(a, SH | NB);
    T(b, SH); T(a, SH | NB);
    T(b, UN); T(b, UN); T(a, EX);
    i64 d = sys3(SYS_dup, a, 0, 0);
    T(d, EX | NB); T(b, SH | NB);
    shut(a); T(b, SH | NB);
    shut(d); T(b, EX | NB); T(b, UN);
    T(b, 0); T(b, SH | EX); T(b, NB); T(b, 16); T(b, 32); T(b, 32 | EX); T(b, UN | NB);
    T(b, 0x100000000UL | UN);
    T(-1, SH); T(99, SH); T(99, 0); T(99, 32);
    i64 path = openf(F, O_PATH); T(path, SH); shut(path);
    i64 dir = openf("/tmp", O_DIRECTORY); T(dir, EX | NB); T(dir, UN); shut(dir);
    int p[2], s[2];
    sys3(SYS_pipe2, p, 0, 0);
    T(p[0], EX | NB); T(p[1], EX | NB); T(p[1], SH | NB);
    sys6(SYS_socketpair, 1, 1, 0, (u64)s, 0, 0);
    T(s[0], EX | NB); T(s[1], EX | NB);
    i64 u = openf(F, O_RDWR), v = openf(F, O_RDWR);
    sys3(SYS_unlinkat, -100, F, 0);
    T(u, EX); T(v, EX | NB); shut(u); T(v, EX | NB); shut(v);
    shut(openf(F, O_RDWR | O_CREAT));
    shut(b);
    shut(o);
    block_case(0, 0);
    block_case(1, 1);
    sys3(SYS_unlinkat, -100, F, 0);
    sys3(SYS_unlinkat, -100, G, 0);
    quit(0);
}
