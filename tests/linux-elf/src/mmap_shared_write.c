/* Stores to a writable MAP_SHARED file mapping reach the file, and file writes reach the mapping.
 * With an argument, does one thing ounce-core cannot keep coherent and must stop on. */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>

#define PG 4096

static int err(long r) { return r < 0 ? errno : 0; }

static const char *at(int fd, long off) {
    static char b[16];
    memset(b, 0, sizeof b);
    if (pread(fd, b, 4, off) < 0) return "ERR";
    return b;
}

int main(int argc, char **argv) {
    setvbuf(stdout, 0, _IONBF, 0);
    int fd = open("/tmp/oz_shared", O_CREAT | O_RDWR | O_TRUNC, 0644);
    if (fd < 0 || ftruncate(fd, 2 * PG + 100)) return 1;
    char *p = mmap(0, 3 * PG, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    if (p == MAP_FAILED) return 2;

    if (argc > 1) {
        if (!strcmp(argv[1], "grow")) ftruncate(fd, 4 * PG);
        if (!strcmp(argv[1], "shrink")) ftruncate(fd, PG);
        if (!strcmp(argv[1], "twice")) mmap(0, PG, PROT_READ, MAP_PRIVATE, fd, 0);
        if (!strcmp(argv[1], "mremap")) mremap(p, 3 * PG, PG, 0);
        if (!strcmp(argv[1], "protect")) {
            munmap(p, 3 * PG);
            char *r = mmap(0, PG, PROT_READ, MAP_SHARED, fd, 0);
            mmap(0, PG, PROT_READ, MAP_PRIVATE, fd, 0);
            mprotect(r, PG, PROT_READ | PROT_WRITE);
        }
        puts("not stopped");
        return 0;
    }

    memcpy(p + 5, "abcd", 4);
    printf("store->pread=%s\n", at(fd, 5));
    if (pwrite(fd, "wxyz", 4, PG) != 4) return 3;
    printf("pwrite->load=%.4s\n", p + PG);

    printf("msync=%d", err(msync(p, 3 * PG, MS_SYNC)));
    printf(" async=%d", err(msync(p, PG, MS_ASYNC | MS_INVALIDATE)));
    printf(" unaligned=%d", err(msync(p + 1, PG, MS_SYNC)));
    printf(" flags=%d", err(msync(p, PG, MS_SYNC | MS_ASYNC)));
    printf(" empty=%d\n", err(msync(p, 0, MS_SYNC)));

    /* the tail of the last file page is memory only */
    p[2 * PG + 200] = 'T';
    printf("tail: len=%ld load=%c\n", (long)lseek(fd, 0, SEEK_END), p[2 * PG + 200]);

    /* the kernel storing into the mapping is a store too */
    int pipefd[2];
    if (pipe(pipefd) || write(pipefd[1], "PIPE", 4) != 4) return 4;
    if (read(pipefd[0], p + 40, 4) != 4) return 5;
    printf("kernel-store->pread=%s\n", at(fd, 40));

    p[7] = 'Q';
    if (write(pipefd[1], p + 5, 4) != 4) return 6;
    char b[8] = {0};
    if (read(pipefd[0], b, 4) != 4) return 7;
    printf("store->write(pipe)=%s\n", b);

    if (mprotect(p, PG, PROT_NONE)) return 8;
    if (pwrite(fd, "none", 4, 100) != 4) return 9;
    if (mprotect(p, PG, PROT_READ)) return 10;
    printf("none->read=%.4s\n", p + 100);

    /* unmap the first page; the second stays coherent */
    if (mprotect(p, PG, PROT_READ | PROT_WRITE)) return 11;
    p[200] = 'm';
    p[200] = 'M';
    if (munmap(p, PG)) return 12;
    printf("munmap->pread=%s\n", at(fd, 200));
    p[PG + 8] = 'S';
    printf("rest->pread=%s\n", at(fd, PG + 8));
    p[PG + 9] = 'U';
    if (munmap(p + PG, 2 * PG)) return 13;
    printf("after=%s\n", at(fd, PG + 8));
    close(fd);

    /* read-only shared mapping of a writable descriptor, made writable later; fd closed first */
    fd = open("/tmp/oz_shared", O_RDWR);
    char *q = mmap(0, PG, PROT_READ, MAP_SHARED, fd, 0);
    if (q == MAP_FAILED) return 14;
    int rd = open("/tmp/oz_shared", O_RDONLY);
    close(fd);
    if (mprotect(q, PG, PROT_READ | PROT_WRITE)) return 15;
    memcpy(q + 300, "late", 4);
    printf("mprotect->pread=%s\n", at(rd, 300));
    char *h = mmap(0, 2 * PG, PROT_READ, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (h == MAP_FAILED || munmap(h + PG, PG)) return 16;
    printf("msync-anon=%d", err(msync(h, PG, MS_SYNC)));
    printf(" msync-hole=%d\n", err(msync(h, 2 * PG, MS_SYNC)));

    unlink("/tmp/oz_shared");
    close(rd);
    q[0] = 'z';
    printf("unlinked msync=%d load=%c\n", err(msync(q, PG, MS_SYNC)), q[0]);
    return 0;
}
