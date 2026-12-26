/* The virtual counter under --deterministic counts retired instructions, the same on every engine. Between the two
 * reads of CNTVCT_EL0 this ELF retires 5010: a five-instruction loop run 1000 times and ten instructions after it
 * (llvm-objdump -d). Real hardware counts time there, so there is no Linux or QEMU reference. */
#include "common.h"
static u64 cntvct(void) { u64 v; __asm__ volatile("isb\n mrs %0, cntvct_el0" : "=r"(v)); return v; }
static volatile u64 cell;
void _start(void) {
    u64 a = cntvct();
    for (int i = 0; i < 1000; i++) { cell = cell + 1; }
    u64 b = cntvct();
    put("ticks="); putdec(b - a); put("\n");
    quit(0);
}
