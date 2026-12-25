/* signalfd4 and the reads of its descriptor (#1091 M4).
 *
 * Checks the errno order, what is read first from the two pending queues and the record read, readiness in
 * ppoll, pselect6 and epoll_pwait, dup and close, which thread's signals each reader sees, blocking reads ended
 * by another thread, by an interval timer and by another process, EINTR and SA_RESTART. Only values that do not
 * depend on the schedule are printed. tests/linux-elf/signalfd.expected is what this program prints under
 * qemu-aarch64 8.2.2. Left to unit tests is what that version does differently from Linux: it ignores sizemask,
 * does not consume a signal whose record cannot be written, has no preadv2 and reshapes some queued siginfo. */
#include "common.h"

typedef unsigned int u32;

#define SYS_epoll_create1 20
#define SYS_epoll_ctl 21
#define SYS_epoll_pwait 22
#define SYS_dup 23
#define SYS_fcntl 25
#define SYS_close 57
#define SYS_pipe2 59
#define SYS_lseek 62
#define SYS_read 63
#define SYS_readv 65
#define SYS_pread64 67
#define SYS_pselect6 72
#define SYS_ppoll 73
#define SYS_signalfd4 74
#define SYS_fstat 80
#define SYS_fsync 82
#define SYS_futex 98
#define SYS_nanosleep 101
#define SYS_setitimer 103
#define SYS_sched_yield 124
#define SYS_kill 129
#define SYS_tgkill 131
#define SYS_rt_sigaction 134
#define SYS_rt_sigprocmask 135
#define SYS_rt_sigpending 136
#define SYS_rt_sigqueueinfo 138
#define SYS_getpid 172
#define SYS_getppid 173
#define SYS_getuid 174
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
#define SIGSYS 31
#define RTMIN 34
#define SIG_SETMASK 2
#define SIG_DFL 0
#define SIG_IGN 1
#define SA_RESTART 0x10000000UL
#define SA_RESTORER 0x04000000UL
#define BIT(s) (1UL << ((s) - 1))

#define SFD_NONBLOCK 04000
#define SFD_CLOEXEC 02000000
#define POLLIN 1
#define EPOLL_CTL_ADD 1

struct ksigaction {
    u64 handler, flags, restorer, mask;
};
struct timespec {
    i64 sec, nsec;
};
struct ssi {
    u32 signo;
    int err, code;
    u32 pid, uid;
    int fd;
    u32 tid, band, overrun, trapno;
    int status, value;
    u64 ptr, utime, stime, addr;
    unsigned char rest[48];
};
_Static_assert(sizeof(struct ssi) == 128, "struct signalfd_siginfo");
struct iovec {
    void *base;
    u64 len;
};
struct pollfd {
    int fd;
    short events, revents;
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
static void kill_(i64 pid, int sig) { sys6(SYS_kill, (u64)pid, (u64)sig, 0, 0, 0, 0); }
static void tgkill_(i64 pid, i64 tid, int sig) { sys6(SYS_tgkill, (u64)pid, (u64)tid, (u64)sig, 0, 0, 0); }
static void queue(i64 pid, int sig, int value) {
    int info[32] = {sig, 0, -1 /* SI_QUEUE */, 0, (int)pid, (int)sys6(SYS_getuid, 0, 0, 0, 0, 0, 0), value};
    sys6(SYS_rt_sigqueueinfo, (u64)pid, (u64)sig, (u64)info, 0, 0, 0);
}

static i64 signalfd4(i64 fd, u64 mask, u64 flags) { return sys6(SYS_signalfd4, (u64)fd, (u64)&mask, 8, flags, 0, 0); }
static i64 new_fd(u64 mask, u64 flags) { return signalfd4(-1, mask, flags); }
static i64 read_(i64 fd, void *buf, u64 len) { return sys6(SYS_read, (u64)fd, (u64)buf, len, 0, 0, 0); }
static i64 readv_(i64 fd, struct iovec *iov, u64 cnt) { return sys6(SYS_readv, (u64)fd, (u64)iov, cnt, 0, 0, 0); }
static void close_(i64 fd) { sys6(SYS_close, (u64)fd, 0, 0, 0, 0, 0); }

/* reads one record and returns its signal number, or the errno */
static i64 take(i64 fd, struct ssi *info) {
    struct ssi mine;
    struct ssi *to = info ? info : &mine;
    i64 got = read_(fd, to, sizeof *to);
    return got == 128 ? (i64)to->signo : got;
}
static void drain(i64 fd) {
    struct ssi info;
    while (read_(fd, &info, sizeof info) == 128) {
    }
}

static i64 poll_(i64 fd, int events, i64 ms) {
    struct pollfd p = {(int)fd, (short)events, 0};
    struct timespec t = {ms / 1000, (ms % 1000) * 1000000L};
    i64 n = sys6(SYS_ppoll, (u64)&p, 1, ms < 0 ? 0 : (u64)&t, 0, 8, 0);
    return n == 1 ? p.revents : n;
}
static i64 epoll_on(i64 fd, u32 events) {
    i64 ep = sys6(SYS_epoll_create1, 0, 0, 0, 0, 0, 0);
    struct event e = {events, 77};
    sys6(SYS_epoll_ctl, (u64)ep, EPOLL_CTL_ADD, (u64)fd, (u64)&e, 0, 0);
    return ep;
}
static i64 epoll_wait_(i64 ep, struct event *got, i64 ms) {
    return sys6(SYS_epoll_pwait, (u64)ep, (u64)got, 4, (u64)ms, 0, 8);
}
/* 0 nothing, else read 1, write 2, except 4 */
static i64 select_(i64 fd, i64 ms) {
    u64 r = 1UL << fd, w = r, x = r;
    struct timespec t = {ms / 1000, (ms % 1000) * 1000000L};
    i64 n = sys6(SYS_pselect6, (u64)fd + 1, (u64)&r, (u64)&w, (u64)&x, ms < 0 ? 0 : (u64)&t, 0);
    if (n < 0) {
        return n;
    }
    return (r ? 1 : 0) | (w ? 2 : 0) | (x ? 4 : 0);
}

static void alarm_in(i64 ms) {
    i64 it[4] = {0, 0, 0, ms * 1000};
    sys6(SYS_setitimer, 0, (u64)it, 0, 0, 0, 0);
}

static void errors(void) {
    u64 mask = BIT(SIGUSR1);
    int fds[2];
    sys6(SYS_pipe2, (u64)fds, 0, 0, 0, 0, 0);
    line("einval_flags", new_fd(mask, 1));
    line("efault_mask", sys6(SYS_signalfd4, (u64)-1, 1, 8, 0, 0, 0));
    line("ebadf", signalfd4(999, mask, 0));
    line("ebadf_minus_two", signalfd4(-2, mask, 0));
    line("einval_stdout", signalfd4(1, mask, 0));
    line("einval_pipe", signalfd4(fds[0], mask, 0));

    i64 a = new_fd(mask, 0);
    i64 b = new_fd(mask, SFD_NONBLOCK | SFD_CLOEXEC);
    line("plain_nonblock", sys6(SYS_fcntl, (u64)a, 3 /* F_GETFL */, 0, 0, 0, 0) & SFD_NONBLOCK);
    line("plain_cloexec", sys6(SYS_fcntl, (u64)a, 1 /* F_GETFD */, 0, 0, 0, 0));
    line("flags_nonblock", sys6(SYS_fcntl, (u64)b, 3, 0, 0, 0, 0) & SFD_NONBLOCK);
    line("flags_cloexec", sys6(SYS_fcntl, (u64)b, 1, 0, 0, 0, 0));
    line("update_returns_fd", signalfd4(a, mask, SFD_NONBLOCK | SFD_CLOEXEC) == a);
    line("update_keeps_flags", sys6(SYS_fcntl, (u64)a, 3, 0, 0, 0, 0) & SFD_NONBLOCK);
    line("update_keeps_cloexec", sys6(SYS_fcntl, (u64)a, 1, 0, 0, 0, 0));
    u32 st[32] = {0};
    sys6(SYS_fstat, (u64)b, (u64)st, 0, 0, 0, 0);
    line("mode", st[4]);

    char buf[256];
    struct iovec iov = {buf, 8};
    line("write", sys3(SYS_write, b, buf, 8));
    line("write_nothing", sys3(SYS_write, b, buf, 0));
    line("writev", sys3(SYS_writev, b, &iov, 1));
    line("pread", sys6(SYS_pread64, (u64)b, (u64)buf, 128, 0, 0, 0));
    line("lseek", sys3(SYS_lseek, b, 5, 0));
    line("lseek_whence", sys3(SYS_lseek, b, 0, 100));
    line("fsync", sys3(SYS_fsync, b, 0, 0));
    line("mmap", sys6(SYS_mmap, 0, 4096, 1, 2, (u64)b, 0));

    line("read_empty", read_(b, buf, 128));
    line("read_nothing", read_(b, buf, 0));
    line("read_short", read_(b, buf, 127));
    iov.len = 0;
    line("readv_no_room", readv_(b, &iov, 1));
    line("readv_no_buffers", readv_(b, &iov, 0));
    iov.len = 100;
    line("readv_short", readv_(b, &iov, 1));
    setmask(mask);
    kill_(getpid_(), SIGUSR1);
    line("short_read_with_one_pending", read_(b, buf, 127));
    line("short_read_keeps_it", pending() == mask);
    line("read_it", take(b, 0));
    close_(a);
    close_(b);
    close_(fds[0]);
    close_(fds[1]);
}

/* A buffer outside user space is refused before anything else is looked at, and no signal is taken for it. */
static void bad_buffers(i64 pid) {
    void *bad = (void *)-4096L;
    static char buf[256];
    struct iovec iov[2] = {{bad, 128}, {buf, 1UL << 62}};
    setmask(BIT(SIGUSR1));
    i64 fd = new_fd(BIT(SIGUSR1), 0);
    line("bad_address", read_(fd, bad, 128));
    line("bad_address_short", read_(fd, bad, 127));
    line("bad_address_nothing", read_(fd, bad, 0));
    line("length_past_user_space", read_(fd, buf, 1UL << 62));
    line("readv_bad_address", readv_(fd, iov, 1));
    iov[0] = iov[1];
    line("readv_huge", readv_(fd, iov, 2));
    kill_(pid, SIGUSR1);
    line("bad_address_with_one_pending", read_(fd, bad, 128));
    line("bad_address_keeps_it", pending() == BIT(SIGUSR1));
    line("then_read", take(fd, 0));
    close_(fd);
}

/* With one thread, a signal sent to the thread is as readable through epoll as any. */
static void directed_alone(i64 pid) {
    setmask(BIT(SIGUSR1));
    i64 fd = new_fd(BIT(SIGUSR1), SFD_NONBLOCK);
    i64 ep = epoll_on(fd, POLLIN);
    struct event got[4];
    tgkill_(pid, pid, SIGUSR1);
    line("epoll_directed_alone", epoll_wait_(ep, got, 0));
    line("poll_of_epoll_directed_alone", poll_(ep, POLLIN, 0));
    line("directed_alone_read", take(fd, 0));
    close_(ep);
    close_(fd);
}

static void record(const char *name, const struct ssi *s, i64 pid) {
    put(name);
    put(" signo=");
    num(s->signo);
    put(" errno=");
    num(s->err);
    put(" code=");
    num(s->code);
    put(" from_self=");
    num(s->pid == pid);
    put(" uid=");
    num(s->uid == sys6(SYS_getuid, 0, 0, 0, 0, 0, 0));
    put(" int=");
    num(s->value);
    put(" ptr=");
    num((i64)s->ptr);
    put(" others=");
    num(s->fd | s->tid | s->band | s->overrun | s->trapno | s->status | s->utime | s->stime | s->addr);
    put("\n");
}

static struct ssi records[8];

static void one_thread(i64 pid) {
    u64 mask = BIT(SIGUSR1) | BIT(SIGUSR2) | BIT(SIGSYS) | BIT(SIGTERM) | BIT(SIGCHLD) | BIT(RTMIN) |
               BIT(RTMIN + 1);
    setmask(mask);
    i64 fd = new_fd(BIT(SIGUSR1) | BIT(SIGUSR2) | BIT(RTMIN) | BIT(RTMIN + 1) | BIT(SIGKILL) | BIT(SIGSTOP),
                    SFD_NONBLOCK);

    kill_(pid, SIGUSR1);
    tgkill_(pid, pid, SIGUSR2);
    queue(pid, RTMIN, 77);
    queue(pid, RTMIN, 78);
    tgkill_(pid, pid, RTMIN + 1);
    line("poll", poll_(fd, POLLIN | 4 | 0x40 | 0x100, 0));
    line("select", select_(fd, 0));
    i64 ep = epoll_on(fd, POLLIN | 4 | 0x40);
    struct event got[4] = {{0, 0}};
    line("epoll", epoll_wait_(ep, got, 0));
    line("epoll_events", got[0].events);
    line("epoll_data", got[0].data);

    /* the thread's own queue first, each record 128 bytes, as many as fit */
    line("read_300", read_(fd, records, 300));
    record("first", &records[0], pid);
    record("second", &records[1], pid);
    unsigned char *bytes = (unsigned char *)records;
    for (u64 i = 0; i < sizeof records; i++) {
        bytes[i] = 0xaa;
    }
    line("read_rest", read_(fd, records, sizeof records));
    record("third", &records[0], pid);
    record("fourth", &records[1], pid);
    record("fifth", &records[2], pid);
    line("rest_of_buffer_untouched", bytes[3 * 128] == 0xaa);
    line("poll_after", poll_(fd, POLLIN, 0));
    line("select_after", select_(fd, 0));
    line("epoll_after", epoll_wait_(ep, got, 0));
    close_(ep);

    kill_(pid, SIGUSR1);
    kill_(pid, SIGUSR1);
    line("standard_once", read_(fd, records, sizeof records));

    /* one record may span buffers */
    static unsigned char split[600];
    struct iovec iov[3] = {{split, 10}, {split + 100, 150}, {split + 400, 200}};
    kill_(pid, SIGUSR1);
    tgkill_(pid, pid, SIGUSR2);
    line("readv_split", readv_(fd, iov, 3));
    line("readv_first", split[0]);
    line("readv_second", split[100 + 118]);

    /* a signal outside the mask stays pending until the mask takes it in */
    kill_(pid, SIGTERM);
    line("outside_mask", take(fd, 0));
    line("outside_mask_pending", pending() == BIT(SIGTERM));
    signalfd4(fd, BIT(SIGTERM), 0);
    line("after_update", take(fd, 0));

    /* a synchronous signal goes first, whatever its number */
    signalfd4(fd, BIT(SIGSYS) | BIT(SIGUSR1), 0);
    tgkill_(pid, pid, SIGUSR1);
    tgkill_(pid, pid, SIGSYS);
    line("synchronous_first", take(fd, 0));
    line("then_asynchronous", take(fd, 0));

    /* dup shares the open file and its mask */
    i64 dup = sys6(SYS_dup, (u64)fd, 0, 0, 0, 0, 0);
    signalfd4(dup, BIT(SIGUSR2), 0);
    tgkill_(pid, pid, SIGUSR2);
    line("dup_shares_mask", take(fd, 0));
    close_(fd);
    tgkill_(pid, pid, SIGUSR2);
    line("dup_after_close", take(dup, 0));
    line("closed_read", take(fd, 0));
    line("closed_update", signalfd4(fd, mask, 0));

    /* a blocked signal is kept whatever its disposition, and no handler runs for one that is read */
    signalfd4(dup, BIT(SIGTERM) | BIT(SIGCHLD) | BIT(SIGUSR1), 0);
    act(SIGTERM, SIG_IGN, 0);
    kill_(pid, SIGTERM);
    line("blocked_ignored", take(dup, 0));
    kill_(pid, SIGCHLD);
    line("blocked_default_ignore", take(dup, 0));
    act(SIGUSR1, (u64)handler, 0);
    kill_(pid, SIGUSR1);
    line("blocked_handler", take(dup, 0));
    line("blocked_handler_ran", handled[SIGUSR1]);
    act(SIGTERM, SIG_DFL, 0);
    act(SIGUSR1, SIG_DFL, 0);
    close_(dup);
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

/* what each reader is told to do, and what it found */
static volatile u64 reader_mask[2];
static volatile i64 reader_fd[2], reader_tid[2], result[2], result_code[2], result_again[2];
static volatile int about_to_read[2], done[2];

static void reader(int id) {
    struct ssi info = {0};
    reader_tid[id] = sys6(SYS_gettid, 0, 0, 0, 0, 0, 0);
    setmask(reader_mask[id]);
    __atomic_store_n(&about_to_read[id], 1, __ATOMIC_RELEASE);
    result[id] = take(reader_fd[id], &info);
    result_code[id] = info.code;
    __atomic_store_n(&done[id], 1, __ATOMIC_RELEASE);
}

/* starts a reader of the blocking descriptor `fd` and lets it get into its read */
static void start_reader(int id, u64 mask, i64 fd) {
    reader_mask[id] = mask;
    reader_fd[id] = fd;
    about_to_read[id] = 0;
    done[id] = 0;
    spawn(id, reader);
    while (!__atomic_load_n(&about_to_read[id], __ATOMIC_ACQUIRE)) {
        yield();
    }
    msleep(30);
}

static void look_from_another_thread(int id) {
    result[id] = poll_(reader_fd[id], POLLIN, 0);
    result_code[id] = take(reader_fd[id], 0);
    result_again[id] = take(reader_fd[id], 0);
}

static void late_kill(int id) {
    (void)id;
    msleep(50);
    kill_(getpid_(), SIGUSR1);
}

static void threads(i64 pid) {
    u64 both = BIT(SIGUSR1) | BIT(SIGUSR2);
    setmask(both);

    /* each thread reads its own queue and the process's */
    i64 nonblocking = new_fd(both, SFD_NONBLOCK);
    tgkill_(pid, pid, SIGUSR1);
    kill_(pid, SIGUSR2);
    reader_fd[0] = nonblocking;
    spawn(0, look_from_another_thread);
    join(0);
    line("other_thread_poll", result[0]);
    line("other_thread_read", result_code[0]);
    line("other_thread_read_again", result_again[0]);
    line("owner_read", take(nonblocking, 0));

    i64 fd = new_fd(both, 0);
    start_reader(0, both, fd);
    tgkill_(pid, reader_tid[0], SIGUSR1);
    join(0);
    line("woken_by_tgkill", result[0]);
    line("woken_by_tgkill_code", result_code[0]);

    start_reader(0, both, fd);
    kill_(pid, SIGUSR2);
    join(0);
    line("woken_by_kill", result[0]);
    line("woken_by_kill_code", result_code[0]);

    /* a tgkill to the main thread does not wake another thread's read */
    start_reader(0, both, fd);
    tgkill_(pid, pid, SIGUSR1);
    msleep(20);
    line("not_for_the_reader", done[0]);
    tgkill_(pid, reader_tid[0], SIGUSR2);
    join(0);
    line("for_the_reader", result[0]);
    line("main_keeps_its_own", take(nonblocking, 0));

    /* signalfd4 changes the mask a blocked read waits with */
    signalfd4(fd, 0, 0);
    tgkill_(pid, pid, SIGUSR1);
    drain(nonblocking);
    start_reader(0, both, fd);
    kill_(pid, SIGUSR1);
    msleep(20);
    line("empty_mask_waits", done[0]);
    signalfd4(fd, both, 0);
    join(0);
    line("woken_by_new_mask", result[0]);

    /* close does not end a read, which holds the file */
    i64 gone = new_fd(both, 0);
    start_reader(0, both, gone);
    close_(gone);
    msleep(20);
    line("after_close_waits", done[0]);
    tgkill_(pid, reader_tid[0], SIGUSR1);
    join(0);
    line("after_close_reads", result[0]);

    /* a handler for a signal outside the mask ends the read with EINTR */
    signalfd4(fd, BIT(SIGUSR1), 0);
    act(SIGUSR2, (u64)handler, 0);
    handled[SIGUSR2] = 0;
    start_reader(0, BIT(SIGUSR1), fd);
    do {
        tgkill_(pid, reader_tid[0], SIGUSR2);
        msleep(5);
    } while (!__atomic_load_n(&done[0], __ATOMIC_ACQUIRE));
    join(0);
    line("eintr", result[0]);
    line("eintr_handler_ran", handled[SIGUSR2] > 0);

    /* with SA_RESTART the handler runs and the read goes on */
    act(SIGUSR2, (u64)handler, SA_RESTART);
    handled[SIGUSR2] = 0;
    start_reader(0, BIT(SIGUSR1), fd);
    tgkill_(pid, reader_tid[0], SIGUSR2);
    while (!handled[SIGUSR2]) {
        msleep(1);
    }
    msleep(20);
    line("restart_waits", done[0]);
    line("restart_handler_ran", handled[SIGUSR2]);
    tgkill_(pid, reader_tid[0], SIGUSR1);
    join(0);
    line("restarted_read", result[0]);

    /* an ignored signal does not end the read */
    act(SIGUSR2, SIG_IGN, 0);
    start_reader(0, BIT(SIGUSR1), fd);
    tgkill_(pid, reader_tid[0], SIGUSR2);
    msleep(20);
    line("ignored_signal_waits", done[0]);
    tgkill_(pid, reader_tid[0], SIGUSR1);
    join(0);
    line("then_reads", result[0]);

    /* a signal in the mask that the reader did not block is read, and its handler does not run */
    act(SIGUSR1, (u64)handler, 0);
    handled[SIGUSR1] = 0;
    start_reader(0, 0, fd);
    tgkill_(pid, reader_tid[0], SIGUSR1);
    join(0);
    line("unblocked_read", result[0]);
    line("unblocked_read_handler_ran", handled[SIGUSR1]);
    setmask(0);
    spawn(0, late_kill);
    line("main_reads_unblocked", take(fd, 0));
    join(0);
    line("main_reads_handler_ran", handled[SIGUSR1]);
    /* outside a read the handler runs */
    kill_(pid, SIGUSR1);
    line("handler_outside_read", handled[SIGUSR1]);

    act(SIGUSR1, SIG_DFL, 0);
    act(SIGUSR2, SIG_DFL, 0);
    close_(fd);
    close_(nonblocking);
}

static void timer(void) {
    struct ssi info = {0};
    u64 alrm = BIT(SIGALRM);
    setmask(alrm);
    i64 fd = new_fd(alrm, 0);
    alarm_in(20);
    line("alarm", take(fd, &info));
    line("alarm_code", info.code);
    line("alarm_pid", info.pid);

    struct event got[4] = {{0, 0}};
    i64 ep = epoll_on(fd, POLLIN);
    alarm_in(20);
    line("alarm_epoll", epoll_wait_(ep, got, -1));
    line("alarm_epoll_read", take(fd, 0));
    alarm_in(20);
    line("alarm_select", select_(fd, -1));
    line("alarm_select_read", take(fd, 0));
    alarm_in(20);
    line("alarm_epoll_timeout", epoll_wait_(ep, got, 500));
    line("alarm_epoll_timeout_read", take(fd, 0));
    close_(ep);

    start_reader(0, alrm, fd);
    alarm_in(20);
    join(0);
    line("alarm_to_a_thread", result[0]);

    /* a handled alarm that is not in the mask ends the read */
    setmask(0);
    act(SIGALRM, (u64)handler, 0);
    handled[SIGALRM] = 0;
    signalfd4(fd, BIT(SIGUSR1), 0);
    alarm_in(20);
    line("alarm_eintr", take(fd, 0));
    line("alarm_handler_ran", handled[SIGALRM]);
    act(SIGALRM, SIG_DFL, 0);
    close_(fd);
}

static i64 fork_(void) { return sys6(SYS_clone, SIGCHLD, 0, 0, 0, 0, 0); }

/* the raw wait status */
static int reap(i64 child) {
    int status = 0;
    while (sys6(SYS_wait4, (u64)child, (u64)&status, 0, 0, 0, 0) != child) {
    }
    return status;
}

/* a child that reads `fd`, sent `sig` by the parent once it is reading; returns its wait status */
static int signal_a_reading_child(i64 fd, int sig) {
    i64 child = fork_();
    if (child == 0) {
        quit((int)take(fd, 0));
    }
    msleep(50);
    kill_(child, sig);
    return reap(child);
}

static void processes(i64 pid) {
    struct ssi info = {0};
    u64 mask = BIT(SIGCHLD) | BIT(SIGUSR1) | BIT(SIGUSR2);
    setmask(mask);
    i64 fd = new_fd(mask, 0);
    i64 nonblocking = new_fd(mask, SFD_NONBLOCK);

    i64 child = fork_();
    if (child == 0) {
        quit(3);
    }
    line("sigchld", take(fd, &info));
    line("sigchld_code", info.code);
    line("sigchld_from_child", info.pid == child);
    line("sigchld_status", info.status);
    reap(child);

    i64 ep = epoll_on(fd, POLLIN);
    struct event got[4] = {{0, 0}};
    child = fork_();
    if (child == 0) {
        msleep(20);
        kill_(sys6(SYS_getppid, 0, 0, 0, 0, 0, 0), SIGUSR1);
        msleep(20);
        quit(0);
    }
    line("epoll_for_child", epoll_wait_(ep, got, -1));
    line("from_child", take(fd, &info));
    line("from_child_code", info.code);
    line("from_child_pid_is_child", info.pid == child);
    line("then_sigchld", take(fd, 0));
    reap(child);
    close_(ep);

    /* the child's reads are of the child's signals */
    kill_(pid, SIGUSR1);
    child = fork_();
    if (child == 0) {
        i64 first = take(nonblocking, 0);
        tgkill_(getpid_(), getpid_(), SIGUSR2);
        quit(first == -11 && take(nonblocking, &info) == SIGUSR2 && info.pid == getpid_() ? 5 : 6);
    }
    line("child_sees_its_own", reap(child) >> 8);
    line("parent_keeps_its_own", take(nonblocking, 0));
    line("parent_then_sigchld", take(nonblocking, 0));

    line("reading_child_exit", signal_a_reading_child(fd, SIGUSR1) >> 8);
    drain(nonblocking);

    /* and its own epoll is woken by another process's kill */
    child = fork_();
    if (child == 0) {
        i64 own = epoll_on(fd, POLLIN);
        struct event mine[4];
        quit(epoll_wait_(own, mine, -1) == 1 && take(fd, 0) == SIGUSR1 ? 5 : 6);
    }
    msleep(50);
    kill_(child, SIGUSR1);
    line("epoll_child_exit", reap(child) >> 8);
    drain(nonblocking);

    /* the default action of a signal in the mask that the reader did not block */
    setmask(0);
    signalfd4(fd, BIT(SIGTERM) | BIT(SIGQUIT), 0);
    line("unblocked_term_status", signal_a_reading_child(fd, SIGTERM));
    line("unblocked_quit_exit", signal_a_reading_child(fd, SIGQUIT) >> 8);
    close_(fd);
    close_(nonblocking);
}

static void poller(int id) {
    reader_tid[id] = sys6(SYS_gettid, 0, 0, 0, 0, 0, 0);
    __atomic_store_n(&about_to_read[id], 1, __ATOMIC_RELEASE);
    while ((result[id] = take(reader_fd[id], 0)) == -11) {
    }
}

/* A loop of non-blocking reads lets whoever is to send the signal run: a sibling thread or another process. */
static void polls(i64 pid) {
    u64 usr = BIT(SIGUSR1) | BIT(SIGUSR2);
    setmask(usr);
    i64 fd = new_fd(usr, SFD_NONBLOCK);
    reader_fd[0] = fd;
    about_to_read[0] = 0;
    spawn(0, poller);
    while (!__atomic_load_n(&about_to_read[0], __ATOMIC_ACQUIRE)) {
        yield();
    }
    msleep(10);
    tgkill_(pid, reader_tid[0], SIGUSR1);
    join(0);
    line("thread_poll", result[0]);

    i64 child = fork_();
    if (child == 0) {
        msleep(10);
        kill_(pid, SIGUSR2);
        quit(0);
    }
    i64 got;
    while ((got = take(fd, 0)) == -11) {
    }
    line("poll_for_child", got);
    reap(child);
    close_(fd);
}

static volatile i64 shared_ep;

/* waits on the instance that the main thread set up, for as long as `msleep(300)` */
static void epoll_waiter(int id) {
    struct event got[4];
    reader_tid[id] = sys6(SYS_gettid, 0, 0, 0, 0, 0, 0);
    __atomic_store_n(&about_to_read[id], 1, __ATOMIC_RELEASE);
    result[id] = epoll_wait_(shared_ep, got, 300);
}

static void start_epoll_waiter(void) {
    about_to_read[0] = 0;
    spawn(0, epoll_waiter);
    while (!__atomic_load_n(&about_to_read[0], __ATOMIC_ACQUIRE)) {
        yield();
    }
    msleep(30);
}

/* Waits that nothing can ever end, on which Linux hangs, and what run-elf does not model: not part of the
 * recorded run. */
static void unrecorded(const char *mode, i64 pid) {
    u64 usr = BIT(SIGUSR1) | BIT(SIGUSR2);
    setmask(usr);
    i64 fd = new_fd(BIT(SIGUSR1), 0);
    if (mode[0] == 'f') { /* forever */
        start_reader(0, usr, fd);
        start_reader(1, usr, fd);
        join(0);
    }
    if (mode[0] == 'a') { /* alarm: a periodic SIGALRM that no thread can take */
        setmask(usr | BIT(SIGALRM));
        i64 it[4] = {0, 1000, 0, 1000};
        sys6(SYS_setitimer, 0, (u64)it, 0, 0, 0, 0);
        line("returned", take(fd, 0));
    }
    if (mode[0] == 'p') { /* ppoll: waits for ever, or here for the alarm */
        alarm_in(20);
        line("returned", poll_(fd, POLLIN, -1));
    }
    if (mode[0] == 'e') { /* epoll: the child's wait on the watch its parent added */
        i64 ep = epoll_on(fd, POLLIN);
        i64 child = fork_();
        if (child == 0) {
            struct event got[4];
            kill_(getpid_(), SIGUSR1);
            line("child_returned", epoll_wait_(ep, got, 10));
            quit(0);
        }
        reap(child);
    }
    if (mode[0] == 't') { /* timeout: a ppoll that a sibling's signal ends before its timeout */
        spawn(0, late_kill);
        line("returned", poll_(fd, POLLIN, 2000));
    }
    if (mode[0] == 'n') { /* nested: a ppoll of an epoll instance that watches the signalfd */
        i64 ep = epoll_on(fd, POLLIN);
        spawn(0, late_kill);
        line("returned", poll_(ep, POLLIN, -1));
    }
    if (mode[0] == 'r') { /* rdnorm: a signalfd never reports it, so only the alarm ends this */
        alarm_in(20);
        line("returned", poll_(fd, 0x40, -1));
    }
    if (mode[0] == 'd') { /* directed: sent to a waiting thread before another adds the watch; Linux says 0 */
        shared_ep = sys6(SYS_epoll_create1, 0, 0, 0, 0, 0, 0);
        start_epoll_waiter();
        tgkill_(pid, reader_tid[0], SIGUSR1);
        struct event e = {POLLIN, 77};
        sys6(SYS_epoll_ctl, (u64)shared_ep, EPOLL_CTL_ADD, (u64)fd, (u64)&e, 0, 0);
        join(0);
        line("returned", result[0]);
    }
    if (mode[0] == 'l') { /* later: a sibling that cannot read it looks first; Linux then says 0 here too */
        shared_ep = epoll_on(fd, POLLIN);
        start_epoll_waiter();
        tgkill_(pid, pid, SIGUSR1);
        join(0);
        struct event got[4];
        line("returned", epoll_wait_(shared_ep, got, 100));
    }
    if (mode[0] == 'c') { /* child: another process that cannot read it looks first; Linux then says 0 */
        i64 ep = epoll_on(fd, POLLIN);
        struct event got[4];
        kill_(pid, SIGUSR1);
        i64 child = fork_();
        if (child == 0) {
            epoll_wait_(ep, got, 0);
            quit(0);
        }
        reap(child);
        line("returned", epoll_wait_(ep, got, 0));
    }
    if (mode[0] == 'u') { /* update: a mask changed under another process's read */
        i64 child = fork_();
        if (child == 0) {
            quit((int)take(fd, 0));
        }
        msleep(50);
        line("returned", signalfd4(fd, usr, 0));
        kill_(child, SIGUSR1);
        reap(child);
    }
}

void __attribute__((naked)) _start(void) { __asm__ volatile("mov x0, sp\nbl cmain"); }

void cmain(const u64 *stack) {
    i64 pid = getpid_();
    if (stack[0] > 1) {
        unrecorded((const char *)stack[2], pid);
        quit(1);
    }
    errors();
    bad_buffers(pid);
    directed_alone(pid);
    one_thread(pid);
    threads(pid);
    timer();
    processes(pid);
    polls(pid);
    quit(0);
}
