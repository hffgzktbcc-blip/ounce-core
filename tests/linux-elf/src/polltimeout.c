/* `ppoll` with a timeout waits on pipes, sockets and nothing at all, ends when another process or thread writes or a
 * signal arrives, and writes back the time left. Every line is what Linux and qemu-aarch64 8.2.2 print. */
#include "common.h"

#define SYS_close 57
#define SYS_pipe2 59
#define SYS_read 63
#define SYS_ppoll 73
#define SYS_futex 98
#define SYS_nanosleep 101
#define SYS_setitimer 103
#define SYS_clock_gettime 113
#define SYS_rt_sigaction 134
#define SYS_socketpair 199
#define SYS_clone 220
#define SYS_wait4 260

#define THREAD_FLAGS (0x100 | 0x200 | 0x400 | 0x800 | 0x10000 | 0x40000 | 0x80000 | 0x100000 | 0x200000 | 0x1000000)
#define SIGALRM 14
#define SIGCHLD 17
#define POLLIN 1

struct pollfd {
    int fd;
    short events, revents;
};
struct timespec {
    i64 sec, nsec;
};
struct action {
    void (*handler)(int);
    u64 flags;
    void *restorer;
    u64 mask;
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
static void nap(i64 ms) {
    struct timespec t = {0, ms * 1000000};
    sys3(SYS_nanosleep, &t, 0, 0);
}
static i64 now_ms(void) {
    struct timespec t;
    sys3(SYS_clock_gettime, 1, &t, 0);
    return t.sec * 1000 + t.nsec / 1000000;
}
static void close_(int fd) { sys6(SYS_close, (u64)fd, 0, 0, 0, 0, 0); }
static void nothing(int sig) { (void)sig; }

/* Polls `fd` (none when it is negative) for up to `ms` (for ever when negative). Prints what came back, whether that
 * took at least `least` ms when nothing but the clock can end it (`least` 0 prints nothing: under `--deterministic` a
 * writer process's sleep does not move this process's clock), and how much of the timeout the call says is left. */
static void poll_one(const char *name, int fd, i64 ms, i64 least) {
    struct pollfd p = {fd, POLLIN, 0};
    struct timespec t = {ms / 1000, (ms % 1000) * 1000000};
    i64 start = now_ms();
    i64 n = sys6(SYS_ppoll, fd < 0 ? 0 : (u64)&p, fd < 0 ? 0 : 1, ms < 0 ? 0 : (u64)&t, 0, 8, 0);
    put(name);
    put(": ");
    line("result", n);
    line("  readable", fd >= 0 && (p.revents & POLLIN) != 0);
    if (least) {
        line("  waited", now_ms() - start >= least);
    }
    if (ms >= 0) {
        line("  left_over_half", t.sec * 1000 + t.nsec / 1000000 > ms / 2);
    }
}

static void child_writes(int fd) {
    if (sys6(SYS_clone, SIGCHLD, 0, 0, 0, 0, 0) == 0) {
        nap(50);
        sys3(SYS_write, fd, "c", 1);
        quit(0);
    }
}
static void reap(void) { sys6(SYS_wait4, (u64)-1, 0, 0, 0, 0, 0); }
static void drain(int fd) {
    char b[8];
    sys3(SYS_read, fd, b, sizeof b);
}

static char stack[16384] __attribute__((aligned(16)));
static volatile int ctid;
static int thread_fd;
static void writer_thread(void) {
    nap(50);
    sys3(SYS_write, thread_fd, "t", 1);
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
    int s[2], p[2];
    sys6(SYS_socketpair, 1, 1, 0, (u64)s, 0, 0);
    sys3(SYS_pipe2, p, 0, 0);

    poll_one("socket, nothing comes", s[0], 200, 200);
    poll_one("pipe, nothing comes", p[0], 200, 200);
    poll_one("no descriptor", -1, 150, 150);
    poll_one("zero timeout", s[0], 0, 0);

    child_writes(s[1]);
    poll_one("socket, a child writes", s[0], 5000, 0);
    reap();
    drain(s[0]);

    child_writes(s[1]);
    poll_one("socket, no timeout", s[0], -1, 0);
    reap();
    drain(s[0]);

    child_writes(p[1]);
    poll_one("pipe, a child writes", p[0], 5000, 0);
    reap();
    drain(p[0]);

    thread_fd = s[1];
    ctid = 1;
    spawn(writer_thread);
    poll_one("socket, a thread writes", s[0], 5000, 0);
    join();
    drain(s[0]);

    struct action act = {nothing, 0, 0, 0};
    sys6(SYS_rt_sigaction, SIGALRM, (u64)&act, 0, 8, 0, 0);
    u64 timer[4] = {0, 0, 0, 100000};
    sys3(SYS_setitimer, 0, timer, 0);
    poll_one("socket, an alarm", s[0], 5000, 90);
    quit(0);
}
