// Does a store-exclusive with an open monitor (it must fail) still fault on a page that cannot be written? The
// architecture leaves it to the implementation. Build and run on an AArch64 host: cc -O1 excl_fault_probe.c && ./a.out
// nightly-fuzz.yml runs it with family=excl; `--family excl` alone only reaches no-access pages.
#include <setjmp.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>
static sigjmp_buf jb;
static void h(int s) { siglongjmp(jb, s); }
int main(void) {
    struct sigaction sa; memset(&sa, 0, sizeof sa); sa.sa_handler = h;
    sigaction(SIGSEGV, &sa, 0); sigaction(SIGBUS, &sa, 0);
    size_t ps = (size_t)sysconf(_SC_PAGESIZE);
    const struct { const char *name; int prot; } t[] = {{"read-write", PROT_READ | PROT_WRITE}, {"read-only ", PROT_READ}, {"no-access ", PROT_NONE}};
    for (int i = 0; i < 3; i++) {
        void *p = mmap(0, ps, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANON, -1, 0);
        *(volatile uint64_t *)p = 5;                      // page is really mapped before the protection changes
        mprotect(p, ps, t[i].prot);
        int sig = sigsetjmp(jb, 1);
        if (sig) { printf("%s page: signal %d (%s)\n", t[i].name, sig, sig == SIGSEGV ? "SIGSEGV" : "SIGBUS"); continue; }
        uint32_t status = 9;
        __asm__ volatile("clrex\n stxr %w0, %1, [%2]" : "=&r"(status) : "r"((uint64_t)7), "r"(p) : "memory");
        printf("%s page: no signal, status %u\n", t[i].name, status);
    }
    return 0;
}
