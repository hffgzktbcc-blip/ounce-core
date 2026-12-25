/* Two threads of one process that both wait, on descriptors or a timeout, each sleep until their own wait ends
 * (#1632). Every line is what Linux and qemu-aarch64 8.2.2 print. Results are printed after the join, so the order in
 * which two timeouts run out is not part of the output. */
#include "common.h"

typedef unsigned int u32;

#define SYS_epoll_create1 20
#define SYS_epoll_ctl 21
#define SYS_epoll_pwait 22
#define SYS_close 57
#define SYS_pipe2 59
#define SYS_read 63
#define SYS_pselect6 72
#define SYS_timerfd_create 85
#define SYS_timerfd_settime 86
#define SYS_futex 98
#define SYS_setitimer 103
#define SYS_clone 220
#define SYS_rt_sigaction 134

#define THREAD_FLAGS (0x100 | 0x200 | 0x400 | 0x800 | 0x10000 | 0x40000 | 0x80000 | 0x100000 | 0x200000 | 0x1000000)
#define SA_RESTORER 0x04000000UL
#define SIGALRM 14
#define EPOLLIN 1

struct timespec {
    i64 sec, nsec;
};
struct itimerspec {
    struct timespec interval, value;
};
struct itimerval {
    i64 isec, iusec, vsec, vusec;
};
struct epoll_event {
    u32 events, pad;
    u64 data;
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
static void pipe_(int fds[2]) { sys3(SYS_pipe2, fds, 0, 0); }
static i64 read1(int fd) {
    unsigned char c = 0;
    i64 n = sys3(SYS_read, fd, &c, 1);
    return n == 1 ? c : n;
}
static void write1(int fd, char c) { sys3(SYS_write, fd, &c, 1); }

/* select for reading on one descriptor (or none, with fd < 0); ms < 0 waits for ever */
static i64 select_(int fd, int ms) {
    u64 set = 0;
    struct timespec t = {0, ms * 1000000L};
    if (fd >= 0) {
        set = 1UL << fd;
    }
    return sys6(SYS_pselect6, fd + 1, fd >= 0 ? (u64)&set : 0, 0, 0, ms < 0 ? 0 : (u64)&t, 0);
}
static int epoll_of(int fd) {
    int ep = (int)sys6(SYS_epoll_create1, 0, 0, 0, 0, 0, 0);
    struct epoll_event e = {EPOLLIN, 0, (u64)fd};
    sys6(SYS_epoll_ctl, (u64)ep, 1, (u64)fd, (u64)&e, 0, 0);
    return ep;
}
static i64 epoll_(int ep, int ms) {
    struct epoll_event e;
    return sys6(SYS_epoll_pwait, (u64)ep, (u64)&e, 1, (u64)(i64)ms, 0, 8);
}
static void __attribute__((naked)) restorer(void) { __asm__ volatile("mov x8, #139\nsvc #0\n"); }
static volatile int alarms;
static void on_alarm(int sig) {
    (void)sig;
    alarms++;
}
static void close_both(int fds[2]) {
    close_(fds[0]);
    close_(fds[1]);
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

static int a[2], b[2];
static int ep, tfd;
static volatile i64 got;

static void select_100(void) { got = select_(-1, 100); }
static void epoll_100(void) { got = epoll_(ep, 100); }
static void read_a(void) { got = read1(a[0]); }
static void timer_read_then_write(void) {
    u64 ticks = 0;
    sys3(SYS_read, tfd, &ticks, 8);
    write1(a[1], 'R');
    got = (i64)ticks;
}
static void epoll_timer(void) { got = epoll_(ep, -1); }
static void arm(void) {
    struct itimerspec ts = {{0, 0}, {0, 50000000}};
    sys6(SYS_timerfd_settime, (u64)tfd, 0, (u64)&ts, 0, 0, 0);
}
static void timer_then_write(void) {
    i64 n = epoll_(ep, -1);
    write1(a[1], 'T');
    got = n;
}

void _start(void) {
    got = -99;
    spawn(select_100);
    i64 mine = select_(-1, 200);
    join();
    line("two_selects_thread", got);
    line("two_selects_main", mine);

    pipe_(a);
    ep = epoll_of(a[0]);
    got = -99;
    spawn(epoll_100);
    mine = epoll_(ep, 200);
    join();
    line("two_epolls_thread", got);
    line("two_epolls_main", mine);
    close_(ep);
    close_both(a);

    pipe_(a);
    pipe_(b);
    got = -99;
    spawn(read_a);
    mine = select_(b[0], 100);
    write1(a[1], 'R');
    join();
    line("read_beside_select_main", mine);
    line("read_beside_select_thread", got);
    close_both(a);
    close_both(b);

    pipe_(a);
    pipe_(b);
    got = -99;
    spawn(read_a);
    ep = epoll_of(b[0]);
    mine = epoll_(ep, 100);
    write1(a[1], 'E');
    join();
    line("read_beside_epoll_main", mine);
    line("read_beside_epoll_thread", got);
    close_(ep);
    close_both(a);
    close_both(b);

    /* a timer ends one wait while the other thread is blocked in read */
    pipe_(a);
    tfd = (int)sys6(SYS_timerfd_create, 1, 0, 0, 0, 0, 0);
    arm();
    ep = epoll_of(tfd);
    got = -99;
    spawn(timer_then_write);
    mine = read1(a[0]);
    join();
    line("read_until_timer_thread_writes", mine);
    line("timer_wait", got);
    close_(ep);
    close_(tfd);
    close_both(a);

    /* a read of a timer, beside a read */
    pipe_(a);
    tfd = (int)sys6(SYS_timerfd_create, 1, 0, 0, 0, 0, 0);
    arm();
    got = -99;
    spawn(timer_read_then_write);
    mine = read1(a[0]);
    join();
    line("read_until_timer_read_writes", mine);
    line("timer_ticks", got);
    close_(tfd);
    close_both(a);

    /* a timer armed by the thread whose own wait times out */
    tfd = (int)sys6(SYS_timerfd_create, 1, 0, 0, 0, 0, 0);
    ep = epoll_of(tfd);
    got = -99;
    spawn(epoll_timer);
    mine = select_(-1, 50);
    arm();
    join();
    line("select_before_arming", mine);
    line("timer_armed_later", got);
    close_(ep);
    close_(tfd);

    /* select on an epoll instance that watches a timer, alone and beside a read */
    tfd = (int)sys6(SYS_timerfd_create, 1, 0, 0, 0, 0, 0);
    arm();
    ep = epoll_of(tfd);
    line("select_epoll_timer", select_(ep, -1));
    close_(ep);
    close_(tfd);

    pipe_(a);
    tfd = (int)sys6(SYS_timerfd_create, 1, 0, 0, 0, 0, 0);
    arm();
    ep = epoll_of(tfd);
    got = -99;
    spawn(read_a);
    mine = select_(ep, -1);
    write1(a[1], 'S');
    join();
    line("select_epoll_timer_beside_read", mine);
    line("read_beside_select_epoll_timer", got);
    close_(ep);
    close_(tfd);
    close_both(a);

    /* an alarm ends the main thread's wait with no timeout, while the other thread is blocked in read */
    struct ksigaction act = {(u64)on_alarm, SA_RESTORER, (u64)restorer, 0};
    sys6(SYS_rt_sigaction, SIGALRM, (u64)&act, 0, 8, 0, 0);
    pipe_(a);
    pipe_(b);
    got = -99;
    spawn(read_a);
    struct itimerval it = {0, 0, 0, 50000};
    sys6(SYS_setitimer, 0, (u64)&it, 0, 0, 0, 0);
    mine = select_(b[0], -1);
    write1(a[1], 'A');
    join();
    line("select_ended_by_alarm", mine);
    line("alarms", alarms);
    line("read_beside_alarm", got);
    quit(0);
}
