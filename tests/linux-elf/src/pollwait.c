/* ppoll, which is poll on AArch64, with no timeout waits for what it asks about: a pipe to fill or drain, a hang-up, a
 * signal or another thread. A timer is polled as before, beside a timed wait it must not end. Every line is what Linux and qemu-aarch64 8.2.2 print. */
#include "common.h"

#define SYS_eventfd2 19
#define SYS_openat 56
#define SYS_close 57
#define SYS_pipe2 59
#define SYS_read 63
#define SYS_ppoll 73
#define SYS_timerfd_create 85
#define SYS_timerfd_settime 86
#define SYS_futex 98
#define SYS_nanosleep 101
#define SYS_kill 129
#define SYS_rt_sigaction 134
#define SYS_getpid 172
#define SYS_clone 220
#define SYS_wait4 260

#define AT_FDCWD (-100)
#define SIGUSR1 10
#define SIGCHLD 17
#define SA_RESTORER 0x04000000UL
#define O_NONBLOCK 04000
#define THREAD_FLAGS (0x100 | 0x200 | 0x400 | 0x800 | 0x10000 | 0x40000 | 0x80000 | 0x100000 | 0x200000 | 0x1000000)

#define POLLIN 1
#define POLLOUT 4

struct pollfd {
    int fd;
    short events, revents;
};
struct timespec {
    i64 sec, nsec;
};
struct itimerspec {
    struct timespec interval, value;
};
struct ksigaction {
    u64 handler, flags, restorer, mask;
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
static void close_(int fd) { sys6(SYS_close, (u64)fd, 0, 0, 0, 0, 0); }
static void pipe_(int fds[2], int flags) { sys3(SYS_pipe2, fds, flags, 0); }
static i64 fork_(void) { return sys6(SYS_clone, SIGCHLD, 0, 0, 0, 0, 0); }
static void reap(i64 child) {
    int status = 0;
    sys6(SYS_wait4, (u64)child, (u64)&status, 0, 0, 0, 0);
}
static void sleep_ms(long ms) {
    struct timespec t = {ms / 1000, (ms % 1000) * 1000000L};
    sys6(SYS_nanosleep, (u64)&t, 0, 0, 0, 0, 0);
}

/* one descriptor, with no timeout, or with `now` a zero one. Prints what ppoll returned and the events it reported. */
static void poll_fd(const char *name, int fd, short events, int now) {
    struct pollfd p = {fd, events, -1};
    struct timespec t = {0, 0};
    i64 r = sys6(SYS_ppoll, (u64)&p, 1, now ? (u64)&t : 0, 0, 8, 0);
    put(name);
    put("=");
    if (r < 0) {
        put("-");
    }
    putdec(r < 0 ? (u64)-r : (u64)r);
    /* after an error qemu-user leaves revents as they were, so they are not printed */
    if (r >= 0) {
        put(" revents=");
        putdec((unsigned short)p.revents);
    }
    put("\n");
}
static void poll1(const char *name, int fd, short events) { poll_fd(name, fd, events, 0); }

static void __attribute__((naked)) restorer(void) { __asm__ volatile("mov x8, #139\nsvc #0\n"); }
static volatile int handled;
static void on_usr1(int sig) {
    (void)sig;
    handled++;
}

static volatile int timer_done;
static void poll_timer(void) {
    int timer = (int)sys6(SYS_timerfd_create, 1, 0, 0, 0, 0, 0);
    struct itimerspec in = {{0, 0}, {0, 1000000L}};
    sys6(SYS_timerfd_settime, (u64)timer, 0, (u64)&in, 0, 0, 0);
    struct pollfd p = {timer, POLLIN, 0};
    while (sys6(SYS_ppoll, (u64)&p, 1, 0, 0, 8, 0) == 0) {
        sleep_ms(1);
    }
    timer_done = 1;
    sys6(SYS_futex, (u64)&timer_done, 1 /* FUTEX_WAKE */, 1, 0, 0, 0);
    close_(timer);
}
static char stack[16384] __attribute__((aligned(16)));
static volatile int ctid;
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

static int shared[2];
static void write_later(void) {
    sleep_ms(20);
    sys3(SYS_write, shared[1], "t", 1);
}

static char block[65536];

void _start(void) {
    int fds[2];
    char c;

    /* a child fills the pipe the parent waits on */
    pipe_(fds, 0);
    i64 child = fork_();
    if (child == 0) {
        sleep_ms(20);
        sys3(SYS_write, fds[1], "x", 1);
        quit(0);
    }
    poll1("wait_for_data", fds[0], POLLIN);
    reap(child);

    /* data already there, then the writer leaves with it unread, then read */
    poll1("data_ready", fds[0], POLLIN);
    close_(fds[1]);
    poll1("data_and_hangup", fds[0], POLLIN);
    sys3(SYS_read, fds[0], &c, 1);
    poll1("hangup_only", fds[0], POLLIN);
    poll1("hangup_unasked", fds[0], 0);
    close_(fds[0]);

    /* a child closes the only write end while the parent waits for nothing but the hang-up */
    pipe_(fds, 0);
    child = fork_();
    if (child == 0) {
        sleep_ms(20);
        quit(0);
    }
    close_(fds[1]);
    poll1("wait_for_hangup", fds[0], 0);
    reap(child);
    close_(fds[0]);

    /* a write end nobody reads */
    pipe_(fds, 0);
    close_(fds[0]);
    poll1("no_reader", fds[1], POLLOUT);
    poll1("no_reader_unasked", fds[1], 0);
    close_(fds[1]);

    /* a child drains the full pipe the parent waits to write */
    pipe_(fds, O_NONBLOCK);
    while (sys3(SYS_write, fds[1], block, sizeof block) > 0) {
    }
    poll_fd("full_now", fds[1], POLLOUT, 1);
    child = fork_();
    if (child == 0) {
        sleep_ms(20);
        sys3(SYS_read, fds[0], block, sizeof block);
        quit(0);
    }
    poll1("wait_for_room", fds[1], POLLOUT);
    reap(child);
    close_(fds[0]);
    close_(fds[1]);

    /* a zero timeout does not wait */
    pipe_(fds, 0);
    poll_fd("empty_now", fds[0], POLLIN, 1);

    /* another thread writes */
    shared[0] = fds[0];
    shared[1] = fds[1];
    spawn(write_later);
    poll1("wait_for_thread", fds[0], POLLIN);
    join();
    sys3(SYS_read, fds[0], &c, 1);

    /* a handled signal ends the wait */
    struct ksigaction act = {(u64)on_usr1, SA_RESTORER, (u64)restorer, 0};
    sys6(SYS_rt_sigaction, SIGUSR1, (u64)&act, 0, 8, 0, 0);
    i64 parent = sys6(SYS_getpid, 0, 0, 0, 0, 0, 0);
    child = fork_();
    if (child == 0) {
        sleep_ms(20);
        sys6(SYS_kill, (u64)parent, SIGUSR1, 0, 0, 0, 0);
        quit(0);
    }
    poll1("interrupted", fds[0], POLLIN);
    line("handled", handled);
    reap(child);
    close_(fds[0]);
    close_(fds[1]);

    /* a thread polls a timer until it fires, beside this thread's futex wait with a long timeout */
    spawn(poll_timer);
    struct timespec long_wait = {5, 0};
    i64 woken = 0;
    while (!timer_done && woken == 0) {
        woken = sys6(SYS_futex, (u64)&timer_done, 0 /* FUTEX_WAIT */, 0, (u64)&long_wait, 0, 0);
    }
    line("timed_wait_beside_timer", woken);
    join();

    /* an eventfd */
    int counter = (int)sys6(SYS_eventfd2, 0, 0, 0, 0, 0, 0);
    child = fork_();
    if (child == 0) {
        sleep_ms(20);
        u64 one = 1;
        sys3(SYS_write, counter, &one, 8);
        quit(0);
    }
    poll1("wait_for_eventfd", counter, POLLIN);
    reap(child);
    close_(counter);

    /* files with no readiness of their own are ready at once, whatever they were opened for */
    int file = (int)sys6(SYS_openat, AT_FDCWD, (u64)"/dev/null", 0, 0, 0, 0);
    poll1("read_only_file", file, POLLIN | POLLOUT);
    close_(file);
    int dir = (int)sys6(SYS_openat, AT_FDCWD, (u64)"/tmp", 0, 0, 0, 0);
    poll1("directory", dir, POLLIN | POLLOUT);
    close_(dir);
    poll1("closed", 99, POLLIN);
    poll_fd("negative", -1, POLLIN, 1);
    quit(0);
}
