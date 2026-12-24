/* Multi-threaded signal delivery check (#1091 M1+M2).
 *
 * Verifies:
 *   - New threads inherit the creator's signal mask and start with sigaltstack disabled (SS_DISABLE).
 *   - tgkill(pid, tid, sig) delivers to the targeted thread with si_code == SI_TKILL (-6) and
 *     switches to that thread's own SA_ONSTACK alternate stack.
 *   - Process-directed kill(pid, sig) delivers to an unblocked thread with si_code == SI_USER (0)
 *     while threads that block the signal do not receive it. */
#include "common.h"

#define SYS_futex 98
#define SYS_sched_yield 124
#define SYS_kill 129
#define SYS_tgkill 131
#define SYS_sigaltstack 132
#define SYS_rt_sigaction 134
#define SYS_rt_sigprocmask 135
#define SYS_rt_sigreturn 139
#define SYS_getpid 172
#define SYS_gettid 178
#define SYS_clone 220

#define FUTEX_WAIT 0
#define THREAD_FLAGS (0x100 | 0x200 | 0x400 | 0x800 | 0x10000 | 0x40000 | 0x80000 | 0x100000 | 0x200000 | 0x1000000)

#define SIGUSR1 10
#define SIGUSR2 12
#define SIG_BLOCK 0
#define SIG_UNBLOCK 1
#define SIG_SETMASK 2
#define SA_SIGINFO 4
#define SA_RESTORER 0x04000000UL
#define SA_ONSTACK 0x08000000UL
#define SS_DISABLE 2
#define SI_USER 0
#define SI_TKILL (-6)

#define SIG_BIT(s) (1UL << ((s) - 1))

typedef unsigned int u32;

struct ksigaction {
    u64 handler;
    u64 flags;
    u64 restorer;
    u64 mask;
};

struct altstack {
    u64 sp;
    u32 flags;
    u32 pad;
    u64 size;
};

struct worker {
    volatile int ptid, ctid;
    int id;
    volatile i64 tid;
};

static struct worker workers[2];
static char stacks[2][16384] __attribute__((aligned(16)));
static char main_alt[16384] __attribute__((aligned(16)));
static char alt1[16384] __attribute__((aligned(16)));
static char alt2[16384] __attribute__((aligned(16)));

static volatile int ready_count;
static volatile int stop_flag;
static volatile int inherited_mask_ok[2];
static volatile int initial_alt_disabled[2];
static volatile int t1_tkill_ok;
static volatile int t2_tkill_ok;
static volatile int proc_kill_ok;
static volatile int wrong_delivery;

static void __attribute__((naked)) restorer(void) {
    __asm__ volatile("mov x8, #139\nsvc #0\n");
}

static int on_buf(u64 sp, const char *buf, u64 size) {
    u64 base = (u64)buf;
    return sp >= base && sp < base + size;
}

static void handler(int sig, void *info, void *uctx) {
    (void)uctx;
    u64 sp;
    __asm__ volatile("mov %0, sp" : "=r"(sp));
    i64 tid = sys6(SYS_gettid, 0, 0, 0, 0, 0, 0);
    int code = *(const int *)((const char *)info + 8);
    if (tid == workers[0].tid && sig == SIGUSR1 && code == SI_TKILL && on_buf(sp, alt1, sizeof alt1)) {
        t1_tkill_ok = 1;
    } else if (tid == workers[1].tid && sig == SIGUSR2 && code == SI_TKILL && on_buf(sp, alt2, sizeof alt2)) {
        t2_tkill_ok = 1;
    } else if (tid == workers[0].tid && sig == SIGUSR1 && code == SI_USER && on_buf(sp, alt1, sizeof alt1)) {
        proc_kill_ok = 1;
    } else {
        wrong_delivery = 1;
    }
}

static void worker_main(struct worker *me) {
    int id = me->id;
    me->tid = sys6(SYS_gettid, 0, 0, 0, 0, 0, 0);

    u64 cur_mask = 0;
    sys6(SYS_rt_sigprocmask, SIG_SETMASK, 0, (u64)&cur_mask, 8, 0, 0);
    inherited_mask_ok[id] = (cur_mask & SIG_BIT(SIGUSR1)) != 0;

    struct altstack oss = {0, 0, 0, 0};
    sys6(SYS_sigaltstack, 0, (u64)&oss, 0, 0, 0, 0);
    initial_alt_disabled[id] = (oss.flags == SS_DISABLE && oss.size == 0);

    char *buf = (id == 0) ? alt1 : alt2;
    struct altstack ss = {(u64)buf, 0, 0, sizeof alt1};
    sys6(SYS_sigaltstack, (u64)&ss, 0, 0, 0, 0, 0);

    u64 mask = (id == 0) ? SIG_BIT(SIGUSR2) : SIG_BIT(SIGUSR1);
    sys6(SYS_rt_sigprocmask, SIG_SETMASK, (u64)&mask, 0, 8, 0, 0);

    __atomic_fetch_add(&ready_count, 1, __ATOMIC_RELEASE);
    while (!__atomic_load_n(&stop_flag, __ATOMIC_ACQUIRE)) {
        sys6(SYS_sched_yield, 0, 0, 0, 0, 0, 0);
    }
}

static i64 spawn(struct worker *me) {
    register u64 x8 __asm__("x8") = SYS_clone;
    register u64 x0 __asm__("x0") = THREAD_FLAGS;
    register u64 x1 __asm__("x1") = (u64)(stacks[me->id] + sizeof stacks[0]);
    register u64 x2 __asm__("x2") = (u64)&me->ptid;
    register u64 x3 __asm__("x3") = 0x3000 + (u64)me->id;
    register u64 x4 __asm__("x4") = (u64)&me->ctid;
    register u64 x9 __asm__("x9") = (u64)me;
    register u64 x10 __asm__("x10") = (u64)worker_main;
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
    return (i64)x0;
}

static void wait_flag(volatile int *flag, int want) {
    while (__atomic_load_n(flag, __ATOMIC_ACQUIRE) != want) {
        sys6(SYS_sched_yield, 0, 0, 0, 0, 0, 0);
    }
}

void __attribute__((naked)) _start(void) { __asm__ volatile("bl cmain"); }

void cmain(void) {
    i64 pid = sys6(SYS_getpid, 0, 0, 0, 0, 0, 0);

    struct ksigaction act = {(u64)handler, SA_SIGINFO | SA_ONSTACK | SA_RESTORER, (u64)restorer, 0};
    sys6(SYS_rt_sigaction, SIGUSR1, (u64)&act, 0, 8, 0, 0);
    sys6(SYS_rt_sigaction, SIGUSR2, (u64)&act, 0, 8, 0, 0);

    struct altstack mss = {(u64)main_alt, 0, 0, sizeof main_alt};
    sys6(SYS_sigaltstack, (u64)&mss, 0, 0, 0, 0, 0);

    u64 main_mask = SIG_BIT(SIGUSR1) | SIG_BIT(SIGUSR2);
    sys6(SYS_rt_sigprocmask, SIG_SETMASK, (u64)&main_mask, 0, 8, 0, 0);

    workers[0].id = 0;
    workers[1].id = 1;
    if (spawn(&workers[0]) <= 0 || spawn(&workers[1]) <= 0) {
        put("clone failed\n");
        quit(2);
    }

    wait_flag(&ready_count, 2);

    sys6(SYS_tgkill, (u64)pid, (u64)workers[0].tid, SIGUSR1, 0, 0, 0);
    sys6(SYS_tgkill, (u64)pid, (u64)workers[1].tid, SIGUSR2, 0, 0, 0);
    wait_flag(&t1_tkill_ok, 1);
    wait_flag(&t2_tkill_ok, 1);

    /* Main and thread 2 block SIGUSR1; only thread 1 unblocks it. */
    sys6(SYS_kill, (u64)pid, SIGUSR1, 0, 0, 0, 0);
    wait_flag(&proc_kill_ok, 1);

    __atomic_store_n(&stop_flag, 1, __ATOMIC_RELEASE);
    for (int i = 0; i < 2; i++) {
        int t;
        while ((t = __atomic_load_n(&workers[i].ctid, __ATOMIC_ACQUIRE)) != 0) {
            sys6(SYS_futex, (u64)&workers[i].ctid, FUTEX_WAIT, (u64)t, 0, 0, 0);
        }
    }

    int inh = inherited_mask_ok[0] && inherited_mask_ok[1];
    int alt = initial_alt_disabled[0] && initial_alt_disabled[1];
    put(inh ? "inherited_mask=ok\n" : "inherited_mask=bad\n");
    put(alt ? "initial_altstack=disabled\n" : "initial_altstack=bad\n");
    put(t1_tkill_ok ? "tgkill_t1=ok\n" : "tgkill_t1=bad\n");
    put(t2_tkill_ok ? "tgkill_t2=ok\n" : "tgkill_t2=bad\n");
    put(proc_kill_ok ? "kill_unblocked_t1=ok\n" : "kill_unblocked_t1=bad\n");
    put(!wrong_delivery ? "wrong_delivery=0\n" : "wrong_delivery=1\n");

    int ok = inh && alt && t1_tkill_ok && t2_tkill_ok && proc_kill_ok && !wrong_delivery;
    quit(ok ? 0 : 1);
}
