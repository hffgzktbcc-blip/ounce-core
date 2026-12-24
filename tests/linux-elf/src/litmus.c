/* Armv8-A atomic and exclusive litmus suite (#1096 M1).
 *
 * Tests 5 standard litmus patterns from the Arm Architecture Reference Manual
 * (DDI 0487, Section B2.3) plus exclusive and FEAT_LSE atomic increment races:
 *   1. MP+dmb.ish and MP+rel-acq (message passing): (flag=1, data=0) forbidden
 *   2. SB+dmb.ish (store buffering): (r0=0, r1=0) forbidden
 *   3. LB+dmb.ish (load buffering): (r0=1, r1=1) forbidden
 *   4. IRIW+dmb.ish (4 threads, multi-copy atomicity): (1, 0, 1, 0) forbidden
 *   5. 2-thread increment races (2000 each = 4000): LDAXR/STLXR, LDADDAL, CASAL
 *
 * Prints deterministic invariant summary lines and exits 0 iff every forbidden
 * outcome count is 0 and every atomic counter equals 4000. */
#include "common.h"

#define SYS_futex 98
#define SYS_clone 220
#define FUTEX_WAIT 0
#define FUTEX_WAIT_PRIVATE 128
#define FUTEX_WAKE_PRIVATE 129
/* VM FS FILES SIGHAND THREAD SYSVSEM SETTLS PARENT_SETTID CHILD_CLEARTID CHILD_SETTID */
#define THREAD_FLAGS (0x100 | 0x200 | 0x400 | 0x800 | 0x10000 | 0x40000 | 0x80000 | 0x100000 | 0x200000 | 0x1000000)

#define AT(x) ".arch_extension lse\n" x

#define MP_ROUNDS 128
#define SB_ROUNDS 128
#define LB_ROUNDS 128
#define IRIW_ROUNDS 64
#define INC_PER_THREAD 2000
#define INC_EXPECTED (INC_PER_THREAD * 2)

typedef unsigned int u32;

struct worker {
    volatile int ptid, ctid;
    int id;
    int mode;
    int rounds;
};

static struct worker workers[4];
static char stacks[4][16384] __attribute__((aligned(16)));

static volatile int go_gen;
static volatile int done_count;
static volatile int n_active;

/* Test locations placed on separate 64-byte cache lines. */
static volatile u32 loc_x __attribute__((aligned(64)));
static volatile u32 loc_y __attribute__((aligned(64)));
static volatile u32 res_a[4] __attribute__((aligned(64)));
static volatile u32 res_b[4] __attribute__((aligned(64)));

static volatile u32 cnt_llsc __attribute__((aligned(64)));
static volatile u32 cnt_ldaddal __attribute__((aligned(64)));
static volatile u32 cnt_casal __attribute__((aligned(64)));

static volatile u32 mp_dmb_forbidden;
static volatile u32 mp_ra_forbidden;
static volatile u32 sb_dmb_forbidden;
static volatile u32 lb_dmb_forbidden;
static volatile u32 iriw_dmb_forbidden;

static i64 futex_wait(volatile int *addr, u64 op, int val) {
    return sys6(SYS_futex, (u64)addr, op, (u64)val, 0, 0, 0);
}

static i64 futex_wake_priv(volatile int *addr, int count) {
    return sys6(SYS_futex, (u64)addr, FUTEX_WAKE_PRIVATE, (u64)count, 0, 0, 0);
}

static void worker_done(void) {
    int prev = __atomic_fetch_add(&done_count, 1, __ATOMIC_ACQ_REL);
    if (prev == n_active - 1) {
        futex_wake_priv(&done_count, 1);
    }
}

static void worker_wait_round(int r) {
    int g;
    while ((g = __atomic_load_n(&go_gen, __ATOMIC_ACQUIRE)) < r) {
        futex_wait(&go_gen, FUTEX_WAIT_PRIVATE, g);
    }
}

enum {
    MODE_MP_DMB = 1,
    MODE_MP_RA = 2,
    MODE_SB_DMB = 3,
    MODE_LB_DMB = 4,
    MODE_IRIW_DMB = 5,
    MODE_INC = 6,
};

static void run_llsc_inc(volatile u32 *addr) {
    for (int i = 0; i < INC_PER_THREAD; i++) {
        u32 tmp, status;
        __asm__ volatile(
            "1:\n"
            "ldaxr %w0, [%2]\n"
            "add %w0, %w0, #1\n"
            "stlxr %w1, %w0, [%2]\n"
            "cbnz %w1, 1b\n"
            : "=&r"(tmp), "=&r"(status)
            : "r"(addr)
            : "memory");
    }
}

static void run_ldaddal_inc(volatile u32 *addr) {
    u32 one = 1;
    for (int i = 0; i < INC_PER_THREAD; i++) {
        __asm__ volatile(AT("ldaddal %w0, wzr, [%1]") : : "r"(one), "r"(addr) : "memory");
    }
}

static void run_casal_inc(volatile u32 *addr) {
    for (int i = 0; i < INC_PER_THREAD; i++) {
        u32 expected, observed, desired;
        do {
            expected = __atomic_load_n(addr, __ATOMIC_RELAXED);
            desired = expected + 1;
            observed = expected;
            __asm__ volatile(
                AT("casal %w0, %w1, [%2]")
                : "+r"(observed)
                : "r"(desired), "r"(addr)
                : "memory");
        } while (observed != expected);
    }
}

static void worker_main(struct worker *me) {
    int id = me->id;
    int mode = me->mode;
    int rounds = me->rounds;
    if (mode == MODE_INC) {
        worker_wait_round(1);
        run_llsc_inc(&cnt_llsc);
        run_ldaddal_inc(&cnt_ldaddal);
        run_casal_inc(&cnt_casal);
        worker_done();
        return;
    }
    for (int r = 1; r <= rounds; r++) {
        worker_wait_round(r);
        if (mode == MODE_MP_DMB) {
            if (id == 0) {
                __asm__ volatile(
                    "mov w9, #1\n"
                    "str w9, [%0]\n"
                    "dmb ish\n"
                    "str w9, [%1]\n"
                    :
                    : "r"(&loc_x), "r"(&loc_y)
                    : "w9", "memory");
            } else {
                u32 f, d;
                __asm__ volatile(
                    "ldr %w0, [%2]\n"
                    "dmb ish\n"
                    "ldr %w1, [%3]\n"
                    : "=&r"(f), "=&r"(d)
                    : "r"(&loc_y), "r"(&loc_x)
                    : "memory");
                res_a[id] = f;
                res_b[id] = d;
            }
        } else if (mode == MODE_MP_RA) {
            if (id == 0) {
                __asm__ volatile(
                    "mov w9, #1\n"
                    "str w9, [%0]\n"
                    "stlr w9, [%1]\n"
                    :
                    : "r"(&loc_x), "r"(&loc_y)
                    : "w9", "memory");
            } else {
                u32 f, d;
                __asm__ volatile(
                    "ldar %w0, [%2]\n"
                    "ldr %w1, [%3]\n"
                    : "=&r"(f), "=&r"(d)
                    : "r"(&loc_y), "r"(&loc_x)
                    : "memory");
                res_a[id] = f;
                res_b[id] = d;
            }
        } else if (mode == MODE_SB_DMB) {
            volatile u32 *my = (id == 0) ? &loc_x : &loc_y;
            volatile u32 *other = (id == 0) ? &loc_y : &loc_x;
            u32 v;
            __asm__ volatile(
                "mov w9, #1\n"
                "str w9, [%1]\n"
                "dmb ish\n"
                "ldr %w0, [%2]\n"
                : "=&r"(v)
                : "r"(my), "r"(other)
                : "w9", "memory");
            res_a[id] = v;
        } else if (mode == MODE_LB_DMB) {
            volatile u32 *first = (id == 0) ? &loc_x : &loc_y;
            volatile u32 *second = (id == 0) ? &loc_y : &loc_x;
            u32 v;
            __asm__ volatile(
                "ldr %w0, [%1]\n"
                "dmb ish\n"
                "mov w9, #1\n"
                "str w9, [%2]\n"
                : "=&r"(v)
                : "r"(first), "r"(second)
                : "w9", "memory");
            res_a[id] = v;
        } else if (mode == MODE_IRIW_DMB) {
            if (id == 0) {
                __asm__ volatile("mov w9, #1\nstr w9, [%0]\n" : : "r"(&loc_x) : "w9", "memory");
            } else if (id == 1) {
                __asm__ volatile("mov w9, #1\nstr w9, [%0]\n" : : "r"(&loc_y) : "w9", "memory");
            } else if (id == 2) {
                u32 a, b;
                __asm__ volatile(
                    "ldr %w0, [%2]\n"
                    "dmb ish\n"
                    "ldr %w1, [%3]\n"
                    : "=&r"(a), "=&r"(b)
                    : "r"(&loc_x), "r"(&loc_y)
                    : "memory");
                res_a[2] = a;
                res_b[2] = b;
            } else {
                u32 a, b;
                __asm__ volatile(
                    "ldr %w0, [%2]\n"
                    "dmb ish\n"
                    "ldr %w1, [%3]\n"
                    : "=&r"(a), "=&r"(b)
                    : "r"(&loc_y), "r"(&loc_x)
                    : "memory");
                res_a[3] = a;
                res_b[3] = b;
            }
        }
        worker_done();
    }
}

static i64 spawn(struct worker *me) {
    register u64 x8 __asm__("x8") = SYS_clone;
    register u64 x0 __asm__("x0") = THREAD_FLAGS;
    register u64 x1 __asm__("x1") = (u64)(stacks[me->id] + sizeof stacks[0]);
    register u64 x2 __asm__("x2") = (u64)&me->ptid;
    register u64 x3 __asm__("x3") = 0x2000 + (u64)me->id;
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

static void start_phase(int n, int mode, int rounds) {
    __atomic_store_n(&go_gen, 0, __ATOMIC_RELEASE);
    __atomic_store_n(&done_count, 0, __ATOMIC_RELEASE);
    __atomic_store_n(&n_active, n, __ATOMIC_RELEASE);
    for (int i = 0; i < n; i++) {
        workers[i].id = i;
        workers[i].mode = mode;
        workers[i].rounds = rounds;
        workers[i].ptid = 0;
        workers[i].ctid = 0;
        if (spawn(&workers[i]) <= 0) {
            put("clone failed\n");
            quit(2);
        }
    }
}

static void wait_phase_round(int n, int r) {
    __atomic_store_n(&loc_x, 0, __ATOMIC_RELAXED);
    __atomic_store_n(&loc_y, 0, __ATOMIC_RELAXED);
    for (int i = 0; i < 4; i++) {
        res_a[i] = 0;
        res_b[i] = 0;
    }
    __atomic_store_n(&done_count, 0, __ATOMIC_RELEASE);
    __atomic_store_n(&go_gen, r, __ATOMIC_RELEASE);
    futex_wake_priv(&go_gen, n);
    int d;
    while ((d = __atomic_load_n(&done_count, __ATOMIC_ACQUIRE)) < n) {
        futex_wait(&done_count, FUTEX_WAIT_PRIVATE, d);
    }
}

static void join_phase(int n) {
    for (int i = 0; i < n; i++) {
        int t;
        while ((t = __atomic_load_n(&workers[i].ctid, __ATOMIC_ACQUIRE)) != 0) {
            futex_wait(&workers[i].ctid, FUTEX_WAIT, t);
        }
    }
}

static void print_kv(const char *k, u64 v) {
    put(k);
    putdec(v);
    put("\n");
}

void __attribute__((naked)) _start(void) { __asm__ volatile("bl cmain"); }

void cmain(void) {
    start_phase(2, MODE_MP_DMB, MP_ROUNDS);
    for (int r = 1; r <= MP_ROUNDS; r++) {
        wait_phase_round(2, r);
        if (res_a[1] == 1 && res_b[1] == 0) {
            mp_dmb_forbidden++;
        }
    }
    join_phase(2);

    start_phase(2, MODE_MP_RA, MP_ROUNDS);
    for (int r = 1; r <= MP_ROUNDS; r++) {
        wait_phase_round(2, r);
        if (res_a[1] == 1 && res_b[1] == 0) {
            mp_ra_forbidden++;
        }
    }
    join_phase(2);

    start_phase(2, MODE_SB_DMB, SB_ROUNDS);
    for (int r = 1; r <= SB_ROUNDS; r++) {
        wait_phase_round(2, r);
        if (res_a[0] == 0 && res_a[1] == 0) {
            sb_dmb_forbidden++;
        }
    }
    join_phase(2);

    start_phase(2, MODE_LB_DMB, LB_ROUNDS);
    for (int r = 1; r <= LB_ROUNDS; r++) {
        wait_phase_round(2, r);
        if (res_a[0] == 1 && res_a[1] == 1) {
            lb_dmb_forbidden++;
        }
    }
    join_phase(2);

    start_phase(4, MODE_IRIW_DMB, IRIW_ROUNDS);
    for (int r = 1; r <= IRIW_ROUNDS; r++) {
        wait_phase_round(4, r);
        if (res_a[2] == 1 && res_b[2] == 0 && res_a[3] == 1 && res_b[3] == 0) {
            iriw_dmb_forbidden++;
        }
    }
    join_phase(4);

    start_phase(2, MODE_INC, 1);
    wait_phase_round(2, 1);
    join_phase(2);

    print_kv("mp_dmb_forbidden=", mp_dmb_forbidden);
    print_kv("mp_rel_acq_forbidden=", mp_ra_forbidden);
    print_kv("sb_dmb_forbidden=", sb_dmb_forbidden);
    print_kv("lb_dmb_forbidden=", lb_dmb_forbidden);
    print_kv("iriw_dmb_forbidden=", iriw_dmb_forbidden);
    print_kv("ldaxr_stlxr=", cnt_llsc);
    print_kv("ldaddal=", cnt_ldaddal);
    print_kv("casal=", cnt_casal);

    int ok = mp_dmb_forbidden == 0 && mp_ra_forbidden == 0 && sb_dmb_forbidden == 0 && lb_dmb_forbidden == 0 &&
             iriw_dmb_forbidden == 0 && cnt_llsc == INC_EXPECTED && cnt_ldaddal == INC_EXPECTED &&
             cnt_casal == INC_EXPECTED;
    quit(ok ? 0 : 1);
}
