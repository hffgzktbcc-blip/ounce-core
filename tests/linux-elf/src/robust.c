/* Robust futex lists (#1091). set_robust_list keeps a list head for each thread. When the thread exits, or its process
 * exits, is killed or execs, Linux marks every listed futex the thread still owns FUTEX_OWNER_DIED and wakes one
 * waiter. qemu-aarch64 8.2.2 answers set_robust_list with ENOSYS, so it is no reference here: the expected lines are
 * what Linux 6.18 prints for this program's calls, and CI runs this ELF on real AArch64 Linux. */
#include "common.h"

#define SYS_unlinkat 35
#define SYS_ftruncate 46
#define SYS_openat 56
#define SYS_futex 98
#define SYS_set_robust_list 99
#define SYS_get_robust_list 100
#define SYS_nanosleep 101
#define SYS_kill 129
#define SYS_getpid 172
#define SYS_getppid 173
#define SYS_gettid 178
#define SYS_clone 220
#define SYS_execve 221
#define SYS_wait4 260

#define FUTEX_WAIT 0
#define FUTEX_WAKE 1
#define WAITERS 0x80000000u
#define OWNER_DIED 0x40000000u

#define CLONE_VM 0x100
#define CLONE_VFORK 0x4000
#define SIGKILL 9
#define SIGCHLD 17
/* VM FS FILES SIGHAND THREAD SYSVSEM PARENT_SETTID CHILD_CLEARTID */
#define THREAD_FLAGS (CLONE_VM | 0x200 | 0x400 | 0x800 | 0x10000 | 0x40000 | 0x100000 | 0x200000)

/* a lock as a libc lays it out: the list pointer, then the futex word, which the head's offset leads to */
struct lock {
    u64 next;
    volatile unsigned word;
};
struct head {
    u64 next;
    i64 offset;
    u64 pending;
};
struct timespec {
    i64 sec, nsec;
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

/* a futex word, told against the thread that owned it (tids differ between systems) */
static void word(const char *name, unsigned v, i64 owner) {
    put(name);
    put(v & OWNER_DIED ? "=died" : (v & ~WAITERS) == (unsigned)owner ? "=owned" : v == 0 ? "=free" : "=other");
    put(v & WAITERS ? "+waiters\n" : "\n");
}

static i64 gettid_(void) { return sys6(SYS_gettid, 0, 0, 0, 0, 0, 0); }
static i64 futex(volatile unsigned *addr, u64 op, unsigned val, const struct timespec *timeout) {
    return sys6(SYS_futex, (u64)addr, op, val, (u64)timeout, 0, 0);
}
static void msleep(i64 ms) {
    struct timespec t = {0, ms * 1000000L};
    sys6(SYS_nanosleep, (u64)&t, 0, 0, 0, 0, 0);
}
static i64 set_list(struct head *h, u64 len) { return sys6(SYS_set_robust_list, (u64)h, len, 0, 0, 0, 0); }
static i64 get_list(i64 pid, u64 *head, u64 *len) {
    return sys6(SYS_get_robust_list, (u64)pid, (u64)head, (u64)len, 0, 0, 0);
}
static void start_list(struct head *h, struct lock *first) {
    h->next = (u64)first;
    h->offset = (char *)&first->word - (char *)first;
    h->pending = 0;
    set_list(h, sizeof *h);
}

/* clone(flags, stack, ptid, tls, ctid); the child calls fn(arg) on its stack and then exits */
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

static char stacks[5][8192] __attribute__((aligned(16)));
static volatile unsigned tids[5];
static void thread(int i, void (*fn)(u64), u64 arg) {
    spawn(THREAD_FLAGS, fn, arg, stacks[i] + sizeof stacks[i], &tids[i]);
}
static void join(int i) {
    unsigned t;
    while ((t = tids[i]) != 0) {
        futex(&tids[i], FUTEX_WAIT, t, 0);
    }
}

/* the thread that exits holding locks */
static struct head ha;
static struct lock a[5];
static volatile unsigned ready, gate;
static i64 owner_tid;

static void owner(u64 unused) {
    (void)unused;
    owner_tid = gettid_();
    u64 head = 1, len = 0;
    get_list(0, &head, &len);
    line("new_thread_head", (i64)head);
    /* a[0] held, a[1] held and waited for, a[2] the same but marked as a PI futex, a[3] held by another thread,
     * a[4] a lock or unlock that was under way */
    start_list(&ha, &a[0]);
    a[0].next = (u64)&a[1];
    a[1].next = (u64)&a[2] | 1;
    a[2].next = (u64)&a[3];
    a[3].next = (u64)&ha;
    ha.pending = (u64)&a[4];
    a[0].word = (unsigned)owner_tid;
    a[1].word = (unsigned)owner_tid | WAITERS;
    a[2].word = (unsigned)owner_tid | WAITERS;
    a[3].word = (unsigned)owner_tid + 1000;
    a[4].word = 0;
    ready = 1;
    futex(&ready, FUTEX_WAKE, 1, 0);
    while (!gate) {
        futex(&gate, FUTEX_WAIT, 0, 0);
    }
}

static i64 woken[3];
static const int waited[3] = {1, 2, 4};
static void waiter(u64 n) {
    int i = waited[n];
    struct timespec ten = {10, 0}, short_one = {0, 300000000};
    unsigned expect = i == 4 ? 0 : (unsigned)owner_tid | WAITERS;
    woken[n] = futex(&a[i].word, FUTEX_WAIT, expect, i == 2 ? &short_one : &ten);
}

/* a list whose next pointer faults, and one that loops: each holds a lock and has another pending */
static struct head hb;
static struct lock b[2];
static i64 b_tid;
static void ends_badly(u64 loops) {
    b_tid = gettid_();
    start_list(&hb, &b[0]);
    b[0].next = loops ? (u64)&b[0] : 8;
    b[0].word = (unsigned)b_tid;
    b[1].word = (unsigned)b_tid;
    hb.pending = (u64)&b[1];
}

/* a CLONE_VM child, whose memory the parent sees, holding a lock when it ends */
static struct head hm, hv;
static struct lock m, v;
static i64 child_tid;
static u64 parent_head, child_head;
static void child(u64 how) {
    child_tid = gettid_();
    u64 len = 0;
    child_head = 1;
    get_list(0, &child_head, &len);
    get_list(sys6(SYS_getppid, 0, 0, 0, 0, 0, 0), &parent_head, &len);
    start_list(&hv, &v);
    v.next = (u64)&hv;
    v.word = (unsigned)child_tid;
    if (how == 1) {
        sys6(SYS_kill, (u64)sys6(SYS_getpid, 0, 0, 0, 0, 0, 0), SIGKILL, 0, 0, 0, 0);
    }
    if (how == 2) {
        const char *argv[] = {"robust", "child", 0};
        sys6(SYS_execve, (u64) "/proc/self/exe", (u64)argv, 0, 0, 0, 0);
    }
    quit(0);
}

/* a forked child holding a lock in a shared file mapping, which is all the two processes share */
static struct head hf;
static void killed_over_a_file(void) {
    static const char path[] = "/tmp/ounce-robust.lock";
    i64 fd = sys6(SYS_openat, (u64)-100, (u64)path, 2 | 0100 | 01000, 0600, 0, 0); /* AT_FDCWD, RDWR CREAT TRUNC */
    sys6(SYS_ftruncate, (u64)fd, 4096, 0, 0, 0, 0);
    struct lock *f = (struct lock *)sys6(SYS_mmap, 0, 4096, 3, 1, (u64)fd, 0); /* READ WRITE, SHARED */
    i64 pid = sys6(SYS_clone, SIGCHLD, 0, 0, 0, 0, 0);
    if (pid == 0) {
        start_list(&hf, f);
        f->next = (u64)&hf;
        f->word = (unsigned)gettid_();
        sys6(SYS_kill, (u64)sys6(SYS_getpid, 0, 0, 0, 0, 0, 0), SIGKILL, 0, 0, 0, 0);
    }
    int status = 0;
    sys6(SYS_wait4, (u64)pid, (u64)&status, 0, 0, 0, 0);
    put("file_mapping\n");
    word("  lock", f->word, pid);
    line("  status", status);
    sys6(SYS_unlinkat, (u64)-100, (u64)path, 0, 0, 0, 0);
}

void __attribute__((naked)) _start(void) { __asm__ volatile("mov x0, sp\n bl cmain"); }

void cmain(u64 *sp) {
    if (sp[0] > 1) {
        quit(0); /* the image a child execs */
    }
    u64 head = 0, len = 0;
    hm.next = (u64)&hm;
    line("set_bad_size", set_list(&hm, 16));
    line("set", set_list(&hm, sizeof hm));
    line("get", get_list(0, &head, &len));
    line("  head_is_ours", head == (u64)&hm);
    line("  len", (i64)len);
    head = len = 0;
    line("get_by_tid", get_list(gettid_(), &head, &len));
    line("  head_is_ours", head == (u64)&hm);
    line("get_no_such_thread", get_list(0x7fffffff, &head, &len));
    line("get_negative_pid", get_list(-1, &head, &len));
    line("get_bad_head_pointer", get_list(0, (u64 *)8, &len));
    line("get_bad_len_pointer", get_list(0, &head, (u64 *)8));

    thread(0, owner, 0);
    while (!ready) {
        futex(&ready, FUTEX_WAIT, 0, 0);
    }
    get_list(tids[0], &head, &len);
    line("get_other_thread", head == (u64)&ha);
    for (int n = 0; n < 3; n++) {
        thread(n + 1, waiter, (u64)n);
    }
    msleep(50);
    gate = 1;
    futex(&gate, FUTEX_WAKE, 1, 0);
    for (int i = 0; i < 4; i++) {
        join(i);
    }
    word("held", a[0].word, owner_tid);
    word("held_waited_for", a[1].word, owner_tid);
    word("held_pi_entry", a[2].word, owner_tid);
    word("held_by_another", a[3].word, owner_tid);
    word("pending_free", a[4].word, owner_tid);
    line("waiter_woken", woken[0]);
    line("pi_entry_waiter", woken[1]);
    line("pending_waiter_woken", woken[2]);

    for (int loops = 0; loops < 2; loops++) {
        thread(4, ends_badly, (u64)loops);
        join(4);
        put(loops ? "looping list\n" : "faulting list\n");
        word("  listed", b[0].word, b_tid);
        word("  pending", b[1].word, b_tid);
    }

    static const char *const ends[3] = {"child_exit\n", "child_killed\n", "child_exec\n"};
    for (int how = 0; how < 3; how++) {
        v.word = 0;
        parent_head = 0;
        i64 pid = spawn(CLONE_VM | CLONE_VFORK | SIGCHLD, child, (u64)how, stacks[4] + sizeof stacks[4], 0);
        put(ends[how]);
        line("  head_at_start", (i64)child_head);
        line("  sees_parent_head", parent_head == (u64)&hm);
        word("  lock", v.word, child_tid);
        int status = 0;
        sys6(SYS_wait4, (u64)pid, (u64)&status, 0, 0, 0, 0);
        line("  status", status);
    }
    killed_over_a_file();
    quit(0);
}
