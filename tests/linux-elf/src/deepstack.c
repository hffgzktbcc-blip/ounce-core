/* Uses about 6 MiB of stack, as deep recursion does, and prints the stack limit. Linux gives 8 MiB by default.
 * The expected output is what `qemu-aarch64` 8.2.2 prints. */
#include "common.h"

#define SYS_prlimit64 261
#define RLIMIT_STACK 3

static u64 down(u64 depth) {
    volatile u64 frame[512];
    frame[depth & 511] = depth; /* an index the compiler cannot know, so the whole frame stays */
    u64 below = depth ? down(depth - 1) : 0;
    return below + (frame[depth & 511] == depth);
}

void _start(void) {
    u64 limit[2] = {0, 0};
    sys6(SYS_prlimit64, 0, RLIMIT_STACK, 0, (u64)limit, 0, 0);
    put("stack_limit=");
    putdec(limit[0]);
    put("\nframes=");
    putdec(down(1535));
    put("\n");
    quit(0);
}
