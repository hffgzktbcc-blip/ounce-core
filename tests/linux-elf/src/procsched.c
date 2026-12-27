/* Process identity and scheduling calls: sched_setscheduler and sched_setparam, setreuid and setregid, and queries
 * that name the caller by its own pid, thread id or process group, also in a forked child (whose pid is not 1).
 * Prints only what Linux fixes for an unprivileged process with RLIMIT_RTPRIO and RLIMIT_NICE of 0 (a negative
 * number is -errno): ids and priorities are compared, not printed. `procsched.expected` is what this same ELF prints
 * under `qemu-aarch64` 8.2.2 as uid and gid 1000. */
#include "common.h"

#define SYS_futex 98
#define SYS_sched_setparam 118
#define SYS_sched_setscheduler 119
#define SYS_sched_getscheduler 120
#define SYS_sched_getparam 121
#define SYS_sched_setaffinity 122
#define SYS_sched_getaffinity 123
#define SYS_setpriority 140
#define SYS_getpriority 141
#define SYS_setregid 143
#define SYS_setreuid 145
#define SYS_setresuid 147
#define SYS_getresuid 148
#define SYS_setresgid 149
#define SYS_getresgid 150
#define SYS_setfsuid 151
#define SYS_setfsgid 152
#define SYS_setpgid 154
#define SYS_getpgid 155
#define SYS_getpid 172
#define SYS_getuid 174
#define SYS_geteuid 175
#define SYS_getgid 176
#define SYS_getegid 177
#define SYS_gettid 178
#define SYS_clone 220
#define SYS_wait4 260

#define OTHER 0
#define FIFO 1
#define RR 2
#define BATCH 3
#define IDLE 5
#define RESET_ON_FORK 0x40000000
#define SIGCHLD 17
#define FUTEX_WAIT 0
/* CLONE_VM, FS, FILES, SIGHAND, THREAD, SYSVSEM, CHILD_CLEARTID, CHILD_SETTID */
#define THREAD_FLAGS (0x100 | 0x200 | 0x400 | 0x800 | 0x10000 | 0x40000 | 0x200000 | 0x1000000)

#define NOBODY 99999999
#define BAD ((void *)8)
#define HIGH 0x500000000UL

static void sayn(i64 r) {
    if (r < 0) { put("-"); r = -r; }
    putdec((u64)r);
}
static void say(const char *what, i64 r) {
    put(what); put(": "); sayn(r); put("\n");
}
static i64 sc(u64 nr, u64 a, u64 b, u64 c) { return sys3(nr, a, b, c); }

static i64 priority(i64 which, i64 who) { return sc(SYS_getpriority, which, who, 0); }
static i64 scheduler(i64 pid) { return sc(SYS_sched_getscheduler, pid, 0, 0); }
static i64 set_scheduler(i64 pid, i64 policy, int prio) {
    int param = prio;
    return sc(SYS_sched_setscheduler, pid, policy, (u64)&param);
}
static i64 set_param(i64 pid, int prio) {
    int param = prio;
    return sc(SYS_sched_setparam, pid, (u64)&param, 0);
}
static i64 get_param(i64 pid) {
    int param = 77;
    i64 r = sc(SYS_sched_getparam, pid, (u64)&param, 0);
    return r ? r : param;
}

/* fork: the child returns 0; the parent waits for it and returns its pid */
static i64 fork_and_wait(void) {
    i64 child = sys6(SYS_clone, SIGCHLD, 0, 0, 0, 0, 0);
    if (child > 0) {
        sys6(SYS_wait4, (u64)child, 0, 0, 0, 0, 0);
    }
    return child;
}

static void arguments(void) {
    i64 pid = sc(SYS_getpid, 0, 0, 0);
    int zero = 0;
    say("getscheduler 0", scheduler(0));
    say("getscheduler self", scheduler(pid));
    say("setscheduler 0 other", set_scheduler(0, OTHER, 0));
    say("setscheduler self other", set_scheduler(pid, OTHER, 0));
    say("setscheduler policy -1", set_scheduler(0, -1, 0));
    say("setscheduler null", sc(SYS_sched_setscheduler, 0, OTHER, 0));
    say("setscheduler pid -1", set_scheduler(-1, OTHER, 0));
    say("setscheduler bad address", sc(SYS_sched_setscheduler, 0, OTHER, (u64)BAD));
    say("setscheduler no such pid", set_scheduler(NOBODY, OTHER, 0));
    say("setscheduler policy 4", set_scheduler(0, 4, 0));
    say("setscheduler deadline", set_scheduler(0, 6, 0));
    say("setscheduler policy 8", set_scheduler(0, 8, 0));
    say("setscheduler other priority 1", set_scheduler(0, OTHER, 1));
    say("setscheduler batch priority 1", set_scheduler(0, BATCH, 1));
    say("setscheduler idle priority 1", set_scheduler(0, IDLE, 1));
    say("setscheduler fifo priority 0", set_scheduler(0, FIFO, 0));
    say("setscheduler fifo priority 100", set_scheduler(0, FIFO, 100));
    say("setscheduler fifo priority -1", set_scheduler(0, FIFO, -1));
    say("setscheduler fifo priority 1", set_scheduler(0, FIFO, 1));
    say("setscheduler rr priority 99", set_scheduler(0, RR, 99));
    say("setscheduler rr reset-on-fork", set_scheduler(0, RR | RESET_ON_FORK, 1));
    say("setparam 0", set_param(0, 0));
    say("setparam self", set_param(pid, 0));
    say("setparam null", sc(SYS_sched_setparam, 0, 0, 0));
    say("setparam pid -1", set_param(-1, 0));
    say("setparam bad address", sc(SYS_sched_setparam, 0, (u64)BAD, 0));
    say("setparam no such pid", set_param(NOBODY, 0));
    say("setparam priority 1", set_param(0, 1));
    say("setparam priority -1", set_param(0, -1));
    say("getparam no such pid", sc(SYS_sched_getparam, NOBODY, (u64)&zero, 0));
    say("policy after all that", scheduler(0));
}

static void batch(void) {
    say("setscheduler batch", set_scheduler(0, BATCH, 0));
    say(" getscheduler", scheduler(0));
    say(" setparam", set_param(0, 0));
    say(" getscheduler", scheduler(0));
    say(" getparam", get_param(0));
    if (fork_and_wait() == 0) {
        say(" a child inherits", scheduler(0));
        quit(0);
    }
    say("setscheduler other again", set_scheduler(0, OTHER, 0));
    say(" getscheduler", scheduler(0));
}

static void child_by_its_own_pid(void) {
    if (fork_and_wait() != 0) {
        say("parent's policy after the child", scheduler(0));
        return;
    }
    i64 pid = sc(SYS_getpid, 0, 0, 0);
    say("child getpriority self succeeds", priority(0, pid) > 0);
    say("child getpriority self is its own", priority(0, pid) == priority(0, 0));
    say("child setpriority self 19", sc(SYS_setpriority, 0, pid, 19));
    say(" getpriority self", priority(0, pid));
    say("child getscheduler self", scheduler(pid));
    say("child getparam self", get_param(pid));
    say("child setscheduler idle", set_scheduler(pid, IDLE, 0));
    say(" getscheduler self", scheduler(pid));
    say(" idle to other", set_scheduler(pid, OTHER, 0));
    say(" idle to batch", set_scheduler(pid, BATCH, 0));
    say(" idle to idle", set_scheduler(pid, IDLE, 0));
    say(" setparam", set_param(pid, 0));
    say(" getscheduler self", scheduler(pid));
    u64 mask[16] = {0};
    say("child getaffinity self succeeds", sc(SYS_sched_getaffinity, pid, sizeof mask, (u64)mask) > 0);
    say("child setaffinity self", sc(SYS_sched_setaffinity, pid, sizeof mask, (u64)mask));
    say("child setpgid", sc(SYS_setpgid, 0, 0, 0));
    say("child leads its group", sc(SYS_getpgid, 0, 0, 0) == pid);
    say("child getpriority own group by id succeeds", priority(1, pid) > 0);
    say("child getpriority own group by 0 succeeds", priority(1, 0) > 0);
    quit(0);
}

static void reset_on_fork(void) {
    if (fork_and_wait() != 0) {
        return;
    }
    say("set batch reset-on-fork", set_scheduler(0, BATCH | RESET_ON_FORK, 0));
    say(" getscheduler", scheduler(0));
    say(" clear the flag, batch", set_scheduler(0, BATCH, 0));
    say(" clear the flag, other", set_scheduler(0, OTHER, 0));
    say(" setparam keeps it", set_param(0, 0));
    say(" getscheduler", scheduler(0));
    say(" other reset-on-fork", set_scheduler(0, OTHER | RESET_ON_FORK, 0));
    say(" batch reset-on-fork", set_scheduler(0, BATCH | RESET_ON_FORK, 0));
    if (fork_and_wait() == 0) {
        say(" grandchild", scheduler(0));
        say(" grandchild to other", set_scheduler(0, OTHER, 0));
        quit(0);
    }
    quit(0);
}

static char stack[8192] __attribute__((aligned(16)));
static volatile int ctid = 1;

static void thread_main(void) {
    i64 tid = sc(SYS_gettid, 0, 0, 0);
    say("thread id differs from pid", tid != sc(SYS_getpid, 0, 0, 0));
    say("thread getpriority own tid succeeds", priority(0, tid) > 0);
    say("thread getscheduler own tid", scheduler(tid));
    say("thread getparam own tid", get_param(tid));
    say("thread setscheduler own tid", set_scheduler(tid, OTHER, 0));
    say("thread setparam own tid", set_param(tid, 0));
}

static void thread(void) {
    register u64 x8 __asm__("x8") = SYS_clone;
    register u64 x0 __asm__("x0") = THREAD_FLAGS;
    register u64 x1 __asm__("x1") = (u64)(stack + sizeof stack);
    register u64 x2 __asm__("x2") = 0;
    register u64 x3 __asm__("x3") = 0;
    register u64 x4 __asm__("x4") = (u64)&ctid;
    register u64 x9 __asm__("x9") = (u64)thread_main;
    __asm__ volatile("svc #0\n"
                     "cbnz x0, 1f\n"
                     "blr x9\n"
                     "mov x8, #93\n"
                     "mov x0, #0\n"
                     "svc #0\n"
                     "1:\n"
                     : "+r"(x0)
                     : "r"(x8), "r"(x1), "r"(x2), "r"(x3), "r"(x4), "r"(x9)
                     : "memory", "x30");
    if ((i64)x0 < 0) {
        say("thread clone", (i64)x0);
        return;
    }
    int t;
    while ((t = ctid) != 0) {
        sys6(SYS_futex, (u64)&ctid, FUTEX_WAIT, (u64)t, 0, 0, 0);
    }
}

/* setreuid/setregid (and the setres forms, given high bits) with the caller's own id, or -1, or another one */
static void ids(const char *kind, u64 set_two, u64 set_three, u64 id) {
    const u64 keep = 0xffffffffUL;
    put(kind); put("\n");
    say(" keep both", sc(set_two, keep, keep, 0));
    say(" keep both, 64-bit -1", sc(set_two, ~0UL, ~0UL, 0));
    say(" own, own", sc(set_two, id, id, 0));
    say(" own, keep", sc(set_two, id, keep, 0));
    say(" keep, own", sc(set_two, keep, id, 0));
    say(" own with high bits", sc(set_two, HIGH | id, HIGH | id, 0));
    say(" root, keep", sc(set_two, 0, keep, 0));
    say(" keep, root", sc(set_two, keep, 0, 0));
    say(" another, own", sc(set_two, id + 1, id, 0));
    say(" own, another", sc(set_two, id, id + 1, 0));
    say(" three, own with high bits", sc(set_three, HIGH | id, HIGH | id, HIGH | id));
    say(" three, another last", sc(set_three, id, id, id + 1));
}

/* setfsuid/setfsgid never fail: they answer with the previous id, also when the new one is refused */
static void fsid(const char *kind, u64 set, u64 id) {
    const u64 keep = 0xffffffffUL;
    put(kind); put("\n");
    say(" ask with -1 gives own", (u64)sc(set, keep, 0, 0) == id);
    say(" set own gives own", (u64)sc(set, id, 0, 0) == id);
    say(" set own with high bits gives own", (u64)sc(set, HIGH | id, 0, 0) == id);
    say(" set root gives own", (u64)sc(set, 0, 0, 0) == id);
    say(" set another gives own", (u64)sc(set, id + 1, 0, 0) == id);
    say(" still own", (u64)sc(set, keep, 0, 0) == id);
}

static void identity(void) {
    u64 uid = (u64)sc(SYS_getuid, 0, 0, 0);
    u64 gid = (u64)sc(SYS_getgid, 0, 0, 0);
    ids("setreuid", SYS_setreuid, SYS_setresuid, uid);
    ids("setregid", SYS_setregid, SYS_setresgid, gid);
    fsid("setfsuid", SYS_setfsuid, uid);
    fsid("setfsgid", SYS_setfsgid, gid);
    unsigned r = 0, e = 0, s = 0;
    sc(SYS_getresuid, (u64)&r, (u64)&e, (u64)&s);
    say("user ids unchanged", r == uid && e == uid && s == uid && (u64)sc(SYS_geteuid, 0, 0, 0) == uid);
    r = e = s = 0;
    sc(SYS_getresgid, (u64)&r, (u64)&e, (u64)&s);
    say("group ids unchanged", r == gid && e == gid && s == gid && (u64)sc(SYS_getegid, 0, 0, 0) == gid);
}

void __attribute__((naked)) _start(void) { __asm__ volatile("bl cmain"); }

void cmain(void) {
    arguments();
    batch();
    child_by_its_own_pid();
    reset_on_fork();
    thread();
    identity();
    quit(0);
}
