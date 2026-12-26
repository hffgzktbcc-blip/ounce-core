/* CLOCK_REALTIME_COARSE and CLOCK_MONOTONIC_COARSE: a coarse clock is the time at the last timer tick, so it is never
 * ahead of the fine clock read after it, its resolution is a tick, and it cannot be slept on or made a timer. */
#include "common.h"

#define SYS_timerfd_create 85
#define SYS_clock_gettime 113
#define SYS_clock_getres 114
#define SYS_clock_nanosleep 115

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

static i64 gettime(u64 clk, struct timespec *t) { return sys6(SYS_clock_gettime, clk, (u64)t, 0, 0, 0, 0); }
static i64 ns(const struct timespec *t) { return t->sec * 1000000000L + t->nsec; }

/* 100 coarse reads, each followed by a read of the fine clock */
static void pair(const char *name, u64 coarse, u64 fine) {
    struct timespec c, f, res = {-1, -1};
    i64 last = 0, lag = 0, backwards = 0, ahead = 0;
    put(name);
    put("\n");
    line("  gettime", gettime(coarse, &c));
    for (int i = 0; i < 100; i++) {
        gettime(coarse, &c);
        gettime(fine, &f);
        backwards |= ns(&c) < last;
        ahead |= ns(&c) > ns(&f);
        lag |= ns(&f) - ns(&c) > 1000000000L;
        last = ns(&c);
    }
    line("  went_backwards", backwards);
    line("  ahead_of_fine", ahead);
    line("  a_second_behind", lag);
    line("  getres", sys6(SYS_clock_getres, coarse, (u64)&res, 0, 0, 0, 0));
    line("  res_is_a_tick", res.sec == 0 && res.nsec >= 1000000 && res.nsec <= 10000000);
    line("  getres_no_buffer", sys6(SYS_clock_getres, coarse, 0, 0, 0, 0, 0));
    line("  gettime_bad_pointer", gettime(coarse, (struct timespec *)8));
    struct timespec none = {0, 0};
    line("  nanosleep", sys6(SYS_clock_nanosleep, coarse, 0, (u64)&none, 0, 0, 0));
    line("  nanosleep_bad_pointer", sys6(SYS_clock_nanosleep, coarse, 0, 8, 0, 0, 0));
    line("  timerfd_create", sys6(SYS_timerfd_create, coarse, 0, 0, 0, 0, 0));
}

void _start(void) {
    pair("realtime_coarse", 5, 0);
    pair("monotonic_coarse", 6, 1);
    quit(0);
}
