/* Writes to both standard streams and exits 7. With argv[1] "big" it also writes
 * 257 blocks of 64 KiB to stdout (16 MiB + 64 KiB), one write past the capture cap. */
#include "common.h"

static int streq(const char *a, const char *b) {
    while (*a && *a == *b) { a++; b++; }
    return *a == *b;
}

static char block[64 * 1024];

void __attribute__((naked)) _start(void) {
    __asm__ volatile("mov x0, sp\n bl cmain");
}
void cmain(u64 *sp) {
    u64 argc = sp[0];
    char **argv = (char **)(sp + 1);
    const char *mode = argc > 1 ? argv[1] : "";
    if (streq(mode, "exact")) {
        /* exactly 16 MiB to each stream: the last write fills the cap, nothing is dropped */
        for (int i = 0; i < 256; i++) {
            sys3(SYS_write, 1, block, sizeof block);
            sys3(SYS_write, 2, block, sizeof block);
        }
        quit(7);
    }
    puts_fd(1, "stdout line\n");
    puts_fd(2, "stderr line\n");
    if (streq(mode, "big")) {
        for (int i = 0; i < 257; i++) sys3(SYS_write, 1, block, sizeof block);
    } else if (streq(mode, "bigerr")) {
        for (int i = 0; i < 257; i++) sys3(SYS_write, 2, block, sizeof block);
    }
    quit(7);
}
