/* MIT: a signal raised with tkill/tgkill, and the SIGTRAP of a BRK, reach a guest handler with the Linux arm64
 * siginfo and sigcontext. One thread only. It also runs unchanged on Linux AArch64 hardware, which is the
 * reference for the delivery order and the saved registers. Each failed check exits with its own status.
 * Sources: kernel/signal.c (do_tkill: SI_TKILL, si_pid, si_uid), arch/arm64/kernel/signal.c (one frame per
 * pending signal, lowest number first, so the highest runs first) and debug-monitors.c (TRAP_BRKPT, pc unmoved). */
#include "common.h"
#define SI_TKILL (-6)
#define TRAP_BRKPT 1
#define SA_SIGINFO 4UL
#define SA_ONSTACK 0x08000000UL
#define BIT(s) (1UL << ((s) - 1))
#define CHECK(ok, status) do { if (!(ok)) quit(status); } while (0)

static volatile u64 count, order, last_code, last_addr, last_pc, last_x0, last_pid, last_uid, last_fault, last_record;
static volatile u64 mask_in_handler, handler_sp, reraise, depth, max_depth;
static u64 pid, tid;
static unsigned char alt[16384] __attribute__((aligned(16)));

static u64 current_mask(void) {
    u64 mask = 0;
    sys6(135, 0, 0, (u64)&mask, 8, 0, 0);
    return mask;
}

static void handler(u64 sig, u64 *info, unsigned char *uc) {
    unsigned char local;
    u64 *context = (u64 *)(uc + 176);
    u64 pc = context[33];
    if (++depth > max_depth) max_depth = depth;
    count++;
    order = order * 100 + sig;
    last_code = (u64)(long)((int *)info)[2];
    last_addr = info[2];
    last_pid = ((unsigned int *)info)[4];
    last_uid = ((unsigned int *)info)[5];
    last_fault = context[0];
    last_x0 = context[1];
    last_pc = pc;
    last_record = *(unsigned int *)(uc + 176 + 288 + 528);
    mask_in_handler = current_mask();
    handler_sp = (u64)&local;
    if (sig == 5) context[33] = pc + 4; /* skip the BRK */
    if (reraise) {
        reraise = 0;
        sys3(131, pid, tid, sig); /* blocked while this handler runs: delivered after it returns */
    }
    depth--;
}

static void install(u64 sig, u64 flags) {
    u64 action[4] = {(u64)handler, SA_SIGINFO | flags, 0, 0};
    CHECK(sys6(134, sig, (u64)action, 0, 8, 0, 0) == 0, 1);
}

void _start(void) {
    pid = sys3(172, 0, 0, 0);
    tid = sys3(178, 0, 0, 0);
    u64 uid = sys3(174, 0, 0, 0);
    u64 stack[3] = {(u64)alt, 0, sizeof alt};
    CHECK(sys3(132, stack, 0, 0) == 0, 2);
    install(5, 0);
    install(10, SA_ONSTACK);
    install(12, 0);

    /* tgkill: delivered before the call returns, with the result already in the saved x0 */
    register u64 x8 __asm__("x8") = 131;
    register u64 x0 __asm__("x0") = pid;
    register u64 x1 __asm__("x1") = tid;
    register u64 x2 __asm__("x2") = 10;
    u64 after_svc;
    __asm__ volatile("svc #0\n1: adr %1, 1b" : "+r"(x0), "=r"(after_svc) : "r"(x8), "r"(x1), "r"(x2) : "memory");
    CHECK(x0 == 0, 10);
    CHECK(count == 1 && order == 10, 11);
    CHECK(last_code == (u64)(long)SI_TKILL && last_pid == pid && last_uid == uid, 12);
    CHECK(last_x0 == 0 && last_pc == after_svc && last_fault == 0 && last_record == 0, 13);
    CHECK((mask_in_handler & BIT(10)) && !(current_mask() & BIT(10)), 14);
    CHECK(handler_sp >= (u64)alt && handler_sp < (u64)alt + sizeof alt, 15);

    /* tkill */
    CHECK(sys3(130, tid, 12, 0) == 0, 20);
    CHECK(count == 2 && order == 1012, 21);
    CHECK(handler_sp < (u64)alt || handler_sp >= (u64)alt + sizeof alt, 22);

    /* blocked signals stay pending; unblocking both stacks two frames and the higher number runs first */
    u64 both = BIT(10) | BIT(12);
    order = 0;
    CHECK(sys6(135, 0, (u64)&both, 0, 8, 0, 0) == 0, 30);
    CHECK(sys3(131, pid, tid, 12) == 0 && sys3(131, pid, tid, 10) == 0 && count == 2, 31);
    CHECK(sys6(135, 1, (u64)&both, 0, 8, 0, 0) == 0, 32);
    CHECK(count == 4 && order == 1210, 33);
    CHECK(last_x0 == 0 && current_mask() == 0, 34);

    /* a handler that raises its own signal runs again after it returns, not nested */
    order = 0;
    max_depth = 0;
    reraise = 1;
    CHECK(sys3(131, pid, tid, 12) == 0, 40);
    CHECK(count == 6 && order == 1212 && max_depth == 1, 41);

    /* BRK raises SIGTRAP at the instruction itself */
    u64 insn;
    __asm__ volatile("adr %0, 1f\n1: brk #0" : "=r"(insn) :: "memory");
    CHECK(count == 7 && last_code == TRAP_BRKPT && last_addr == insn && last_pc == insn, 50);
    CHECK(last_fault == 0 && last_record == 0, 51);
    __asm__ volatile("adr %0, 1f\n1: brk #0x3e8" : "=r"(insn) :: "memory");
    CHECK(count == 8 && last_code == TRAP_BRKPT && last_addr == insn && last_pc == insn, 52);

    put("raised signals and SIGTRAP delivery: ok\n");
    quit(0);
}
