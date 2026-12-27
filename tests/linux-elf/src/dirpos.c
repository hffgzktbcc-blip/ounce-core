/* Listing a directory while deleting from it, as `rm` does: every name still there is listed, none twice, and the
 * directory ends up empty. Also the position: seeking back to a `d_off` reads the same name again. */
#include "common.h"

#define SYS_mkdirat 34
#define SYS_unlinkat 35
#define SYS_openat 56
#define SYS_close 57
#define SYS_getdents64 61
#define SYS_lseek 62
#define AT_FDCWD ((u64)-100)
#define AT_REMOVEDIR 0x200
#define O_CREAT 0100
#define O_DIRECTORY 040000

#define DIR_PATH "/tmp/ounce-dirpos"
#define FILES 300

static char ents[256] __attribute__((aligned(8)));
static unsigned char seen[FILES];

/* "fNNN" for 0 <= n < 1000 */
static const char *name_of(int n) {
    static char name[5];
    name[0] = 'f';
    name[1] = '0' + n / 100;
    name[2] = '0' + n / 10 % 10;
    name[3] = '0' + n % 10;
    name[4] = 0;
    return name;
}

static int number_of(const char *name) {
    if (name[0] != 'f')
        return -1;
    return (name[1] - '0') * 100 + (name[2] - '0') * 10 + (name[3] - '0');
}

static void line(const char *what, u64 v) {
    put(what);
    put(" ");
    putdec(v);
    put("\n");
}

void _start(void) {
    u64 made = 0, removed = 0, twice = 0;
    sys3(SYS_mkdirat, AT_FDCWD, DIR_PATH, 0755);
    i64 dir = sys6(SYS_openat, AT_FDCWD, (u64)DIR_PATH, O_DIRECTORY, 0, 0, 0);
    for (int i = 0; i < FILES; i++) {
        i64 fd = sys6(SYS_openat, dir, (u64)name_of(i), O_CREAT | 1, 0644, 0, 0);
        if (fd >= 0)
            made++, sys3(SYS_close, fd, 0, 0);
    }
    line("made", made);

    /* the position of the second entry read, and the name that follows it */
    i64 len = sys3(SYS_getdents64, dir, ents, sizeof ents);
    u64 second = *(unsigned short *)(ents + 16);
    u64 after = *(u64 *)(ents + second + 8);
    u64 third = second + *(unsigned short *)(ents + second + 16);
    char want[8];
    for (int i = 0; i < 8; i++)
        want[i] = ents[third + 19 + i];
    sys3(SYS_lseek, dir, after, 0);
    len = sys3(SYS_getdents64, dir, ents, sizeof ents);
    int again = len > 0;
    for (int i = 0; again && (i == 0 || want[i - 1]); i++)
        again = ents[19 + i] == want[i];
    line("seek back reads the same name", again);

    sys3(SYS_lseek, dir, 0, 0);
    while ((len = sys3(SYS_getdents64, dir, ents, sizeof ents)) > 0) {
        for (i64 at = 0; at < len; at += *(unsigned short *)(ents + at + 16)) {
            int n = number_of(ents + at + 19);
            if (n < 0)
                continue;
            if (seen[n])
                twice++;
            seen[n] = 1;
            if (sys3(SYS_unlinkat, dir, ents + at + 19, 0) == 0)
                removed++;
        }
    }
    line("removed", removed);
    line("listed twice", twice);
    line("directory removed", sys3(SYS_unlinkat, AT_FDCWD, DIR_PATH, AT_REMOVEDIR) == 0);
    quit(0);
}
