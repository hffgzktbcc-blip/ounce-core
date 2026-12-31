// System V shared memory probe: every line must match what real Linux printed.
// Printed by a native build run as an ordinary user, since root passes the permission checks.
//   zig cc -target aarch64-linux-musl -static -O1 -s sysvshm.c -o ../bin/sysvshm.elf
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ipc.h>
#include <sys/mman.h>
#include <sys/shm.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <unistd.h>

#define KEY 0x6f756e63
#ifndef SHM_HUGETLB
#define SHM_HUGETLB 04000
#endif

static int fails(const char *what, long r) {
    int e = errno;
    printf("%s: %s %d\n", what, r == -1 ? "errno" : "ok", r == -1 ? e : 0);
    return r == -1;
}

static void stat_line(const char *what, int id) {
    struct shmid_ds d;
    memset(&d, 0, sizeof d);
    if (shmctl(id, IPC_STAT, &d) == -1) { printf("%s: errno %d\n", what, errno); return; }
    printf("%s: size %zu nattch %lu mode 0%o own-uid %d creator-is-me %d last-is-me %d key %s\n", what,
           (size_t)d.shm_segsz, (unsigned long)d.shm_nattch, (unsigned)d.shm_perm.mode, d.shm_perm.uid == getuid(),
           d.shm_cpid == getpid(), d.shm_lpid == getpid(), d.shm_perm.__key == KEY ? "kept" : d.shm_perm.__key == 0 ? "private" : "other");
}

static int child(void (*body)(void)) {
    fflush(stdout);
    pid_t p = fork();
    if (p == 0) { body(); fflush(stdout); _exit(0); }
    int w = 0;
    waitpid(p, &w, 0);
    return w;
}

static int id;
static char *at;

static void in_child(void) {
    stat_line("child: inherited", id);
    printf("child: reads %s\n", at);
    strcpy(at, "from the child");
}

static void write_read_only(void) {
    shmdt(at);
    char *r = shmat(id, 0, SHM_RDONLY);
    printf("child: read-only reads %s\n", r);
    fails("child: making it writable", mprotect(r, 4096, PROT_READ | PROT_WRITE));
    // the kernel may not write there either
    int fd[2];
    if (pipe(fd) || write(fd[1], "x", 1) != 1) return;
    fails("child: reading a pipe into it", read(fd[0], r, 1));
}

static void makes_one(void) {
    int made = shmget(KEY + 1, 64, IPC_CREAT | IPC_EXCL | 0600);
    char *m = shmat(made, 0, 0);
    strcpy(m, "left by a child that exited");
}

static void attaches_removed(void) {
    shmdt(at);
    char *late = shmat(id, 0, 0);
    fails("removed: can still attach", (long)late);
    printf("removed: and reads %s\n", late);
}

int main(int argc, char **argv) {
    setvbuf(stdout, 0, _IOLBF, 0);
    if (argc > 2) {
        int kept = atoi(argv[2]);
        stat_line("after exec: the removed one", atoi(argv[1]));
        stat_line("after exec: the other", kept);
        char *k = shmat(kept, 0, 0);
        printf("after exec: reads %s\n", k);
        shmdt(k);
        shmctl(kept, IPC_RMID, 0);
        return 0;
    }
    for (int k = 0; k < 3; k++) {
        int old = shmget(KEY + k, 0, 0);
        if (old != -1) shmctl(old, IPC_RMID, 0);
    }

    fails("get: absent key", shmget(KEY, 100, 0600));
    fails("get: size zero", shmget(KEY, 0, IPC_CREAT | 0600));
    id = shmget(KEY, 5000, IPC_CREAT | IPC_EXCL | 0600);
    fails("get: create", id == -1 ? -1 : 0);
    fails("get: create again, exclusive", shmget(KEY, 5000, IPC_CREAT | IPC_EXCL | 0600));
    printf("get: create again is the same %d\n", shmget(KEY, 5000, IPC_CREAT | 0600) == id);
    printf("get: smaller size is the same %d\n", shmget(KEY, 10, 0) == id);
    fails("get: larger size", shmget(KEY, 9000, 0));
    stat_line("stat: new", id);

    at = shmat(id, 0, 0);
    fails("attach", at == (char *)-1 ? -1 : 0);
    printf("attach: page aligned %d zeroed %d\n", ((long)at & 4095) == 0, at[0] == 0 && at[8191] == 0);
    strcpy(at, "from the parent");
    stat_line("stat: attached", id);
    fails("detach", shmdt(at));
    fails("detach: the same again", shmdt(at));
    stat_line("stat: detached", id);
    at = shmat(id, 0, 0);
    printf("attach again: reads %s\n", at);
    fails("detach: inside a mapping", shmdt(at + 4096));
    fails("detach: unaligned", shmdt(at + 1));

    int w = child(in_child);
    printf("child: exit %d\n", w);
    printf("parent: reads %s\n", at);
    stat_line("stat: child gone", id);
    w = child(write_read_only);
    printf("child: exit %d\n", w);
    child(makes_one);
    int made = shmget(KEY + 1, 0, 0);
    char *m = shmat(made, 0, 0);
    printf("parent: reads %s\n", m);
    stat_line("stat: made by the child", made);
    shmdt(m);
    shmctl(made, IPC_RMID, 0);

    shmdt(at);
    fails("attach: bad id", (long)shmat(id + 12345, 0, 0));
    char *hole = mmap(0, 16384, PROT_NONE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    fails("attach: over a mapping", (long)shmat(id, hole, 0));
    munmap(hole, 16384);
    fails("attach: unaligned address", (long)shmat(id, hole + 1, 0));
    fails("attach: no address to remap", (long)shmat(id, 0, SHM_REMAP));
    char *there = shmat(id, hole, 0);
    printf("attach: at a free address %d\n", there == hole);
    shmdt(there);
    there = shmat(id, hole + 5, SHM_RND);
    printf("attach: rounded down %d\n", there == hole);
    shmdt(there);
    at = shmat(id, 0, 0);
    there = shmat(id, at, SHM_REMAP);
    printf("attach: remapped over itself %d reads %s\n", there == at, there);
    stat_line("stat: after remap", id);
    fails("control: bad command", shmctl(id, 999, 0));
    fails("control: bad id", shmctl(id + 12345, IPC_RMID, 0));
    struct shmid_ds d;
    shmctl(id, IPC_STAT, &d);
    d.shm_perm.mode = 0640;
    fails("control: set mode", shmctl(id, IPC_SET, &d));
    stat_line("stat: mode set", id);

    fails("remove: while attached", shmctl(id, IPC_RMID, 0));
    stat_line("removed: still there", id);
    fails("removed: key is free", shmget(KEY, 100, 0));
    printf("removed: bytes remain %s\n", at);
    child(attaches_removed);
    int other = shmget(KEY, 100, IPC_CREAT | IPC_EXCL | 0600);
    printf("removed: key makes a new one %d\n", other != -1 && other != id);
    shmctl(other, IPC_RMID, 0);
    stat_line("removed: unattached one is gone", other);
    fails("detach: last", shmdt(at));
    stat_line("removed: after last detach", id);

    // two attaches that start at one address: shmdt takes the lower one only
    int big = shmget(IPC_PRIVATE, 4 * 4096, 0600), one = shmget(IPC_PRIVATE, 4096, 0600);
    char *x = shmat(big, 0, 0);
    munmap(x, 4096);
    char *y = shmat(one, x, 0);
    printf("same base: attached %d\n", y == x);
    fails("same base: detach", shmdt(x));
    stat_line("same base: the lower one", one);
    stat_line("same base: the one behind", big);
    fails("same base: detach again", shmdt(x));
    stat_line("same base: the one behind after", big);
    shmctl(big, IPC_RMID, 0);
    shmctl(one, IPC_RMID, 0);

    int no_exec = shmget(IPC_PRIVATE, 4096, 0600), may_exec = shmget(IPC_PRIVATE, 4096, 0700);
    fails("execute: a segment without the bit", (long)shmat(no_exec, 0, SHM_EXEC));
    fails("execute: a segment with it", shmat(may_exec, 0, SHM_EXEC) == (void *)-1 ? -1 : 0);
    shmctl(no_exec, IPC_RMID, 0);
    shmctl(may_exec, IPC_RMID, 0);

    int low = shmget(KEY + 2, 4096, IPC_CREAT | 0400);
    fails("mode: attach for writing", (long)shmat(low, 0, 0));
    char *ro = shmat(low, 0, SHM_RDONLY);
    fails("mode: attach for reading", ro == (char *)-1 ? -1 : 0);
    fails("mode: get asking to write", shmget(KEY + 2, 0, 0600));
    fails("mode: get too large, asking to write", shmget(KEY + 2, 9000, 0600));
    // mprotect checks its arguments before the attach; musl rounds them, so ask the kernel
    fails("read-only: protect nothing", syscall(SYS_mprotect, ro, 0L, PROT_READ | PROT_WRITE));
    fails("read-only: protect unaligned", syscall(SYS_mprotect, ro + 1, 4096L, PROT_READ | PROT_WRITE));
    fails("read-only: protect for writing", syscall(SYS_mprotect, ro, 4096L, PROT_READ | PROT_WRITE));
    shmdt(ro);
    shmctl(low, IPC_RMID, 0);
    fails("huge pages: an ordinary user", shmget(IPC_PRIVATE, 4096, 0600 | SHM_HUGETLB));

    int p = shmget(IPC_PRIVATE, 4096, 0600);
    int q = shmget(IPC_PRIVATE, 4096, 0600);
    printf("private: two differ %d\n", p != -1 && q != -1 && p != q);
    stat_line("private: stat", p);
    shmctl(q, IPC_RMID, 0);
    shmat(p, 0, 0);
    shmctl(p, IPC_RMID, 0);
    stat_line("exec: before", p);
    int kept = shmget(IPC_PRIVATE, 4096, 0600);
    char *k = shmat(kept, 0, 0);
    strcpy(k, "written before exec");
    char num[16], num2[16];
    snprintf(num, sizeof num, "%d", p);
    snprintf(num2, sizeof num2, "%d", kept);
    // run a copy of this program from the scratch area
    char image[1 << 16];
    int from = open("/proc/self/exe", O_RDONLY), to = open("/tmp/sysvshm.again", O_WRONLY | O_CREAT | O_TRUNC, 0700);
    for (ssize_t n; (n = read(from, image, sizeof image)) > 0;)
        if (write(to, image, n) != n) return 1;
    close(from);
    close(to);
    execl("/tmp/sysvshm.again", argv[0], num, num2, (char *)0);
    fails("exec", -1);
    return 0;
}
