/* Process and scheduler queries: times, nice values, the scheduler policy and its priority ranges, getsid and
 * getresuid/getresgid. Prints each result (a negative number is -errno); run as uid and gid 1000.
 * `procinfo_kat.expected` is what this same ELF printed on real Linux on arm64. */
#include "common.h"

#define SYS_sched_getparam 121
#define SYS_sched_getscheduler 120
#define SYS_sched_get_priority_max 125
#define SYS_sched_get_priority_min 126
#define SYS_setpriority 140
#define SYS_getpriority 141
#define SYS_getresuid 148
#define SYS_getresgid 150
#define SYS_times 153
#define SYS_getsid 156
#define SYS_getpid 172

#define NOBODY 99999999
#define BAD ((void *)8)

static void sayn(i64 r) {
    if (r < 0) { put("-"); r = -r; }
    putdec((u64)r);
}
static void say(const char *what, i64 r) {
    put(what); put(": "); sayn(r); put("\n");
}
static i64 get(i64 which, i64 who) { return sys3(SYS_getpriority, which, who, 0); }
static i64 set(i64 which, i64 who, i64 nice) { return sys3(SYS_setpriority, which, who, nice); }

void __attribute__((naked)) _start(void) { __asm__ volatile("bl cmain"); }

void cmain(void) {
    i64 pid = sys3(SYS_getpid, 0, 0, 0);

    /* the kernel returns 20 - nice */
    say("getpriority process 0", get(0, 0));
    say("getpriority process self", get(0, pid));
    say("getpriority group 0", get(1, 0));
    say("getpriority user 0", get(2, 0));
    say("getpriority which 3", get(3, 0));
    say("getpriority which -1", get(-1, 0));
    say("getpriority no such pid", get(0, NOBODY));
    say("getpriority pid -1", get(0, -1));
    say("setpriority 0 (unchanged)", set(0, 0, 0));
    say("setpriority 5", set(0, 0, 5));
    say(" now", get(0, 0));
    say("setpriority 3 (raising priority)", set(0, 0, 3));
    say("setpriority 100 (clamped)", set(0, pid, 100));
    say(" now", get(0, 0));
    say(" group", get(1, 0));
    say(" user", get(2, 0));
    say("setpriority -100", set(0, 0, -100));
    say("setpriority which 3", set(3, 0, 0));
    say("setpriority no such pid", set(0, NOBODY, 0));

    say("getscheduler 0", sys3(SYS_sched_getscheduler, 0, 0, 0));
    say("getscheduler self", sys3(SYS_sched_getscheduler, pid, 0, 0));
    say("getscheduler -1", sys3(SYS_sched_getscheduler, -1, 0, 0));
    say("getscheduler no such pid", sys3(SYS_sched_getscheduler, NOBODY, 0, 0));
    int prio = 77;
    say("getparam 0", sys3(SYS_sched_getparam, 0, &prio, 0));
    say(" priority", prio);
    say("getparam null", sys3(SYS_sched_getparam, 0, 0, 0));
    say("getparam bad address", sys3(SYS_sched_getparam, 0, BAD, 0));
    say("getparam -1", sys3(SYS_sched_getparam, -1, &prio, 0));
    say("getparam no such pid", sys3(SYS_sched_getparam, NOBODY, &prio, 0));
    for (i64 policy = -1; policy <= 8; policy++) {
        put("policy "); sayn(policy);
        put(" max "); sayn(sys3(SYS_sched_get_priority_max, policy, 0, 0));
        put(" min "); sayn(sys3(SYS_sched_get_priority_min, policy, 0, 0));
        put("\n");
    }

    say("getsid 0 is own pid", sys3(SYS_getsid, 0, 0, 0) == pid);
    say("getsid self is own pid", sys3(SYS_getsid, pid, 0, 0) == pid);
    say("getsid no such pid", sys3(SYS_getsid, NOBODY, 0, 0));
    say("getsid -1", sys3(SYS_getsid, -1, 0, 0));

    unsigned r = 0, e = 0, s = 0;
    say("getresuid", sys3(SYS_getresuid, &r, &e, &s));
    say(" real", r); say(" effective", e); say(" saved", s);
    r = e = s = 0;
    say("getresgid", sys3(SYS_getresgid, &r, &e, &s));
    say(" real", r); say(" effective", e); say(" saved", s);
    say("getresuid bad address", sys3(SYS_getresuid, &r, BAD, &s));
    say("getresgid bad address", sys3(SYS_getresgid, BAD, &e, &s));

    u64 t[4] = {~0UL, ~0UL, ~0UL, ~0UL};
    i64 a = sys3(SYS_times, t, 0, 0);
    say("times succeeds", a >= 0);
    say("times user and system time are small", t[0] < 100000 && t[1] < 100000);
    say("times has no children", t[2] == 0 && t[3] == 0);
    for (volatile int i = 0; i < 30000000; i++) {}
    u64 u0 = t[0] + t[1];
    i64 b = sys3(SYS_times, t, 0, 0);
    say("times clock moves forward", b > a);
    say("times cpu time grows", t[0] + t[1] > u0);
    say("times null buffer", sys3(SYS_times, 0, 0, 0) >= 0);
    say("times bad address", sys3(SYS_times, BAD, 0, 0));
    quit(0);
}
