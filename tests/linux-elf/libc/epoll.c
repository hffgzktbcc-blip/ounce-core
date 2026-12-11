// epoll probe: every line must match real arm64 Linux.
//   zig cc -target aarch64-linux-musl -static -O1 -s epoll.c -o ../bin/epoll.elf
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/epoll.h>
#include <sys/eventfd.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/timerfd.h>
#include <unistd.h>

static void ret(const char *what, long r) {
    if (r < 0) printf("%s: errno %d\n", what, errno);
    else printf("%s: %ld\n", what, r);
}

static int ctl(int ep, int op, int fd, uint32_t events, uint64_t data) {
    struct epoll_event ev = {.events = events, .data.u64 = data};
    return epoll_ctl(ep, op, fd, &ev);
}

// waits and prints the events sorted by their data, so the line does not depend on list order
static void show(const char *what, int ep, int max, int ms) {
    struct epoll_event ev[8];
    memset(ev, 0, sizeof ev);
    int n = epoll_wait(ep, ev, max, ms);
    if (n < 0) { printf("%s: errno %d\n", what, errno); return; }
    for (int i = 1; i < n; i++)
        for (int j = i; j > 0 && ev[j - 1].data.u64 > ev[j].data.u64; j--) {
            struct epoll_event t = ev[j]; ev[j] = ev[j - 1]; ev[j - 1] = t;
        }
    printf("%s: %d", what, n);
    for (int i = 0; i < n; i++) printf(" [data=%llu events=0x%x]", (unsigned long long)ev[i].data.u64, ev[i].events);
    printf("\n");
}

static void *writer(void *arg) {
    usleep(20000);
    if (write(*(int *)arg, "t", 1) != 1) printf("thread write failed\n");
    return 0;
}

int main(void) {
    char buf[16];
    int p[2], q[2], s[2];
    struct epoll_event ev[2] = {{.events = EPOLLIN}};

    ret("create with unknown flag", epoll_create1(1));
    int ep = epoll_create1(EPOLL_CLOEXEC);
    ret("create", ep < 0 ? -1 : 0);
    ret("close-on-exec flag", fcntl(ep, F_GETFD));
    ret("read the epoll fd", read(ep, buf, sizeof buf));
    ret("write the epoll fd", write(ep, buf, 1));
    ret("seek the epoll fd", lseek(ep, 0, SEEK_SET));
    ret("read at an offset", pread(ep, buf, 1, 0));
    ret("write at an offset", pwrite(ep, buf, 1, 0));
    struct stat st;
    ret("stat", fstat(ep, &st));
    printf("stat mode: %o\n", st.st_mode);

    ret("pipe", pipe(p));
    int file = open("/tmp/epoll_probe_file", O_CREAT | O_RDWR, 0600);
    ret("ctl on a closed epoll fd", ctl(99, EPOLL_CTL_ADD, p[0], EPOLLIN, 1));
    ret("ctl adding a closed fd", ctl(ep, EPOLL_CTL_ADD, 99, EPOLLIN, 1));
    ret("ctl on a pipe as epoll fd", ctl(p[0], EPOLL_CTL_ADD, p[1], EPOLLIN, 1));
    ret("ctl adding itself", ctl(ep, EPOLL_CTL_ADD, ep, EPOLLIN, 1));
    ret("ctl adding a regular file", ctl(ep, EPOLL_CTL_ADD, file, EPOLLIN, 1));
    ret("ctl modify before add", ctl(ep, EPOLL_CTL_MOD, p[0], EPOLLIN, 1));
    ret("ctl delete before add", ctl(ep, EPOLL_CTL_DEL, p[0], 0, 0));
    ret("ctl unknown operation", ctl(ep, 9, p[0], EPOLLIN, 1));
    ret("ctl add with no event", epoll_ctl(ep, EPOLL_CTL_ADD, p[0], 0));
    ret("add pipe read end", ctl(ep, EPOLL_CTL_ADD, p[0], EPOLLIN, 1));
    ret("add it again", ctl(ep, EPOLL_CTL_ADD, p[0], EPOLLIN, 1));

    ret("wait for zero events", epoll_wait(ep, ev, 0, 0));
    ret("wait on a closed fd", epoll_wait(99, ev, 1, 0));
    ret("wait on a pipe", epoll_wait(p[0], ev, 1, 0));
    show("empty pipe", ep, 8, 0);
    show("empty pipe, 10 ms wait", ep, 8, 10);
    ret("write", write(p[1], "ab", 2));
    ret("wait into a bad address", epoll_wait(ep, (void *)1, 1, 0));
    show("pipe with data", ep, 8, 0);
    show("still there next time", ep, 8, -1);
    struct pollfd pf = {.fd = ep, .events = POLLIN};
    ret("poll on the epoll fd", poll(&pf, 1, 0));
    ret("modify the data word", ctl(ep, EPOLL_CTL_MOD, p[0], EPOLLIN, 0x1122334455667788ULL));
    show("new data word", ep, 8, 0);
    ret("drain", read(p[0], buf, sizeof buf));
    show("drained", ep, 8, 0);
    ret("poll on the quiet epoll fd", poll(&pf, 1, 0));
    ret("delete with no event", epoll_ctl(ep, EPOLL_CTL_DEL, p[0], 0));

    ret("add write end", ctl(ep, EPOLL_CTL_ADD, p[1], EPOLLOUT, 2));
    show("write end has room", ep, 8, 0);
    close(p[0]);
    show("write end, reader gone", ep, 8, 0);
    close(p[1]);
    show("both ends closed", ep, 8, 0);

    ret("second pipe", pipe(q));
    ctl(ep, EPOLL_CTL_ADD, q[0], EPOLLIN, 3);
    write(q[1], "x", 1);
    close(q[1]);
    show("writer gone, data left", ep, 8, 0);
    read(q[0], buf, 1);
    show("writer gone, drained", ep, 8, 0);
    ctl(ep, EPOLL_CTL_MOD, q[0], 0, 3);
    show("asked for nothing, hang-up still told", ep, 8, 0);
    close(q[0]);
    show("closed fd drops out", ep, 8, 0);

    int efd = eventfd(0, 0);
    ctl(ep, EPOLL_CTL_ADD, efd, EPOLLIN | EPOLLOUT, 4);
    show("new eventfd", ep, 8, 0);
    eventfd_write(efd, 1);
    show("eventfd after write", ep, 8, 0);

    ctl(ep, EPOLL_CTL_MOD, efd, EPOLLIN | EPOLLONESHOT, 5);
    show("one-shot first wait", ep, 8, 0);
    show("one-shot second wait", ep, 8, 0);
    ctl(ep, EPOLL_CTL_MOD, efd, EPOLLIN | EPOLLONESHOT, 6);
    show("one-shot re-armed", ep, 8, 0);

    int copy = dup(efd);
    ctl(ep, EPOLL_CTL_MOD, efd, EPOLLIN, 7);
    close(efd);
    show("fd closed but a dup is open", ep, 8, 0);
    close(copy);
    show("last dup closed", ep, 8, 0);

    ret("socketpair", socketpair(AF_UNIX, SOCK_STREAM, 0, s));
    ctl(ep, EPOLL_CTL_ADD, s[0], EPOLLIN | EPOLLOUT | EPOLLRDHUP, 8);
    show("fresh socket", ep, 8, 0);
    write(s[1], "s", 1);
    show("socket with data", ep, 8, 0);
    close(s[1]);
    show("socket peer closed", ep, 8, 0);
    close(s[0]);

    int tfd = timerfd_create(CLOCK_MONOTONIC, 0);
    struct itimerspec its = {.it_value = {0, 30000000}};
    timerfd_settime(tfd, 0, &its, 0);
    ctl(ep, EPOLL_CTL_ADD, tfd, EPOLLIN, 9);
    show("timer not due", ep, 8, 0);
    show("wait for the timer", ep, 8, 5000);
    close(tfd);

    int a = eventfd(1, 0), b = eventfd(1, 0), seen = 0;
    ctl(ep, EPOLL_CTL_ADD, a, EPOLLIN, 1);
    ctl(ep, EPOLL_CTL_ADD, b, EPOLLIN, 2);
    for (int i = 0; i < 2; i++) {
        struct epoll_event one;
        if (epoll_wait(ep, &one, 1, 0) == 1) seen |= (int)one.data.u64;
    }
    ret("two ready, one at a time, both seen", seen);
    close(a);
    close(b);

    int r[2];
    pipe(r);
    ctl(ep, EPOLL_CTL_ADD, r[0], EPOLLIN, 10);
    pthread_t th;
    pthread_create(&th, 0, writer, &r[1]);
    show("wait woken by another thread", ep, 8, -1);
    pthread_join(th, 0);
    close(ep);
    unlink("/tmp/epoll_probe_file");
    puts("done");
    return 0;
}
