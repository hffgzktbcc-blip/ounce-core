/* One mmap of 768 MiB, as `samtools sort` makes, of which only a little is written: it succeeds, reads as zeros where
 * nothing was stored and keeps what was, as on Linux. Every line is what Linux and qemu-aarch64 8.2.2 print. */
#include "common.h"

#define LEN (768UL << 20)
#define STEP (16UL << 20)

static void line(const char *name, u64 v) {
    put(name);
    put("=");
    putdec(v);
    put("\n");
}

void _start(void) {
    i64 p = sys6(SYS_mmap, 0, LEN, 3 /* READ|WRITE */, 0x22 /* PRIVATE|ANONYMOUS */, (u64)-1, 0);
    line("mapped", p > 0);
    if (p < 0) {
        quit(1);
    }
    volatile u64 *m = (volatile u64 *)p;
    u64 zeros = 0, kept = 0, untouched = 0;
    for (u64 at = 0; at < LEN; at += STEP) {
        zeros += m[at / 8] == 0;
        m[at / 8] = at + 1;
    }
    for (u64 at = 0; at < LEN; at += STEP) {
        kept += m[at / 8] == at + 1;
        untouched += m[(at + STEP / 2) / 8] == 0;
    }
    line("zero_before", zeros);
    line("kept", kept);
    line("untouched_zero", untouched);
    line("last", m[LEN / 8 - 1]);
    line("unmapped", sys3(SYS_munmap, p, LEN, 0) == 0);
    quit(0);
}
