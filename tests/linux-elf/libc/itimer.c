// alarm(), setitimer() and getitimer(). Built outside build.sh because it needs a C library:
//   zig cc -target aarch64-linux-musl -O2 -static -s itimer.c -o ../bin/itimer.elf
// ../itimer.expected is its stdout on real arm64 Linux (Docker rust:1-bookworm); `itimer.elf die` exits 142 there.
#define _GNU_SOURCE
#include <errno.h>
#include <signal.h>
#include <stdio.h>
#include <string.h>
#include <sys/syscall.h>
#include <sys/time.h>
#include <time.h>
#include <unistd.h>

static volatile sig_atomic_t hits, code, pid;
static void on_alrm(int s, siginfo_t *i, void *u) { (void)s; (void)u; hits++; code = i->si_code; pid = i->si_pid; }
static long raw_set(long which, const void *n, void *o) { long r = syscall(SYS_setitimer, which, n, o); return r < 0 ? -errno : r; }
static long raw_get(long which, void *o) { long r = syscall(SYS_getitimer, which, o); return r < 0 ? -errno : r; }
static void arm(long us, long every) {
    struct itimerval v = {{0, every}, {0, us}};
    setitimer(ITIMER_REAL, &v, 0);
}
static long nap(long sec, long ms, struct timespec *rem) {
    struct timespec t = {sec, ms * 1000000};
    return nanosleep(&t, rem) ? -errno : 0;
}
int main(int argc, char **argv) {
    struct itimerval v, o;
    if (argc > 1) { /* default action of SIGALRM ends the process */
        puts("waiting to die");
        fflush(stdout);
        arm(20000, 0);
        nap(2, 0, 0);
        puts("still alive");
        return 0;
    }
    memset(&o, 0xff, sizeof o);
    long r = raw_get(0, &o);
    printf("get idle %ld %ld %ld %ld %ld\n", r, (long)o.it_interval.tv_sec, (long)o.it_interval.tv_usec, (long)o.it_value.tv_sec, (long)o.it_value.tv_usec);
    printf("get bad which %ld %ld\n", raw_get(3, &o), raw_get(-1, &o));
    printf("get bad ptr %ld\n", raw_get(0, (void *)1));
    memset(&v, 0, sizeof v);
    printf("set bad which %ld\n", raw_set(3, &v, 0));
    v.it_value.tv_usec = 1000000;
    printf("set bad usec %ld\n", raw_set(0, &v, 0));
    v.it_value.tv_usec = 0; v.it_value.tv_sec = -1;
    printf("set bad sec %ld\n", raw_set(0, &v, 0));
    printf("set bad ptr %ld\n", raw_set(0, (void *)1, 0));
    printf("alarm %u\n", alarm(10));
    printf("alarm again %u\n", alarm(5));
    getitimer(ITIMER_REAL, &o);
    printf("remaining 4..5s %d\n", o.it_value.tv_sec == 4 || (o.it_value.tv_sec == 5 && o.it_value.tv_usec == 0));
    printf("alarm off %u\n", alarm(0));

    struct sigaction sa;
    memset(&sa, 0, sizeof sa);
    sa.sa_sigaction = on_alrm;
    sa.sa_flags = SA_SIGINFO | SA_RESTART;
    sigaction(SIGALRM, &sa, 0);

    struct timespec rem = {0, 0};
    arm(20000, 0);
    r = nap(1, 0, &rem);
    printf("nanosleep cut %ld hits %d code %d pid %d\n", r, (int)hits, (int)code, (int)pid);
    printf("rem 0.5..1s %d\n", rem.tv_sec == 0 && rem.tv_nsec > 500000000);
    getitimer(ITIMER_REAL, &o);
    printf("one shot is off %d\n", o.it_value.tv_sec == 0 && o.it_value.tv_usec == 0);

    hits = 0;
    arm(20000, 0);
    r = pause() ? -errno : 0;
    printf("pause cut %ld hits %d\n", r, (int)hits);

    hits = 0;
    arm(5000, 5000);
    while (hits < 5) { }
    getitimer(ITIMER_REAL, &o);
    printf("busy loop saw 5 ticks, interval %ld %ld\n", (long)o.it_interval.tv_sec, (long)o.it_interval.tv_usec);
    memset(&v, 0, sizeof v);
    setitimer(ITIMER_REAL, &v, &o);
    printf("old interval %ld\n", (long)o.it_interval.tv_usec);
    hits = 0;
    printf("after off %ld hits %d\n", nap(0, 30, 0), (int)hits);

    sigset_t set, pend;
    sigemptyset(&set);
    sigaddset(&set, SIGALRM);
    sigprocmask(SIG_BLOCK, &set, 0);
    arm(5000, 0);
    r = nap(0, 30, 0);
    sigpending(&pend);
    printf("blocked: nap %ld hits %d pending %d\n", r, (int)hits, sigismember(&pend, SIGALRM));
    sigprocmask(SIG_UNBLOCK, &set, 0);
    printf("unblocked: hits %d\n", (int)hits);

    signal(SIGALRM, SIG_IGN);
    hits = 0;
    arm(5000, 0);
    r = nap(0, 30, 0);
    printf("ignored: nap %ld hits %d\n", r, (int)hits);
    return 0;
}
