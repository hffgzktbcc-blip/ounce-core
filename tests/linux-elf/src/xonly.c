/* MIT: an execute-only page runs but cannot be read. A data load or store there raises SIGSEGV / SEGV_ACCERR at
 * the data address, and the kernel cannot copy from it (EFAULT). Runs unchanged on Linux AArch64 hardware. */
#include "common.h"
#define SYS_mprotect 226
#define SYS_mremap 216
static volatile u64 code, fault, wnr;
static void handler(u64 sig, u64 *info, unsigned char *uc) {
    u64 *pc = (u64 *)(uc + 176 + 264);
    code = ((unsigned int *)info)[2];
    fault = info[2];
    for (unsigned char *r = uc + 464; *(unsigned int *)r; r += ((unsigned int *)r)[1])
        if (*(unsigned int *)r == 0x45535201) wnr = *(u64 *)(r + 8) >> 6 & 1;
    *pc += 4; /* skip the faulting instruction */
}
static unsigned char *page;
static u64 target[2];
void _start(void);
static void report(const char *name, u64 v) {
    put(name); put(" v="); putdec(v); put(" code="); putdec(code); put(" off=");
    putdec(code ? fault - (u64)page : 0); put("\n");
    code = fault = wnr = 0;
}
#define LOAD(insn, at) ({ u64 v = 0; __asm__ volatile(insn " %w0, [%1]" : "+r"(v) : "r"(at) : "memory"); v; })
static u64 load64(unsigned char *at) { u64 v = 0; __asm__ volatile("ldr %0, [%1]" : "+r"(v) : "r"(at) : "memory"); return v; }
static u64 call(void) { return ((u64 (*)(void))page)(); }
static void protect(u64 prot) { if (sys3(SYS_mprotect, page, 4096, prot)) quit(2); }
static void sync_code(void) {
    __asm__ volatile("dc cvau, %0\n dsb ish\n ic ivau, %0\n dsb ish\n isb" :: "r"(page) : "memory");
}
void _start(void) {
    u64 action[4] = {(u64)handler, 4, 0, 0};
    if (sys6(134, 11, (u64)action, 0, 8, 0, 0) || sys6(134, 7, (u64)action, 0, 8, 0, 0)) quit(1);
    page = (unsigned char *)sys6(SYS_mmap, 0, 4096, 3, 0x22, -1, 0);
    unsigned int *w = (unsigned int *)page;
    w[0] = 0xd2800fe0; /* mov x0, #127 */
    w[1] = 0xd65f03c0; /* ret */
    sync_code();
    u64 sum = 0;
    for (int i = 0; i < 200; i++) sum += LOAD("ldrb", page + 4); /* hot while readable */
    report("rw-read", sum / 200);
    protect(4);
    report("x-call", call());
    report("x-ldrb", LOAD("ldrb", page + 4));
    report("x-ldr64", load64(page + 8));
    for (int i = 0; i < 200; i++) sum = LOAD("ldrb", page + 3);
    report("x-hot", sum);
    __asm__ volatile("str wzr, [%0]" :: "r"(page + 16) : "memory");
    report("x-store", 0);
    report("x-write-syscall", -sys3(SYS_write, 1, page, 4));
    protect(2); report("w-read", LOAD("ldrb", page + 4));
    protect(6); report("wx-read", LOAD("ldrb", page + 4));
    protect(5); report("rx-read", LOAD("ldrb", page + 4));
    unsigned char *anon = (unsigned char *)sys6(SYS_mmap, 0, 4096, 4, 0x22, -1, 0);
    page = anon;
    report("mmap-x-read", LOAD("ldrb", page));
    i64 moved = sys6(SYS_mremap, (u64)anon, 4096, 8192, 1, 0, 0);
    report("mremap-x", moved < 0 ? -moved : 0);
    /* code on an execute-only page: its own literal load faults, and a misaligned store there still says WnR */
    page = (unsigned char *)sys6(SYS_mmap, 0, 4096, 3, 0x22, -1, 0);
    w = (unsigned int *)page;
    w[0] = 0x18000000; /* ldr w0, . */
    w[1] = 0xd65f03c0; /* ret */
    w[2] = 0xc8017c00; /* stxr w1, x0, [x0] */
    w[3] = 0xd65f03c0; /* ret */
    sync_code();
    protect(4);
    ((void (*)(u64))page)(55);
    report("self-load", 0);
    u64 odd = (u64)target + 1;
    ((void (*)(u64))(page + 8))(odd);
    u64 was_store = wnr;
    fault = fault == odd ? (u64)page + 1 : 0;
    report("misaligned-store-wnr", was_store);
    /* this program's own text: readable unless its segment is linked execute-only (PF_X alone) */
    page = (unsigned char *)(u64)_start;
    LOAD("ldrb", page);
    report("own-text", 0);
    quit(0);
}
