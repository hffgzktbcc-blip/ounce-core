/* pselect6 (what select() is on AArch64): readiness of pipes, files, sockets, eventfd and timerfd, timeouts, bad
 * arguments, and a second thread that wakes the waiter. Prints each result (a negative number is -errno).
 * `select_kat.expected` is what this same ELF printed on real Linux 7.0 on arm64. */
#include "common.h"

#define SYS_eventfd2 19
#define SYS_openat 56
#define SYS_close 57
#define SYS_pipe2 59
#define SYS_unlinkat 35
#define SYS_read 63
#define SYS_pselect6 72
#define SYS_timerfd_create 85
#define SYS_timerfd_settime 86
#define SYS_futex 98
#define SYS_nanosleep 101
#define SYS_socketpair 199
#define SYS_clone 220
#define FUTEX_WAIT 0
#define O_WRONLY 1
#define O_RDWR 2
#define O_CREAT 0100
#define O_DIRECTORY 040000
#define O_PATH 010000000
/* VM FS FILES SIGHAND THREAD SYSVSEM SETTLS PARENT_SETTID CHILD_CLEARTID CHILD_SETTID */
#define THREAD_FLAGS (0x100 | 0x200 | 0x400 | 0x800 | 0x10000 | 0x40000 | 0x80000 | 0x100000 | 0x200000 | 0x1000000)
#define WORDS 16
#define NONE ((u64 *)0)

static u64 rs[WORDS], ws[WORDS], xs[WORDS];
static u64 ts[2];

static void clear(void) {
    for (int i = 0; i < WORDS; i++) rs[i] = ws[i] = xs[i] = 0;
}
static void add(u64 *set, i64 fd) { set[fd / 64] |= 1UL << (fd % 64); }
static void sayn(i64 r) {
    if (r < 0) { put("-"); r = -r; }
    putdec((u64)r);
}
static void show(const char *name, const u64 *set) {
    put(" "); put(name); put("=[");
    for (u64 i = 0; i < WORDS * 64; i++)
        if (set[i / 64] >> (i % 64) & 1) { put(" #"); putdec(i); }
    put(" ]");
}
static i64 psel(i64 n, u64 *r, u64 *w, u64 *x, u64 *t, const void *sig) {
    return sys6(SYS_pselect6, (u64)n, (u64)r, (u64)w, (u64)x, (u64)t, (u64)sig);
}
/* select on all three sets with a {sec, nsec} timeout (sec < 0: no timeout) and print what came back */
static void run(const char *what, i64 n, i64 sec, i64 nsec) {
    ts[0] = (u64)sec;
    ts[1] = (u64)nsec;
    i64 r = psel(n, rs, ws, xs, sec < 0 ? NONE : ts, 0);
    put(what); put(": "); sayn(r);
    show("r", rs); show("w", ws); show("x", xs);
    if (sec >= 0) put(ts[0] == 0 && ts[1] == 0 ? " left=none" : " left=some");
    put("\n");
}
static void say(const char *what, i64 r) {
    put(what); put(": "); sayn(r); put("\n");
}
static i64 openf(const char *path, u64 flags) { return sys6(SYS_openat, (u64)-100, (u64)path, flags, 0600, 0, 0); }
static void shut(i64 fd) { sys3(SYS_close, fd, 0, 0); }
static void pipe_(i64 *p) {
    int f[2];
    sys3(SYS_pipe2, f, 0, 0);
    p[0] = f[0];
    p[1] = f[1];
}
/* every fd in all three sets, no waiting */
static void all(const char *what, i64 fd) {
    clear(); add(rs, fd); add(ws, fd); add(xs, fd);
    run(what, fd + 1, 0, 0);
}

static volatile int ptid, ctid;
static i64 wake_fd;
static char stack[16384] __attribute__((aligned(16)));

static void worker_main(void) {
    u64 nap[2] = {0, 20000000};
    sys3(SYS_nanosleep, nap, 0, 0);
    puts_fd(1, "worker writes\n");
    sys3(SYS_write, wake_fd, "k", 1);
}

/* clone(flags, stack, ptid, tls, ctid); the child calls worker_main on its own stack, then exit(0) */
static void spawn(void) {
    register u64 x0 __asm__("x0") = THREAD_FLAGS;
    register u64 x1 __asm__("x1") = (u64)(stack + sizeof stack);
    register u64 x2 __asm__("x2") = (u64)&ptid;
    register u64 x3 __asm__("x3") = 0;
    register u64 x4 __asm__("x4") = (u64)&ctid;
    register u64 x8 __asm__("x8") = SYS_clone;
    register void (*fn)(void) __asm__("x9") = worker_main;
    __asm__ volatile("svc #0\n"
                     "cbnz x0, 1f\n"
                     "blr x9\n"
                     "mov x0, #0\n"
                     "mov x8, #93\n"
                     "svc #0\n"
                     "1:"
                     : "+r"(x0)
                     : "r"(x1), "r"(x2), "r"(x3), "r"(x4), "r"(x8), "r"(fn)
                     : "memory", "x30");
}
static void join(void) {
    int t;
    while ((t = ctid) != 0) sys6(SYS_futex, (u64)&ctid, FUTEX_WAIT, (u64)t, 0, 0, 0);
}

void __attribute__((naked)) _start(void) { __asm__ volatile("bl cmain"); }

void cmain(void) {
    i64 p[2], q[2], s[2];
    char c[8];
    pipe_(p);
    clear(); add(rs, p[0]); run("empty pipe read, poll", p[1] + 1, 0, 0);
    clear(); add(rs, p[0]); run("empty pipe read, 20ms", p[1] + 1, 0, 20000000);
    all("empty pipe, read end", p[0]);
    all("empty pipe, write end", p[1]);
    sys3(SYS_write, p[1], "a", 1);
    clear(); add(rs, p[0]); add(ws, p[1]); run("pipe with data, 5s", p[1] + 1, 5, 0);
    clear(); add(rs, p[0]); add(ws, p[1]); run("pipe with data, no timeout", p[1] + 1, -1, 0);
    clear(); add(rs, p[0]); run("n stops before the fd", p[0], 0, 0);
    sys3(SYS_read, p[0], c, 1);
    shut(p[1]);
    all("pipe, writer gone", p[0]);
    shut(p[0]);
    pipe_(p);
    shut(p[0]);
    all("pipe, reader gone", p[1]);
    shut(p[1]);

    i64 f = openf("/tmp/select_kat", O_RDWR | O_CREAT);
    all("empty regular file", f);
    shut(f);
    f = openf("/tmp/select_kat", O_WRONLY);
    all("write-only file", f);
    shut(f);
    f = openf("/tmp/select_kat", 0);
    all("read-only file", f);
    shut(f);
    f = openf("/tmp/select_kat", O_PATH);
    all("O_PATH file", f);
    shut(f);
    sys3(SYS_unlinkat, -100, "/tmp/select_kat", 0);
    f = openf("/tmp", O_DIRECTORY);
    all("directory", f);
    shut(f);
    f = openf("/dev/null", O_RDWR);
    all("/dev/null", f);
    shut(f);
    f = openf("/dev/urandom", 0);
    all("/dev/urandom", f);
    shut(f);

    int sv[2];
    sys6(SYS_socketpair, 1, 1, 0, (u64)sv, 0, 0);
    s[0] = sv[0];
    s[1] = sv[1];
    all("socket, idle", s[0]);
    sys3(SYS_write, s[1], "a", 1);
    all("socket with data", s[0]);
    sys3(SYS_read, s[0], c, 1);
    shut(s[1]);
    all("socket, peer closed", s[0]);
    shut(s[0]);

    f = sys3(SYS_eventfd2, 0, 0, 0);
    all("eventfd at 0", f);
    u64 one = 1;
    sys3(SYS_write, f, &one, 8);
    all("eventfd at 1", f);
    shut(f);

    clear(); run("no fds, 20ms sleep", 0, 0, 20000000);
    say("negative n", psel(-1, NONE, NONE, NONE, 0, 0));
    ts[0] = 0; ts[1] = 1000000000;
    say("nsec too big", psel(0, NONE, NONE, NONE, ts, 0));
    ts[0] = (u64)-1; ts[1] = 0;
    say("negative seconds", psel(0, NONE, NONE, NONE, ts, 0));
    say("bad timeout pointer", psel(0, NONE, NONE, NONE, (u64 *)8, 0));
    say("bad set pointer", psel(8, (u64 *)8, NONE, NONE, 0, 0));
    say("bad sigmask argument", psel(0, NONE, NONE, NONE, 0, (void *)8));
    u64 mask = 0, sig[2] = {(u64)&mask, 4};
    ts[0] = 0; ts[1] = 0;
    say("sigset size 4", psel(0, NONE, NONE, NONE, ts, sig));
    sig[1] = 8;
    say("empty sigmask", psel(0, NONE, NONE, NONE, ts, sig));
    sig[0] = 0; sig[1] = 4;
    say("no sigmask, size 4", psel(0, NONE, NONE, NONE, ts, sig));
    sig[0] = 8; sig[1] = 8;
    say("bad sigmask pointer", psel(0, NONE, NONE, NONE, ts, sig));

    pipe_(p);
    clear(); add(rs, p[0]); add(ws, 50); run("closed fd 50 in a set", 51, 0, 0);
    clear(); add(rs, p[0]); add(xs, 63); run("closed fd 63 in a set", 64, 0, 0);
    clear(); add(ws, p[1]); add(rs, 200); run("closed fd 200, n 1024", 1024, 0, 0);

    pipe_(q);
    wake_fd = q[1];
    spawn();
    clear(); add(rs, p[0]); add(rs, q[0]); run("thread wakes, no timeout", q[1] + 1, -1, 0);
    join();
    sys3(SYS_read, q[0], c, 1);
    spawn();
    clear(); add(rs, p[0]); add(rs, q[0]); run("thread wakes, 5s", q[1] + 1, 5, 0);
    join();
    sys3(SYS_read, q[0], c, 1);

    f = sys3(SYS_timerfd_create, 1, 0, 0);
    u64 its[4] = {0, 0, 0, 20000000};
    sys6(SYS_timerfd_settime, (u64)f, 0, (u64)its, 0, 0, 0);
    clear(); add(rs, f); run("timer not due, poll", f + 1, 0, 0);
    clear(); add(rs, f); run("timer wakes, 5s", f + 1, 5, 0);
    sys3(SYS_read, f, c, 8);
    sys6(SYS_timerfd_settime, (u64)f, 0, (u64)its, 0, 0, 0);
    clear(); add(rs, f); add(rs, p[0]); run("timer wakes, no timeout", f + 1, -1, 0);
    sys3(SYS_read, f, c, 8);
    its[2] = 60;
    sys6(SYS_timerfd_settime, (u64)f, 0, (u64)its, 0, 0, 0);
    clear(); add(rs, f); run("timer later than the timeout", f + 1, 0, 20000000);
    quit(0);
}
