/* A handled signal ends a blocked pselect6 or epoll_pwait with EINTR, under the call's signal mask (#1091).
 *
 * Each case runs once with pselect6 and once with epoll_pwait: signals from an interval timer, a thread, the thread
 * itself and a child process; what the call's mask blocks and unblocks; the masks the handlers see and save; pipes
 * and a signalfd. Only values that do not depend on the schedule are printed. tests/linux-elf/waitintr.expected is
 * what this program prints under qemu-aarch64 8.2.2. With the argument "linux" it prints what that version does
 * differently from Linux (it leaves pselect6's timeout alone and loses a signal that the call's mask blocked), and
 * with "select-ignored" or "epoll-blocked" it waits for an alarm that cannot end the wait. */
#include "common.h"

typedef unsigned int u32;

#define SYS_epoll_create1 20
#define SYS_epoll_ctl 21
#define SYS_epoll_pwait 22
#define SYS_close 57
#define SYS_pipe2 59
#define SYS_read 63
#define SYS_pselect6 72
#define SYS_signalfd4 74
#define SYS_futex 98
#define SYS_nanosleep 101
#define SYS_setitimer 103
#define SYS_kill 129
#define SYS_tgkill 131
#define SYS_rt_sigaction 134
#define SYS_rt_sigprocmask 135
#define SYS_rt_sigpending 136
#define SYS_getpid 172
#define SYS_gettid 178
#define SYS_clone 220
#define SYS_wait4 260

#define THREAD_FLAGS (0x100 | 0x200 | 0x400 | 0x800 | 0x10000 | 0x40000 | 0x80000 | 0x100000 | 0x200000 | 0x1000000)

#define SIGUSR1 10
#define SIGUSR2 12
#define SIGALRM 14
#define SIGTERM 15
#define SIGCHLD 17
#define SIGWINCH 28
#define SIG_SETMASK 2
#define SIG_DFL 0
#define SIG_IGN 1
#define SA_SIGINFO 4UL
#define SA_RESTART 0x10000000UL
#define SA_RESTORER 0x04000000UL
#define BIT(s) (1UL << ((s) - 1))
#define EPOLL_CTL_ADD 1
#define SELECT 0
#define EPOLL 1
/* what a set or an event holds that the kernel did not write */
#define UNTOUCHED 0x5555555555555555UL

struct ksigaction {
    u64 handler, flags, restorer, mask;
};
struct timespec {
    i64 sec, nsec;
};
struct event {
    u32 events;
    u64 data;
};

static void num(i64 v) {
    if (v < 0) {
        put("-");
        putdec((u64)-v);
    } else {
        putdec((u64)v);
    }
}
static void line(const char *name, i64 v) {
    put(name);
    put("=");
    num(v);
    put("\n");
}
static void row(int kind, const char *name, i64 v) {
    put(kind == SELECT ? "select " : "epoll ");
    line(name, v);
}

static i64 getpid_(void) { return sys6(SYS_getpid, 0, 0, 0, 0, 0, 0); }
static i64 gettid_(void) { return sys6(SYS_gettid, 0, 0, 0, 0, 0, 0); }
static u64 getmask(void) {
    u64 mask = 0;
    sys6(SYS_rt_sigprocmask, 0, 0, (u64)&mask, 8, 0, 0);
    return mask;
}
static void setmask(u64 mask) { sys6(SYS_rt_sigprocmask, SIG_SETMASK, (u64)&mask, 0, 8, 0, 0); }
static u64 pending(void) {
    u64 set = 0;
    sys6(SYS_rt_sigpending, (u64)&set, 8, 0, 0, 0, 0);
    return set;
}

/* what the handlers saw, in the order they ran */
static volatile int runs;
static volatile int ran[4];
static volatile u64 inside[4], saved[4];
static volatile i64 first_tid_wanted, ran_on_wanted;
static volatile i64 pipe_to_write = -1;

static void __attribute__((naked)) restorer(void) { __asm__ volatile("mov x8, #139\nsvc #0\n"); }
static void handler(int sig, void *info, const u64 *context) {
    int i = runs;
    if (i < 4) {
        ran[i] = sig;
        inside[i] = getmask();
        saved[i] = context[5]; /* uc_sigmask */
    }
    if (gettid_() == first_tid_wanted) {
        ran_on_wanted = 1;
    }
    if (pipe_to_write >= 0) {
        sys3(SYS_write, pipe_to_write, "h", 1);
    }
    runs = i + 1;
}
static void act(int sig, u64 h, u64 flags) {
    struct ksigaction a = {h, flags | SA_SIGINFO | SA_RESTORER, (u64)restorer, 0};
    sys6(SYS_rt_sigaction, sig, (u64)&a, 0, 8, 0, 0);
}
static void catch(int sig, u64 flags) { act(sig, (u64)handler, flags); }

static void alarm_every(i64 first_ms, i64 then_ms) {
    i64 it[4] = {0, then_ms * 1000, 0, first_ms * 1000};
    sys6(SYS_setitimer, 0, (u64)it, 0, 0, 0, 0);
}
static void msleep(i64 ms) {
    struct timespec t = {ms / 1000, (ms % 1000) * 1000000L};
    sys6(SYS_nanosleep, (u64)&t, 0, 0, 0, 0, 0);
}
static void kill_(i64 pid, int sig) { sys6(SYS_kill, (u64)pid, (u64)sig, 0, 0, 0, 0); }

/* the two ends of the pipe the waits watch */
static int fds[2];

static void fresh(void) {
    alarm_every(0, 0);
    for (int sig = SIGUSR1; sig <= SIGWINCH; sig++) {
        if (sig != 19) {
            act(sig, SIG_IGN, 0); /* drops what is pending */
            act(sig, SIG_DFL, 0);
        }
    }
    setmask(0);
    if (fds[1]) {
        sys6(SYS_close, (u64)fds[0], 0, 0, 0, 0, 0);
        sys6(SYS_close, (u64)fds[1], 0, 0, 0, 0, 0);
    }
    sys6(SYS_pipe2, (u64)fds, 0, 0, 0, 0, 0);
    runs = 0;
    ran_on_wanted = 0;
    first_tid_wanted = 0;
    pipe_to_write = -1;
}

/* whether the last wait left its set or event as it was */
struct waited {
    i64 r;
    int untouched;
    struct timespec left;
};

/* waits until `fd` is readable, `ms` (-1: none) pass or a signal; `mask` 0: no signal mask */
static struct waited wait_for(int kind, i64 fd, i64 ms, const u64 *mask) {
    struct waited w = {0, 0, {ms / 1000, (ms % 1000) * 1000000L}};
    if (kind == SELECT) {
        /* a set that names `fd` and one bit above `nfds`, which the kernel would clear if it wrote the word back */
        u64 set = (1UL << fd) | (1UL << 63);
        struct {
            const u64 *mask;
            u64 size;
        } sig = {mask, 8};
        w.r = sys6(SYS_pselect6, (u64)fd + 1, (u64)&set, 0, 0, ms < 0 ? 0 : (u64)&w.left, mask ? (u64)&sig : 0);
        w.untouched = set == ((1UL << fd) | (1UL << 63));
    } else {
        i64 ep = sys6(SYS_epoll_create1, 0, 0, 0, 0, 0, 0);
        struct event want = {1, 7}, got = {0, UNTOUCHED};
        sys6(SYS_epoll_ctl, (u64)ep, EPOLL_CTL_ADD, (u64)fd, (u64)&want, 0, 0);
        w.r = sys6(SYS_epoll_pwait, (u64)ep, (u64)&got, 1, (u64)ms, (u64)mask, 8);
        w.untouched = got.data == UNTOUCHED;
        sys6(SYS_close, (u64)ep, 0, 0, 0, 0, 0);
    }
    return w;
}

static void drain(void) {
    char c;
    sys3(SYS_read, fds[0], &c, 1);
}

static void timer(int kind) {
    fresh();
    catch(SIGALRM, SA_RESTART);
    alarm_every(20, 0);
    struct waited w = wait_for(kind, fds[0], -1, 0);
    row(kind, "alarm_sa_restart", w.r);
    row(kind, "untouched", w.untouched);
    row(kind, "handler_runs", runs);

    fresh();
    catch(SIGALRM, 0);
    alarm_every(20, 0);
    w = wait_for(kind, fds[0], 5000, 0);
    row(kind, "alarm_with_a_timeout", w.r);
    row(kind, "handler_runs", runs);

    /* SIGALRM gets in only through the wait's own mask, so no alarm can land between two waits */
    fresh();
    catch(SIGALRM, SA_RESTART);
    setmask(BIT(SIGALRM));
    alarm_every(10, 10);
    int interrupted = 0;
    u64 none = 0;
    while (runs < 3) {
        interrupted += wait_for(kind, fds[0], -1, &none).r == -4;
    }
    alarm_every(0, 0);
    row(kind, "periodic_alarm_interrupts", interrupted >= 3);

    /* the handler makes the descriptor readable: this call still says EINTR, and the next one finds it */
    fresh();
    catch(SIGALRM, 0);
    pipe_to_write = fds[1];
    alarm_every(20, 0);
    w = wait_for(kind, fds[0], -1, 0);
    row(kind, "self_pipe", w.r);
    row(kind, "self_pipe_again", wait_for(kind, fds[0], -1, 0).r);

    /* a handler with a wait of its own */
    fresh();
    catch(SIGALRM, 0);
    catch(SIGUSR1, 0);
    setmask(BIT(SIGUSR1));
    kill_(getpid_(), SIGUSR1);
    alarm_every(20, 0);
    w = wait_for(kind, fds[0], -1, &none);
    row(kind, "pending_before_the_alarm", w.r);
    row(kind, "handler_runs", runs);
    w = wait_for(kind, fds[0], -1, 0);
    row(kind, "then_the_alarm", w.r);
    row(kind, "handler_runs", runs);
}

static void masks(int kind) {
    i64 pid = getpid_();
    u64 none = 0;

    fresh();
    catch(SIGUSR1, SA_RESTART);
    u64 old = BIT(SIGUSR1) | BIT(SIGWINCH), during = BIT(SIGUSR2);
    setmask(old);
    kill_(pid, SIGUSR1);
    struct waited w = wait_for(kind, fds[0], -1, &during);
    row(kind, "pending_unblocked_by_the_call", w.r);
    row(kind, "untouched", w.untouched);
    row(kind, "handler_runs", runs);
    row(kind, "mask_in_handler", inside[0]);
    row(kind, "mask_saved_for_sigreturn", saved[0]);
    row(kind, "mask_after", getmask());
    row(kind, "pending_after", pending());

    fresh();
    catch(SIGUSR1, 0);
    catch(SIGUSR2, 0);
    old = BIT(SIGUSR1) | BIT(SIGUSR2);
    setmask(old);
    kill_(pid, SIGUSR2);
    kill_(pid, SIGUSR1);
    w = wait_for(kind, fds[0], 5000, &none);
    row(kind, "two_pending", w.r);
    for (int i = 0; i < 2; i++) {
        row(kind, "ran", ran[i]);
        row(kind, "mask_in_handler", inside[i]);
        row(kind, "mask_saved_for_sigreturn", saved[i]);
    }
    row(kind, "mask_after", getmask());

    /* what is ready wins over what is pending, which stays blocked */
    fresh();
    catch(SIGUSR1, 0);
    setmask(BIT(SIGUSR1));
    kill_(pid, SIGUSR1);
    sys3(SYS_write, fds[1], "x", 1);
    w = wait_for(kind, fds[0], -1, &none);
    row(kind, "ready_with_a_signal_pending", w.r);
    row(kind, "handler_runs", runs);
    row(kind, "still_pending", pending() == BIT(SIGUSR1));
    drain();

    /* pending and ignored: epoll_pwait still ends with EINTR, select waits on */
    fresh();
    act(SIGUSR1, SIG_IGN, 0);
    setmask(BIT(SIGUSR1));
    kill_(pid, SIGUSR1);
    w = wait_for(kind, fds[0], 30, &none);
    row(kind, "pending_ignored", w.r);
    row(kind, "pending_after", pending());

    fresh();
    setmask(BIT(SIGCHLD));
    kill_(pid, SIGCHLD);
    w = wait_for(kind, fds[0], 30, &none);
    row(kind, "pending_ignored_by_default", w.r);
    row(kind, "pending_after", pending());

    /* errors come before the mask */
    fresh();
    catch(SIGUSR1, 0);
    setmask(BIT(SIGUSR1));
    kill_(pid, SIGUSR1);
    i64 bad = kind == SELECT ? sys6(SYS_pselect6, 41, (u64)&(u64){1UL << 40}, 0, 0, 0,
                                    (u64)&(struct { const u64 *m; u64 n; }){&none, 8})
                             : sys6(SYS_epoll_pwait, 40, (u64)&(struct event){0, 0}, 1, -1UL, (u64)&none, 8);
    row(kind, "bad_descriptor", bad);
    row(kind, "handler_runs", runs);
}

static char stacks[3][16384] __attribute__((aligned(16)));
static volatile int ctids[3];

/* The tid goes to ctids before clone returns (parent-tid), so join cannot pass a thread that has not run yet:
 * on Linux the child-tid store happens in the child. */
static void spawn(int id, void (*fn)(int)) {
    register u64 x8 __asm__("x8") = SYS_clone;
    register u64 x0 __asm__("x0") = THREAD_FLAGS;
    register u64 x1 __asm__("x1") = (u64)(stacks[id] + sizeof stacks[0]);
    register u64 x2 __asm__("x2") = (u64)&ctids[id];
    register u64 x3 __asm__("x3") = 0x3000 + (u64)id;
    register u64 x4 __asm__("x4") = (u64)&ctids[id];
    register u64 x9 __asm__("x9") = (u64)id;
    register u64 x10 __asm__("x10") = (u64)fn;
    __asm__ volatile(
        "svc #0\n"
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
}

static void join(int id) {
    int t;
    while ((t = __atomic_load_n(&ctids[id], __ATOMIC_ACQUIRE)) != 0) {
        sys6(SYS_futex, (u64)&ctids[id], 0, (u64)t, 0, 0, 0);
    }
}

static int wait_kind;
static volatile i64 waiter_tid, waiter_result, waiter_mask_after, main_tid;
static volatile int waiter_done, main_done;

static void waiter(int id) {
    (void)id;
    waiter_tid = gettid_();
    waiter_result = wait_for(wait_kind, fds[0], -1, 0).r;
    __atomic_store_n(&waiter_done, 1, __ATOMIC_RELEASE);
}

static void masked_waiter(int id) {
    (void)id;
    u64 none = 0;
    waiter_tid = gettid_();
    waiter_result = wait_for(wait_kind, fds[0], -1, &none).r;
    waiter_mask_after = getmask();
    __atomic_store_n(&waiter_done, 1, __ATOMIC_RELEASE);
}

/* gives a signal time to be taken before another is sent; under run-elf a sleep beside a runnable thread only yields */
static void pause_while_unset(const volatile int *flag) {
    for (int i = 0; i < 50 && !__atomic_load_n(flag, __ATOMIC_ACQUIRE); i++) {
        msleep(1);
    }
}

/* signals the process until the main thread's wait is over */
static void process_sender(int id) {
    (void)id;
    while (!__atomic_load_n(&main_done, __ATOMIC_ACQUIRE)) {
        kill_(getpid_(), SIGUSR1);
        pause_while_unset(&main_done);
    }
    sys3(SYS_write, fds[1], "x", 1);
}

static void spinner(int id) {
    (void)id;
    while (!__atomic_load_n(&main_done, __ATOMIC_ACQUIRE)) {
    }
}

static void start(void) {
    waiter_done = 0;
    main_done = 0;
    waiter_tid = 0;
}

static void threads(int kind) {
    i64 pid = getpid_();
    wait_kind = kind;
    main_tid = gettid_();

    /* tgkill to a thread blocked in the wait */
    fresh();
    start();
    catch(SIGUSR1, SA_RESTART);
    spawn(0, waiter);
    while (!__atomic_load_n(&waiter_done, __ATOMIC_ACQUIRE)) {
        msleep(2);
        if (waiter_tid) {
            sys3(SYS_tgkill, pid, waiter_tid, SIGUSR1);
            pause_while_unset(&waiter_done);
        }
    }
    join(0);
    row(kind, "thread_tgkill", waiter_result);

    /* sent before or after the thread waits: its call's mask takes it either way */
    fresh();
    start();
    catch(SIGUSR1, 0);
    setmask(BIT(SIGUSR1));
    spawn(0, masked_waiter);
    while (!waiter_tid) {
        msleep(1);
    }
    sys3(SYS_tgkill, pid, waiter_tid, SIGUSR1);
    join(0);
    row(kind, "thread_tgkill_masked", waiter_result);
    row(kind, "handler_runs", runs);
    row(kind, "thread_mask_after", waiter_mask_after);

    /* a signal for the process goes to the main thread, which is waiting, and not to the busy sender */
    fresh();
    start();
    catch(SIGUSR1, 0);
    first_tid_wanted = main_tid;
    spawn(0, process_sender);
    struct waited w = wait_for(kind, fds[0], -1, 0);
    __atomic_store_n(&main_done, 1, __ATOMIC_RELEASE);
    join(0);
    row(kind, "process_signal_to_main", w.r);
    row(kind, "handled_on_main", ran_on_wanted);

    /* and the main thread alone when another thread waits too */
    fresh();
    start();
    catch(SIGUSR1, 0);
    spawn(1, waiter);
    spawn(0, process_sender);
    w = wait_for(kind, fds[0], -1, 0);
    __atomic_store_n(&main_done, 1, __ATOMIC_RELEASE);
    join(0);
    join(1);
    row(kind, "two_waiters_main", w.r);
    row(kind, "two_waiters_other", waiter_result);

    /* an alarm ends the main thread's wait while another thread never stops */
    fresh();
    start();
    catch(SIGALRM, 0);
    spawn(0, spinner);
    alarm_every(5, 0);
    w = wait_for(kind, fds[0], -1, 0);
    __atomic_store_n(&main_done, 1, __ATOMIC_RELEASE);
    join(0);
    row(kind, "alarm_beside_a_busy_thread", w.r);
}

static i64 fork_(void) { return sys6(SYS_clone, SIGCHLD, 0, 0, 0, 0, 0); }

/* the raw wait status */
static int reap(i64 child) {
    int status = 0;
    while (sys6(SYS_wait4, (u64)child, (u64)&status, 0, 0, 0, 0) != child) {
    }
    return status;
}

/* a child that sleeps, sends `first` to its parent, sleeps, sends `second`, and writes to the pipe; 0 sends nothing */
static i64 sender(int first, int second, int write) {
    i64 parent = getpid_();
    i64 child = fork_();
    if (child == 0) {
        msleep(20);
        if (first) {
            kill_(parent, first);
        }
        msleep(20);
        if (second) {
            kill_(parent, second);
        }
        msleep(20);
        if (write) {
            sys3(SYS_write, fds[1], "x", 1);
        }
        quit(0);
    }
    return child;
}

static void processes(int kind) {
    fresh();
    catch(SIGUSR1, SA_RESTART);
    i64 child = sender(SIGUSR1, 0, 0);
    struct waited w = wait_for(kind, fds[0], -1, 0);
    row(kind, "child_kill", w.r);
    row(kind, "handler_runs", runs);
    reap(child);

    fresh();
    catch(SIGCHLD, SA_RESTART);
    child = sender(0, 0, 0);
    w = wait_for(kind, fds[0], -1, 0);
    row(kind, "child_exit", w.r);
    row(kind, "handler_runs", runs);
    reap(child);

    fresh();
    act(SIGUSR1, SIG_IGN, 0);
    child = sender(SIGUSR1, 0, 1);
    row(kind, "ignored_signal_arrives", wait_for(kind, fds[0], -1, 0).r);
    reap(child);

    /* the call's mask holds off SIGUSR1; SIGUSR2 ends the wait, and SIGUSR1 follows its handler */
    fresh();
    catch(SIGUSR1, 0);
    catch(SIGUSR2, 0);
    u64 during = BIT(SIGUSR1);
    child = sender(SIGUSR1, SIGUSR2, 0);
    w = wait_for(kind, fds[0], -1, &during);
    row(kind, "blocked_then_another", w.r);
    row(kind, "ran", ran[0]);
    row(kind, "ran", ran[1]);
    row(kind, "mask_after", getmask());
    reap(child);

    /* a default action that the call's mask unblocks ends the process */
    fresh();
    child = fork_();
    if (child == 0) {
        u64 none = 0;
        setmask(BIT(SIGTERM));
        kill_(getpid_(), SIGTERM);
        wait_for(kind, fds[0], 1000, &none);
        quit(33);
    }
    row(kind, "default_action_status", reap(child));
}

/* a signalfd in the set: readable by its own signal, and any other handled signal still ends the wait */
static void signalfd(int kind) {
    fresh();
    catch(SIGUSR1, 0);
    catch(SIGUSR2, 0);
    setmask(BIT(SIGUSR1));
    u64 mask = BIT(SIGUSR1), none = 0;
    i64 fd = sys6(SYS_signalfd4, (u64)-1, (u64)&mask, 8, 04000 /* SFD_NONBLOCK */, 0, 0);
    i64 child = sender(SIGUSR2, 0, 0);
    row(kind, "signalfd_and_another_signal", wait_for(kind, fd, -1, 0).r);
    reap(child);
    child = sender(SIGUSR1, 0, 0);
    row(kind, "signalfd_own_signal", wait_for(kind, fd, -1, 0).r);
    reap(child);
    row(kind, "signalfd_unblocked_by_the_call", wait_for(kind, fd, -1, &none).r);
    row(kind, "handler_runs", runs);
    row(kind, "still_pending", pending() == BIT(SIGUSR1));
    sys6(SYS_close, (u64)fd, 0, 0, 0, 0, 0);
}

/* the main thread joins while another waits, so the handler is the main thread's and the wait goes on */
static void joined(int kind) {
    fresh();
    start();
    wait_kind = kind;
    catch(SIGUSR1, 0);
    spawn(0, waiter);
    i64 child = sender(SIGUSR1, 0, 1);
    join(0);
    row(kind, "waiter_beside_a_joining_thread", waiter_result);
    row(kind, "handler_runs", runs);
    reap(child);
}

/* what qemu-aarch64 8.2.2 does not do as Linux does */
static void as_linux(void) {
    fresh();
    catch(SIGALRM, 0);
    alarm_every(100, 0);
    struct waited w = wait_for(SELECT, fds[0], 5000, 0);
    row(SELECT, "interrupted", w.r);
    i64 left_ms = w.left.sec * 1000 + w.left.nsec / 1000000;
    row(SELECT, "time_left_written", left_ms > 3000 && left_ms < 5000);

    /* the call's mask holds off the alarm, which runs its handler once the call has timed out */
    for (int kind = SELECT; kind <= EPOLL; kind++) {
        fresh();
        catch(SIGALRM, 0);
        u64 during = BIT(SIGALRM);
        alarm_every(10, 0);
        w = wait_for(kind, fds[0], 60, &during);
        row(kind, "alarm_blocked_by_the_call", w.r);
        row(kind, "handler_runs_after", runs);
    }

    for (int kind = SELECT; kind <= EPOLL; kind++) {
        fresh();
        catch(SIGUSR1, 0);
        u64 during = BIT(SIGUSR1);
        i64 child = sender(SIGUSR1, 0, 1);
        w = wait_for(kind, fds[0], -1, &during);
        row(kind, "ready_after_a_blocked_signal", w.r);
        row(kind, "handler_runs", runs);
        row(kind, "mask_after", getmask());
        reap(child);
    }
}

/* waits that only an ignored alarm, or one the call's mask blocks, could end */
static void forever(int kind, u64 handler_or_ignore, u64 during) {
    fresh();
    if (handler_or_ignore == SIG_IGN) {
        act(SIGALRM, SIG_IGN, 0);
    } else {
        catch(SIGALRM, 0);
    }
    alarm_every(10, 10);
    wait_for(kind, fds[0], -1, &during);
    line("returned", runs);
}

void __attribute__((naked)) _start(void) { __asm__ volatile("mov x0, sp\nbl cmain"); }

static int same(const char *a, const char *b) {
    while (*a && *a == *b) {
        a++, b++;
    }
    return *a == *b;
}

void cmain(const u64 *stack) {
    if (stack[0] > 1) {
        const char *mode = (const char *)stack[2];
        if (same(mode, "linux")) {
            as_linux();
        } else if (same(mode, "select-ignored")) {
            forever(SELECT, SIG_IGN, 0);
        } else if (same(mode, "epoll-blocked")) {
            forever(EPOLL, 2, BIT(SIGALRM));
        }
        quit(0);
    }
    for (int kind = SELECT; kind <= EPOLL; kind++) {
        timer(kind);
        masks(kind);
        threads(kind);
        processes(kind);
        signalfd(kind);
        joined(kind);
    }
    quit(0);
}
