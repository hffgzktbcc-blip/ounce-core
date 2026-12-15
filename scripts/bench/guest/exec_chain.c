/* exec chain: re-execve()s the helper image (this same binary, copied by
 * the driver) `remaining` times, counting down via argv, then prints one
 * deterministic line. Modes: "run"/"step" <remaining> <total> <helper>,
 * and "leaf" (used after vfork by vfork_exec.c: exit 0 silently).
 * A failed execve prints FAIL and exits 4, so a broken exec path is a
 * visible output+exit mismatch, never a silent pass.
 * Exit codes: 2 bad args, 4 execve returned, 6 short write. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

int main(int argc, char **argv) {
    if (argc != 5)
        return 2;
    const char *mode = argv[1];
    long remaining = strtol(argv[2], NULL, 10);
    long total = strtol(argv[3], NULL, 10);
    const char *helper = argv[4];
    if (strcmp(mode, "leaf") == 0)
        _exit(0);
    if (strcmp(mode, "run") != 0 && strcmp(mode, "step") != 0)
        return 2;
    if (remaining <= 0) {
        char buf[96];
        int len = snprintf(buf, sizeof buf, "exec-chain ok total=%ld\n", total);
        if (len < 0 || write(1, buf, (size_t)len) != len)
            return 6;
        return 0;
    }
    char rem[32];
    char tot[32];
    snprintf(rem, sizeof rem, "%ld", remaining - 1);
    snprintf(tot, sizeof tot, "%ld", total);
    char *args[] = {(char *)helper, "step", rem, tot, (char *)helper, NULL};
    char *envp[] = {NULL};
    execve(helper, args, envp);
    const char fail[] = "exec-chain FAIL\n";
    (void)write(1, fail, sizeof fail - 1);
    return 4;
}
