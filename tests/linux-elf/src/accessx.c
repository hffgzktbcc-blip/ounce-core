/* access(X_OK) needs the execute bit, as execve does. With no argument it checks a scratch file it makes, and every
 * line is what Linux and qemu-aarch64 8.2.2 print. With paths as arguments it prints what X_OK says of each. */
#include "common.h"

#define SYS_unlinkat 35
#define SYS_faccessat 48
#define SYS_fchmodat 53
#define SYS_openat 56
#define SYS_close 57
#define AT_FDCWD ((u64)-100)
#define O_WRONLY 1
#define O_CREAT 0100

static void line(const char *name, i64 v) {
    put(name);
    put("=");
    if (v < 0) {
        put("-");
    }
    putdec(v < 0 ? (u64)-v : (u64)v);
    put("\n");
}

static i64 access_x(const char *path) { return sys3(SYS_faccessat, AT_FDCWD, path, 1); }

void __attribute__((naked)) _start(void) {
    __asm__ volatile("mov x0, sp\n bl cmain");
}

void cmain(u64 *sp) {
    u64 argc = sp[0];
    char **argv = (char **)(sp + 1);
    if (argc > 1) {
        for (u64 i = 1; i < argc; i++) {
            line(argv[i], access_x(argv[i]));
        }
        quit(0);
    }
    const char *file = "/tmp/accessx.file";
    sys3(SYS_unlinkat, AT_FDCWD, file, 0);
    i64 fd = sys6(SYS_openat, AT_FDCWD, (u64)file, O_CREAT | O_WRONLY, 0644, 0, 0);
    line("created", fd >= 0);
    sys3(SYS_close, fd, 0, 0);
    line("x_0644", access_x(file));
    sys3(SYS_fchmodat, AT_FDCWD, file, 0755);
    line("x_0755", access_x(file));
    sys3(SYS_fchmodat, AT_FDCWD, file, 0600);
    line("x_0600", access_x(file));
    line("x_tmp", access_x("/tmp"));
    sys3(SYS_unlinkat, AT_FDCWD, file, 0);
    line("x_gone", access_x(file));
    quit(0);
}
