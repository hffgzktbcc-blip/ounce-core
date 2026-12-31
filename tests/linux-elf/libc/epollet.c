// edge-triggered epoll probe: every line must match what real Linux printed.
//   zig cc -target aarch64-linux-musl -static -O1 -s epollet.c -o ../bin/epollet.elf
#define _GNU_SOURCE
#include <arpa/inet.h>
#include <errno.h>
#include <fcntl.h>
#include <netinet/in.h>
#include <poll.h>
#include <pthread.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/epoll.h>
#include <sys/eventfd.h>
#include <sys/signalfd.h>
#include <sys/socket.h>
#include <sys/syscall.h>
#include <sys/time.h>
#include <sys/timerfd.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <unistd.h>

#define IN (EPOLLIN | EPOLLET)
#define OUT (EPOLLOUT | EPOLLET)
#define BOTH (EPOLLIN | EPOLLOUT | EPOLLET)

static char big[65536];

static int ctl(int ep, int op, int fd, uint32_t events, uint64_t data) {
    struct epoll_event ev = {.events = events, .data.u64 = data};
    return epoll_ctl(ep, op, fd, &ev);
}

// waits and prints the events sorted by their data, so the line does not depend on list order
static void show(const char *what, int ep, int ms) {
    struct epoll_event ev[8];
    memset(ev, 0, sizeof ev);
    int n = epoll_wait(ep, ev, 8, ms);
    if (n < 0) { printf("%s: errno %d\n", what, errno); return; }
    for (int i = 1; i < n; i++)
        for (int j = i; j > 0 && ev[j - 1].data.u64 > ev[j].data.u64; j--) {
            struct epoll_event t = ev[j]; ev[j] = ev[j - 1]; ev[j - 1] = t;
        }
    printf("%s: %d", what, n);
    for (int i = 0; i < n; i++) printf(" [data=%llu events=0x%x]", (unsigned long long)ev[i].data.u64, ev[i].events);
    printf("\n");
}

static void put(int fd, size_t n) {
    if (write(fd, big, n) != (ssize_t)n) printf("short write on fd\n");
}

static void take(int fd, size_t n) {
    if (read(fd, big, n) != (ssize_t)n) printf("short read on fd\n");
}

static size_t fill(int fd) {
    size_t total = 0;
    for (;;) {
        ssize_t n = write(fd, big, 4096);
        if (n <= 0) return total;
        total += (size_t)n;
    }
}

static void drain(int fd) {
    while (read(fd, big, sizeof big) > 0) {}
}

static int fresh(void) { return epoll_create1(0); }

static void pipe_reads(void) {
    int p[2], ep = fresh();
    if (pipe2(p, O_NONBLOCK)) return;
    printf("pipe in: add %d\n", ctl(ep, EPOLL_CTL_ADD, p[0], IN, 1));
    show("pipe in: empty", ep, 0);
    put(p[1], 4);
    show("pipe in: written", ep, 0);
    show("pipe in: asked again", ep, 0);
    put(p[1], 1);
    show("pipe in: written while unread", ep, 0);
    take(p[0], 1);
    show("pipe in: part read", ep, 0);
    take(p[0], 4);
    show("pipe in: all read", ep, 0);
    put(p[1], 1);
    take(p[0], 1);
    show("pipe in: written and read before asking", ep, 0);
    put(p[1], 2);
    show("pipe in: written", ep, 0);
    ctl(ep, EPOLL_CTL_MOD, p[0], IN, 2);
    show("pipe in: modified while ready", ep, 0);
    show("pipe in: asked again", ep, 0);
    take(p[0], 2);
    ctl(ep, EPOLL_CTL_MOD, p[0], IN, 3);
    show("pipe in: modified while empty", ep, 0);
    put(p[1], 1);
    int d = dup(p[0]);
    close(p[0]);
    show("pipe in: added descriptor closed, dup open", ep, 0);
    put(p[1], 1);
    show("pipe in: written after that", ep, 0);
    close(p[1]);
    show("pipe in: writer closed, data left", ep, 0);
    show("pipe in: asked again", ep, 0);
    take(d, 2);
    show("pipe in: drained after close", ep, 0);
    close(d);
    close(ep);

    ep = fresh();
    if (pipe2(p, O_NONBLOCK)) return;
    put(p[1], 1);
    ctl(ep, EPOLL_CTL_ADD, p[0], IN, 1);
    show("pipe in: added when ready", ep, 0);
    show("pipe in: asked again", ep, 0);
    struct pollfd pf = {.fd = ep, .events = POLLIN};
    printf("poll of the epoll fd after it reported: %d\n", poll(&pf, 1, 0));
    put(p[1], 1);
    printf("poll of the epoll fd after a write: %d\n", poll(&pf, 1, 0));
    printf("poll of the epoll fd again: %d\n", poll(&pf, 1, 0));
    show("pipe in: then waited", ep, 0);
    printf("poll of the epoll fd after the wait: %d\n", poll(&pf, 1, 0));
    close(p[0]); close(p[1]); close(ep);
}

static void pipe_writes(void) {
    int p[2], ep = fresh();
    if (pipe2(p, O_NONBLOCK)) return;
    ctl(ep, EPOLL_CTL_ADD, p[1], OUT, 1);
    show("pipe out: added", ep, 0);
    show("pipe out: asked again", ep, 0);
    put(p[1], 10);
    take(p[0], 10);
    show("pipe out: written and read, never full", ep, 0);
    size_t n = fill(p[1]);
    printf("pipe out: filled %zu\n", n);
    show("pipe out: full", ep, 0);
    take(p[0], 1);
    show("pipe out: one byte read", ep, 0);
    take(p[0], 8192);
    show("pipe out: room made", ep, 0);
    show("pipe out: asked again", ep, 0);
    take(p[0], 8192);
    show("pipe out: more room", ep, 0);
    close(p[0]);
    show("pipe out: reader closed", ep, 0);
    show("pipe out: asked again", ep, 0);
    close(p[1]); close(ep);
}

static void counters(void) {
    uint64_t v = 1;
    int e = eventfd(0, EFD_NONBLOCK), ep = fresh();
    ctl(ep, EPOLL_CTL_ADD, e, BOTH, 1);
    show("eventfd: added", ep, 0);
    show("eventfd: asked again", ep, 0);
    if (write(e, &v, 8) != 8) return;
    show("eventfd: written", ep, 0);
    show("eventfd: asked again", ep, 0);
    if (write(e, &v, 8) != 8) return;
    show("eventfd: written again", ep, 0);
    if (read(e, &v, 8) != 8) return;
    show("eventfd: read", ep, 0);
    v = 0;
    if (write(e, &v, 8) != 8) return;
    show("eventfd: zero written", ep, 0);
    ctl(ep, EPOLL_CTL_MOD, e, IN, 2);
    show("eventfd in: modified while zero", ep, 0);
    v = 1;
    if (write(e, &v, 8) != 8) return;
    show("eventfd in: written", ep, 0);
    if (read(e, &v, 8) != 8) return;
    show("eventfd in: read", ep, 0);
    close(e); close(ep);

    e = eventfd(0, EFD_NONBLOCK);
    ep = fresh();
    ctl(ep, EPOLL_CTL_ADD, e, IN | EPOLLONESHOT, 1);
    v = 1;
    if (write(e, &v, 8) != 8) return;
    show("one shot: written", ep, 0);
    if (write(e, &v, 8) != 8) return;
    show("one shot: written again", ep, 0);
    ctl(ep, EPOLL_CTL_MOD, e, IN | EPOLLONESHOT, 1);
    show("one shot: rearmed", ep, 0);
    close(e); close(ep);

    e = eventfd(0, EFD_NONBLOCK);
    ep = fresh();
    int f = dup(e);
    ctl(ep, EPOLL_CTL_ADD, e, IN, 1);
    ctl(ep, EPOLL_CTL_ADD, f, EPOLLIN, 2);
    v = 1;
    if (write(e, &v, 8) != 8) return;
    show("edge and level: written", ep, 0);
    show("edge and level: asked again", ep, 0);
    close(e); close(f); close(ep);
}

static void unix_pairs(void) {
    int s[2], ep = fresh();
    if (socketpair(AF_UNIX, SOCK_STREAM | SOCK_NONBLOCK, 0, s)) return;
    ctl(ep, EPOLL_CTL_ADD, s[0], BOTH, 1);
    show("unix: added", ep, 0);
    show("unix: asked again", ep, 0);
    put(s[1], 4);
    show("unix: peer wrote", ep, 0);
    show("unix: asked again", ep, 0);
    put(s[1], 1);
    show("unix: peer wrote more", ep, 0);
    put(s[0], 4);
    show("unix: we wrote", ep, 0);
    take(s[1], 4);
    show("unix: peer read ours, theirs unread", ep, 0);
    take(s[0], 5);
    show("unix: we read all", ep, 0);
    ctl(ep, EPOLL_CTL_MOD, s[0], IN, 2);
    show("unix in: modified while empty", ep, 0);
    put(s[0], 4);
    take(s[1], 4);
    show("unix in: peer read ours", ep, 0);
    shutdown(s[1], SHUT_WR);
    show("unix in: peer shut down writing", ep, 0);
    show("unix in: asked again", ep, 0);
    close(s[1]);
    show("unix in: peer closed", ep, 0);
    show("unix in: asked again", ep, 0);
    close(s[0]); close(ep);

    ep = fresh();
    if (socketpair(AF_UNIX, SOCK_STREAM | SOCK_NONBLOCK, 0, s)) return;
    ctl(ep, EPOLL_CTL_ADD, s[0], OUT, 1);
    show("unix out: added", ep, 0);
    size_t n = fill(s[0]);
    printf("unix out: filled something %d\n", n > 0);
    show("unix out: full", ep, 0);
    drain(s[1]);
    show("unix out: peer drained", ep, 0);
    show("unix out: asked again", ep, 0);
    close(s[1]);
    show("unix out: peer closed", ep, 0);
    close(s[0]); close(ep);
}

static void tcp(void) {
    struct sockaddr_in a = {.sin_family = AF_INET, .sin_addr.s_addr = htonl(INADDR_LOOPBACK)};
    socklen_t len = sizeof a;
    int l = socket(AF_INET, SOCK_STREAM | SOCK_NONBLOCK, 0), ep = fresh();
    if (bind(l, (struct sockaddr *)&a, sizeof a) || listen(l, 8) || getsockname(l, (struct sockaddr *)&a, &len)) return;
    ctl(ep, EPOLL_CTL_ADD, l, IN, 1);
    show("listener: added", ep, 0);
    int c = socket(AF_INET, SOCK_STREAM | SOCK_NONBLOCK, 0);
    int r = connect(c, (struct sockaddr *)&a, sizeof a);
    printf("connect: %d errno %d\n", r, r ? errno : 0);
    show("listener: one waiting", ep, 100);
    show("listener: asked again", ep, 0);
    int c2 = socket(AF_INET, SOCK_STREAM | SOCK_NONBLOCK, 0);
    r = connect(c2, (struct sockaddr *)&a, sizeof a);
    show("listener: another waiting", ep, 100);
    int k = accept4(l, 0, 0, SOCK_NONBLOCK);
    show("listener: one accepted, one left", ep, 0);
    int k2 = accept4(l, 0, 0, SOCK_NONBLOCK);

    int cp = fresh();
    ctl(cp, EPOLL_CTL_ADD, c, BOTH | EPOLLRDHUP, 2);
    show("client: added when connected", cp, 0);
    show("client: asked again", cp, 0);
    put(k, 4);
    show("client: server wrote", cp, 100);
    put(c, 4);
    usleep(20000);
    show("client: we wrote", cp, 0);
    take(k, 4);
    usleep(20000);
    show("client: server read ours", cp, 0);
    take(c, 4);
    ctl(cp, EPOLL_CTL_MOD, c, OUT, 3);
    show("client out: modified", cp, 0);
    size_t n = fill(c);
    printf("client out: filled something %d\n", n > 0);
    usleep(20000);
    fill(c);
    show("client out: full", cp, 0);
    for (int i = 0; i < 20; i++) { drain(k); usleep(5000); }
    show("client out: server drained", cp, 0);
    show("client out: asked again", cp, 0);
    ctl(cp, EPOLL_CTL_MOD, c, IN | EPOLLRDHUP, 4);
    show("client in: modified", cp, 0);
    shutdown(k, SHUT_WR);
    show("client in: server shut down writing", cp, 100);
    show("client in: asked again", cp, 0);
    close(k);
    usleep(20000);
    show("client in: server closed", cp, 0);
    close(c); close(c2); close(k2); close(l); close(ep); close(cp);

    int refused = socket(AF_INET, SOCK_STREAM | SOCK_NONBLOCK, 0);
    cp = fresh();
    r = connect(refused, (struct sockaddr *)&a, sizeof a);
    ctl(cp, EPOLL_CTL_ADD, refused, BOTH, 5);
    show("refused: added", cp, 100);
    show("refused: asked again", cp, 0);
    close(refused); close(cp);
}

static void around_connecting(void) {
    struct sockaddr_in a = {.sin_family = AF_INET, .sin_addr.s_addr = htonl(INADDR_LOOPBACK)};
    socklen_t len = sizeof a;
    int l = socket(AF_INET, SOCK_STREAM | SOCK_NONBLOCK, 0), ep = fresh();
    if (bind(l, (struct sockaddr *)&a, sizeof a) || listen(l, 8) || getsockname(l, (struct sockaddr *)&a, &len)) return;
    int c = socket(AF_INET, SOCK_STREAM | SOCK_NONBLOCK, 0);
    ctl(ep, EPOLL_CTL_ADD, c, BOTH, 1);
    show("before connect: added", ep, 0);
    show("before connect: asked again", ep, 0);
    int r = connect(c, (struct sockaddr *)&a, sizeof a);
    printf("connect: %d errno %d\n", r, r ? errno : 0);
    show("before connect: connected", ep, 100);
    show("before connect: asked again", ep, 0);
    int k = accept4(l, 0, 0, SOCK_NONBLOCK);
    ctl(ep, EPOLL_CTL_MOD, c, EPOLLIN, 2);
    put(k, 1);
    show("level then edge: level", ep, 100);
    show("level then edge: level again", ep, 0);
    ctl(ep, EPOLL_CTL_MOD, c, IN, 3);
    show("level then edge: edge", ep, 0);
    show("level then edge: edge again", ep, 0);
    drain(c);
    close(k);
    usleep(20000);
    show("closed by the server", ep, 0);
    put(c, 1);
    usleep(20000);
    show("wrote to the closed server", ep, 0);
    show("asked again", ep, 0);
    r = write(c, big, 1);
    printf("write again: %d errno %d\n", r, r < 0 ? errno : 0);
    ctl(ep, EPOLL_CTL_MOD, c, EPOLLIN, 4);
    show("after the error was taken", ep, 0);
    close(c);

    c = socket(AF_INET, SOCK_STREAM, 0);
    if (connect(c, (struct sockaddr *)&a, sizeof a)) return;
    close(accept(l, 0, 0));
    usleep(20000);
    put(c, 1);
    usleep(20000);
    ctl(ep, EPOLL_CTL_ADD, c, EPOLLIN, 5);
    show("another: error waiting", ep, 0);
    int e = -1;
    socklen_t el = sizeof e;
    getsockopt(c, SOL_SOCKET, SO_ERROR, &e, &el);
    printf("another: SO_ERROR %d\n", e);
    getsockopt(c, SOL_SOCKET, SO_ERROR, &e, &el);
    printf("another: SO_ERROR again %d\n", e);
    show("another: after it was read", ep, 0);
    close(c); close(l); close(ep);
}

static void timers(void) {
    int t = timerfd_create(CLOCK_MONOTONIC, TFD_NONBLOCK), ep = fresh();
    struct itimerspec every = {.it_value.tv_nsec = 10000000, .it_interval.tv_nsec = 10000000};
    timerfd_settime(t, 0, &every, 0);
    ctl(ep, EPOLL_CTL_ADD, t, IN, 1);
    show("timer: before it expires", ep, 0);
    show("timer: waited", ep, 1000);
    show("timer: asked again", ep, 0);
    usleep(30000);
    show("timer: expired again, not read", ep, 0);
    uint64_t v;
    if (read(t, &v, 8) != 8) printf("timer read failed\n");
    show("timer: read", ep, 0);
    show("timer: waited", ep, 1000);
    close(t); close(ep);
}

static void signals_and_children(void) {
    sigset_t set;
    sigemptyset(&set);
    sigaddset(&set, SIGUSR1);
    sigaddset(&set, SIGUSR2);
    sigprocmask(SIG_BLOCK, &set, 0);
    int s = signalfd(-1, &set, SFD_NONBLOCK), ep = fresh();
    ctl(ep, EPOLL_CTL_ADD, s, IN, 1);
    show("signalfd: none", ep, 0);
    kill(getpid(), SIGUSR1);
    show("signalfd: one sent", ep, 0);
    show("signalfd: asked again", ep, 0);
    kill(getpid(), SIGUSR2);
    show("signalfd: another sent", ep, 0);
    struct signalfd_siginfo si;
    while (read(s, &si, sizeof si) == sizeof si) {}
    show("signalfd: read", ep, 0);
    close(s); close(ep);

    int go[2];
    if (pipe(go)) return;
    fflush(stdout);
    pid_t child = fork();
    if (child == 0) {
        char x;
        if (read(go[0], &x, 1) != 1) _exit(1);
        _exit(0);
    }
    int pfd = (int)syscall(SYS_pidfd_open, child, 0);
    ep = fresh();
    ctl(ep, EPOLL_CTL_ADD, pfd, IN, 1);
    show("pidfd: running", ep, 0);
    put(go[1], 1);
    show("pidfd: exited", ep, 1000);
    show("pidfd: asked again", ep, 0);
    waitpid(child, 0, 0);
    close(pfd); close(ep); close(go[0]); close(go[1]);
}

static void widened(void) {
    sigset_t one, two;
    sigemptyset(&one);
    sigaddset(&one, SIGUSR1);
    two = one;
    sigaddset(&two, SIGUSR2);
    sigprocmask(SIG_BLOCK, &two, 0);
    int f = signalfd(-1, &one, SFD_NONBLOCK), ep = fresh();
    ctl(ep, EPOLL_CTL_ADD, f, IN, 1);
    kill(getpid(), SIGUSR1);
    kill(getpid(), SIGUSR2);
    show("mask: first", ep, 0);
    struct signalfd_siginfo si;
    if (read(f, &si, sizeof si) != sizeof si) printf("no signal\n");
    show("mask: the other is not in it", ep, 0);
    signalfd(f, &two, 0);
    show("mask: widened to the other", ep, 0);
    signalfd(f, &two, 0);
    show("mask: set again, unread", ep, 0);
    while (read(f, &si, sizeof si) == sizeof si) {}
    signalfd(f, &two, 0);
    show("mask: set again, read", ep, 0);
    close(f); close(ep);
}

// an interval timer that only an edge-triggered signalfd can see, waited for with no time limit
static void alarms(void) {
    sigset_t m;
    sigemptyset(&m);
    sigaddset(&m, SIGALRM);
    sigprocmask(SIG_BLOCK, &m, 0);
    int f = signalfd(-1, &m, SFD_NONBLOCK), ep = fresh();
    ctl(ep, EPOLL_CTL_ADD, f, IN, 1);
    struct itimerval every = {{0, 20000}, {0, 20000}}, off = {{0, 0}, {0, 0}};
    setitimer(ITIMER_REAL, &every, 0);
    for (int i = 0; i < 3; i++) {
        show("alarm: endless wait", ep, -1);
        struct signalfd_siginfo si;
        while (read(f, &si, sizeof si) == sizeof si) {}
    }
    setitimer(ITIMER_REAL, &off, 0);
    close(f); close(ep);
}

static void rearmed(void) {
    int t = timerfd_create(CLOCK_MONOTONIC, TFD_NONBLOCK), ep = fresh();
    struct itimerspec every = {{0, 200000000}, {0, 200000000}}, got;
    timerfd_settime(t, 0, &every, 0);
    ctl(ep, EPOLL_CTL_ADD, t, IN, 1);
    show("gettime: first", ep, 2000);
    show("gettime: not read", ep, 300);
    timerfd_gettime(t, &got);
    show("gettime: just asked", ep, 0);
    show("gettime: the next time", ep, -1);
    show("gettime: and then", ep, 0);
    uint64_t n = 0;
    if (read(t, &n, sizeof n) != sizeof n) printf("no count\n");
    printf("gettime: more than one expiry %d\n", n > 1);
    close(t); close(ep);
}

// timerfd_gettime on an interval timer, then a new time, or an expiry that had not been reported yet
static void asked_then_changed(void) {
    struct itimerspec slow = {{3, 0}, {0, 10000000}}, soon = {{0, 0}, {0, 50000000}}, got;
    uint64_t n;
    for (int endless = 0; endless < 2; endless++) {
        int t = timerfd_create(CLOCK_MONOTONIC, TFD_NONBLOCK), ep = fresh();
        timerfd_settime(t, 0, &slow, 0);
        ctl(ep, EPOLL_CTL_ADD, t, IN, 1);
        show("set again: first", ep, 1000);
        timerfd_gettime(t, &got);
        timerfd_settime(t, 0, &soon, 0);
        show("set again: the sooner time", ep, endless ? -1 : 1000);
        close(t); close(ep);
    }
    int t = timerfd_create(CLOCK_MONOTONIC, TFD_NONBLOCK), ep = fresh();
    struct itimerspec every = {{0, 200000000}, {0, 200000000}};
    timerfd_settime(t, 0, &every, 0);
    ctl(ep, EPOLL_CTL_ADD, t, IN, 1);
    show("asked late: first", ep, 2000);
    if (read(t, &n, sizeof n) != sizeof n) printf("no count\n");
    usleep(220000);
    timerfd_gettime(t, &got);
    show("asked late: the expiry from before", ep, 0);
    int seen = 0;
    struct epoll_event ev;
    if (read(t, &n, sizeof n) != sizeof n) printf("no count\n");
    for (int i = 0; i < 4 && !seen; i++) {
        usleep(220000);
        timerfd_gettime(t, &got);
        seen = epoll_wait(ep, &ev, 1, 0) == 1;
    }
    printf("asked late: seen while asking each round %d\n", seen);
    close(t); close(ep);
}

static void datagrams(void) {
    int s[2], ep = fresh();
    if (socketpair(AF_UNIX, SOCK_DGRAM | SOCK_NONBLOCK, 0, s)) return;
    ctl(ep, EPOLL_CTL_ADD, s[0], OUT, 1);
    show("dgram out: add", ep, 0);
    while (write(s[0], big, 1000) > 0) {}
    show("dgram out: full", ep, 0);
    close(s[1]);
    show("dgram out: peer closed while full", ep, 0);
    close(s[0]); close(ep);

    ep = fresh();
    if (socketpair(AF_UNIX, SOCK_DGRAM | SOCK_NONBLOCK, 0, s)) return;
    ctl(ep, EPOLL_CTL_ADD, s[0], OUT, 1);
    show("dgram out: add", ep, 0);
    put(s[0], 10);
    close(s[1]);
    show("dgram out: peer closed, one unread", ep, 0);
    close(s[0]); close(ep);

    ep = fresh();
    if (socketpair(AF_UNIX, SOCK_DGRAM | SOCK_NONBLOCK, 0, s)) return;
    ctl(ep, EPOLL_CTL_ADD, s[0], OUT, 1);
    show("dgram out: add", ep, 0);
    close(s[1]);
    show("dgram out: peer closed, none unread", ep, 0);
    close(s[0]); close(ep);
}

static void one_end(void) {
    int p[2], ep = fresh();
    if (pipe2(p, O_NONBLOCK)) return;
    ctl(ep, EPOLL_CTL_ADD, p[1], BOTH, 1);
    show("write end: add", ep, 0);
    put(p[1], 1);
    show("write end: after a write", ep, 0);
    ctl(ep, EPOLL_CTL_ADD, p[0], BOTH, 2);
    show("read end: add", ep, 0);
    take(p[0], 1);
    show("read end: after a read", ep, 0);
    close(p[1]);
    show("read end: writer closed", ep, 0);
    close(p[0]); close(ep);
}

static void halves(void) {
    int s[2], ep = fresh();
    if (socketpair(AF_UNIX, SOCK_DGRAM | SOCK_NONBLOCK, 0, s)) return;
    ctl(ep, EPOLL_CTL_ADD, s[0], OUT, 1);
    show("dgram shut: add", ep, 0);
    shutdown(s[0], SHUT_RD);
    show("dgram shut: own reading", ep, 0);
    shutdown(s[1], SHUT_RD);
    show("dgram shut: peer stops reading", ep, 0);
    close(s[0]); close(s[1]); close(ep);

    struct sockaddr_in a = {.sin_family = AF_INET, .sin_addr.s_addr = htonl(INADDR_LOOPBACK)};
    socklen_t len = sizeof a;
    int l = socket(AF_INET, SOCK_STREAM, 0);
    if (bind(l, (struct sockaddr *)&a, sizeof a) || listen(l, 8) || getsockname(l, (struct sockaddr *)&a, &len)) return;
    int c = socket(AF_INET, SOCK_STREAM, 0);
    if (connect(c, (struct sockaddr *)&a, sizeof a)) return;
    int k = accept(l, 0, 0);
    ep = fresh();
    ctl(ep, EPOLL_CTL_ADD, c, OUT, 1);
    show("tcp shut: add", ep, 0);
    shutdown(k, SHUT_RD);
    usleep(20000);
    show("tcp shut: peer stops reading", ep, 0);
    close(k);
    usleep(20000);
    show("tcp shut: peer closed", ep, 0);
    put(c, 1);
    usleep(20000);
    show("tcp shut: sent to it", ep, 0);
    shutdown(c, SHUT_WR);
    int sent = (int)send(c, big, 1, MSG_NOSIGNAL), why = errno;
    printf("tcp shut: send after own shutdown %d errno %d\n", sent, sent < 0 ? why : 0);
    ctl(ep, EPOLL_CTL_MOD, c, EPOLLIN, 2);
    show("tcp shut: after that send", ep, 0);
    close(c); close(l); close(ep);

    struct sockaddr_un u = {.sun_family = AF_UNIX};
    strcpy(u.sun_path, "/tmp/epollet.sock");
    unlink(u.sun_path);
    l = socket(AF_UNIX, SOCK_STREAM, 0);
    if (bind(l, (struct sockaddr *)&u, sizeof u) || listen(l, 8)) return;
    c = socket(AF_UNIX, SOCK_STREAM | SOCK_NONBLOCK, 0);
    ep = fresh();
    ctl(ep, EPOLL_CTL_ADD, c, BOTH, 1);
    show("unix connect: before", ep, 0);
    if (connect(c, (struct sockaddr *)&u, sizeof u)) return;
    show("unix connect: after", ep, 0);
    close(c); close(l); close(ep);
    unlink(u.sun_path);
}

// Linux wakes a sender whose send over AF_UNIX finds nobody to take it
static void refused_sends(void) {
    for (int stream = 0; stream < 2; stream++) {
        for (int closing = 0; closing < 2; closing++) {
            int s[2], ep = fresh();
            if (socketpair(AF_UNIX, (stream ? SOCK_STREAM : SOCK_DGRAM) | SOCK_NONBLOCK, 0, s)) return;
            ctl(ep, EPOLL_CTL_ADD, s[0], OUT, 1);
            show("refused: add", ep, 0);
            if (closing) close(s[1]); else shutdown(s[1], SHUT_RD);
            show("refused: peer gone or not reading", ep, 0);
            for (int i = 0; i < 2; i++) {
                int sent = (int)send(s[0], big, 1, MSG_NOSIGNAL), why = errno;
                printf("refused: stream %d closed %d send %d errno %d\n", stream, closing, sent, sent < 0 ? why : 0);
                show("refused: after it", ep, 0);
            }
            close(s[0]);
            if (!closing) close(s[1]);
            close(ep);
        }
    }
}

static void *later(void *arg) {
    usleep(20000);
    put(*(int *)arg, 1);
    return 0;
}

static void waits(void) {
    int p[2], ep = fresh();
    if (pipe2(p, O_NONBLOCK)) return;
    ctl(ep, EPOLL_CTL_ADD, p[0], IN, 1);
    put(p[1], 1);
    show("wait: first", ep, -1);
    show("wait: nothing new, times out", ep, 20);
    pthread_t t;
    pthread_create(&t, 0, later, &p[1]);
    show("wait: woken by another thread", ep, -1);
    pthread_join(t, 0);
    pthread_create(&t, 0, later, &p[1]);
    show("wait: woken again, data still unread", ep, 1000);
    pthread_join(t, 0);
    close(p[0]); close(p[1]); close(ep);
}

int main(void) {
    signal(SIGPIPE, SIG_IGN);
    setvbuf(stdout, 0, _IOLBF, 0);
    pipe_reads();
    pipe_writes();
    counters();
    unix_pairs();
    tcp();
    around_connecting();
    timers();
    signals_and_children();
    waits();
    widened();
    alarms();
    rearmed();
    asked_then_changed();
    datagrams();
    one_end();
    halves();
    refused_sends();
    return 0;
}
