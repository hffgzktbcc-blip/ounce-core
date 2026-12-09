/* A page of a file mapping that lies wholly past the end of the file raises SIGBUS (BUS_ADRERR);
 * the rest of the last file page reads as zero. */
#define _GNU_SOURCE
#include <fcntl.h>
#include <setjmp.h>
#include <signal.h>
#include <stdio.h>
#include <sys/mman.h>
#include <unistd.h>

static sigjmp_buf jb;
static volatile long code, off;
static volatile unsigned char *base;

static void on_fault(int sig, siginfo_t *si, void *uc) {
    (void)uc;
    code = si->si_code;
    off = (volatile unsigned char *)si->si_addr - base;
    siglongjmp(jb, sig);
}

static void store(const char *name, volatile unsigned char *p, long at) {
    base = p;
    code = off = 0;
    int sig = sigsetjmp(jb, 1);
    if (sig == 0)
        p[at] = 1;
    printf("%s: sig=%d code=%ld off=%ld\n", name, sig, code, off);
}

static void touch(const char *name, volatile unsigned char *p, long at) {
    base = p;
    code = off = 0;
    int sig = sigsetjmp(jb, 1);
    int val = -1;
    if (sig == 0)
        val = p[at];
    printf("%s: sig=%d code=%ld off=%ld val=%d\n", name, sig, code, off, val);
}

int main(void) {
    struct sigaction sa = {0};
    sa.sa_sigaction = on_fault;
    sa.sa_flags = SA_SIGINFO;
    sigaction(SIGBUS, &sa, 0);
    sigaction(SIGSEGV, &sa, 0);

    int fd = open("/tmp/mmap_eof", O_RDWR | O_CREAT | O_TRUNC, 0600);
    if (fd < 0 || write(fd, "ABCD", 4) != 4)
        return 1;
    unsigned char *s = mmap(0, 12288, PROT_READ, MAP_SHARED, fd, 0);
    unsigned char *v = mmap(0, 8192, PROT_READ | PROT_WRITE, MAP_PRIVATE, fd, 0);
    unsigned char *n = mmap(0, 8192, PROT_NONE, MAP_PRIVATE, fd, 0);
    unsigned char *o = mmap(0, 4096, PROT_READ, MAP_PRIVATE, fd, 4096);
    if (s == MAP_FAILED || v == MAP_FAILED || n == MAP_FAILED || o == MAP_FAILED)
        return 2;
    touch("head", s, 0);
    touch("tail", s, 4095);
    touch("past", s, 4096);
    touch("far", s, 8200);
    touch("private", v, 4100);
    touch("offset", o, 1);
    store("store-rw", v, 4096);
    store("store-ro", s, 4096);
    touch("none", n, 4096);
    if (mprotect(n, 8192, PROT_READ))
        return 3;
    touch("unprotected", n, 4096);
    if (mprotect(s, 12288, PROT_READ))
        return 4;
    touch("reprotect", s, 4096);
    printf("write=%zd\n", write(1, s + 4096, 1));
    if (munmap(s, 12288))
        return 5;
    touch("unmapped", s, 4096);
    fflush(stdout);
    signal(SIGBUS, SIG_DFL);
    return v[4096]; /* dies with SIGBUS */
}
