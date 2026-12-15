/* vfork+exec loop: N times vfork(), the child execve()s the helper in
 * "leaf" mode (which _exit(0)s), the parent waitpid()s and checks the
 * status. Between vfork and execve the child only calls execve/_exit,
 * as vfork requires. One deterministic output line via write(2).
 * Exit codes: 2 bad args, 3 vfork failed, 4 waitpid failed, 5 bad status
 * (prints FAIL), 6 short write. */
#include <stdio.h>
#include <stdlib.h>
#include <sys/wait.h>
#include <unistd.h>

int main(int argc, char **argv) {
    if (argc != 3)
        return 2;
    long n = strtol(argv[1], NULL, 10);
    const char *helper = argv[2];
    if (n < 0)
        return 2;
    char *envp[] = {NULL};
    for (long i = 0; i < n; i++) {
        pid_t pid = vfork();
        if (pid < 0)
            return 3;
        if (pid == 0) {
            char *args[] = {(char *)helper, "leaf", "0", "0", (char *)helper, NULL};
            execve(helper, args, envp);
            _exit(3);
        }
        int status = 0;
        if (waitpid(pid, &status, 0) != pid)
            return 4;
        if (!WIFEXITED(status) || WEXITSTATUS(status) != 0) {
            const char fail[] = "vfork-exec FAIL\n";
            (void)write(1, fail, sizeof fail - 1);
            return 5;
        }
    }
    char buf[64];
    int len = snprintf(buf, sizeof buf, "vfork-exec ok n=%ld\n", n);
    if (len < 0 || write(1, buf, (size_t)len) != len)
        return 6;
    return 0;
}
