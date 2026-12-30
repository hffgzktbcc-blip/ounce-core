// Stream sockets between programs: AF_INET on loopback, and AF_UNIX with names. Every line must match real
// Linux; `tests/linux-elf/sockets.expected` is what a Linux 6.18 kernel printed for this source.
//   python3 -m ziglang cc -target aarch64-linux-musl -static -O1 -s sockets.c -o ../bin/sockets.elf
#define _GNU_SOURCE
#include <arpa/inet.h>
#include <errno.h>
#include <fcntl.h>
#include <netinet/in.h>
#include <netinet/tcp.h>
#include <poll.h>
#include <pthread.h>
#include <signal.h>
#include <stddef.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/epoll.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <unistd.h>

static const char *err(void) {
    switch (errno) {
    case EAGAIN: return "EAGAIN";
    case ECONNREFUSED: return "ECONNREFUSED";
    case ECONNRESET: return "ECONNRESET";
    case EADDRINUSE: return "EADDRINUSE";
    case EADDRNOTAVAIL: return "EADDRNOTAVAIL";
    case EINPROGRESS: return "EINPROGRESS";
    case EINVAL: return "EINVAL";
    case EISCONN: return "EISCONN";
    case ENOENT: return "ENOENT";
    case ENOTCONN: return "ENOTCONN";
    case ENOTSOCK: return "ENOTSOCK";
    case EOPNOTSUPP: return "EOPNOTSUPP";
    case EPIPE: return "EPIPE";
    case EAFNOSUPPORT: return "EAFNOSUPPORT";
    case EROFS: return "EROFS";
    default: return "other";
    }
}

// The result of a call: its value, or the error's name.
static void show(const char *what, long r) {
    if (r < 0)
        printf("%s: %s\n", what, err());
    else
        printf("%s: %ld\n", what, r);
}

static struct sockaddr_in loopback(int port) {
    struct sockaddr_in a = {.sin_family = AF_INET, .sin_port = htons(port)};
    a.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    return a;
}

static int port_of(int fd) {
    struct sockaddr_in a;
    socklen_t n = sizeof a;
    if (getsockname(fd, (struct sockaddr *)&a, &n) < 0)
        return -1;
    return ntohs(a.sin_port);
}

static void show_name(const char *what, int fd, int peer) {
    union {
        struct sockaddr sa;
        struct sockaddr_in in;
        struct sockaddr_in6 in6;
        struct sockaddr_un un;
    } a;
    socklen_t n = sizeof a;
    memset(&a, 0, sizeof a);
    int r = peer ? getpeername(fd, &a.sa, &n) : getsockname(fd, &a.sa, &n);
    char text[64] = "";
    if (r < 0) {
        printf("%s: %s\n", what, err());
    } else if (a.sa.sa_family == AF_INET) {
        inet_ntop(AF_INET, &a.in.sin_addr, text, sizeof text);
        printf("%s: inet %s port%s0 len %u\n", what, text, a.in.sin_port ? "!=" : "=", n);
    } else if (a.sa.sa_family == AF_INET6) {
        inet_ntop(AF_INET6, &a.in6.sin6_addr, text, sizeof text);
        printf("%s: inet6 %s port%s0 len %u\n", what, text, a.in6.sin6_port ? "!=" : "=", n);
    } else if (n == sizeof(sa_family_t)) {
        printf("%s: unix unnamed\n", what);
    } else if (a.un.sun_path[0] == 0) {
        printf("%s: unix abstract %s len %u\n", what, a.un.sun_path + 1, n);
    } else {
        printf("%s: unix %s len %u\n", what, a.un.sun_path, n);
    }
}

static int opt(int fd, int level, int name) {
    int v = -1;
    socklen_t n = sizeof v;
    if (getsockopt(fd, level, name, &v, &n) < 0)
        return -errno;
    return v;
}

static int ready(int fd, short events) {
    struct pollfd p = {.fd = fd, .events = events};
    int r = poll(&p, 1, 0);
    return r <= 0 ? r : p.revents;
}

static int listener(int *port) {
    int s = socket(AF_INET, SOCK_STREAM, 0);
    struct sockaddr_in a = loopback(0);
    bind(s, (struct sockaddr *)&a, sizeof a);
    listen(s, 8);
    *port = port_of(s);
    return s;
}

static int dial(int port, int flags) {
    int c = socket(AF_INET, SOCK_STREAM | flags, 0);
    struct sockaddr_in a = loopback(port);
    show("connect", connect(c, (struct sockaddr *)&a, sizeof a));
    return c;
}

static void tcp_basics(void) {
    puts("== tcp");
    char buf[64];
    int s = socket(AF_INET, SOCK_STREAM, 0);
    struct stat st;
    fstat(s, &st);
    printf("is socket: %d\n", S_ISSOCK(st.st_mode) != 0);
    printf("type %d domain %d protocol %d listening %d\n", opt(s, SOL_SOCKET, SO_TYPE), opt(s, SOL_SOCKET, SO_DOMAIN),
           opt(s, SOL_SOCKET, SO_PROTOCOL), opt(s, SOL_SOCKET, SO_ACCEPTCONN));
    printf("fresh poll: %#x\n", ready(s, POLLIN | POLLOUT));
    show_name("fresh name", s, 0);
    show_name("fresh peer", s, 1);
    show("fresh recv", recv(s, buf, sizeof buf, 0));
    show("fresh send", send(s, "x", 1, MSG_NOSIGNAL));
    show("fresh accept", accept(s, 0, 0));
    struct iovec part = {.iov_base = buf, .iov_len = sizeof buf};
    struct msghdr message = {.msg_iov = &part, .msg_iovlen = 1};
    show("fresh recvmsg", recvmsg(s, &message, 0));
    show("fresh sendmsg", sendmsg(s, &message, MSG_NOSIGNAL));
    int one = 1;
    show("reuseaddr", setsockopt(s, SOL_SOCKET, SO_REUSEADDR, &one, sizeof one));
    struct sockaddr_in a = loopback(0);
    show("bind", bind(s, (struct sockaddr *)&a, sizeof a));
    show("bind again", bind(s, (struct sockaddr *)&a, sizeof a));
    show_name("bound", s, 0);
    int port = port_of(s);
    printf("ephemeral: %d\n", port >= 1024);
    show("listen", listen(s, 8));
    printf("listening %d reuse %d\n", opt(s, SOL_SOCKET, SO_ACCEPTCONN), opt(s, SOL_SOCKET, SO_REUSEADDR) != 0);
    printf("idle listener poll: %#x\n", ready(s, POLLIN));
    int c = dial(port, 0);
    printf("pending listener poll: %#x\n", ready(s, POLLIN));
    show("early send", send(c, "early", 5, 0));
    int d = accept4(s, 0, 0, SOCK_CLOEXEC);
    printf("accepted: %d cloexec %d\n", d >= 0, fcntl(d, F_GETFD));
    show_name("client name", c, 0);
    show_name("client peer", c, 1);
    show_name("server name", d, 0);
    show_name("server peer", d, 1);
    struct sockaddr_in peer;
    socklen_t n = sizeof peer;
    getpeername(d, (struct sockaddr *)&peer, &n);
    printf("ports agree: %d %d\n", ntohs(peer.sin_port) == port_of(c), port_of(d) == port);
    long got = recv(d, buf, sizeof buf, 0);
    printf("server got %ld %.*s\n", got, (int)got, buf);
    write(d, "pong", 4);
    got = read(c, buf, sizeof buf);
    printf("client got %ld %.*s\n", got, (int)got, buf);
    show("connect twice", connect(c, (struct sockaddr *)&a, sizeof a));
    printf("nodelay %d\n", opt(c, IPPROTO_TCP, TCP_NODELAY));
    show("set nodelay", setsockopt(c, IPPROTO_TCP, TCP_NODELAY, &one, sizeof one));
    printf("nodelay %d\n", opt(c, IPPROTO_TCP, TCP_NODELAY) != 0);
    int b = socket(AF_INET, SOCK_STREAM, 0);
    struct sockaddr_in taken = loopback(port);
    show("bind taken port", bind(b, (struct sockaddr *)&taken, sizeof taken));
    struct sockaddr_in any = {.sin_family = AF_INET, .sin_port = htons(port)};
    show("bind taken port, any", bind(b, (struct sockaddr *)&any, sizeof any));
    struct sockaddr_in far = {.sin_family = AF_INET};
    inet_pton(AF_INET, "192.0.2.1", &far.sin_addr);
    show("bind foreign address", bind(b, (struct sockaddr *)&far, sizeof far));
    close(b);
    show("shutdown", shutdown(c, SHUT_WR));
    usleep(20000);
    show("server after shutdown", recv(d, buf, sizeof buf, 0));
    show("server still sends", send(d, "more", 4, 0));
    show("client still reads", recv(c, buf, sizeof buf, 0));
    close(d);
    usleep(20000);
    show("client after close", recv(c, buf, sizeof buf, 0));
    close(c);
    close(s);
}

static void tcp_errors(void) {
    puts("== tcp errors");
    char buf[16];
    int port;
    int s = listener(&port);
    close(s);
    int c = dial(port, 0);
    close(c);
    s = listener(&port);
    show("empty accept", (fcntl(s, F_SETFL, O_NONBLOCK), accept(s, 0, 0)));
    c = dial(port, SOCK_NONBLOCK);
    printf("writable: %#x\n", (poll(&(struct pollfd){.fd = c, .events = POLLOUT}, 1, 1000), ready(c, POLLOUT)));
    printf("so_error %d\n", opt(c, SOL_SOCKET, SO_ERROR));
    struct sockaddr_in to = loopback(port);
    show("connect again", connect(c, (struct sockaddr *)&to, sizeof to));
    show("and again", connect(c, (struct sockaddr *)&to, sizeof to));
    int d = accept(s, 0, 0);
    printf("accepted: %d blocking: %d\n", d >= 0, (fcntl(d, F_GETFL) & O_NONBLOCK) == 0);
    show("nothing yet", recv(c, buf, sizeof buf, 0));
    close(d);
    usleep(20000);
    printf("closed peer poll: %#x\n", ready(c, POLLIN | POLLOUT | POLLRDHUP));
    show("first send to closed peer", send(c, "a", 1, MSG_NOSIGNAL));
    usleep(20000);
    show("second send to closed peer", send(c, "b", 1, MSG_NOSIGNAL));
    close(c);
    close(s);
    c = socket(AF_INET, SOCK_STREAM | SOCK_NONBLOCK, 0);
    struct sockaddr_in a = loopback(port);
    show("nonblocking connect, nothing there", connect(c, (struct sockaddr *)&a, sizeof a));
    printf("poll: %#x\n", (poll(&(struct pollfd){.fd = c, .events = POLLOUT}, 1, 1000), ready(c, POLLIN | POLLOUT)));
    printf("so_error is ECONNREFUSED: %d\n", opt(c, SOL_SOCKET, SO_ERROR) == ECONNREFUSED);
    printf("so_error then %d\n", opt(c, SOL_SOCKET, SO_ERROR));
    close(c);
    s = listener(&port);
    c = dial(port, 0);
    close(s);
    usleep(20000);
    show("listener closed before accept", recv(c, buf, sizeof buf, 0));
    close(c);
    s = socket(AF_INET, SOCK_STREAM, 0);
    show("listen unbound", listen(s, 1));
    printf("got a port: %d\n", port_of(s) >= 1024);
    close(s);
}

static socklen_t unix_addr(struct sockaddr_un *a, const char *path) {
    memset(a, 0, sizeof *a);
    a->sun_family = AF_UNIX;
    if (path[0] == '@') {
        memcpy(a->sun_path + 1, path + 1, strlen(path + 1));
        return offsetof(struct sockaddr_un, sun_path) + strlen(path);
    }
    strcpy(a->sun_path, path);
    return offsetof(struct sockaddr_un, sun_path) + strlen(path) + 1;
}

static void unix_named(const char *path) {
    printf("== unix %s\n", path);
    char buf[32];
    struct sockaddr_un a;
    socklen_t n = unix_addr(&a, path);
    int s = socket(AF_UNIX, SOCK_STREAM, 0);
    printf("fresh poll: %#x\n", ready(s, POLLIN | POLLOUT));
    int c = socket(AF_UNIX, SOCK_STREAM, 0);
    show("connect before bind", connect(c, (struct sockaddr *)&a, n));
    show("bind", bind(s, (struct sockaddr *)&a, n));
    struct stat st;
    if (path[0] != '@')
        printf("socket file: %d\n", stat(path, &st) == 0 && S_ISSOCK(st.st_mode));
    int t = socket(AF_UNIX, SOCK_STREAM, 0);
    show("bind in use", bind(t, (struct sockaddr *)&a, n));
    close(t);
    show("connect before listen", connect(c, (struct sockaddr *)&a, n));
    show("listen", listen(s, 4));
    show("connect", connect(c, (struct sockaddr *)&a, n));
    printf("pending listener poll: %#x\n", ready(s, POLLIN));
    int d = accept(s, 0, 0);
    show_name("server name", d, 0);
    show_name("server peer", d, 1);
    show_name("client name", c, 0);
    show_name("client peer", c, 1);
    write(c, "hi", 2);
    long got = read(d, buf, sizeof buf);
    printf("server got %ld %.*s\n", got, (int)got, buf);
    close(d);
    show("client after close", read(c, buf, sizeof buf));
    show("send to closed peer", send(c, "x", 1, MSG_NOSIGNAL));
    close(c);
    close(s);
    c = socket(AF_UNIX, SOCK_STREAM, 0);
    show("connect after close", connect(c, (struct sockaddr *)&a, n));
    if (path[0] != '@') {
        show("unlink", unlink(path));
        show("connect after unlink", connect(c, (struct sockaddr *)&a, n));
    }
    close(c);
}

static void *serve_one(void *arg) {
    int s = *(int *)arg;
    int d = accept(s, 0, 0);
    char buf[32];
    long got = recv(d, buf, sizeof buf, 0);
    send(d, buf, got, 0);
    close(d);
    return 0;
}

static void more_cases(void) {
    puts("== more cases");
    char buf[16];
    int port;
    int s = listener(&port);
    int c = dial(port, 0);
    int d = accept(s, 0, 0);
    struct sockaddr_in other = loopback(9);
    show("sendto with an address", sendto(c, "abc", 3, 0, (struct sockaddr *)&other, sizeof other));
    socklen_t n = sizeof other;
    show("recvfrom", recvfrom(d, buf, sizeof buf, 0, (struct sockaddr *)&other, &n));
    printf("address length %u\n", n);
    show("shutdown read", shutdown(d, SHUT_RD));
    show("peer still sends", send(c, "d", 1, MSG_NOSIGNAL));
    printf("so_error %d\n", opt(c, SOL_SOCKET, SO_ERROR));
    close(d);
    close(c);

    // closing with data unread resets the connection
    c = dial(port, 0);
    d = accept(s, 0, 0);
    send(c, "unread", 6, 0);
    usleep(20000);
    close(d);
    usleep(20000);
    show("send after reset", send(c, "x", 1, MSG_NOSIGNAL));
    show("then", send(c, "x", 1, MSG_NOSIGNAL));
    close(c);

    c = dial(port, 0);
    d = accept(s, 0, 0);
    send(c, "unread", 6, 0);
    usleep(20000);
    close(d);
    usleep(20000);
    show("recv after reset", recv(c, buf, sizeof buf, 0));
    show("then", recv(c, buf, sizeof buf, 0));
    close(c);

    show("listener shutdown", shutdown(s, SHUT_RDWR));
    show("accept after shutdown", accept(s, 0, 0));
    c = dial(port, 0);
    close(c);
    close(s);

    s = socket(AF_UNIX, SOCK_STREAM, 0);
    show("unix fresh recv", recv(s, buf, sizeof buf, 0));
    show("unix fresh send", send(s, "x", 1, MSG_NOSIGNAL));
    show("unix fresh accept", accept(s, 0, 0));
    c = socket(AF_UNIX, SOCK_STREAM, 0);
    show("unix fresh shutdown", shutdown(c, SHUT_RDWR));
    close(c);
    struct sockaddr_un a;
    socklen_t len = unix_addr(&a, "@ounce-sockets-more");
    show("bind", bind(s, (struct sockaddr *)&a, len));
    listen(s, 1);
    c = socket(AF_UNIX, SOCK_STREAM, 0);
    connect(c, (struct sockaddr *)&a, len);
    d = accept(s, 0, 0);
    close(d);
    printf("closed peer poll: %#x\n", ready(c, POLLIN | POLLOUT | POLLRDHUP));
    close(c);
    close(s);
}

// a full backlog: a blocking AF_UNIX connect waits for `accept`
static void full_backlog(void) {
    puts("== full backlog");
    struct sockaddr_un a;
    socklen_t n = unix_addr(&a, "@ounce-sockets-full");
    int s = socket(AF_UNIX, SOCK_STREAM, 0);
    bind(s, (struct sockaddr *)&a, n);
    listen(s, 0);
    int c = socket(AF_UNIX, SOCK_STREAM, 0);
    show("first", connect(c, (struct sockaddr *)&a, n));
    int d = socket(AF_UNIX, SOCK_STREAM | SOCK_NONBLOCK, 0);
    show("nonblocking", connect(d, (struct sockaddr *)&a, n));
    fflush(stdout);
    pid_t child = fork();
    if (child == 0) {
        usleep(100000);
        accept(s, 0, 0);
        accept(s, 0, 0);
        _exit(0);
    }
    int e = socket(AF_UNIX, SOCK_STREAM, 0);
    show("blocking", connect(e, (struct sockaddr *)&a, n));
    waitpid(child, 0, 0);
    close(c);
    close(d);
    close(e);
    close(s);
}

static void noted(int sig) {
    (void)sig;
}

// A signal that arrives while `accept` waits: `EINTR`, or with SA_RESTART the wait goes on.
static void signals(void) {
    puts("== signals");
    for (int restart = 0; restart < 2; restart++) {
        int port;
        int s = listener(&port);
        struct sigaction act = {.sa_handler = noted, .sa_flags = restart ? SA_RESTART : 0};
        sigaction(SIGUSR1, &act, 0);
        fflush(stdout);
        pid_t parent = getpid(), child = fork();
        if (child == 0) {
            usleep(100000);
            kill(parent, SIGUSR1);
            usleep(100000);
            int c = socket(AF_INET, SOCK_STREAM, 0);
            struct sockaddr_in a = loopback(port);
            connect(c, (struct sockaddr *)&a, sizeof a);
            _exit(0);
        }
        int d = accept(s, 0, 0);
        if (d < 0)
            printf("restart %d: %s\n", restart, errno == EINTR ? "EINTR" : err());
        else
            printf("restart %d: accepted\n", restart);
        waitpid(child, 0, 0);
        close(d);
        close(s);
    }
}

static void threads_and_processes(void) {
    puts("== threads and processes");
    char buf[4096];
    int port;
    int s = listener(&port);
    pthread_t t;
    pthread_create(&t, 0, serve_one, &s);
    int c = dial(port, 0);
    send(c, "echo", 4, 0);
    long got = recv(c, buf, sizeof buf, 0);
    printf("echoed %ld %.*s\n", got, (int)got, buf);
    pthread_join(t, 0);
    close(c);

    // a child sends more than any socket buffer holds while the parent waits in epoll
    fflush(stdout);
    pid_t child = fork();
    if (child == 0) {
        close(s);
        int k = socket(AF_INET, SOCK_STREAM, 0);
        struct sockaddr_in a = loopback(port);
        if (connect(k, (struct sockaddr *)&a, sizeof a) < 0)
            _exit(1);
        memset(buf, 'z', sizeof buf);
        for (int i = 0; i < 256; i++)
            if (send(k, buf, sizeof buf, 0) != sizeof buf)
                _exit(2);
        _exit(0);
    }
    int ep = epoll_create1(0);
    struct epoll_event e = {.events = EPOLLIN, .data.fd = s}, out;
    epoll_ctl(ep, EPOLL_CTL_ADD, s, &e);
    printf("epoll listener: %d\n", epoll_wait(ep, &out, 1, 5000));
    int d = accept(s, 0, 0);
    e.data.fd = d;
    epoll_ctl(ep, EPOLL_CTL_ADD, d, &e);
    epoll_ctl(ep, EPOLL_CTL_DEL, s, 0);
    long total = 0;
    while (epoll_wait(ep, &out, 1, 5000) == 1) {
        got = read(d, buf, sizeof buf);
        if (got <= 0)
            break;
        total += got;
    }
    int status = -1;
    waitpid(child, &status, 0);
    printf("received %ld, child %d\n", total, WEXITSTATUS(status));
    close(d);
    close(ep);
    close(s);
}

// `sockets probe PORT PATH`: what a program sees of a port and a socket file that only the host listens on. Nothing.
static int probe(int port, const char *path) {
    int c = socket(AF_INET, SOCK_STREAM, 0);
    struct sockaddr_in a = loopback(port);
    show("host port", connect(c, (struct sockaddr *)&a, sizeof a));
    close(c);
    c = socket(AF_UNIX, SOCK_STREAM, 0);
    struct sockaddr_un u;
    socklen_t n = unix_addr(&u, path);
    show("host socket file", connect(c, (struct sockaddr *)&u, n));
    show("bind on a host path", bind(c, (struct sockaddr *)&u, n));
    n = unix_addr(&u, "/new.sock");
    show("new file outside /tmp", bind(c, (struct sockaddr *)&u, n));
    close(c);
    return 0;
}

int main(int argc, char **argv) {
    signal(SIGPIPE, SIG_IGN);
    setvbuf(stdout, 0, _IOLBF, 0);
    alarm(30);
    if (argc == 4 && !strcmp(argv[1], "probe"))
        return probe(atoi(argv[2]), argv[3]);
    tcp_basics();
    tcp_errors();
    unlink("/tmp/ounce-sockets-test");
    unix_named("/tmp/ounce-sockets-test");
    unix_named("@ounce-sockets-test");
    more_cases();
    full_backlog();
    signals();
    threads_and_processes();
    puts("done");
    return 0;
}
