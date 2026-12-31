// prctl(PR_SET_PDEATHSIG) probe: every line must match what real Linux printed.
//   zig cc -target aarch64-linux-musl -static -O1 -s pdeathsig.c -o ../bin/pdeathsig.elf
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <linux/futex.h>
#include <stdlib.h>
#include <sys/syscall.h>
#include <pthread.h>
#include <signal.h>
#include <stdio.h>
#include <string.h>
#include <sys/prctl.h>
#include <sys/wait.h>
#include <unistd.h>

static void say(const char *what, int r) {
    int why = errno;
    printf("%s: %d errno %d\n", what, r, r == -1 ? why : 0);
}

static int asked(void) {
    int sig = -1;
    if (prctl(PR_GET_PDEATHSIG, &sig)) return -errno;
    return sig;
}

static volatile sig_atomic_t got, from;

static void on_usr1(int sig, siginfo_t *i, void *u) {
    (void)u;
    got = sig;
    from = i->si_pid;
}

// a child whose parent exits: what it receives, and who the signal says sent it
static void orphan(int sig, int clear, int in_a_child_of_it) {
    int report[2];
    if (pipe(report)) return;
    fflush(stdout);
    pid_t parent = fork();
    if (parent == 0) {
        int ready[2];
        if (pipe(ready)) _exit(1);
        pid_t child = fork();
        if (child == 0) {
            struct sigaction sa = {.sa_sigaction = on_usr1, .sa_flags = SA_SIGINFO};
            sigaction(SIGUSR1, &sa, 0);
            sigset_t block, old;
            sigemptyset(&block);
            sigaddset(&block, SIGUSR1);
            sigprocmask(SIG_BLOCK, &block, &old);
            pid_t my_parent = getppid();
            if (sig) prctl(PR_SET_PDEATHSIG, sig);
            if (clear) prctl(PR_SET_PDEATHSIG, 0);
            if (in_a_child_of_it) {
                // the setting is not inherited
                int inner[2];
                if (pipe(inner)) _exit(1);
                if (fork() == 0) {
                    int n = asked();
                    if (write(inner[1], &n, sizeof n) != sizeof n) _exit(1);
                    _exit(0);
                }
                int n = -1;
                if (read(inner[0], &n, sizeof n) != sizeof n) _exit(1);
                wait(0);
                if (write(report[1], &n, sizeof n) != sizeof n) _exit(1);
            }
            if (write(ready[1], "r", 1) != 1) _exit(1);
            struct timespec limit = {0, 200000000};
            siginfo_t info;
            memset(&info, 0, sizeof info);
            int r = sigtimedwait(&block, &info, &limit);
            int answer[3] = {r, r > 0 && info.si_pid == my_parent, getppid() != my_parent};
            if (write(report[1], answer, sizeof answer) != sizeof answer) _exit(1);
            _exit(0);
        }
        char c;
        if (read(ready[0], &c, 1) != 1) _exit(1);
        _exit(0);
    }
    close(report[1]);
    waitpid(parent, 0, 0);
    if (in_a_child_of_it) {
        int n = -1;
        if (read(report[0], &n, sizeof n) != sizeof n) return;
        printf("orphan: its own child has %d\n", n);
    }
    int answer[3] = {0};
    if (read(report[0], answer, sizeof answer) != sizeof answer) return;
    printf("orphan: set %d cleared %d: signal %d from the parent %d reparented %d\n", sig, clear,
           answer[0] > 0 ? answer[0] : 0, answer[1], answer[2]);
    close(report[0]);
}

static void *set_in_thread(void *x) {
    (void)x;
    say("thread: set", prctl(PR_SET_PDEATHSIG, SIGUSR2));
    printf("thread: reads back %d\n", asked());
    return 0;
}

// waits for the signal in a child that asked for it, and reports what came and from whom
static void await(int ready, int report) {
    sigset_t block;
    sigemptyset(&block);
    sigaddset(&block, SIGUSR1);
    sigprocmask(SIG_BLOCK, &block, 0);
    pid_t my_parent = getppid();
    prctl(PR_SET_PDEATHSIG, SIGUSR1);
    if (write(ready, "r", 1) != 1) _exit(1);
    struct timespec limit = {2, 0};
    siginfo_t info;
    memset(&info, 0, sizeof info);
    int r = sigtimedwait(&block, &info, &limit);
    int answer[3] = {r > 0 ? r : 0, r > 0 && info.si_pid == my_parent, getppid() != my_parent};
    if (write(report, answer, sizeof answer) != sizeof answer) _exit(1);
}

static void report_of(const char *what, int fd) {
    int answer[3] = {0};
    if (read(fd, answer, sizeof answer) != sizeof answer) return;
    printf("%s: signal %d from the parent %d reparented %d\n", what, answer[0], answer[1], answer[2]);
}

// a child blocked on a pipe or a futex that nothing will wake
static void gone_while_blocked(int sig, int on_futex) {
    int report[2], hold[2];
    if (pipe(report) || pipe(hold)) return;
    fflush(stdout);
    pid_t parent = fork();
    if (parent == 0) {
        int ready[2];
        if (pipe(ready)) _exit(1);
        if (fork() == 0) {
            close(report[0]);
            prctl(PR_SET_PDEATHSIG, sig);
            if (write(ready[1], "r", 1) != 1) _exit(1);
            static int word;
            char c;
            if (on_futex)
                syscall(SYS_futex, &word, FUTEX_WAIT_PRIVATE, 0, 0, 0, 0);
            else if (read(hold[0], &c, 1) < 0)
                _exit(1);
            if (write(report[1], "s", 1) != 1) _exit(1);
            _exit(0);
        }
        char c;
        if (read(ready[0], &c, 1) != 1) _exit(1);
        _exit(0);
    }
    close(report[1]);
    waitpid(parent, 0, 0);
    char c;
    printf("blocked on a %s, signal %d: %s\n", on_futex ? "futex" : "pipe", sig,
           read(report[0], &c, 1) == 0 ? "gone" : "still there");
    close(report[0]);
    close(hold[0]);
    close(hold[1]);
}

// the child ends its own parent: the signal answers the child's own system call
static void kills_its_parent(int handled) {
    int report[2], hold[2];
    if (pipe(report) || pipe(hold)) return;
    fflush(stdout);
    pid_t parent = fork();
    char c;
    if (parent == 0) {
        if (fork() == 0) {
            close(report[0]);
            sigset_t block;
            sigemptyset(&block);
            sigaddset(&block, SIGUSR1);
            sigprocmask(SIG_BLOCK, &block, 0);
            pid_t my_parent = getppid();
            prctl(PR_SET_PDEATHSIG, handled ? SIGUSR1 : SIGTERM);
            kill(my_parent, SIGKILL);
            if (handled) {
                struct timespec limit = {2, 0};
                siginfo_t info;
                int r = sigtimedwait(&block, &info, &limit);
                int answer[3] = {r > 0 ? r : 0, r > 0 && info.si_pid == my_parent, 1};
                if (write(report[1], answer, sizeof answer) != sizeof answer) _exit(1);
            } else if (read(hold[0], &c, 1) == 1 && write(report[1], "s", 1) != 1) {
                _exit(1);
            }
            _exit(0);
        }
        if (read(hold[0], &c, 1) < 0) _exit(1);
        _exit(0);
    }
    close(report[1]);
    int status = 0;
    waitpid(parent, &status, 0);
    printf("parent killed by its child: signal %d\n", WIFSIGNALED(status) ? WTERMSIG(status) : 0);
    if (handled)
        report_of("then the child got", report[0]);
    else
        printf("then the child is %s\n", read(report[0], &c, 1) == 0 ? "gone" : "still there");
    close(report[0]);
    close(hold[0]);
    close(hold[1]);
}

static int report_fd[2], ready_fd[2], stayed_fd[2], never_fd[2];

static void *fork_from_a_thread(void *stay) {
    if (fork() == 0) {
        await(ready_fd[1], report_fd[1]);
        _exit(0);
    }
    char c;
    if (read(ready_fd[0], &c, 1) != 1) _exit(1);
    if (stay) {
        if (write(stayed_fd[1], "t", 1) != 1) _exit(1);
        if (read(never_fd[0], &c, 1) < 0) _exit(1);
    }
    return 0;
}

// one byte of `taken` for each signal the adopted child takes
static int taken[2];
static pthread_t first_thread;

static int took(void) {
    char c;
    return read(taken[0], &c, 1) == 1;
}

static void *stays(void *x) {
    printf("the thread that adopted ended: signal again %d\n", took());
    _exit(0);
}

// runs in a subreaper whose first thread has ended
static void *adopts(void *x) {
    pthread_join(first_thread, 0);
    int ready[2];
    if (pipe(ready)) _exit(1);
    pid_t c = fork();
    if (c == 0) {
        if (fork() == 0) {
            sigset_t block;
            sigemptyset(&block);
            sigaddset(&block, SIGUSR1);
            sigprocmask(SIG_BLOCK, &block, 0);
            prctl(PR_SET_PDEATHSIG, SIGUSR1);
            if (write(ready[1], "r", 1) != 1) _exit(1);
            struct timespec limit = {2, 0};
            while (sigtimedwait(&block, 0, &limit) == SIGUSR1)
                if (write(taken[1], "g", 1) != 1) break;
            _exit(0);
        }
        char r;
        if (read(ready[0], &r, 1) != 1) _exit(1);
        _exit(0);
    }
    close(taken[1]);
    waitpid(c, 0, 0);
    printf("adopted by a subreaper without its first thread: signal %d\n", took());
    pthread_t t;
    pthread_create(&t, 0, stays, 0);
    return 0;
}

static void adopted_without_a_first_thread(void) {
    if (pipe(taken)) return;
    fflush(stdout);
    pid_t p = fork();
    if (p == 0) {
        prctl(PR_SET_CHILD_SUBREAPER, 1);
        first_thread = pthread_self();
        pthread_t t;
        pthread_create(&t, 0, adopts, 0);
        pthread_exit(0);
    }
    close(taken[1]);
    waitpid(p, 0, 0);
    printf("then its process ended: signal again %d\n", took());
    close(taken[0]);
}

// a real-time signal arrives even when the queue for them is full
static void with_the_queue_full(void) {
    int report[2];
    if (pipe(report)) return;
    fflush(stdout);
    pid_t parent = fork();
    if (parent == 0) {
        int ready[2];
        if (pipe(ready)) _exit(1);
        if (fork() == 0) {
            sigset_t block, wanted;
            sigemptyset(&wanted);
            sigaddset(&wanted, SIGRTMIN + 1);
            block = wanted;
            sigaddset(&block, SIGRTMIN);
            sigprocmask(SIG_BLOCK, &block, 0);
            union sigval value = {0};
            int queued = 0;
            while (queued < 1000000 && sigqueue(getpid(), SIGRTMIN, value) == 0) queued++;
            int full = errno == EAGAIN;
            prctl(PR_SET_PDEATHSIG, SIGRTMIN + 1);
            if (write(ready[1], "r", 1) != 1) _exit(1);
            struct timespec limit = {2, 0};
            int answer[2] = {full, sigtimedwait(&wanted, 0, &limit) == SIGRTMIN + 1};
            if (write(report[1], answer, sizeof answer) != sizeof answer) _exit(1);
            _exit(0);
        }
        char c;
        if (read(ready[0], &c, 1) != 1) _exit(1);
        _exit(0);
    }
    close(report[1]);
    waitpid(parent, 0, 0);
    int answer[2] = {0};
    if (read(report[0], answer, sizeof answer) == sizeof answer)
        printf("real-time queue full %d: signal %d\n", answer[0], answer[1]);
    close(report[0]);
}

// runs a copy of this program from the scratch area
static void run_again(const char *arg0, const char *mode, int fd) {
    char image[1 << 16], num[16];
    int from = open("/proc/self/exe", O_RDONLY), to = open("/tmp/pdeathsig.again", O_WRONLY | O_CREAT | O_TRUNC, 0700);
    for (ssize_t n; (n = read(from, image, sizeof image)) > 0;)
        if (write(to, image, n) != n) _exit(1);
    close(from);
    close(to);
    snprintf(num, sizeof num, "%d", fd);
    fflush(stdout);
    execl("/tmp/pdeathsig.again", arg0, mode, num, (char *)0);
    printf("exec: errno %d\n", errno);
}

int main(int argc, char **argv) {
    setvbuf(stdout, 0, _IOLBF, 0);
    if (argc > 1) {
        if (!strcmp(argv[1], "after"))
            printf("after exec: %d\n", asked());
        else
            report_of("exec ended the thread that forked", atoi(argv[2]));
        return 0;
    }
    printf("at start: %d\n", asked());
    say("set", prctl(PR_SET_PDEATHSIG, SIGUSR1));
    printf("reads back %d\n", asked());
    say("set 64", prctl(PR_SET_PDEATHSIG, 64));
    say("set 65", prctl(PR_SET_PDEATHSIG, 65));
    say("set -1", prctl(PR_SET_PDEATHSIG, -1));
    printf("after the bad ones %d\n", asked());
    say("read into nowhere", prctl(PR_GET_PDEATHSIG, (int *)8));
    say("clear", prctl(PR_SET_PDEATHSIG, 0));
    printf("reads back %d\n", asked());
    pthread_t t;
    pthread_create(&t, 0, set_in_thread, 0);
    pthread_join(t, 0);
    printf("main thread has %d\n", asked());

    orphan(SIGUSR1, 0, 0);
    orphan(0, 0, 0);
    orphan(SIGUSR1, 1, 0);
    orphan(SIGUSR1, 0, 1);

    gone_while_blocked(SIGKILL, 0);
    gone_while_blocked(SIGTERM, 0);
    gone_while_blocked(SIGTERM, 1);
    kills_its_parent(0);
    kills_its_parent(1);

    // the thread that forked ends, and its process goes on
    if (pipe(report_fd) || pipe(ready_fd) || pipe(stayed_fd) || pipe(never_fd)) return 1;
    fflush(stdout);
    pthread_create(&t, 0, fork_from_a_thread, 0);
    pthread_join(t, 0);
    report_of("the thread that forked ended", report_fd[0]);
    wait(0);

    // another thread's exec ends it
    pid_t p = fork();
    if (p == 0) {
        pthread_create(&t, 0, fork_from_a_thread, (void *)1);
        char c;
        if (read(stayed_fd[0], &c, 1) != 1) _exit(1);
        run_again(argv[0], "report", report_fd[0]);
        _exit(1);
    }
    waitpid(p, 0, 0);

    adopted_without_a_first_thread();
    with_the_queue_full();

    prctl(PR_SET_PDEATHSIG, SIGHUP);
    run_again(argv[0], "after", 0);
    return 0;
}
