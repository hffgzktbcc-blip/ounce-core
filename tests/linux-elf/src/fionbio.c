/* ioctl's descriptor requests: FIONBIO sets and clears O_NONBLOCK, and FIOCLEX and FIONCLEX the close-on-exec flag.
 * Python's socket.setblocking, and so asyncio, uses FIONBIO. Every line is what Linux and qemu-aarch64 8.2.2 print. */
#include "common.h"

#define SYS_dup 23
#define SYS_fcntl 25
#define SYS_ioctl 29
#define SYS_openat 56
#define SYS_close 57
#define SYS_pipe2 59
#define SYS_read 63
#define SYS_socketpair 199

#define FIONCLEX 0x5450
#define FIOCLEX 0x5451
#define FIONBIO 0x5421
#define TCGETS 0x5401
#define O_NONBLOCK 04000

static void line(const char *name, i64 v) {
    put(name);
    put("=");
    if (v < 0) {
        put("-");
    }
    putdec(v < 0 ? (u64)-v : (u64)v);
    put("\n");
}

static i64 io(int fd, u64 request, const void *arg) { return sys3(SYS_ioctl, (u64)fd, request, (u64)arg); }
static i64 nonblock(int fd) { return (sys3(SYS_fcntl, (u64)fd, 3, 0) & O_NONBLOCK) != 0; }
static i64 cloexec(int fd) { return sys3(SYS_fcntl, (u64)fd, 1, 0); }

static const int on = 1, off = 0, any = -7;

static void check(const char *name, int fd) {
    char byte;
    put(name);
    line(" on", io(fd, FIONBIO, &on));
    line("  nonblocking", nonblock(fd));
    int other = (int)sys3(SYS_dup, (u64)fd, 0, 0);
    line("  the_copy_too", nonblock(other));
    line("  off_through_the_copy", io(other, FIONBIO, &off));
    line("  nonblocking", nonblock(fd));
    line("  any_value_is_on", io(fd, FIONBIO, &any));
    line("  nonblocking", nonblock(fd));
    line("  empty_read", sys3(SYS_read, (u64)fd, (u64)&byte, 1));
    line("  fioclex", io(fd, FIOCLEX, 0));
    line("  cloexec", cloexec(fd));
    line("  the_copy_keeps_its_own", cloexec(other));
    line("  fionclex", io(fd, FIONCLEX, 0));
    line("  cloexec", cloexec(fd));
    line("  bad_pointer", io(fd, FIONBIO, (const void *)8));
    line("  still_nonblocking", nonblock(fd));
    line("  not_a_terminal", io(fd, TCGETS, 0));
    sys3(SYS_close, (u64)other, 0, 0);
}

void _start(void) {
    int pipe_ends[2], sockets[2];
    sys3(SYS_pipe2, (u64)pipe_ends, 0, 0);
    sys6(SYS_socketpair, 1, 1, 0, (u64)sockets, 0, 0);
    check("pipe", pipe_ends[0]);
    check("socket", sockets[0]);
    int null = (int)sys6(SYS_openat, (u64)-100, (u64) "/dev/null", 0, 0, 0, 0);
    line("dev_null on", io(null, FIONBIO, &on));
    line("  nonblocking", nonblock(null));
    sys3(SYS_close, (u64)null, 0, 0);
    line("closed_fionbio", io(null, FIONBIO, &on));
    line("closed_fioclex", io(null, FIOCLEX, 0));
    quit(0);
}
