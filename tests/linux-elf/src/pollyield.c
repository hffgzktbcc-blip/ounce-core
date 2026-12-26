/* A loop that polls with a call that does not wait still lets the one it waits for run: `ppoll` with a short timeout,
 * and `pselect6` and `epoll_pwait` with none, each waiting for a child process that shares no memory, then for a second
 * thread. Every line is what Linux and qemu-aarch64 8.2.2 print. */
#include "common.h"

#define SYS_epoll_create1 20
#define SYS_epoll_ctl 21
#define SYS_epoll_pwait 22
#define SYS_close 57
#define SYS_pipe2 59
#define SYS_pselect6 72
#define SYS_ppoll 73
#define SYS_futex 98
#define SYS_clone 220
#define SYS_wait4 260

#define SIGCHLD 17
#define THREAD_FLAGS (0x100 | 0x200 | 0x400 | 0x800 | 0x10000 | 0x40000 | 0x80000 | 0x100000 | 0x200000 | 0x1000000)
#define POLLS 200000

struct timespec {
    i64 sec, nsec;
};
struct pollfd {
    int fd;
    short events, revents;
};
struct epoll_event {
    unsigned int events, pad;
    u64 data;
};

static void line(const char *name, i64 v) {
    put(name);
    put("=");
    putdec((u64)v);
    put("\n");
}

static char stack[16384] __attribute__((aligned(16)));
static volatile int ctid;

static void spawn_writer(u64 fd) {
    register u64 x8 __asm__("x8") = SYS_clone;
    register u64 x0 __asm__("x0") = THREAD_FLAGS;
    register u64 x1 __asm__("x1") = (u64)(stack + sizeof stack);
    register u64 x2 __asm__("x2") = (u64)&ctid;
    register u64 x3 __asm__("x3") = 0;
    register u64 x4 __asm__("x4") = (u64)&ctid;
    register u64 x9 __asm__("x9") = fd;
    __asm__ volatile(
        "svc #0\n"
        "cbnz x0, 1f\n"
        "mov x8, #64\n" /* write(fd, "x", 1), then exit: the new thread needs no stack */
        "mov x0, x9\n"
        "adr x1, 2f\n"
        "mov x2, #1\n"
        "svc #0\n"
        "mov x8, #93\n"
        "mov x0, #0\n"
        "svc #0\n"
        "2: .ascii \"x\"\n"
        ".balign 4\n"
        "1:\n"
        : "+r"(x0)
        : "r"(x8), "r"(x1), "r"(x2), "r"(x3), "r"(x4), "r"(x9)
        : "memory");
}
static void join(void) {
    int t;
    while ((t = __atomic_load_n(&ctid, __ATOMIC_ACQUIRE)) != 0) {
        sys6(SYS_futex, (u64)&ctid, 0, (u64)t, 0, 0, 0);
    }
}

/* A child process or a second thread writes a byte; the caller asks `how` until it sees it, or gives up. */
static i64 answered(int how, int thread) {
    int fd[2];
    sys3(SYS_pipe2, fd, 0, 0);
    if (thread) {
        spawn_writer((u64)fd[1]);
    } else if (sys6(SYS_clone, SIGCHLD, 0, 0, 0, 0, 0) == 0) {
        sys3(SYS_write, fd[1], "x", 1);
        quit(0);
    }
    int ep = (int)sys3(SYS_epoll_create1, 0, 0, 0);
    struct epoll_event want = {1, 0, 0}, got;
    sys6(SYS_epoll_ctl, (u64)ep, 1, (u64)fd[0], (u64)&want, 0, 0);
    i64 ready = 0;
    for (int i = 0; i < POLLS && ready == 0; i++) {
        if (how == 0) {
            struct pollfd p = {fd[0], 1, 0};
            struct timespec soon = {0, 1000000};
            ready = sys6(SYS_ppoll, (u64)&p, 1, (u64)&soon, 0, 8, 0);
        } else if (how == 1) {
            u64 set = 1UL << fd[0];
            struct timespec none = {0, 0};
            ready = sys6(SYS_pselect6, (u64)fd[0] + 1, (u64)&set, 0, 0, (u64)&none, 0);
        } else {
            ready = sys6(SYS_epoll_pwait, (u64)ep, (u64)&got, 1, 0, 0, 8);
        }
    }
    if (thread) {
        join();
    } else {
        sys6(SYS_wait4, (u64)-1, 0, 0, 0, 0, 0);
    }
    sys3(SYS_close, ep, 0, 0);
    sys3(SYS_close, fd[0], 0, 0);
    sys3(SYS_close, fd[1], 0, 0);
    return ready == 1;
}

void _start(void) {
    line("ppoll_saw_the_child", answered(0, 0));
    line("pselect_saw_the_child", answered(1, 0));
    line("epoll_saw_the_child", answered(2, 0));
    line("ppoll_saw_the_thread", answered(0, 1));
    line("pselect_saw_the_thread", answered(1, 1));
    line("epoll_saw_the_thread", answered(2, 1));
    quit(0);
}
