// `O_ASYNC`: the kernel sends `SIGIO` to the owner of a socket or pipe when data arrives, room comes back after it
// was full, or the other end goes. Every line is what Linux prints.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <netinet/in.h>
#include <pthread.h>
#include <semaphore.h>
#include <signal.h>
#include <stdio.h>
#include <string.h>
#include <sys/eventfd.h>
#include <sys/ioctl.h>
#include <sys/socket.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

static volatile sig_atomic_t hits, code;
static char block[4096];
static int on = 1, off = 0;

static void on_io(int s, siginfo_t *i, void *u) {
    (void)s;
    (void)u;
    hits++;
    code = i->si_code;
}

static void say(const char *what) {
    printf("%s: signals %d code %d\n", what, hits, code);
    hits = 0;
    code = 0;
}

static void result(const char *what, long r) {
    int e = errno;
    printf("%s: %ld errno %d\n", what, r, r < 0 ? e : 0);
}

static void pause_ms(int ms) {
    struct timespec t = {0, ms * 1000000L};
    while (nanosleep(&t, &t) && errno == EINTR) {
    }
}

static void pair(int s[2]) {
    if (socketpair(AF_UNIX, SOCK_STREAM, 0, s)) _exit(1);
    fcntl(s[0], F_SETFL, O_NONBLOCK);
    fcntl(s[1], F_SETFL, O_NONBLOCK);
}

static void armed(int fd) {
    ioctl(fd, FIOASYNC, &on);
    fcntl(fd, F_SETOWN, getpid());
}

static void drain(int fd) {
    while (read(fd, block, sizeof block) > 0) {
    }
}

static void sockets(void) {
    int s[2];
    pair(s);
    result("ioctl on", ioctl(s[0], FIOASYNC, &on));
    printf("flag shown %d\n", !!(fcntl(s[0], F_GETFL) & O_ASYNC));
    printf("owner at first %d\n", fcntl(s[0], F_GETOWN));
    if (write(s[1], "a", 1) != 1) _exit(1);
    say("data with no owner");
    result("set owner", fcntl(s[0], F_SETOWN, getpid()));
    printf("owner is me %d\n", fcntl(s[0], F_GETOWN) == getpid());
    say("owner set with data waiting");
    if (write(s[1], "b", 1) != 1) _exit(1);
    say("data");
    if (write(s[1], "c", 1) != 1) _exit(1);
    say("more data before any is read");
    drain(s[0]);
    say("own read");
    if (write(s[0], "d", 1) != 1) _exit(1);
    say("own write");
    drain(s[1]);
    say("peer reads what never filled it");
    while (write(s[0], block, sizeof block) > 0) {
    }
    say("filled");
    drain(s[1]);
    say("peer drains it");
    result("ioctl off", ioctl(s[0], FIOASYNC, &off));
    printf("flag shown %d\n", !!(fcntl(s[0], F_GETFL) & O_ASYNC));
    if (write(s[1], "e", 1) != 1) _exit(1);
    say("data while off");
    fcntl(s[0], F_SETFL, O_NONBLOCK | O_ASYNC);
    printf("flag set by fcntl %d\n", !!(fcntl(s[0], F_GETFL) & O_ASYNC));
    say("turned on with data waiting");
    if (write(s[1], "f", 1) != 1) _exit(1);
    say("data");
    int d = dup(s[0]);
    if (write(s[1], "g", 1) != 1) _exit(1);
    say("data with two descriptors for it");
    close(s[0]);
    if (write(s[1], "h", 1) != 1) _exit(1);
    say("data after closing the first");
    shutdown(s[1], SHUT_RD);
    say("peer stops reading");
    shutdown(s[1], SHUT_WR);
    say("peer stops writing");
    close(s[1]);
    say("peer closes");
    close(d);

    pair(s);
    armed(s[0]);
    result("clear owner", fcntl(s[0], F_SETOWN, 0));
    if (write(s[1], "a", 1) != 1) _exit(1);
    say("data after the owner was cleared");
    struct f_owner_ex who = {F_OWNER_PID, getpid()}, got = {0, 0};
    result("set owner ex", fcntl(s[0], F_SETOWN_EX, &who));
    result("get owner ex", fcntl(s[0], F_GETOWN_EX, &got));
    printf("kind %d is me %d\n", got.type, got.pid == getpid());
    if (write(s[1], "b", 1) != 1) _exit(1);
    say("data");
    result("owner that does not exist", fcntl(s[0], F_SETOWN, 999999999));
    printf("owner kept %d\n", fcntl(s[0], F_GETOWN) == getpid());
    close(s[0]);
    close(s[1]);
}

// the owner is another process
static void owner_is_a_child(void) {
    int s[2], ready[2], report[2];
    pair(s);
    if (pipe(ready) || pipe(report)) _exit(1);
    fflush(stdout);
    pid_t child = fork();
    if (child == 0) {
        sigset_t io;
        sigemptyset(&io);
        sigaddset(&io, SIGIO);
        sigprocmask(SIG_BLOCK, &io, 0);
        if (write(ready[1], "r", 1) != 1) _exit(1);
        struct timespec limit = {2, 0};
        int answer = sigtimedwait(&io, 0, &limit) == SIGIO;
        if (write(report[1], &answer, sizeof answer) != sizeof answer) _exit(1);
        _exit(0);
    }
    char c;
    if (read(ready[0], &c, 1) != 1) _exit(1);
    ioctl(s[0], FIOASYNC, &on);
    fcntl(s[0], F_SETOWN, child);
    printf("owner is the child %d\n", fcntl(s[0], F_GETOWN) == child);
    if (write(s[1], "a", 1) != 1) _exit(1);
    int answer = 0;
    if (read(report[0], &answer, sizeof answer) != sizeof answer) _exit(1);
    waitpid(child, 0, 0);
    printf("the child got it %d\n", answer);
    say("and the parent");
    close(s[0]);
    close(s[1]);
}

static void tcp_pair(int s[2]) {
    struct sockaddr_in at = {.sin_family = AF_INET, .sin_addr.s_addr = htonl(INADDR_LOOPBACK)};
    socklen_t len = sizeof at;
    int l = socket(AF_INET, SOCK_STREAM, 0);
    if (bind(l, (void *)&at, len) || listen(l, 1) || getsockname(l, (void *)&at, &len)) _exit(1);
    s[1] = socket(AF_INET, SOCK_STREAM, 0);
    if (connect(s[1], (void *)&at, len)) _exit(1);
    s[0] = accept(l, 0, 0);
    close(l);
}

enum kind { STREAM, DATAGRAM, TCP };
enum act { WRITE, SHUT, CLOSE, RESET };

// what the owner gets when something happens to a socket a reader is already asleep on
static void reader_asleep(enum kind kind, enum act act, int late, const char *what) {
    int s[2];
    if (kind == TCP)
        tcp_pair(s);
    else if (socketpair(AF_UNIX, kind == STREAM ? SOCK_STREAM : SOCK_DGRAM, 0, s))
        _exit(1);
    if (!late) armed(s[0]);
    fflush(stdout);
    pid_t child = fork();
    if (child == 0) {
        close(s[1]);
        char c;
        // what the peer never reads makes its close a reset over TCP
        if (act == RESET && write(s[0], "x", 1) != 1) _exit(1);
        _exit(read(s[0], &c, 1) >= 0 || errno == ECONNRESET ? 0 : 1);
    }
    pause_ms(50);
    // a reader that fell asleep before O_ASYNC was on does not hold the signal back
    if (late) armed(s[0]);
    if (act == WRITE && write(s[1], "a", 1) != 1) _exit(1);
    if (act == SHUT) shutdown(s[1], SHUT_WR);
    if (act == CLOSE || act == RESET) close(s[1]);
    waitpid(child, 0, 0);
    say(what);
    close(s[0]);
    if (act == WRITE || act == SHUT) close(s[1]);
}

static void on_usr(int s) { (void)s; }

static sem_t go;

static volatile int ended;

static void *interrupted(void *fd) {
    char c;
    long r = read(*(int *)fd, &c, 1);
    ended = r < 0 && errno == EINTR;
    // nothing but the wait: the thread makes no other call before the data is written
    sem_wait(&go);
    return 0;
}

// a reader a signal woke sleeps on the socket no longer
static void reader_interrupted(void) {
    int s[2];
    if (socketpair(AF_UNIX, SOCK_STREAM, 0, s) || sem_init(&go, 0, 0)) _exit(1);
    struct sigaction sa = {.sa_handler = on_usr};
    sigaction(SIGUSR1, &sa, 0);
    armed(s[0]);
    pthread_t t;
    pthread_create(&t, 0, interrupted, &s[0]);
    pause_ms(50);
    pthread_kill(t, SIGUSR1);
    pause_ms(50);
    if (write(s[1], "a", 1) != 1) _exit(1);
    say("data after that");
    sem_post(&go);
    pthread_join(t, 0);
    printf("the read was ended by the signal %d\n", ended);
    close(s[0]);
    close(s[1]);
}

// room after a send found none while O_ASYNC was off is not told
static void filled_before(int tcp, const char *what) {
    int s[2];
    if (tcp) {
        tcp_pair(s);
        fcntl(s[0], F_SETFL, O_NONBLOCK);
        fcntl(s[1], F_SETFL, O_NONBLOCK);
    } else {
        pair(s);
    }
    while (write(s[0], block, sizeof block) > 0) {
    }
    armed(s[0]);
    drain(s[1]);
    say(what);
    close(s[0]);
    close(s[1]);
}

static void more_sockets(void) {
    int s[2];
    tcp_pair(s);
    armed(s[0]);
    shutdown(s[1], SHUT_WR);
    say("tcp peer stops writing");
    shutdown(s[1], SHUT_WR);
    say("and again");
    close(s[0]);
    close(s[1]);

    pair(s);
    armed(s[0]);
    shutdown(s[1], SHUT_WR);
    say("unix peer stops writing");
    shutdown(s[1], SHUT_WR);
    say("and again");
    close(s[0]);
    close(s[1]);

    pair(s);
    armed(s[0]);
    while (write(s[0], block, sizeof block) > 0) {
    }
    ioctl(s[0], FIOASYNC, &off);
    ioctl(s[0], FIOASYNC, &on);
    drain(s[1]);
    say("filled, off, on, then drained");

    struct f_owner_ex who = {F_OWNER_TID, 0}, got = {9, 9};
    result("no thread as owner", fcntl(s[0], F_SETOWN_EX, &who));
    for (who.type = F_OWNER_PID; who.type <= F_OWNER_PGRP; who.type++) {
        result("no id as owner", fcntl(s[0], F_SETOWN_EX, &who));
        fcntl(s[0], F_GETOWN_EX, &got);
        printf("kind %d id %d\n", got.type, got.pid);
    }
    close(s[0]);
    close(s[1]);
}

static void pipes(void) {
    int p[2];
    if (pipe(p)) _exit(1);
    fcntl(p[0], F_SETFL, O_NONBLOCK);
    fcntl(p[1], F_SETFL, O_NONBLOCK);
    result("pipe ioctl", ioctl(p[0], FIOASYNC, &on));
    fcntl(p[0], F_SETOWN, getpid());
    if (write(p[1], "x", 1) != 1) _exit(1);
    say("pipe data");
    armed(p[1]);
    drain(p[0]);
    say("a little read from a pipe never full");
    while (write(p[1], block, sizeof block) > 0) {
    }
    say("pipe filled, at the reader");
    drain(p[0]);
    say("pipe drained, at the writer");
    close(p[1]);
    say("pipe writer closed");
    close(p[0]);
    if (pipe(p)) _exit(1);
    armed(p[1]);
    close(p[0]);
    say("pipe reader closed");
    close(p[1]);
}

static void others(void) {
    int f = open("/tmp/sigio.file", O_RDWR | O_CREAT, 0600);
    result("file on", ioctl(f, FIOASYNC, &on));
    result("file off", ioctl(f, FIOASYNC, &off));
    result("file fcntl", fcntl(f, F_SETFL, O_ASYNC));
    printf("file flag shown %d\n", !!(fcntl(f, F_GETFL) & O_ASYNC));
    close(f);
    unlink("/tmp/sigio.file");
    int e = eventfd(0, 0);
    result("eventfd on", ioctl(e, FIOASYNC, &on));
    close(e);
    result("closed descriptor", ioctl(e, FIOASYNC, &on));
    result("bad address", ioctl(0, FIOASYNC, (void *)8));
}

int main(void) {
    setvbuf(stdout, 0, _IOLBF, 0);
    struct sigaction sa = {.sa_sigaction = on_io, .sa_flags = SA_SIGINFO | SA_RESTART};
    sigaction(SIGIO, &sa, 0);
    signal(SIGPIPE, SIG_IGN);
    sockets();
    more_sockets();
    filled_before(0, "filled before O_ASYNC, then drained");
    filled_before(1, "tcp the same");
    owner_is_a_child();
    reader_asleep(STREAM, WRITE, 0, "data a sleeping reader takes");
    reader_asleep(STREAM, SHUT, 0, "a shutdown it sleeps through to");
    reader_asleep(STREAM, CLOSE, 0, "a close it sleeps through to");
    reader_asleep(DATAGRAM, WRITE, 0, "a datagram a sleeping reader takes");
    reader_asleep(TCP, WRITE, 0, "tcp data a sleeping reader takes");
    reader_asleep(TCP, CLOSE, 0, "a tcp close it sleeps through to");
    reader_asleep(TCP, RESET, 0, "a tcp reset wakes it");
    reader_asleep(STREAM, WRITE, 1, "data for a reader asleep before O_ASYNC");
    reader_asleep(STREAM, CLOSE, 1, "a close for such a reader");
    reader_asleep(TCP, WRITE, 1, "tcp data for such a reader");
    reader_interrupted();
    pipes();
    others();
    return 0;
}
