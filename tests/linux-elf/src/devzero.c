/* /dev/zero: a read is zeros of the length asked for, a write is discarded, seeking answers 0, and it is the
 * character device 1:5. Every line is what Linux and qemu-aarch64 8.2.2 print. */
#include "common.h"

#define AT_FDCWD (-100)
#define SYS_dup 23
#define SYS_openat 56
#define SYS_close 57
#define SYS_lseek 62
#define SYS_read 63
#define SYS_readv 65
#define SYS_pread64 67
#define SYS_newfstatat 79
#define SYS_fstat 80
#define O_RDWR 2
#define O_DIRECTORY 040000

struct iovec {
    void *base;
    u64 len;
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

static unsigned char buf[8192];
static long filled(void) {
    long zeros = 0;
    for (u64 i = 0; i < sizeof buf; i++) {
        zeros += buf[i] == 0;
    }
    return zeros;
}
static void dirty(void) {
    for (u64 i = 0; i < sizeof buf; i++) {
        buf[i] = 0x5a;
    }
}
/* struct stat: st_mode at byte 16, st_rdev at byte 32 */
static unsigned int st[32];

void _start(void) {
    i64 fd = sys6(SYS_openat, AT_FDCWD, (u64)"/dev/zero", O_RDWR, 0, 0, 0);
    line("opened", fd >= 0);
    line("not_a_directory", sys6(SYS_openat, AT_FDCWD, (u64)"/dev/zero", O_DIRECTORY, 0, 0, 0));

    dirty();
    line("read", sys3(SYS_read, fd, buf, 5000));
    line("zeros_after_read", filled());
    dirty();
    struct iovec v[2] = {{buf, 100}, {buf + 4000, 200}};
    line("readv", sys3(SYS_readv, fd, v, 2));
    line("zeros_after_readv", filled());
    dirty();
    line("pread", sys6(SYS_pread64, (u64)fd, (u64)buf, 7, 12345, 0, 0));
    line("zeros_after_pread", filled());

    line("write", sys3(SYS_write, fd, buf, 8192));
    line("seek_set", sys3(SYS_lseek, fd, 100, 0));
    line("seek_cur", sys3(SYS_lseek, fd, 0, 1));
    line("seek_end", sys3(SYS_lseek, fd, 0, 2));

    line("fstat", sys3(SYS_fstat, fd, st, 0));
    line("is_char_device", (st[4] & 0170000) == 020000);
    line("mode", st[4] & 0777);
    line("rdev", st[8]);
    line("stat", sys6(SYS_newfstatat, AT_FDCWD, (u64)"/dev/zero", (u64)st, 0, 0, 0));
    line("rdev_by_path", st[8]);
    quit(0);
}
