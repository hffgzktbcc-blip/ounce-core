/* A write with no reader raises SIGPIPE in the writing thread, unless MSG_NOSIGNAL says not to; the write is EPIPE
 * whenever the process lives to see it. Every line is what Linux and qemu-aarch64 8.2.2 print. */
#include "common.h"

#define SYS_close 57
#define SYS_pipe2 59
#define SYS_read 63
#define SYS_rt_sigaction 134
#define SYS_rt_sigprocmask 135
#define SYS_getpid 172
#define SYS_socketpair 199
#define SYS_sendto 206
#define SYS_clone 220
#define SYS_wait4 260

#define SIGCHLD 17
#define SIGPIPE 13
#define SIG_BLOCK 0
#define SIG_UNBLOCK 1
#define SA_SIGINFO 4
#define SA_RESTORER 0x04000000UL
#define MSG_NOSIGNAL 0x4000

struct iovec {
    const void *base;
    u64 len;
};
struct ksigaction {
    u64 handler, flags, restorer, mask;
};

static void line(const char *name, i64 v) {
    put(name);
    put("=");
    if (v < 0) {
        put("-");
    }
    putdec(v < 0 ? (u64)-v : (u64)v);
    put("\n");
}

static i64 fork_(void) { return sys6(SYS_clone, SIGCHLD, 0, 0, 0, 0, 0); }
static int reap(i64 child) {
    int status = 0;
    while (sys6(SYS_wait4, (u64)child, (u64)&status, 0, 0, 0, 0) != child) {
    }
    return status;
}
static void close_(int fd) { sys6(SYS_close, (u64)fd, 0, 0, 0, 0, 0); }
static void pipe_(int fds[2], int flags) { sys3(SYS_pipe2, fds, flags, 0); }

static void __attribute__((naked)) restorer(void) { __asm__ volatile("mov x8, #139\nsvc #0\n"); }
static volatile int handled, code, from_self;
static i64 pid;
static void on_pipe(int sig, int *info, void *context) {
    (void)context;
    handled += sig == SIGPIPE;
    code = info[2];
    from_self = info[4] == (int)pid;
}
static void action(u64 handler) {
    struct ksigaction act = {handler, SA_RESTORER | SA_SIGINFO, (u64)restorer, 0};
    sys6(SYS_rt_sigaction, SIGPIPE, (u64)&act, 0, 8, 0, 0);
}
static void mask(int how) {
    u64 set = 1UL << (SIGPIPE - 1);
    sys6(SYS_rt_sigprocmask, (u64)how, (u64)&set, 0, 8, 0, 0);
}
/* the write end of a pipe nobody can read */
static int broken_pipe(void) {
    int fds[2];
    pipe_(fds, 0);
    close_(fds[0]);
    return fds[1];
}

/* the wait status of a child that runs `how`, and exits 7 if it lives */
static int child_doing(int how) {
    i64 child = fork_();
    if (child != 0) {
        return reap(child);
    }
    char c = 'x';
    if (how == 0) {
        sys3(SYS_write, broken_pipe(), &c, 1);
    } else if (how == 1) {
        struct iovec v = {&c, 1};
        sys3(SYS_writev, broken_pipe(), &v, 1);
    } else {
        int fds[2];
        sys6(SYS_socketpair, 1, 1, 0, (u64)fds, 0, 0);
        close_(fds[1]);
        sys6(SYS_sendto, (u64)fds[0], (u64)&c, 1, how == 3 ? MSG_NOSIGNAL : 0, 0, 0);
    }
    quit(7);
    return 0;
}

void _start(void) {
    pid = sys6(SYS_getpid, 0, 0, 0, 0, 0, 0);
    char c = 'x';
    /* a parent may have ignored it, as CI runners do, and that is inherited */
    action(0);

    line("write_status", child_doing(0));
    line("writev_status", child_doing(1));
    line("send_status", child_doing(2));
    line("send_nosignal_status", child_doing(3));

    /* a writer that waits for room is killed when the reader leaves */
    int fds[2];
    pipe_(fds, 0);
    i64 writer = fork_();
    if (writer == 0) {
        close_(fds[0]);
        static char big[4096];
        for (;;) {
            sys3(SYS_write, fds[1], big, sizeof big);
        }
    }
    close_(fds[1]);
    sys3(SYS_read, fds[0], &c, 1);
    close_(fds[0]);
    line("waiting_writer_status", reap(writer));

    action((u64)on_pipe);
    int fd = broken_pipe();
    line("handled_write", sys3(SYS_write, fd, &c, 1));
    line("handled", handled);
    line("si_code", code);
    line("si_pid_is_self", from_self);

    mask(SIG_BLOCK);
    line("blocked_write", sys3(SYS_write, fd, &c, 1));
    line("handled_while_blocked", handled);
    mask(SIG_UNBLOCK);
    line("handled_after_unblock", handled);

    action(1);
    line("ignored_write", sys3(SYS_write, fd, &c, 1));
    line("empty_write_to_pipe", sys3(SYS_write, fd, &c, 0));
    int pair[2];
    sys6(SYS_socketpair, 1, 1, 0, (u64)pair, 0, 0);
    close_(pair[1]);
    line("empty_write_to_socket", sys3(SYS_write, pair[0], &c, 0));
    line("handled_at_end", handled);
    quit(0);
}
