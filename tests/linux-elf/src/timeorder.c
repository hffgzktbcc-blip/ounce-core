/* Timed waits run out in the order of their deadlines, not of their threads, and the time they ask for passes: a
 * futex, pselect6, epoll_pwait, a timerfd inside epoll_pwait and rt_sigtimedwait, each against a longer wait in the
 * first thread. Every line is what Linux and qemu-aarch64 8.2.2 print. */
#include "common.h"

typedef unsigned int u32;

#define SYS_epoll_create1 20
#define SYS_epoll_ctl 21
#define SYS_epoll_pwait 22
#define SYS_pipe2 59
#define SYS_pselect6 72
#define SYS_timerfd_create 85
#define SYS_timerfd_settime 86
#define SYS_futex 98
#define SYS_clock_gettime 113
#define SYS_rt_sigtimedwait 137
#define SYS_clone 220

#define THREAD_FLAGS (0x100 | 0x200 | 0x400 | 0x800 | 0x10000 | 0x40000 | 0x80000 | 0x100000 | 0x200000 | 0x1000000)
#define FUTEX_WAIT (0 | 128)
#define FUTEX_WAKE (1 | 128)
#define FUTEX_WAIT_BITSET (9 | 128)

struct timespec {
    i64 sec, nsec;
};
struct itimerspec {
    struct timespec interval, value;
};
struct epoll_event {
    u32 events, pad;
    u64 data;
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

static i64 now_ms(void) {
    struct timespec t;
    sys3(SYS_clock_gettime, 1, &t, 0);
    return t.sec * 1000 + t.nsec / 1000000;
}

static i64 wait_on(volatile u32 *word, i64 ms) {
    struct timespec t = {ms / 1000, ms % 1000 * 1000000};
    return sys6(SYS_futex, (u64)word, FUTEX_WAIT, 0, (u64)&t, 0, 0);
}
static i64 wait_until(volatile u32 *word, i64 ms) {
    struct timespec t;
    sys3(SYS_clock_gettime, 1, &t, 0);
    t.sec += ms / 1000;
    t.nsec += ms % 1000 * 1000000;
    if (t.nsec >= 1000000000) {
        t.nsec -= 1000000000;
        t.sec++;
    }
    return sys6(SYS_futex, (u64)word, FUTEX_WAIT_BITSET, 0, (u64)&t, 0, 0xffffffffu);
}
static void release(volatile u32 *word) {
    __atomic_store_n(word, 1, __ATOMIC_RELEASE);
    sys6(SYS_futex, (u64)word, FUTEX_WAKE, 1, 0, 0, 0);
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

static volatile u32 done, never;
static volatile i64 got;
static int fds[2], ep, tfd;

static int epoll_of(int fd) {
    int e = (int)sys6(SYS_epoll_create1, 0, 0, 0, 0, 0, 0);
    struct epoll_event ev = {1, 0, (u64)fd};
    sys6(SYS_epoll_ctl, (u64)e, 1, (u64)fd, (u64)&ev, 0, 0);
    return e;
}
static i64 epoll_(int e, int ms) {
    struct epoll_event ev;
    return sys6(SYS_epoll_pwait, (u64)e, (u64)&ev, 1, (u64)(i64)ms, 0, 8);
}
static i64 select_(int fd, i64 ms) {
    u64 set = 1UL << fd;
    struct timespec t = {ms / 1000, ms % 1000 * 1000000};
    return sys6(SYS_pselect6, fd + 1, (u64)&set, 0, 0, (u64)&t, 0);
}

static void short_wait_then_release(void) {
    got = wait_on(&never, 30);
    release(&done);
}
static void short_deadline_then_release(void) {
    got = wait_until(&never, 30);
    release(&done);
}
static void short_wait_then_write(void) {
    got = wait_on(&never, 30);
    sys3(SYS_write, fds[1], "x", 1);
}
static void short_epoll_then_release(void) {
    got = epoll_(ep, 30);
    release(&done);
}
static void timer_then_release(void) {
    got = epoll_(ep, -1);
    release(&done);
}
static void short_sigwait_then_release(void) {
    u64 set = 1UL << (10 - 1);
    struct timespec t = {0, 30000000};
    got = sys6(SYS_rt_sigtimedwait, (u64)&set, 0, (u64)&t, 8, 0, 0);
    release(&done);
}

/* the thread's wait ends first, and only then can it release the first thread's five-second wait */
static void against_a_long_wait(const char *thread, const char *mine, void (*fn)(void)) {
    done = 0;
    got = -99;
    spawn(fn);
    i64 r = wait_on(&done, 5000);
    join();
    line(thread, got);
    line(mine, r);
}

void _start(void) {
    i64 start = now_ms();
    line("alone", wait_on(&never, 30));
    line("alone_waited", now_ms() - start >= 30);

    struct timespec bad = {0, 1000000000};
    line("bad_timeout", sys6(SYS_futex, (u64)&never, FUTEX_WAIT, 0, (u64)&bad, 0, 0));
    line("unreadable_timeout", sys6(SYS_futex, (u64)&never, FUTEX_WAIT, 0, 8, 0, 0));

    against_a_long_wait("relative_thread", "relative_main", short_wait_then_release);

    done = 0;
    got = -99;
    spawn(short_deadline_then_release);
    i64 r = wait_until(&done, 5000);
    join();
    line("absolute_thread", got);
    line("absolute_main", r);

    sys3(SYS_pipe2, fds, 0, 0);
    got = -99;
    spawn(short_wait_then_write);
    r = select_(fds[0], 5000);
    join();
    line("select_thread", got);
    line("select_main", r);

    sys3(SYS_pipe2, fds, 0, 0);
    ep = epoll_of(fds[0]);
    got = -99;
    spawn(short_wait_then_write);
    r = epoll_(ep, 5000);
    join();
    line("epoll_thread", got);
    line("epoll_main", r);

    sys3(SYS_pipe2, fds, 0, 0);
    ep = epoll_of(fds[0]);
    against_a_long_wait("short_epoll_thread", "short_epoll_main", short_epoll_then_release);

    tfd = (int)sys6(SYS_timerfd_create, 1, 0, 0, 0, 0, 0);
    struct itimerspec its = {{0, 0}, {0, 30000000}};
    sys6(SYS_timerfd_settime, (u64)tfd, 0, (u64)&its, 0, 0, 0);
    ep = epoll_of(tfd);
    against_a_long_wait("timerfd_thread", "timerfd_main", timer_then_release);

    against_a_long_wait("sigwait_thread", "sigwait_main", short_sigwait_then_release);

    line("no_long_wait_ran_out", now_ms() - start < 4000);
    quit(0);
}
