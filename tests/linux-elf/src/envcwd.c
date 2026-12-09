/* Prints each environment string as "env: <string>" and the working directory (getcwd) as "cwd: <path>". */
#include "common.h"
#define SYS_getcwd 17
void __attribute__((naked)) _start(void) {
    __asm__ volatile("mov x0, sp\n bl cmain");
}
void cmain(u64 *sp) {
    u64 argc = sp[0];
    char **envp = (char **)(sp + 1) + argc + 1;
    for (; *envp; envp++) { put("env: "); put(*envp); put("\n"); }
    char cwd[256];
    i64 n = sys6(SYS_getcwd, (u64)cwd, sizeof cwd, 0, 0, 0, 0);
    put("cwd: "); put(n > 0 ? cwd : "?"); put("\n");
    quit(0);
}
