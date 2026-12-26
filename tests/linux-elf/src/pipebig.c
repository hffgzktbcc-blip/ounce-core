/* One blocking write (or writev) of more than a pipe holds waits until all of it is in, as on Linux, and returns short
 * only when a signal, or the last reader closing, ends it part way. Every line is what Linux and qemu-aarch64 8.2.2
 * print. */
#include "common.h"

#define SYS_fcntl 25
#define SYS_close 57
#define SYS_pipe2 59
#define SYS_read 63
#define SYS_futex 98
#define SYS_setitimer 103
#define SYS_rt_sigaction 134
#define SYS_socketpair 199
#define SYS_clone 220
#define SYS_wait4 260
#define SYS_sendto 206
#define MSG_DONTWAIT 0x40

#define THREAD_FLAGS (0x100 | 0x200 | 0x400 | 0x800 | 0x10000 | 0x40000 | 0x80000 | 0x100000 | 0x200000 | 0x1000000)
#define SIGPIPE 13
#define SIGALRM 14
#define SIGCHLD 17
#define SIG_IGN ((void (*)(int))1)
#define SA_RESTART 0x10000000
#define F_SETFL 4
#define O_NONBLOCK 04000
#define TOTAL 200000

struct iovec {
    const void *base;
    u64 len;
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

static unsigned char out[TOTAL], in[TOTAL];

static i64 fork_(void) { return sys6(SYS_clone, SIGCHLD, 0, 0, 0, 0, 0); }
static int reap(i64 child) {
    int status = 0;
    while (sys6(SYS_wait4, (u64)child, (u64)&status, 0, 0, 0, 0) != child) {
    }
    return status;
}
static void close_(int fd) { sys6(SYS_close, (u64)fd, 0, 0, 0, 0, 0); }
static void pipe_(int fds[2], int flags) { sys3(SYS_pipe2, fds, flags, 0); }

/* reads `want` bytes (or to end of file) and returns how many matched `out` in order */
static i64 read_matching(int fd, i64 want) {
    i64 got = 0, same = 0;
    while (got < want) {
        i64 n = sys3(SYS_read, fd, in, want - got < 7000 ? want - got : 7000);
        if (n <= 0) {
            break;
        }
        for (i64 i = 0; i < n; i++) {
            same += in[i] == out[(got + i) % TOTAL];
        }
        got += n;
    }
    return same;
}

static char stack[16384] __attribute__((aligned(16)));
static volatile int ctid;
static int thread_fd;
static volatile i64 thread_wrote;
static void writer_thread(void) { thread_wrote = sys3(SYS_write, thread_fd, out, TOTAL); }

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

static void nothing(int sig) { (void)sig; }
static void on(int sig, void (*handler)(int), u64 flags) {
    struct action act = {handler, flags, 0, 0};
    sys6(SYS_rt_sigaction, sig, (u64)&act, 0, 8, 0, 0);
}
static void alarm_soon(void) {
    u64 timer[4] = {0, 0, 0, 100000}; /* 100 ms, once */
    sys3(SYS_setitimer, 0, timer, 0);
}

/* The parent writes everything with one call while a child reads it. */
static void one_call(const char *name, int fds[2], int vectored) {
    i64 child = fork_();
    if (child == 0) {
        close_(fds[1]);
        quit(read_matching(fds[0], TOTAL) == TOTAL ? 0 : 1);
    }
    close_(fds[0]);
    struct iovec parts[3] = {{out, 70000}, {out + 70000, 70000}, {out + 140000, TOTAL - 140000}};
    line(name, vectored ? sys3(SYS_writev, fds[1], parts, 3) : sys3(SYS_write, fds[1], out, TOTAL));
    line("reader_status", reap(child));
    close_(fds[1]);
}

void _start(void) {
    for (int i = 0; i < TOTAL; i++) {
        out[i] = (unsigned char)(i * 7 + i / 251);
    }
    int fds[2];

    pipe_(fds, 0);
    one_call("write", fds, 0);
    pipe_(fds, 0);
    one_call("writev", fds, 1);
    sys6(SYS_socketpair, 1, 1, 0, (u64)fds, 0, 0);
    one_call("socket_write", fds, 0);

    pipe_(fds, 0);
    thread_fd = fds[1];
    ctid = 1;
    spawn(writer_thread);
    line("thread_read", read_matching(fds[0], TOTAL));
    join();
    line("thread_write", thread_wrote);
    close_(fds[0]);
    close_(fds[1]);

    /* nobody reads: an alarm ends the call with what went in, with and without SA_RESTART */
    pipe_(fds, 0);
    on(SIGALRM, nothing, 0);
    alarm_soon();
    line("cut_by_signal", sys3(SYS_write, fds[1], out, TOTAL));
    line("left_in_pipe", read_matching(fds[0], 65536));
    on(SIGALRM, nothing, SA_RESTART);
    alarm_soon();
    line("cut_restarting", sys3(SYS_write, fds[1], out, TOTAL));
    close_(fds[0]);
    close_(fds[1]);

    /* the reader takes a little and goes away */
    on(SIGPIPE, SIG_IGN, 0);
    pipe_(fds, 0);
    i64 child = fork_();
    if (child == 0) {
        close_(fds[1]);
        read_matching(fds[0], 4096);
        quit(0);
    }
    close_(fds[0]);
    i64 n = sys3(SYS_write, fds[1], out, TOTAL);
    line("cut_by_close", n >= 65536 && n < TOTAL);
    reap(child);
    line("then", sys3(SYS_write, fds[1], out, TOTAL));
    close_(fds[1]);

    /* MSG_DONTWAIT takes what fits of a blocking socket and never waits */
    sys6(SYS_socketpair, 1, 1, 0, (u64)fds, 0, 0);
    n = sys6(SYS_sendto, fds[1], (u64)out, TOTAL, MSG_DONTWAIT, 0, 0);
    line("dontwait_took_some", n > 0);
    while (n > 0) {
        n = sys6(SYS_sendto, fds[1], (u64)out, TOTAL, MSG_DONTWAIT, 0, 0);
    }
    line("dontwait_full", n);
    close_(fds[0]);
    close_(fds[1]);

    /* a non-blocking descriptor still takes what fits and no more */
    pipe_(fds, O_NONBLOCK);
    line("nonblocking", sys3(SYS_write, fds[1], out, TOTAL));
    quit(0);
}
