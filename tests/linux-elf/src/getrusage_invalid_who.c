/* Compare an unsupported getrusage(who) value with Linux on a native ARM64 runner. */
#include "common.h"

#define SYS_getrusage 165
#define EINVAL 22

struct rusage {
    i64 fields[18];
};

void cmain(void) {
    struct rusage usage;
    i64 result = sys6(SYS_getrusage, (u64)(i64)-3, (u64)&usage, 0, 0, 0, 0);
    if (result == -EINVAL) {
        put("getrusage(who=-3): errno=22\n");
        quit(0);
    }
    put("getrusage(who=-3): unexpected result=");
    if (result < 0) {
        put("-");
        putdec((u64)-result);
    } else {
        putdec((u64)result);
    }
    put("\n");
    quit(1);
}

void __attribute__((naked)) _start(void) { __asm__ volatile("bl cmain"); }
