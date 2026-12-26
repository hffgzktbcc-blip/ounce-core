/* File dates: a file already on disk keeps its date, a new one is dated now, and a write, a truncate, a touch or a
 * directory entry change moves it. argv[1] is a file whose date was set to 1000000000. Every line is what Linux and
 * qemu-aarch64 8.2.2 print. */
#include "common.h"

#define SYS_mkdirat 34
#define SYS_unlinkat 35
#define SYS_fchmodat 53
#define SYS_openat 56
#define SYS_close 57
#define SYS_read 63
#define SYS_ftruncate 46
#define SYS_newfstatat 79
#define SYS_fstat 80
#define SYS_utimensat 88
#define SYS_nanosleep 101
#define SYS_clock_gettime 113
#define SYS_statx 291
#define AT_FDCWD ((u64)-100)
#define AT_REMOVEDIR 0x200
#define O_RDWR 2
#define O_CREAT 0100
#define O_TRUNC 01000

#define NEW "/tmp/ounce-filetimes-new"
#define DIR "/tmp/ounce-filetimes-dir"
#define ENTRY "/tmp/ounce-filetimes-dir/entry"

struct timespec {
    i64 sec, nsec;
};
struct stamps {
    struct timespec atime, mtime, ctime;
};

static i64 raw[32];

static struct stamps from_stat(void) {
    struct stamps s = {{raw[9], raw[10]}, {raw[11], raw[12]}, {raw[13], raw[14]}};
    return s;
}

static struct stamps at(const char *path) {
    sys6(SYS_newfstatat, AT_FDCWD, (u64)path, (u64)raw, 0, 0, 0);
    return from_stat();
}

static int later(struct timespec a, struct timespec b) {
    return a.sec > b.sec || (a.sec == b.sec && a.nsec > b.nsec);
}

static int same(struct timespec a, struct timespec b) { return a.sec == b.sec && a.nsec == b.nsec; }

static int near_now(struct timespec t) {
    struct timespec now;
    sys3(SYS_clock_gettime, 0, &now, 0);
    return now.sec - t.sec >= -5 && now.sec - t.sec <= 5;
}

static void pause_50ms(void) {
    struct timespec t = {0, 50000000};
    sys3(SYS_nanosleep, &t, 0, 0);
}

static void line(const char *name, u64 v) {
    put(name);
    put("=");
    putdec(v);
    put("\n");
}

static i64 create(const char *path) {
    return sys6(SYS_openat, AT_FDCWD, (u64)path, O_RDWR | O_CREAT | O_TRUNC, 0644, 0, 0);
}

void __attribute__((naked)) _start(void) {
    __asm__ volatile("mov x0, sp\n bl cmain");
}

void cmain(u64 *sp) {
    const char *old = (const char *)sp[2];
    struct stamps root = at(old);
    line("root_mtime", (u64)root.mtime.sec);

    i64 x[32];
    for (int i = 0; i < 32; i++) x[i] = 0;
    sys6(SYS_statx, AT_FDCWD, (u64)old, 0, 0x7ff, (u64)x, 0);
    line("statx_agrees", x[0x70 / 8] == root.mtime.sec);
    i64 fd = sys6(SYS_openat, AT_FDCWD, (u64)old, 0, 0, 0, 0);
    sys3(SYS_fstat, fd, raw, 0);
    line("fstat_agrees", same(from_stat().mtime, root.mtime));
    sys3(SYS_close, fd, 0, 0);

    fd = create(NEW);
    sys3(SYS_write, fd, "ab", 2);
    struct stamps made = at(NEW);
    line("new_file_is_dated_now", near_now(made.mtime));
    line("new_file_is_newer", later(made.mtime, root.mtime));

    pause_50ms();
    char byte = 0;
    i64 reader = sys6(SYS_openat, AT_FDCWD, (u64)NEW, 0, 0, 0, 0);
    sys3(SYS_read, reader, &byte, 1);
    sys3(SYS_close, reader, 0, 0);
    line("read_keeps_date", byte == 'a' && same(at(NEW).mtime, made.mtime));
    sys3(SYS_write, fd, "cd", 2);
    struct stamps written = at(NEW);
    line("write_moves_date", later(written.mtime, made.mtime));

    pause_50ms();
    sys3(SYS_ftruncate, fd, 1, 0);
    struct stamps cut = at(NEW);
    line("truncate_moves_date", later(cut.mtime, written.mtime));

    pause_50ms();
    sys3(SYS_fchmodat, AT_FDCWD, NEW, 0600);
    struct stamps moded = at(NEW);
    line("chmod_keeps_mtime", same(moded.mtime, cut.mtime));
    line("chmod_moves_ctime", later(moded.ctime, cut.ctime));

    struct timespec given[2] = {{1234567890, 5}, {1234567891, 7}};
    sys6(SYS_utimensat, AT_FDCWD, (u64)NEW, (u64)given, 0, 0, 0);
    struct stamps set = at(NEW);
    line("set_date_kept", same(set.atime, given[0]) && same(set.mtime, given[1]));
    sys6(SYS_utimensat, AT_FDCWD, (u64)NEW, 0, 0, 0, 0);
    line("touch_is_dated_now", near_now(at(NEW).mtime));

    sys3(SYS_mkdirat, AT_FDCWD, DIR, 0755);
    struct timespec empty = at(DIR).mtime;
    pause_50ms();
    sys3(SYS_close, create(ENTRY), 0, 0);
    struct timespec added = at(DIR).mtime;
    line("new_entry_moves_dir_date", later(added, empty));
    pause_50ms();
    sys3(SYS_unlinkat, AT_FDCWD, ENTRY, 0);
    line("removed_entry_moves_dir_date", later(at(DIR).mtime, added));

    sys3(SYS_unlinkat, AT_FDCWD, DIR, AT_REMOVEDIR);
    sys3(SYS_unlinkat, AT_FDCWD, NEW, 0);
    quit(0);
}
