/* Job control (#1091): SIGSTOP, SIGTSTP, SIGTTIN and SIGTTOU stop a process, SIGCONT resumes it, and wait4, waitid
 * and SIGCHLD tell the parent about both. Every line is what real Linux prints. */
#include "common.h"

#define SYS_waitid 95
#define SYS_nanosleep 101
#define SYS_kill 129
#define SYS_tgkill 131
#define SYS_rt_sigaction 134
#define SYS_rt_sigprocmask 135
#define SYS_rt_sigpending 136
#define SYS_setpgid 154
#define SYS_getpid 172
#define SYS_getppid 173
#define SYS_gettid 178
#define SYS_clone 220
#define SYS_wait4 260

#define SIGKILL 9
#define SIGUSR1 10
#define SIGTERM 15
#define SIGCHLD 17
#define SIGCONT 18
#define SIGSTOP 19
#define SIGTSTP 20
#define SIGTTIN 21
#define SIGTTOU 22

#define WNOHANG 1
#define WUNTRACED 2
#define WSTOPPED 2
#define WEXITED 4
#define WCONTINUED 8
#define WNOWAIT 0x01000000

#define SA_NOCLDSTOP 1
#define SA_SIGINFO 4
#define SA_RESTART 0x10000000

/* VM FS FILES SIGHAND THREAD SYSVSEM PARENT_SETTID CHILD_CLEARTID */
#define THREAD_FLAGS (0x100 | 0x200 | 0x400 | 0x800 | 0x10000 | 0x40000 | 0x100000 | 0x200000)

struct timespec {
    i64 sec, nsec;
};

#ifdef __x86_64__
/* x86_64 has no vDSO return path for handlers: the action names one. */
__asm__("sigreturn_stub:\n mov $15, %rax\n syscall\n");
extern void sigreturn_stub(void);
#define SA_RESTORER 0x04000000
#endif

static void num(i64 v) {
    if (v < 0) {
        put("-");
        v = -v;
    }
    putdec((u64)v);
}
static void line(const char *name, i64 v) {
    put(name);
    put("=");
    num(v);
    put("\n");
}

static void nap(u64 ms) {
    struct timespec t = {0, (i64)ms * 1000000};
    sys6(SYS_nanosleep, (u64)&t, 0, 0, 0, 0, 0);
}
static i64 fork_(void) { return sys6(SYS_clone, SIGCHLD, 0, 0, 0, 0, 0); }
static i64 kill_(i64 pid, u64 sig) { return sys6(SYS_kill, (u64)pid, sig, 0, 0, 0, 0); }
static i64 getpid_(void) { return sys6(SYS_getpid, 0, 0, 0, 0, 0, 0); }
static void exit_(u64 code) {
    sys3(SYS_exit_group, code, 0, 0);
    for (;;) {}
}

static void handle(u64 sig, void *handler, u64 flags) {
    u64 action[4] = {(u64)handler, flags, 0, 0};
#ifdef __x86_64__
    action[1] |= SA_RESTORER;
    action[2] = (u64)sigreturn_stub;
#endif
    sys6(SYS_rt_sigaction, sig, (u64)action, 0, 8, 0, 0);
}
static void mask(u64 how, u64 sig) {
    u64 set = 1UL << (sig - 1);
    sys6(SYS_rt_sigprocmask, how, (u64)&set, 0, 8, 0, 0);
}
static int is_pending(u64 sig) {
    u64 set = 0;
    sys6(SYS_rt_sigpending, (u64)&set, 8, 0, 0, 0, 0);
    return (set >> (sig - 1)) & 1;
}

/* "name: status=N", "name: none" or "name: error N"; a status is printed only for the child asked about */
static void reap(const char *name, i64 pid, u64 options) {
    unsigned status = 0;
    i64 r = sys6(SYS_wait4, (u64)pid, (u64)&status, options, 0, 0, 0);
    put(name);
    put(": ");
    if (r == pid) {
        put("status=");
        putdec(status);
    } else if (r == 0) {
        put("none");
    } else {
        put("error ");
        num(-r);
    }
    put("\n");
}

/* waitid(P_PID): "name: code=C status=S", "name: none" or "name: error N" */
static void peek(const char *name, i64 pid, u64 options) {
    int info[32] = {0};
    i64 r = sys6(SYS_waitid, 1, (u64)pid, (u64)info, options, 0, 0);
    put(name);
    put(": ");
    if (r < 0) {
        put("error ");
        num(-r);
    } else if (info[4] == 0) {
        put("none");
    } else {
        put("code=");
        num(info[2]);
        put(" status=");
        num(info[6]);
    }
    put("\n");
}

static i64 looper(void) {
    i64 pid = fork_();
    if (pid == 0) {
        for (;;) {
            nap(1);
        }
    }
    return pid;
}

/* waits, without consuming the report, until the child is stopped */
static void until_stopped(i64 pid) {
    int info[32] = {0};
    sys6(SYS_waitid, 1, (u64)pid, (u64)info, WSTOPPED | WNOWAIT, 0, 0);
}

static volatile u64 chld_seen, chld_code, chld_status, cont_seen;

static void on_chld(u64 sig, int *info, void *context) {
    (void)sig;
    (void)context;
    chld_code = (u64)(i64)info[2];
    chld_status = (u64)(i64)info[6];
    chld_seen = chld_seen + 1;
}
static void on_cont(u64 sig) {
    (void)sig;
    cont_seen = 1;
}
static void on_usr1(u64 sig) {
    (void)sig;
    put("child: SIGUSR1 handled\n");
}

static void chld_report(const char *name) {
    put(name);
    put(": SIGCHLD seen=");
    putdec(chld_seen);
    if (chld_seen) {
        put(" code=");
        num((i64)chld_code);
        put(" status=");
        num((i64)chld_status);
    }
    put("\n");
    chld_seen = 0;
}

static volatile u64 ticks;
static char counter_stack[16384] __attribute__((aligned(16)));
static volatile unsigned counter_tid;

static void counter(u64 arg) {
    (void)arg;
    for (;;) {
        nap(1);
        ticks = ticks + 1;
    }
}

static i64 spawn(u64 flags, void (*fn)(u64), u64 arg, char *stack_top, volatile unsigned *tid) {
    register u64 x8 __asm__("x8") = SYS_clone;
    register u64 x0 __asm__("x0") = flags;
    register u64 x1 __asm__("x1") = (u64)stack_top;
    register u64 x2 __asm__("x2") = (u64)tid;
    register u64 x3 __asm__("x3") = 0;
    register u64 x4 __asm__("x4") = (u64)tid;
    register u64 x9 __asm__("x9") = arg;
    register u64 x10 __asm__("x10") = (u64)fn;
    __asm__ volatile("svc #0\n"
                     "cbnz x0, 1f\n"
                     "mov x0, x9\n"
                     "blr x10\n"
                     "mov x8, #93\n"
                     "mov x0, #0\n"
                     "svc #0\n"
                     "1:\n"
                     : "+r"(x0)
                     : "r"(x8), "r"(x1), "r"(x2), "r"(x3), "r"(x4), "r"(x9), "r"(x10)
                     : "memory", "x30");
    return (i64)x0;
}

static void stop_and_continue(void) {
    i64 child = looper();
    line("cont of a running child", kill_(child, SIGCONT));
    peek("continued, none yet", child, WCONTINUED | WNOHANG);
    reap("running child", child, WNOHANG | WUNTRACED | WCONTINUED);

    line("stop", kill_(child, SIGSTOP));
    reap("stopped", child, WUNTRACED);
    reap("stop told once", child, WNOHANG | WUNTRACED);
    peek("stop told once (waitid)", child, WSTOPPED | WNOHANG);
    line("stop again", kill_(child, SIGSTOP));
    nap(10);
    reap("no second stop", child, WNOHANG | WUNTRACED);

    line("cont", kill_(child, SIGCONT));
    peek("continued, kept", child, WCONTINUED | WNOWAIT);
    peek("continued", child, WCONTINUED);
    peek("continued told once", child, WCONTINUED | WNOHANG);

    kill_(child, SIGSTOP);
    peek("stopped, kept", child, WSTOPPED | WNOWAIT);
    reap("plain wait ignores a stop", child, WNOHANG);
    peek("stopped, taken", child, WSTOPPED);
    peek("stopped, gone", child, WSTOPPED | WNOHANG);

    kill_(child, SIGCONT);
    kill_(child, SIGSTOP);
    until_stopped(child);
    kill_(child, SIGCONT);
    reap("a continue replaces an unread stop", child, WNOHANG | WUNTRACED | WCONTINUED);
    reap("then nothing", child, WNOHANG | WUNTRACED | WCONTINUED);

    kill_(child, SIGSTOP);
    until_stopped(child);
    kill_(child, SIGCONT);
    kill_(child, SIGSTOP);
    until_stopped(child);
    reap("a stop replaces an unread continue", child, WNOHANG | WUNTRACED | WCONTINUED);
    reap("then nothing", child, WNOHANG | WUNTRACED | WCONTINUED);

    line("SIGTERM to a stopped child", kill_(child, SIGTERM));
    nap(20);
    reap("it stays stopped", child, WNOHANG);
    kill_(child, SIGCONT);
    reap("continued, SIGTERM ends it", child, 0);

    child = looper();
    kill_(child, SIGSTOP);
    reap("stopped", child, WUNTRACED);
    line("SIGKILL to a stopped child", kill_(child, SIGKILL));
    reap("killed", child, 0);

    child = fork_();
    if (child == 0) {
        exit_(0);
    }
    peek("a zombie", child, WEXITED | WNOWAIT);
    peek("a zombie has no stop", child, WSTOPPED);
    reap("reaped", child, 0);
}

static void sigchld(void) {
    handle(SIGCHLD, (void *)on_chld, SA_SIGINFO | SA_RESTART);
    i64 child = looper();
    kill_(child, SIGSTOP);
    /* Linux can let the parent reap the stop before it has built SIGCHLD, which then reports status 0: wait for the
     * signal first. */
    for (int i = 0; i < 2000 && !chld_seen; i++) {
        nap(1);
    }
    reap("stopped", child, WUNTRACED);
    chld_report("stop");
    kill_(child, SIGCONT);
    reap("continued", child, WCONTINUED);
    for (int i = 0; i < 2000 && !chld_seen; i++) {
        nap(1);
    }
    chld_report("continue");

    handle(SIGCHLD, (void *)on_chld, SA_SIGINFO | SA_RESTART | SA_NOCLDSTOP);
    kill_(child, SIGSTOP);
    reap("stopped with SA_NOCLDSTOP", child, WUNTRACED);
    nap(20);
    chld_report("stop with SA_NOCLDSTOP");
    kill_(child, SIGCONT);
    reap("continued with SA_NOCLDSTOP", child, WCONTINUED);
    nap(20);
    chld_report("continue with SA_NOCLDSTOP");
    kill_(child, SIGKILL);
    reap("killed", child, 0);
    chld_report("death with SA_NOCLDSTOP");
    handle(SIGCHLD, 0, 0);
}

static void self_stop(void) {
    i64 child = fork_();
    if (child == 0) {
        handle(SIGCONT, (void *)on_cont, 0);
        handle(SIGUSR1, (void *)on_usr1, 0);
        i64 r = kill_(getpid_(), SIGSTOP);
        put("child: resumed\n");
        exit_(r == 0 && cont_seen ? 42 : 1);
    }
    reap("child stopped itself", child, WUNTRACED);
    kill_(child, SIGUSR1);
    nap(20);
    put("parent: continuing\n");
    kill_(child, SIGCONT);
    reap("child exit", child, 0);

    for (int ignored = 0; ignored < 2; ignored++) {
        child = fork_();
        if (child == 0) {
            if (ignored) {
                handle(SIGCONT, (void *)1, 0); /* SIG_IGN */
            } else {
                mask(0, SIGCONT); /* SIG_BLOCK */
            }
            kill_(getpid_(), SIGSTOP);
            exit_(43 + is_pending(SIGCONT));
        }
        reap(ignored ? "stopped, SIGCONT ignored" : "stopped, SIGCONT blocked", child, WUNTRACED);
        kill_(child, SIGCONT);
        reap("resumed", child, 0);
    }
}

/* a pending stop signal and a pending SIGCONT discard each other when the other is sent */
static void discards(void) {
    i64 child = fork_();
    if (child == 0) {
        i64 me = getpid_();
        mask(0, SIGTSTP);
        sys6(SYS_tgkill, (u64)me, (u64)sys6(SYS_gettid, 0, 0, 0, 0, 0, 0), SIGTSTP, 0, 0, 0);
        line("SIGTSTP pending", is_pending(SIGTSTP));
        kill_(me, SIGCONT);
        line("after SIGCONT, SIGTSTP pending", is_pending(SIGTSTP));
        mask(0, SIGCONT);
        kill_(me, SIGCONT);
        line("SIGCONT pending", is_pending(SIGCONT));
        kill_(me, SIGTSTP);
        line("after SIGTSTP, SIGCONT pending", is_pending(SIGCONT));
        line("after SIGTSTP, SIGTSTP pending", is_pending(SIGTSTP));
        handle(SIGTSTP, (void *)1, 0);
        line("ignored, SIGTSTP pending", is_pending(SIGTSTP));
        exit_(0);
    }
    reap("discards", child, 0);
}

/* SIGTSTP and friends do nothing in an orphaned process group, so these run in a group whose parent is outside it */
static void terminal_stops(void) {
    i64 leader = fork_();
    if (leader == 0) {
        sys6(SYS_setpgid, 0, 0, 0, 0, 0, 0);
        for (u64 sig = SIGTSTP; sig <= SIGTTOU; sig++) {
            i64 child = looper();
            line("signal", (i64)sig);
            kill_(child, sig);
            reap("stopped", child, WUNTRACED);
            kill_(child, SIGKILL);
            reap("killed", child, 0);
        }
        exit_(0);
    }
    reap("group leader", leader, 0);
}

static void threads_stop_too(void) {
    i64 child = fork_();
    if (child == 0) {
        spawn(THREAD_FLAGS, counter, 0, counter_stack + sizeof(counter_stack), &counter_tid);
        nap(10);
        u64 before = ticks;
        kill_(getpid_(), SIGSTOP);
        exit_(ticks - before < 20 ? 45 : 1);
    }
    reap("two threads stopped", child, WUNTRACED);
    nap(60);
    kill_(child, SIGCONT);
    reap("the other thread was stopped as well", child, 0);
}

/* the first process stops itself and only its child can continue it */
static void main_stops(void) {
    i64 child = fork_();
    if (child == 0) {
        i64 parent = sys6(SYS_getppid, 0, 0, 0, 0, 0, 0);
        for (int i = 0; i < 500; i++) {
            nap(10);
            kill_(parent, SIGCONT);
        }
        exit_(0);
    }
    line("first process stops and is continued", kill_(getpid_(), SIGSTOP));
    kill_(child, SIGKILL);
    reap("helper", child, 0);
}

void _start(void) {
    stop_and_continue();
    sigchld();
    self_stop();
    discards();
    terminal_stops();
    threads_stop_too();
    main_stops();
    put("stopcont: done\n");
    quit(0);
}
