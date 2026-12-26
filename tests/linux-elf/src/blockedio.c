/* Signals that arrive while a plain `read` or `write` waits on a pipe: without SA_RESTART a handled one ends the call
 * with EINTR, with it the call carries on, and an ignored one does not disturb it.
 * The expected output is what `qemu-aarch64` 8.2.2 prints. */
#include "common.h"

#define SYS_fcntl 25
#define SYS_pipe2 59
#define SYS_read 63
#define SYS_nanosleep 101
#define SYS_setitimer 103
#define SYS_kill 129
#define SYS_rt_sigaction 134
#define SYS_getpid 172
#define SYS_clone 220
#define SYS_wait4 260

#define SIGUSR1 10
#define SIGALRM 14
#define SIGCHLD 17
#define SIG_IGN ((void (*)(int))1)
#define SA_RESTART 0x10000000
#define O_NONBLOCK 0x800
#define F_SETFL 4

struct action {
    void (*handler)(int);
    u64 flags;
    void *restorer;
    u64 mask;
};

static int fds[2];
static char page[4096];

static void on(int sig, void (*handler)(int), u64 flags) {
    struct action act = {handler, flags, 0, 0};
    sys6(SYS_rt_sigaction, sig, (u64)&act, 0, 8, 0, 0);
}

static void answer(int sig) {
    (void)sig;
    sys3(SYS_write, fds[1], "bar", 3);
}

static void nothing(int sig) { (void)sig; }

static void alarm_soon(void) {
    u64 timer[4] = {0, 0, 0, 50000}; /* 50 ms, once */
    sys3(SYS_setitimer, 0, timer, 0);
}

static void show(const char *name, i64 n) {
    put(name);
    put("=");
    if (n < 0) {
        put("-");
        putdec(-n);
    } else {
        putdec(n);
    }
    put("\n");
}

/* A child that waits, sends SIGUSR1 to its parent, then writes `data` if there is any. */
static void signalling_child(const char *data) {
    u64 parent = sys6(SYS_getpid, 0, 0, 0, 0, 0, 0);
    if (sys6(SYS_clone, SIGCHLD, 0, 0, 0, 0, 0) == 0) {
        u64 pause[2] = {0, 50000000};
        sys3(SYS_nanosleep, pause, 0, 0);
        sys3(SYS_kill, parent, SIGUSR1, 0);
        if (data) {
            sys3(SYS_nanosleep, pause, 0, 0);
            sys3(SYS_write, fds[1], data, slen(data));
        }
        quit(0);
    }
}

static void reap(void) { sys6(SYS_wait4, -1, 0, 0, 0, 0, 0); }

void _start(void) {
    char buf[8];

    sys3(SYS_pipe2, fds, 0, 0);
    on(SIGALRM, answer, 0);
    sys3(SYS_write, fds[1], "foo", 3);
    alarm_soon();
    show("read_with_data", sys3(SYS_read, fds[0], buf, 6));
    show("read_interrupted", sys3(SYS_read, fds[0], buf, 6));
    show("read_after", sys3(SYS_read, fds[0], buf, 6));

    on(SIGALRM, answer, SA_RESTART);
    alarm_soon();
    show("read_restarted", sys3(SYS_read, fds[0], buf, 6));

    sys3(SYS_pipe2, fds, O_NONBLOCK, 0);
    while (sys3(SYS_write, fds[1], page, sizeof page) > 0) {
    }
    sys3(SYS_fcntl, fds[1], F_SETFL, 0);
    on(SIGALRM, nothing, 0);
    alarm_soon();
    show("write_interrupted", sys3(SYS_write, fds[1], page, sizeof page));

    sys3(SYS_pipe2, fds, 0, 0);
    on(SIGUSR1, nothing, 0);
    signalling_child(0);
    show("read_killed", sys3(SYS_read, fds[0], buf, 6));
    reap();

    on(SIGUSR1, SIG_IGN, 0);
    signalling_child("ok");
    show("read_ignoring", sys3(SYS_read, fds[0], buf, 6));
    reap();
    quit(0);
}
