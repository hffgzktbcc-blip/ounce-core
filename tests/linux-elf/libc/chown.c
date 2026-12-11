// chown(), fchown(), lchown() and fchownat() as an ordinary (not root) user. Built outside build.sh because it
// needs a C library:
//   zig cc -target aarch64-linux-musl -O2 -static -s chown.c -o ../bin/chown.elf
// ../chown.expected is its stdout on real arm64 Linux as uid and gid 1000 (docker run --user 1000:1000).
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <unistd.h>

#define SHOW(name, call) do { errno = 0; long r = (call); printf("%s = %ld %d\n", name, r, r < 0 ? errno : 0); } while (0)

static void stat_line(const char *when, const char *path) {
    struct stat s;
    if (lstat(path, &s)) { printf("%s: stat errno %d\n", when, errno); return; }
    printf("%s: uid %u gid %u mode %o\n", when, s.st_uid, s.st_gid, s.st_mode & 07777);
}

static void make(const char *path, int mode) {
    int fd = open(path, O_CREAT | O_RDWR | O_TRUNC, 0600);
    close(fd);
    chmod(path, mode);
}

int main(void) {
    const char *f = "/tmp/chown_f", *l = "/tmp/chown_l", *d = "/tmp/chown_d";
    unlink(f); unlink(l); rmdir(d);
    make(f, 0644);
    symlink(f, l);
    mkdir(d, 0755);
    int fd = open(f, O_RDONLY), dirfd = open("/tmp", O_RDONLY | O_DIRECTORY);

    SHOW("chown own ids", chown(f, 1000, 1000));
    SHOW("chown -1 -1", chown(f, -1, -1));
    SHOW("chown uid only", chown(f, 1000, -1));
    SHOW("chown to root", chown(f, 0, -1));
    SHOW("chown to other group", chown(f, -1, 4242));
    SHOW("chown to other user", chown(f, 4242, 4242));
    stat_line("after", f);
    SHOW("fchown own ids", fchown(fd, 1000, 1000));
    SHOW("fchown to root", fchown(fd, 0, 0));
    SHOW("fchown bad fd", fchown(999, -1, -1));
    SHOW("lchown the link", lchown(l, 1000, 1000));
    SHOW("lchown the link to root", lchown(l, 0, 0));
    SHOW("chown through the link", chown(l, -1, 1000));
    SHOW("chown missing", chown("/tmp/chown_none", -1, -1));
    SHOW("chown missing to root", chown("/tmp/chown_none", 0, 0));
    SHOW("chown empty path", chown("", -1, -1));
    SHOW("chown file as dir", chown("/tmp/chown_f/", -1, -1));
    SHOW("chown null path", syscall(SYS_fchownat, AT_FDCWD, NULL, -1, -1, 0));
    SHOW("fchownat relative", fchownat(dirfd, "chown_f", 1000, 1000, 0));
    SHOW("fchownat bad dirfd", fchownat(999, "chown_f", -1, -1, 0));
    SHOW("fchownat empty path on fd", fchownat(fd, "", -1, -1, AT_EMPTY_PATH));
    SHOW("fchownat empty path to root", fchownat(fd, "", 0, 0, AT_EMPTY_PATH));
    SHOW("fchownat empty path no flag", fchownat(fd, "", -1, -1, 0));
    SHOW("fchownat bad flag", fchownat(dirfd, "chown_f", -1, -1, 0x4));

    // changing owner removes the set-user-ID bit, and set-group-ID when the group may execute
    int modes[] = {04755, 02755, 06755, 02644, 01755};
    for (int i = 0; i < 5; i++) {
        char when[32];
        chmod(f, modes[i]);
        chown(f, -1, -1);
        snprintf(when, sizeof when, "chown on %o", modes[i]);
        stat_line(when, f);
        chmod(f, modes[i]);
        fchown(fd, 1000, 1000);
        snprintf(when, sizeof when, "fchown on %o", modes[i]);
        stat_line(when, f);
    }
    chmod(f, 06755);
    chown(f, 0, 0);
    stat_line("refused chown on 6755", f);
    chmod(d, 06755);
    SHOW("chown a directory", chown(d, -1, -1));
    stat_line("directory", d);
    stat_line("link", l);

    int p[2];
    pipe(p);
    SHOW("fchown pipe", fchown(p[1], -1, -1));
    SHOW("fchown pipe to root", fchown(p[1], 0, 0));
    unlink(f); unlink(l); rmdir(d);
    return 0;
}
