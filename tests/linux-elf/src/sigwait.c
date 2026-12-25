/* rt_sigtimedwait, the system call behind sigwait, sigwaitinfo and sigtimedwait (#1091 M4).
 *
 * Checks the errno order, what is taken first from the two pending queues, the siginfo, timeouts, waits
 * ended by another thread, by an interval timer and by another process, and EINTR. Only values that do
 * not depend on the schedule are printed. tests/linux-elf/sigwait.expected is what this program prints
 * under qemu-aarch64 8.2.2. */
#include "common.h"

#define SYS_futex 98
#define SYS_nanosleep 101
#define SYS_setitimer 103
#define SYS_sched_yield 124
#define SYS_kill 129
#define SYS_tgkill 131
#define SYS_rt_sigaction 134
#define SYS_rt_sigprocmask 135
#define SYS_rt_sigpending 136
#define SYS_rt_sigtimedwait 137
#define SYS_rt_sigqueueinfo 138
#define SYS_getpid 172
#define SYS_getppid 173
#define SYS_gettid 178
#define SYS_clone 220
#define SYS_wait4 260

#define THREAD_FLAGS (0x100 | 0x200 | 0x400 | 0x800 | 0x10000 | 0x40000 | 0x80000 | 0x100000 | 0x200000 | 0x1000000)

#define SIGQUIT 3
#define SIGKILL 9
#define SIGUSR1 10
#define SIGUSR2 12
#define SIGALRM 14
#define SIGTERM 15
#define SIGCHLD 17
#define SIGSTOP 19
#define SIGTSTP 20
#define SIGSYS 31
#define RTMIN 34
#define SIG_SETMASK 2
#define SIG_DFL 0
#define SIG_IGN 1
#define SA_RESTART 0x10000000UL
#define SA_RESTORER 0x04000000UL
#define BIT(s) (1UL << ((s) - 1))

struct ksigaction {
    u64 handler, flags, restorer, mask;
};
struct timespec {
    i64 sec, nsec;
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

static volatile int handled[65];
static void __attribute__((naked)) restorer(void) { __asm__ volatile("mov x8, #139\nsvc #0\n"); }
static void handler(int sig) { handled[sig]++; }
static void act(int sig, u64 h, u64 flags) {
    struct ksigaction a = {h, flags | SA_RESTORER, (u64)restorer, 0};
    sys6(SYS_rt_sigaction, sig, (u64)&a, 0, 8, 0, 0);
}
static void setmask(u64 mask) { sys6(SYS_rt_sigprocmask, SIG_SETMASK, (u64)&mask, 0, 8, 0, 0); }
static u64 pending(void) {
    u64 set = 0;
    sys6(SYS_rt_sigpending, (u64)&set, 8, 0, 0, 0, 0);
    return set;
}
static i64 getpid_(void) { return sys6(SYS_getpid, 0, 0, 0, 0, 0, 0); }
static void msleep(i64 ms) {
    struct timespec t = {0, ms * 1000000L};
    sys6(SYS_nanosleep, (u64)&t, 0, 0, 0, 0, 0);
}
static void yield(void) { sys6(SYS_sched_yield, 0, 0, 0, 0, 0, 0); }

/* siginfo: si_signo 0, si_code 8, si_pid 16, si_uid 20, si_status or si_value 24 */
struct info {
    int word[32];
};
#define CODE(i) ((i).word[2])
#define PID(i) ((i).word[4])
#define VALUE(i) ((i).word[6])

/* `ms` < 0 waits for ever */
static i64 wait_for(u64 set, struct info *info, i64 ms) {
    struct timespec t = {ms / 1000, (ms % 1000) * 1000000L};
    return sys6(SYS_rt_sigtimedwait, (u64)&set, (u64)info, ms < 0 ? 0 : (u64)&t, 8, 0, 0);
}

static void alarm_in(i64 ms) {
    i64 it[4] = {0, 0, 0, ms * 1000};
    sys6(SYS_setitimer, 0, (u64)it, 0, 0, 0, 0);
}

static void errors(i64 pid) {
    u64 set = BIT(SIGUSR1);
    line("einval_size", sys6(SYS_rt_sigtimedwait, 1, 0, 1, 4, 0, 0));
    line("efault_set", sys6(SYS_rt_sigtimedwait, 1, 0, 1, 8, 0, 0));
    line("efault_timeout", sys6(SYS_rt_sigtimedwait, (u64)&set, 0, 1, 8, 0, 0));
    struct timespec big = {0, 1000000000}, past = {-1, 0};
    line("einval_nsec", sys6(SYS_rt_sigtimedwait, (u64)&set, 0, (u64)&big, 8, 0, 0));
    line("einval_sec", sys6(SYS_rt_sigtimedwait, (u64)&set, 0, (u64)&past, 8, 0, 0));
    line("eagain_zero", wait_for(set, 0, 0));
    line("eagain_timeout", wait_for(set, 0, 20));
    setmask(BIT(SIGUSR1));
    sys6(SYS_kill, pid, SIGUSR1, 0, 0, 0, 0);
    sys6(SYS_rt_sigtimedwait, (u64)&set, 0, (u64)&big, 8, 0, 0);
    line("einval_keeps_pending", pending() == BIT(SIGUSR1));
    line("info_efault", sys6(SYS_rt_sigtimedwait, (u64)&set, 1, 0, 8, 0, 0));
    line("info_efault_consumed", pending() == 0);
}

static void one_thread(i64 pid) {
    struct info info;
    setmask(BIT(SIGUSR1) | BIT(SIGUSR2) | BIT(SIGSYS) | BIT(SIGTERM) | BIT(SIGCHLD) | BIT(RTMIN) | BIT(RTMIN + 1));
    sys6(SYS_kill, pid, SIGUSR1, 0, 0, 0, 0);
    line("kill", wait_for(BIT(SIGUSR1), &info, 0));
    line("kill_code", CODE(info));
    line("kill_from_self", PID(info) == pid);
    sys6(SYS_tgkill, pid, pid, SIGUSR1, 0, 0, 0);
    line("tgkill", wait_for(BIT(SIGUSR1), &info, 0));
    line("tgkill_code", CODE(info));
    line("tgkill_from_self", PID(info) == pid);
    sys6(SYS_kill, pid, SIGUSR1, 0, 0, 0, 0);
    line("null_info", wait_for(BIT(SIGUSR1), 0, -1));
    /* the thread's own queue is emptied before the process's */
    sys6(SYS_kill, pid, SIGUSR1, 0, 0, 0, 0);
    sys6(SYS_tgkill, pid, pid, SIGUSR2, 0, 0, 0);
    line("thread_queue_first", wait_for(BIT(SIGUSR1) | BIT(SIGUSR2), 0, 0));
    line("then_process_queue", wait_for(BIT(SIGUSR1) | BIT(SIGUSR2), 0, 0));
    /* a synchronous signal goes first, whatever its number */
    sys6(SYS_tgkill, pid, pid, SIGUSR1, 0, 0, 0);
    sys6(SYS_tgkill, pid, pid, SIGSYS, 0, 0, 0);
    line("synchronous_first", wait_for(BIT(SIGUSR1) | BIT(SIGSYS), 0, 0));
    line("then_asynchronous", wait_for(BIT(SIGUSR1) | BIT(SIGSYS), 0, 0));
    /* real-time signals queue, lowest number first; a standard signal is pending once */
    sys6(SYS_tgkill, pid, pid, RTMIN + 1, 0, 0, 0);
    sys6(SYS_tgkill, pid, pid, RTMIN, 0, 0, 0);
    sys6(SYS_tgkill, pid, pid, RTMIN, 0, 0, 0);
    u64 rt = BIT(RTMIN) | BIT(RTMIN + 1);
    line("rt_1", wait_for(rt, 0, 0));
    line("rt_2", wait_for(rt, 0, 0));
    line("rt_3", wait_for(rt, 0, 0));
    line("rt_4", wait_for(rt, 0, 0));
    sys6(SYS_kill, pid, SIGUSR1, 0, 0, 0, 0);
    sys6(SYS_kill, pid, SIGUSR1, 0, 0, 0, 0);
    line("standard_1", wait_for(BIT(SIGUSR1), 0, 0));
    line("standard_2", wait_for(BIT(SIGUSR1), 0, 0));
    line("kill_and_stop_not_waited", wait_for(BIT(SIGKILL) | BIT(SIGSTOP), 0, 0));
    struct info queued = {{RTMIN, 0, -1, 0, (int)pid, 0, 4242}};
    sys6(SYS_rt_sigqueueinfo, pid, RTMIN, (u64)&queued, 0, 0, 0);
    line("sigqueue", wait_for(BIT(RTMIN), &info, 0));
    line("sigqueue_code", CODE(info));
    line("sigqueue_value", VALUE(info));
    /* a blocked signal is kept whatever its disposition */
    act(SIGTERM, SIG_IGN, 0);
    sys6(SYS_kill, pid, SIGTERM, 0, 0, 0, 0);
    line("blocked_ignored", wait_for(BIT(SIGTERM), 0, 0));
    sys6(SYS_kill, pid, SIGCHLD, 0, 0, 0, 0);
    line("blocked_default_ignore", wait_for(BIT(SIGCHLD), 0, 0));
    act(SIGUSR1, (u64)handler, 0);
    sys6(SYS_kill, pid, SIGUSR1, 0, 0, 0, 0);
    line("blocked_handler", wait_for(BIT(SIGUSR1), 0, 0));
    line("blocked_handler_ran", handled[SIGUSR1]);
    /* an ignored signal that is not blocked is dropped when it is sent */
    setmask(0);
    act(SIGUSR2, SIG_IGN, 0);
    sys6(SYS_kill, pid, SIGUSR2, 0, 0, 0, 0);
    line("unblocked_ignored", wait_for(BIT(SIGUSR2), 0, 0));
    act(SIGTERM, SIG_DFL, 0);
}

static char stacks[2][16384] __attribute__((aligned(16)));
static volatile int ctids[2];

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

/* what each worker is told to do, and what it found */
static volatile u64 worker_mask[2], worker_set[2];
static volatile i64 worker_ms[2], worker_tid[2], result[2], result_code[2];
static volatile u64 still_pending[2];
static volatile int about_to_wait[2], done[2];

static void waiter(int id) {
    struct info info = {{0}};
    worker_tid[id] = sys6(SYS_gettid, 0, 0, 0, 0, 0, 0);
    setmask(worker_mask[id]);
    __atomic_store_n(&about_to_wait[id], 1, __ATOMIC_RELEASE);
    result[id] = wait_for(worker_set[id], &info, worker_ms[id]);
    result_code[id] = CODE(info);
    still_pending[id] = pending();
    __atomic_store_n(&done[id], 1, __ATOMIC_RELEASE);
}

/* starts a waiter and lets it get into its wait */
static void start_waiter(int id, u64 mask, u64 set, i64 ms) {
    worker_mask[id] = mask;
    worker_set[id] = set;
    worker_ms[id] = ms;
    about_to_wait[id] = 0;
    done[id] = 0;
    spawn(id, waiter);
    while (!__atomic_load_n(&about_to_wait[id], __ATOMIC_ACQUIRE)) {
        yield();
    }
    msleep(30);
}

static void late_kill(int id) {
    (void)id;
    msleep(50);
    sys6(SYS_kill, getpid_(), SIGUSR1, 0, 0, 0, 0);
}

static void timeout_then_tgkill(int id) {
    result[id] = wait_for(BIT(SIGUSR2), 0, 20);
    sys6(SYS_tgkill, getpid_(), worker_tid[0], SIGUSR1, 0, 0, 0);
}

static void threads(i64 pid) {
    u64 both = BIT(SIGUSR1) | BIT(SIGUSR2);
    setmask(both);

    start_waiter(0, both, BIT(SIGUSR1), -1);
    sys6(SYS_tgkill, pid, worker_tid[0], SIGUSR1, 0, 0, 0);
    join(0);
    line("thread_sigwaitinfo_tgkill", result[0]);
    line("thread_sigwaitinfo_tgkill_code", result_code[0]);

    start_waiter(0, both, BIT(SIGUSR1), -1);
    sys6(SYS_kill, pid, SIGUSR1, 0, 0, 0, 0);
    join(0);
    line("thread_sigwaitinfo_kill", result[0]);
    line("thread_sigwaitinfo_kill_code", result_code[0]);

    /* a tgkill reaches only the named waiter */
    start_waiter(0, both, BIT(SIGUSR1), 100);
    start_waiter(1, both, BIT(SIGUSR1), 2000);
    sys6(SYS_tgkill, pid, worker_tid[1], SIGUSR1, 0, 0, 0);
    join(0);
    join(1);
    line("other_waiter", result[0]);
    line("named_waiter", result[1]);

    /* the shorter timeout ends first, and its thread then ends the longer wait */
    start_waiter(0, both, BIT(SIGUSR1), 2000);
    spawn(1, timeout_then_tgkill);
    join(1);
    join(0);
    line("short_timeout", result[1]);
    line("long_wait", result[0]);

    /* a timeout runs out while another thread keeps sleeping */
    start_waiter(0, both, BIT(SIGUSR1), 40);
    while (!__atomic_load_n(&done[0], __ATOMIC_ACQUIRE)) {
        msleep(1);
    }
    join(0);
    line("timeout_beside_a_sleeper", result[0]);

    /* a handled signal that is not waited for ends the wait with EINTR, SA_RESTART or not */
    act(SIGUSR2, (u64)handler, SA_RESTART);
    handled[SIGUSR2] = 0;
    start_waiter(0, BIT(SIGUSR1), BIT(SIGUSR1), 2000);
    do {
        sys6(SYS_tgkill, pid, worker_tid[0], SIGUSR2, 0, 0, 0);
        msleep(5);
    } while (!__atomic_load_n(&done[0], __ATOMIC_ACQUIRE));
    join(0);
    line("eintr", result[0]);
    line("eintr_handler_ran", handled[SIGUSR2] > 0);

    act(SIGUSR2, SIG_IGN, 0);
    start_waiter(0, BIT(SIGUSR1), BIT(SIGUSR1), 100);
    sys6(SYS_tgkill, pid, worker_tid[0], SIGUSR2, 0, 0, 0);
    join(0);
    line("ignored_signal_no_eintr", result[0]);

    /* a waited signal the waiter did not block is taken by the wait, not by the handler */
    act(SIGUSR2, (u64)handler, 0);
    handled[SIGUSR2] = 0;
    start_waiter(0, 0, BIT(SIGUSR2), 2000);
    sys6(SYS_tgkill, pid, worker_tid[0], SIGUSR2, 0, 0, 0);
    join(0);
    line("unblocked_waited", result[0]);
    line("unblocked_waited_handler_ran", handled[SIGUSR2]);

    /* a blocked signal that is not waited for neither ends the wait nor is lost */
    start_waiter(0, both, BIT(SIGUSR1), 2000);
    sys6(SYS_tgkill, pid, worker_tid[0], SIGUSR2, 0, 0, 0);
    sys6(SYS_tgkill, pid, worker_tid[0], SIGUSR1, 0, 0, 0);
    join(0);
    line("blocked_other", result[0]);
    line("blocked_other_still_pending", still_pending[0] == BIT(SIGUSR2));

    /* the main thread waits, and the sender does not block the signal: the main thread still gets it */
    act(SIGUSR1, (u64)handler, 0);
    handled[SIGUSR1] = 0;
    setmask(0);
    spawn(0, late_kill);
    line("main_waits", wait_for(BIT(SIGUSR1), 0, 2000));
    join(0);
    line("main_waits_handler_ran", handled[SIGUSR1]);

    /* the main thread does not block the signal and is not waiting: its handler runs, not the waiter */
    start_waiter(0, BIT(SIGUSR1), BIT(SIGUSR1), 150);
    sys6(SYS_kill, pid, SIGUSR1, 0, 0, 0, 0);
    join(0);
    line("unblocked_main_handler_ran", handled[SIGUSR1]);
    line("unblocked_main_waiter", result[0]);
}

static i64 fork_(void) { return sys6(SYS_clone, SIGCHLD, 0, 0, 0, 0, 0); }

/* the raw wait status */
static int reap(i64 child) {
    int status = 0;
    while (sys6(SYS_wait4, (u64)child, (u64)&status, 0, 0, 0, 0) != child) {
    }
    return status;
}

static void timer(void) {
    struct info info;
    setmask(BIT(SIGALRM));
    alarm_in(20);
    line("alarm", wait_for(BIT(SIGALRM), &info, -1));
    line("alarm_code", CODE(info));

    setmask(0);
    act(SIGALRM, (u64)handler, 0);
    alarm_in(20);
    line("alarm_eintr", wait_for(BIT(SIGUSR1), 0, -1));
    line("alarm_handler_ran", handled[SIGALRM]);

    setmask(BIT(SIGALRM));
    start_waiter(0, BIT(SIGALRM), BIT(SIGALRM), -1);
    alarm_in(20);
    join(0);
    line("alarm_to_a_thread", result[0]);
    act(SIGALRM, SIG_DFL, 0);
}

/* a child that waits for `set`, sent `sig` by the parent once it is waiting; returns its wait status */
static int signal_a_waiting_child(u64 set, int sig) {
    i64 child = fork_();
    if (child == 0) {
        quit((int)wait_for(set, 0, 2000));
    }
    msleep(50);
    sys6(SYS_kill, (u64)child, (u64)sig, 0, 0, 0, 0);
    return reap(child);
}

static void processes(i64 pid) {
    struct info info;
    setmask(BIT(SIGCHLD));
    i64 child = fork_();
    if (child == 0) {
        quit(3);
    }
    line("sigchld", wait_for(BIT(SIGCHLD), &info, -1));
    line("sigchld_code", CODE(info));
    line("sigchld_from_child", PID(info) == child);
    line("sigchld_status", VALUE(info));
    reap(child);

    setmask(BIT(SIGCHLD) | BIT(SIGUSR1));
    child = fork_();
    if (child == 0) {
        msleep(20);
        sys6(SYS_kill, (u64)sys6(SYS_getppid, 0, 0, 0, 0, 0, 0), SIGUSR1, 0, 0, 0, 0);
        quit(0);
    }
    line("from_child", wait_for(BIT(SIGUSR1), &info, -1));
    line("from_child_code", CODE(info));
    line("from_child_pid_is_child", PID(info) == child);
    reap(child);
    line("then_sigchld", wait_for(BIT(SIGCHLD), 0, 0));

    child = fork_();
    if (child == 0) {
        i64 got = wait_for(BIT(SIGUSR1), &info, -1);
        quit(got == SIGUSR1 && CODE(info) == 0 && PID(info) == pid ? 5 : 6);
    }
    msleep(50);
    sys6(SYS_kill, (u64)child, SIGUSR1, 0, 0, 0, 0);
    line("child_waiter_exit", reap(child) >> 8);

    /* the default action of a signal that is not blocked, waited for or not */
    setmask(0);
    line("unblocked_waited_term_status", signal_a_waiting_child(BIT(SIGTERM), SIGTERM));
    line("unblocked_waited_quit_exit", signal_a_waiting_child(BIT(SIGQUIT), SIGQUIT) >> 8);
    line("unblocked_waited_tstp_exit", signal_a_waiting_child(BIT(SIGTSTP), SIGTSTP) >> 8);
    child = fork_();
    if (child == 0) {
        alarm_in(20);
        quit((int)wait_for(BIT(SIGUSR1), 0, -1));
    }
    line("unwaited_alarm_status", reap(child));
}

/* Waits that nothing can ever end: Linux hangs, so these are not part of the recorded run. */
static void forever(const char *mode, i64 pid) {
    u64 usr = BIT(SIGUSR1) | BIT(SIGUSR2);
    setmask(usr);
    if (mode[7] == '-' && mode[8] == 't') { /* forever-threads */
        start_waiter(0, usr, BIT(SIGUSR1), -1);
        start_waiter(1, usr, BIT(SIGUSR2), -1);
        join(0);
    }
    if (mode[7] == '-' && mode[8] == 'a') { /* forever-alarm: a periodic SIGALRM that no thread can take */
        setmask(usr | BIT(SIGALRM));
        i64 it[4] = {0, 1000, 0, 1000};
        sys6(SYS_setitimer, 0, (u64)it, 0, 0, 0, 0);
    }
    (void)pid;
    line("returned", wait_for(BIT(SIGUSR1), 0, -1));
}

/* The leader exits while a thread is in a timed wait: what it did not block no longer counts. */
static void outlive_the_leader(int id) {
    (void)id;
    setmask(BIT(SIGUSR1) | BIT(SIGUSR2));
    __atomic_store_n(&about_to_wait[0], 1, __ATOMIC_RELEASE);
    line("wait_across_leader_exit", wait_for(BIT(SIGUSR2), 0, 100));
    sys6(SYS_kill, getpid_(), SIGUSR1, 0, 0, 0, 0);
    line("then_process_signal", wait_for(BIT(SIGUSR1), 0, 0));
    quit(0);
}

static void leader_exits(void) {
    setmask(0);
    spawn(0, outlive_the_leader);
    while (!__atomic_load_n(&about_to_wait[0], __ATOMIC_ACQUIRE)) {
        yield();
    }
    msleep(20);
    sys6(SYS_exit, 0, 0, 0, 0, 0, 0);
}

/* Two processes' timeouts come in the order of their lengths, and one that polls with a short timeout does not
 * hold up the other's longer wait. */
static void across_processes(void) {
    setmask(BIT(SIGUSR1));
    i64 child = fork_();
    if (child == 0) {
        quit(wait_for(BIT(SIGUSR1), 0, 2000) == SIGUSR1 ? 0 : 1);
    }
    line("parent_short", wait_for(BIT(SIGUSR1), 0, 100));
    sys6(SYS_kill, (u64)child, SIGUSR1, 0, 0, 0, 0);
    line("child_long_status", reap(child));
    child = fork_();
    if (child == 0) {
        while (wait_for(BIT(SIGUSR1), 0, 10) == -11) {
        }
        quit(0);
    }
    line("parent_long", wait_for(BIT(SIGUSR1), 0, 200));
    sys6(SYS_kill, (u64)child, SIGUSR1, 0, 0, 0, 0);
    line("child_poller_status", reap(child));
}

static void poller(int id) {
    worker_tid[id] = sys6(SYS_gettid, 0, 0, 0, 0, 0, 0);
    __atomic_store_n(&about_to_wait[id], 1, __ATOMIC_RELEASE);
    while ((result[id] = wait_for(worker_set[id], 0, 0)) == -11) {
    }
}

/* starts a thread that polls for `set` and lets it get into its loop */
static void start_poller(int id, u64 set) {
    worker_set[id] = set;
    about_to_wait[id] = 0;
    spawn(id, poller);
    while (!__atomic_load_n(&about_to_wait[id], __ATOMIC_ACQUIRE)) {
        yield();
    }
    msleep(10);
}

/* A loop of zero-timeout waits lets whoever is to send the signal run: a sibling thread, another process, or both. */
static void polls(i64 pid) {
    setmask(BIT(SIGUSR1) | BIT(SIGUSR2) | BIT(SIGCHLD));
    start_poller(0, BIT(SIGUSR1));
    sys6(SYS_tgkill, pid, worker_tid[0], SIGUSR1, 0, 0, 0);
    join(0);
    line("thread_poll", result[0]);

    i64 child = fork_();
    if (child == 0) {
        while (wait_for(BIT(SIGUSR1), 0, 0) == -11) {
        }
        quit(7);
    }
    msleep(10);
    sys6(SYS_kill, (u64)child, SIGUSR1, 0, 0, 0, 0);
    line("child_poll_sigchld", wait_for(BIT(SIGCHLD), 0, -1));
    line("child_poll_status", reap(child));

    /* two threads poll, and one of them waits on another process */
    start_poller(0, BIT(SIGUSR2));
    child = fork_();
    if (child == 0) {
        msleep(10);
        sys6(SYS_kill, (u64)pid, SIGUSR1, 0, 0, 0, 0);
        quit(0);
    }
    i64 got;
    while ((got = wait_for(BIT(SIGUSR1), 0, 0)) == -11) {
    }
    line("poll_for_child", got);
    sys6(SYS_tgkill, pid, worker_tid[0], SIGUSR2, 0, 0, 0);
    join(0);
    line("sibling_poll", result[0]);
    reap(child);
}

static int sleep_until_gone(i64 child) {
    int status = 0;
    while (sys6(SYS_wait4, (u64)child, (u64)&status, 1 /* WNOHANG */, 0, 0, 0) == 0) {
        msleep(10);
    }
    return status;
}

/* A process waiting in sigtimedwait gets its SIGALRM while another one stays busy sleeping. */
static void alarms_beside_a_sleeper(void) {
    setmask(BIT(SIGALRM) | BIT(SIGCHLD));
    i64 child = fork_();
    if (child == 0) {
        for (;;) {
            msleep(10);
        }
    }
    alarm_in(50);
    line("waited_alarm", wait_for(BIT(SIGALRM) | BIT(SIGCHLD), 0, -1));
    sys6(SYS_kill, (u64)child, SIGKILL, 0, 0, 0, 0);
    reap(child);

    /* now the child waits and the parent is busy: a handler, then the default action */
    setmask(0);
    act(SIGALRM, (u64)handler, 0);
    child = fork_();
    if (child == 0) {
        alarm_in(50);
        i64 got = wait_for(BIT(SIGUSR1), 0, -1);
        quit(got == -4 && handled[SIGALRM] == 1 ? 5 : 6);
    }
    line("handled_alarm_status", sleep_until_gone(child));
    act(SIGALRM, SIG_DFL, 0);
    child = fork_();
    if (child == 0) {
        alarm_in(50);
        quit((int)wait_for(BIT(SIGUSR1), 0, -1));
    }
    line("default_alarm_status", sleep_until_gone(child));
}

void __attribute__((naked)) _start(void) { __asm__ volatile("mov x0, sp\nbl cmain"); }

void cmain(const u64 *stack) {
    i64 pid = getpid_();
    if (stack[0] > 1) {
        const char *mode = (const char *)stack[2];
        if (mode[0] == 'f') {
            forever(mode, pid);
        } else if (mode[0] == 'a') {
            across_processes();
            quit(0);
        } else if (mode[0] == 'p') {
            polls(pid);
            quit(0);
        } else if (mode[0] == 'b') {
            alarms_beside_a_sleeper();
            quit(0);
        } else {
            leader_exits();
        }
        quit(1);
    }
    errors(pid);
    one_thread(pid);
    threads(pid);
    timer();
    processes(pid);
    quit(0);
}
