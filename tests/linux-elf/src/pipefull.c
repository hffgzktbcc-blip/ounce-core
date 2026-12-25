/* A write with no room waits for the reader unless the descriptor is non-blocking, and a write of up to 4096 bytes
 * (PIPE_BUF) to a pipe goes in whole or not at all. Every line is what Linux and qemu-aarch64 8.2.2 print. */
#include "common.h"

typedef unsigned int u32;

#define SYS_eventfd2 19
#define SYS_close 57
#define SYS_pipe2 59
#define SYS_read 63
#define SYS_ppoll 73
#define SYS_nanosleep 101
#define SYS_futex 98
#define SYS_rt_sigaction 134
#define SYS_socketpair 199
#define SYS_clone 220
#define SYS_wait4 260

#define THREAD_FLAGS (0x100 | 0x200 | 0x400 | 0x800 | 0x10000 | 0x40000 | 0x80000 | 0x100000 | 0x200000 | 0x1000000)
#define SIGCHLD 17
#define SIGPIPE 13
#define O_NONBLOCK 04000
#define POLLOUT 4
#define TOTAL 200000

struct iovec {
    const void *base;
    u64 len;
};
struct pollfd {
    int fd;
    short events, revents;
};
struct timespec {
    i64 sec, nsec;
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

/* every byte of `out`, however many calls it takes; the number of bytes that went */
static i64 write_all(int fd) {
    i64 done = 0;
    while (done < TOTAL) {
        i64 n = sys3(SYS_write, fd, out + done, TOTAL - done);
        if (n <= 0) {
            break;
        }
        done += n;
    }
    return done;
}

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

static void across_processes(const char *name, int fds[2]) {
    i64 child = fork_();
    if (child == 0) {
        close_(fds[0]);
        quit(write_all(fds[1]) == TOTAL ? 0 : 1);
    }
    close_(fds[1]);
    line(name, read_matching(fds[0], TOTAL));
    line("writer_status", reap(child));
    close_(fds[0]);
}

static char stack[16384] __attribute__((aligned(16)));
static volatile int ctid;
static int thread_fd;
static volatile i64 thread_wrote;
static void writer_thread(void) { thread_wrote = write_all(thread_fd); }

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
    for (int i = 0; i < TOTAL; i++) {
        out[i] = (unsigned char)(i * 7 + i / 251);
    }
    int fds[2];

    pipe_(fds, 0);
    across_processes("pipe_bytes", fds);

    sys6(SYS_socketpair, 1, 1, 0, (u64)fds, 0, 0);
    across_processes("socket_bytes", fds);

    pipe_(fds, 0);
    thread_fd = fds[1];
    spawn(writer_thread);
    line("thread_bytes", read_matching(fds[0], TOTAL));
    join();
    line("thread_wrote", thread_wrote);
    close_(fds[0]);
    close_(fds[1]);

    /* a writev of 2000 bytes waits and then goes in whole, so 40 of them never come up short */
    pipe_(fds, 0);
    i64 child = fork_();
    if (child == 0) {
        close_(fds[0]);
        struct iovec v[2] = {{out, 1000}, {out + 1000, 1000}};
        int shorts = 0;
        for (int i = 0; i < 40; i++) {
            shorts += sys3(SYS_writev, fds[1], v, 2) != 2000;
        }
        quit(shorts);
    }
    close_(fds[1]);
    i64 drained = 0, n;
    while ((n = sys3(SYS_read, fds[0], in, 3000)) > 0) {
        drained += n;
    }
    line("writev_bytes", drained);
    line("writev_short_status", reap(child));
    close_(fds[0]);

    /* a blocking write that fits the buffer waits until all of it is in: no short counts */
    for (int socket = 0; socket < 2; socket++) {
        if (socket) {
            sys6(SYS_socketpair, 1, 1, 0, (u64)fds, 0, 0);
        } else {
            pipe_(fds, 0);
        }
        child = fork_();
        if (child == 0) {
            close_(fds[0]);
            int shorts = 0;
            for (int i = 0; i < 30; i++) {
                shorts += sys3(SYS_write, fds[1], out, 10000) != 10000;
            }
            quit(shorts);
        }
        close_(fds[1]);
        drained = 0;
        while ((n = sys3(SYS_read, fds[0], in, 3000)) > 0) {
            drained += n;
        }
        line(socket ? "socket_large_writes_bytes" : "pipe_large_writes_bytes", drained);
        line("large_writes_short_status", reap(child));
        close_(fds[0]);
    }

    pipe_(fds, O_NONBLOCK);
    int whole = 1;
    while ((n = sys3(SYS_write, fds[1], out, 3000)) > 0) {
        whole &= n == 3000;
    }
    line("small_writes_whole", whole);
    line("small_write_on_full", n);
    close_(fds[0]);
    close_(fds[1]);

    pipe_(fds, O_NONBLOCK);
    line("large_write_into_empty", sys3(SYS_write, fds[1], out, 100000));
    line("one_byte_into_full", sys3(SYS_write, fds[1], out, 1));
    close_(fds[0]);
    close_(fds[1]);

    pipe_(fds, O_NONBLOCK);
    line("nearly_fill", sys3(SYS_write, fds[1], out, 65000));
    struct pollfd p = {fds[1], POLLOUT, 0};
    struct timespec zero = {0, 0};
    line("poll_out_nearly_full", sys6(SYS_ppoll, (u64)&p, 1, (u64)&zero, 0, 8, 0));
    line("write_that_does_not_fit", sys3(SYS_write, fds[1], out, 1000));
    line("drained", sys3(SYS_read, fds[0], in, 65000));
    line("poll_out_empty", sys6(SYS_ppoll, (u64)&p, 1, (u64)&zero, 0, 8, 0));
    close_(fds[0]);
    close_(fds[1]);

    /* the reader leaves while the writer waits: with SIGPIPE ignored the write is EPIPE */
    u64 ignore[4] = {1, 0, 0, 0};
    sys6(SYS_rt_sigaction, SIGPIPE, (u64)ignore, 0, 8, 0, 0);
    pipe_(fds, 0);
    child = fork_();
    if (child == 0) {
        close_(fds[1]);
        sys3(SYS_read, fds[0], in, 10);
        quit(0);
    }
    close_(fds[0]);
    while ((n = sys3(SYS_write, fds[1], out, 10000)) > 0) {
    }
    line("write_after_reader_left", n);
    reap(child);
    close_(fds[1]);

    /* an eventfd counter with no room waits too, until a read takes the count */
    int efd = (int)sys6(SYS_eventfd2, 0, 0, 0, 0, 0, 0);
    u64 value = ~0UL - 1;
    sys3(SYS_write, efd, &value, 8);
    child = fork_();
    if (child == 0) {
        struct timespec ms = {0, 10000000};
        sys6(SYS_nanosleep, (u64)&ms, 0, 0, 0, 0, 0);
        u64 got = 0;
        sys3(SYS_read, efd, &got, 8);
        quit(got == ~0UL - 1 ? 0 : 1);
    }
    value = 5;
    line("eventfd_write", sys3(SYS_write, efd, &value, 8));
    line("eventfd_reader_status", reap(child));
    value = 0;
    sys3(SYS_read, efd, &value, 8);
    line("eventfd_count", (i64)value);
    quit(0);
}
