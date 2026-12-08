/* MIT: instruction fetch needs PROT_EXEC. Calling into a page without it raises SIGSEGV / SEGV_ACCERR at the
 * fetch address, also after the same code already ran there. Runs unchanged on Linux AArch64 hardware. */
#include "common.h"
#define SYS_mprotect 226
static volatile u64 code, addr_is_pc, fault;
static void handler(u64 sig, u64 *info, unsigned char *uc) {
    u64 *x = (u64 *)(uc + 176 + 8), *pc = (u64 *)(uc + 176 + 264);
    code = ((unsigned int *)info)[2];
    fault = info[2];
    addr_is_pc = info[2] == *pc;
    x[0] = 99;
    *pc = x[30]; /* return to the caller of the faulting function */
}
static unsigned char *page;
static void run(const char *name, unsigned char *at) {
    code = addr_is_pc = fault = 0;
    u64 v = 0;
    for (int i = 0; i < 100; i++) { /* hot enough for every tier to translate it */
        v = ((u64 (*)(void))at)();
        if (code) break;
    }
    put(name); put(" v="); putdec(v); put(" code="); putdec(code); put(" at_pc="); putdec(addr_is_pc);
    put(" off="); putdec(code ? fault - (u64)at : 0); put("\n");
}
static void write_code(unsigned int *p) {
    p[0] = 0xd2800fe0; /* mov x0, #127 */
    p[1] = 0xd65f03c0; /* ret */
    __asm__ volatile("dc cvau, %0\n dsb ish\n ic ivau, %0\n dsb ish\n isb" :: "r"(p) : "memory");
}
static void protect(u64 len, u64 prot) { if (sys3(SYS_mprotect, page, len, prot)) quit(2); }
void _start(void) {
    u64 action[4] = {(u64)handler, 4, 0, 0};
    if (sys6(134, 11, (u64)action, 0, 8, 0, 0)) quit(1);
    page = (unsigned char *)sys6(SYS_mmap, 0, 8192, 7, 0x22, -1, 0);
    write_code((unsigned int *)page);
    run("rwx", page);
    protect(4096, 1); run("r", page);
    protect(4096, 5); run("rx", page);
    protect(4096, 0); run("none", page);
    protect(4096, 3); run("rw", page);
    protect(4096, 4); run("x", page);
    /* a block that runs off an executable page into a non-executable one faults on the second page */
    protect(8192, 7);
    write_code((unsigned int *)(page + 4092));
    run("cross-rwx", page + 4092);
    if (sys3(SYS_mprotect, page + 4096, 4096, 3)) quit(3);
    run("cross-rw", page + 4092);
    unsigned int on_stack[4] __attribute__((aligned(16)));
    write_code(on_stack);
    run("stack", (unsigned char *)on_stack);
    quit(0);
}
