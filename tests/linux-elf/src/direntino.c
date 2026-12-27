/* The inode numbers a directory listing gives are the ones `fstatat` gives for the same names. */
#include "common.h"

#define SYS_mkdirat 34
#define SYS_unlinkat 35
#define SYS_symlinkat 36
#define SYS_openat 56
#define SYS_close 57
#define SYS_getdents64 61
#define SYS_newfstatat 79
#define AT_FDCWD ((u64)-100)
#define AT_SYMLINK_NOFOLLOW 0x100
#define AT_REMOVEDIR 0x200
#define O_CREAT 0100
#define O_DIRECTORY 040000

#define DIR_PATH "/tmp/ounce-direntino"

static char ents[4096] __attribute__((aligned(8)));
static unsigned char st[128] __attribute__((aligned(8)));

static int same(const char *a, const char *b) {
    while (*a && *a == *b) a++, b++;
    return *a == *b;
}

/* the d_ino the listing gives `name`; 0 if the name is not in it */
static u64 listed(i64 len, const char *name) {
    for (i64 at = 0; at < len; at += *(unsigned short *)(ents + at + 16))
        if (same(ents + at + 19, name))
            return *(u64 *)(ents + at);
    return 0;
}

static u64 stated(i64 dir, const char *name) {
    if (sys6(SYS_newfstatat, dir, (u64)name, (u64)st, AT_SYMLINK_NOFOLLOW, 0, 0) != 0)
        return 0;
    return *(u64 *)(st + 8);
}

static void clean(void) {
    sys3(SYS_unlinkat, AT_FDCWD, DIR_PATH "/link", 0);
    sys3(SYS_unlinkat, AT_FDCWD, DIR_PATH "/file", 0);
    sys3(SYS_unlinkat, AT_FDCWD, DIR_PATH "/sub", AT_REMOVEDIR);
    sys3(SYS_unlinkat, AT_FDCWD, DIR_PATH, AT_REMOVEDIR);
}

void _start(void) {
    static const char *const names[] = {".", "..", "file", "sub", "link"};
    u64 ino[5];
    clean();
    sys3(SYS_mkdirat, AT_FDCWD, DIR_PATH, 0755);
    sys3(SYS_mkdirat, AT_FDCWD, DIR_PATH "/sub", 0755);
    sys3(SYS_close, sys6(SYS_openat, AT_FDCWD, (u64)DIR_PATH "/file", O_CREAT | 1, 0644, 0, 0), 0, 0);
    sys3(SYS_symlinkat, "file", AT_FDCWD, DIR_PATH "/link");

    i64 dir = sys6(SYS_openat, AT_FDCWD, (u64)DIR_PATH, O_DIRECTORY, 0, 0, 0);
    i64 len = sys3(SYS_getdents64, dir, ents, sizeof ents);
    for (int i = 0; i < 5; i++) {
        ino[i] = listed(len, names[i]);
        put(names[i]);
        put(ino[i] != 0 && ino[i] == stated(dir, names[i]) ? " same\n" : " differs\n");
    }
    put(ino[2] != ino[3] && ino[2] != ino[4] && ino[3] != ino[4] ? "entries differ\n" : "entries collide\n");
    clean();
    quit(0);
}
