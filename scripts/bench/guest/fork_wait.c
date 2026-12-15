/* fork+wait loop: N sequential fork() children that _exit(0), each reaped
 * with waitpid() and checked. Output is one deterministic line written with
 * write(2) only, so nothing buffered is lost or duplicated across fork.
 * Exit codes: 2 bad args, 3 fork failed, 4 waitpid failed, 5 bad status,
 * 6 short write. Built by scripts/bench/exec_chain_bench.py. */
#include <stdio.h>
#include <stdlib.h>
#include <sys/wait.h>
#include <unistd.h>

int main(int argc, char **argv) {
    if (argc != 2)
        return 2;
    long n = strtol(argv[1], NULL, 10);
    if (n < 0)
        return 2;
    for (long i = 0; i < n; i++) {
        pid_t pid = fork();
        if (pid < 0)
            return 3;
        if (pid == 0)
            _exit(0);
        int status = 0;
        if (waitpid(pid, &status, 0) != pid)
            return 4;
        if (!WIFEXITED(status) || WEXITSTATUS(status) != 0)
            return 5;
    }
    char buf[64];
    int len = snprintf(buf, sizeof buf, "fork-wait ok n=%ld\n", n);
    if (len < 0 || write(1, buf, (size_t)len) != len)
        return 6;
    return 0;
}
