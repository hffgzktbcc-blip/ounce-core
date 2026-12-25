/* /dev/fd/N, /proc/self/fd/N and /dev/stdout: opening one opens what descriptor N refers to, anew. A shell's
 * <(command) depends on it. Every line is what Linux and qemu-aarch64 8.2.2 print, run with stdout a pipe. */
#include "common.h"

#define AT_FDCWD (-100)
#define SYS_dup3 24
#define SYS_faccessat 48
#define SYS_openat 56
#define SYS_close 57
#define SYS_pipe2 59
#define SYS_lseek 62
#define SYS_read 63
#define SYS_newfstatat 79
#define O_WRONLY 1
#define O_RDWR 2
#define O_CREAT 0100
#define O_EXCL 0200
#define O_TRUNC 01000
#define AT_SYMLINK_NOFOLLOW 0x100

static void line(const char *name, i64 v) {
    put(name);
    put("=");
    if (v < 0) {
        put("-");
    }
    putdec(v < 0 ? (u64)-v : (u64)v);
    put("\n");
}

static i64 open_(const char *path, int flags) {
    return sys6(SYS_openat, (u64)AT_FDCWD, (u64)path, flags, 0600, 0, 0);
}

/* "/dev/fd/N" with the given prefix, N below 100 */
static const char *fd_path(char *buf, const char *prefix, i64 fd) {
    u64 n = 0;
    while (prefix[n]) {
        buf[n] = prefix[n];
        n++;
    }
    if (fd >= 10) {
        buf[n++] = (char)('0' + fd / 10);
    }
    buf[n++] = (char)('0' + fd % 10);
    buf[n] = 0;
    return buf;
}

static void text(const char *name, i64 fd) {
    char b[32];
    i64 n = sys3(SYS_read, fd, b, sizeof b - 1);
    b[n > 0 ? n : 0] = 0;
    put(name);
    put("=");
    put(b);
    put("\n");
}

static unsigned mode_of(const char *path, int flags) {
    unsigned st[32];
    st[4] = 0;
    i64 r = sys6(SYS_newfstatat, (u64)AT_FDCWD, (u64)path, (u64)st, flags, 0, 0);
    return r < 0 ? (unsigned)-r : st[4] & 0170000;
}

void _start(void) {
    char p[32];
    int fds[2];
    line("pipe", sys3(SYS_pipe2, fds, 0, 0));

    i64 r = open_(fd_path(p, "/dev/fd/", fds[0]), 0);
    line("reopened_read_end", r > fds[1]);
    sys3(SYS_write, fds[1], "through", 7);
    text("read", r);
    line("close", sys3(SYS_close, r, 0, 0));

    i64 w = open_(fd_path(p, "/proc/self/fd/", fds[1]), O_WRONLY | O_CREAT | O_TRUNC);
    line("reopened_write_end", w > fds[1]);
    line("write", sys3(SYS_write, w, "back", 4));
    text("read", fds[0]);
    line("read_end_not_writable", sys3(SYS_write, open_(fd_path(p, "/dev/fd/", fds[0]), 0), "x", 1));
    line("exclusive", open_(fd_path(p, "/dev/fd/", fds[0]), O_CREAT | O_EXCL | O_WRONLY));

    line("stat_is_fifo", mode_of(fd_path(p, "/dev/fd/", fds[0]), 0) == 010000);
    line("lstat_is_link", mode_of(fd_path(p, "/proc/self/fd/", fds[0]), AT_SYMLINK_NOFOLLOW) == 0120000);
    line("access", sys6(SYS_faccessat, (u64)AT_FDCWD, (u64)fd_path(p, "/dev/fd/", fds[0]), 4, 0, 0, 0));

    i64 f = open_("/tmp/devfd", O_RDWR | O_CREAT | O_TRUNC);
    sys3(SYS_write, f, "abcdef", 6);
    i64 again = open_(fd_path(p, "/dev/fd/", f), 0);
    text("file_from_start", again);
    line("offsets_apart", sys3(SYS_lseek, f, 0, 1));
    open_(fd_path(p, "/dev/fd/", f), O_WRONLY | O_TRUNC);
    line("truncated_size", sys3(SYS_lseek, f, 0, 2));

    line("not_open", open_("/dev/fd/99", 0));
    line("not_open_stat", mode_of("/proc/self/fd/99", 0));

    i64 out = open_("/dev/stdout", O_WRONLY);
    line("stdout_opened", out > 2);
    sys3(SYS_write, out, "through /dev/stdout\n", 20);
    /* descriptor 2 pointed at our own pipe: what the caller gave as stderr may be a socket, which does not open */
    line("dup_to_stderr", sys3(SYS_dup3, fds[1], 2, 0));
    i64 err = open_("/dev/stderr", O_WRONLY);
    line("stderr_opened", err > 2);
    sys3(SYS_write, err, "aimed", 5);
    text("read", fds[0]);
    quit(0);
}
