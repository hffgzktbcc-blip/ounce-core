// What native execution on Windows on Arm (#1097 M4) would rely on, asked of a real host. The engine runs guest code at
// guest address == host address on the guest's own stack, takes its faults as host faults and preempts it from outside;
// each line below is one of those, on this machine. Build and run (the Windows-on-Arm workflow does both):
//   clang --target=aarch64-pc-windows-msvc -O1 probe.c -o probe.exe && probe.exe
#define _CRT_SECURE_NO_WARNINGS
#include <windows.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

#define REGION ((size_t)1 << 20)   // the stand-in for a guest stack

extern void fault_udf(char *sp, uint64_t *saved_sp);
extern void fault_load(char *sp, uint64_t *saved_sp);
extern void spin(char *sp, uint64_t *saved_sp, volatile LONG *running);
extern char udf_at[], load_at[], fault_done[], spin_done[];

// Each moves sp to the given address, then faults or spins there; the handler or the other thread sends it to the
// matching "done" label with the saved host sp.
__asm__(
    ".text\n"
    ".p2align 2\n.globl fault_udf\nfault_udf:\n"
    "stp x29, x30, [sp, #-16]!\nmov x2, sp\nstr x2, [x1]\nmov sp, x0\n"
    ".globl udf_at\nudf_at:\nudf #0\n"
    "b fault_done\n"
    ".p2align 2\n.globl fault_load\nfault_load:\n"
    "stp x29, x30, [sp, #-16]!\nmov x2, sp\nstr x2, [x1]\nmov sp, x0\n"
    "mov x3, #0\n.globl load_at\nload_at:\nldr x2, [x3]\n"
    ".globl fault_done\nfault_done:\n"
    "ldp x29, x30, [sp], #16\nret\n"
    ".p2align 2\n.globl spin\nspin:\n"
    "stp x29, x30, [sp, #-16]!\nmov x3, sp\nstr x3, [x1]\nmov sp, x0\n"
    "mov w4, #1\nstlr w4, [x2]\n"
    "1: b 1b\n"
    ".globl spin_done\nspin_done:\n"
    "ldp x29, x30, [sp], #16\nret\n");

static uint64_t x18(void) {
    uint64_t v;
    __asm__("mov %0, x18" : "=r"(v));
    return v;
}

static uint64_t saved_sp;
static DWORD seen_code;
static int teb_in_handler;
static char *context_at;

static LONG CALLBACK on_fault(EXCEPTION_POINTERS *info) {
    CONTEXT *c = info->ContextRecord;
    if (c->Pc != (DWORD64)udf_at && c->Pc != (DWORD64)load_at) return EXCEPTION_CONTINUE_SEARCH;
    seen_code = info->ExceptionRecord->ExceptionCode;
    teb_in_handler = x18() == (uint64_t)NtCurrentTeb();
    context_at = (char *)c;
    c->Pc = (DWORD64)fault_done;
    c->Sp = saved_sp;
    return EXCEPTION_CONTINUE_EXECUTION;
}

static void reserve(uint64_t at, uint64_t size) {
    void *p = VirtualAlloc((void *)at, size, MEM_RESERVE, PAGE_NOACCESS);
    if (p) {
        printf("reserve 0x%llx + %llu MiB: ok\n", (unsigned long long)at, (unsigned long long)(size >> 20));
        VirtualFree(p, 0, MEM_RELEASE);
        return;
    }
    DWORD why = GetLastError();
    MEMORY_BASIC_INFORMATION m;
    VirtualQuery((void *)at, &m, sizeof m);
    printf("reserve 0x%llx + %llu MiB: refused, error %lu (there: state 0x%lx, type 0x%lx, %llu KiB)\n",
           (unsigned long long)at, (unsigned long long)(size >> 20), why, m.State, m.Type,
           (unsigned long long)(m.RegionSize >> 10));
}

static void pages(void) {
    char *r = VirtualAlloc(NULL, 1 << 16, MEM_RESERVE, PAGE_NOACCESS);
    if (!r || !VirtualAlloc(r + 4096, 4096, MEM_COMMIT, PAGE_READWRITE)) {
        printf("commit one 4 KiB page in a reservation: failed, error %lu\n", GetLastError());
        return;
    }
    MEMORY_BASIC_INFORMATION page, next;
    VirtualQuery(r + 4096, &page, sizeof page);
    VirtualQuery(r + 8192, &next, sizeof next);
    DWORD old;
    uint32_t ret = 0xd65f03c0;
    memcpy(r + 4096, &ret, 4);
    int sealed = VirtualProtect(r + 4096, 4096, PAGE_EXECUTE_READ, &old);
    FlushInstructionCache(GetCurrentProcess(), r + 4096, 4);
    if (sealed) ((void (*)(void))(r + 4096))();
    printf("commit one 4 KiB page in a reservation: %llu bytes committed, the next page %s; made executable and called: %s\n",
           (unsigned long long)page.RegionSize, next.State == MEM_RESERVE ? "still reserved" : "NOT reserved",
           sealed ? "ok" : "refused");
}

// A fault taken while sp is `room` bytes above the bottom of a committed region that is not the thread's stack.
static int fault_on_own_stack(void (*fault)(char *, uint64_t *), const char *name, size_t room) {
    char *region = VirtualAlloc(NULL, REGION + 4096, MEM_RESERVE, PAGE_NOACCESS);
    char *low = region ? VirtualAlloc(region + 4096, REGION, MEM_COMMIT, PAGE_READWRITE) : NULL;
    if (!low) return 1;
    memset(low, 0xab, REGION);
    char *sp = low + room;
    seen_code = 0;
    fault(sp, &saved_sp);
    char *first = low;
    while (first < sp && (unsigned char)*first == 0xab) first++;
    printf("%s with sp outside the thread's stack, %zu bytes of room: handler got code 0x%lx, x18 %s the TEB there, "
           "%lld bytes written below sp (CONTEXT starts %lld below)\n",
           name, room, seen_code, teb_in_handler ? "is" : "is NOT", (long long)(sp - first),
           (long long)(sp - context_at));
    VirtualFree(region, 0, MEM_RELEASE);
    return 0;
}

// Which exception a lone instruction raises: the word and a `ret` in a page of their own, called with `operand` in x0.
static uint32_t *lone;

static LONG CALLBACK on_lone(EXCEPTION_POINTERS *info) {
    CONTEXT *c = info->ContextRecord;
    if (c->Pc != (DWORD64)lone) return EXCEPTION_CONTINUE_SEARCH;
    seen_code = info->ExceptionRecord->ExceptionCode;
    c->Pc += 4;   // past it, to the ret
    return EXCEPTION_CONTINUE_EXECUTION;
}

static int raise_one(uint32_t word, void *operand) {
    lone = VirtualAlloc(NULL, 4096, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE);
    DWORD old;
    if (!lone) return 1;
    lone[0] = word;
    lone[1] = 0xd65f03c0;
    if (!VirtualProtect(lone, 4096, PAGE_EXECUTE_READ, &old)) return 1;
    FlushInstructionCache(GetCurrentProcess(), lone, 8);
    seen_code = 0;
    ((void (*)(void *))lone)(operand);
    VirtualFree(lone, 0, MEM_RELEASE);
    return 0;
}

// The same in a child process, for words that may end the process before any handler runs.
static void raise_in_child(const char *name, const char *word) {
    char cmd[MAX_PATH + 32], self[MAX_PATH];
    GetModuleFileNameA(NULL, self, sizeof self);
    snprintf(cmd, sizeof cmd, "\"%s\" word %s", self, word);
    STARTUPINFOA start = {sizeof start};
    PROCESS_INFORMATION child;
    if (!CreateProcessA(NULL, cmd, NULL, NULL, TRUE, 0, NULL, NULL, &start, &child)) return;
    WaitForSingleObject(child.hProcess, 30000);
    DWORD code = 0;
    GetExitCodeProcess(child.hProcess, &code);
    printf("%s: the child ended with 0x%lx\n", name, code);
}

static volatile LONG running;

static DWORD WINAPI spin_thread(void *sp) {
    spin(sp, &saved_sp, &running);
    return 7;
}

static void preempt(void) {
    char *region = VirtualAlloc(NULL, REGION, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE);
    char *sp = region + REGION - 64;
    HANDLE t = CreateThread(NULL, 0, spin_thread, sp, 0, NULL);
    while (!running) Sleep(1);
    CONTEXT c;
    c.ContextFlags = CONTEXT_CONTROL | CONTEXT_INTEGER;
    int stopped = SuspendThread(t) != (DWORD)-1 && GetThreadContext(t, &c);
    int saw_sp = stopped && c.Sp == (DWORD64)sp;
    c.Pc = (DWORD64)spin_done;
    c.Sp = saved_sp;
    int moved = stopped && SetThreadContext(t, &c);
    ResumeThread(t);
    DWORD code = 0;
    int ended = WaitForSingleObject(t, 5000) == WAIT_OBJECT_0 && GetExitCodeThread(t, &code);
    printf("preempt a thread spinning with sp outside its stack: context read %s (sp %s), redirected %s, thread %s\n",
           stopped ? "ok" : "failed", saw_sp ? "as set" : "different", moved ? "ok" : "failed",
           ended && code == 7 ? "returned normally" : "did not return");
    if (!ended) TerminateThread(t, 1);
}

int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IONBF, 0);
    AddVectoredExceptionHandler(1, on_fault);
    AddVectoredExceptionHandler(1, on_lone);
    static _Alignas(16) char words16[32];
    // The children of the checks below: an instruction that may end the process, or a fault with almost no room below sp.
    if (argc > 2) {
        if (raise_one((uint32_t)strtoul(argv[2], NULL, 16), words16 + 12)) return 1;
        printf("  handler got 0x%lx\n", seen_code);
        return 0;
    }
    if (argc > 1) return fault_on_own_stack(fault_udf, "udf", (size_t)strtoul(argv[1], NULL, 10));

    SYSTEM_INFO s;
    GetSystemInfo(&s);
    printf("page %lu bytes, allocation granularity %lu, lowest application address %p\n", s.dwPageSize,
           s.dwAllocationGranularity, s.lpMinimumApplicationAddress);
    printf("x18 %s the TEB\n", x18() == (uint64_t)NtCurrentTeb() ? "is" : "is NOT");
    reserve(0x10000, 1 << 16);
    reserve(0x200000, 1 << 16);
    reserve(0x400000, 1 << 16);
    reserve(0x400000, 1u << 30);
    reserve(0x10000000, 1u << 30);
    pages();
    if (fault_on_own_stack(fault_udf, "udf", REGION / 2)) return 1;
    if (fault_on_own_stack(fault_load, "load from address 0", REGION / 2)) return 1;
    preempt();
    raise_in_child("udf #0", "00000000");
    raise_in_child("brk #0", "d4200000");
    raise_in_child("brk #0x4e43 (the engine's launch slot)", "d429c860");
    raise_in_child("brk #0xf000 (__debugbreak)", "d43e0000");
    raise_in_child("brk #0xf003 (__fastfail)", "d43e0060");
    raise_in_child("ldxr x1, [x0] across a 16-byte block", "c85f7c01");
    raise_in_child("mrs x1, ttbr0_el1", "d5382001");

    const char *rooms[] = {"4096", "256", "16"};
    for (int i = 0; i < 3; i++) {
        char cmd[MAX_PATH + 32], self[MAX_PATH];
        GetModuleFileNameA(NULL, self, sizeof self);
        snprintf(cmd, sizeof cmd, "\"%s\" %s", self, rooms[i]);
        STARTUPINFOA start = {sizeof start};
        PROCESS_INFORMATION child;
        if (!CreateProcessA(NULL, cmd, NULL, NULL, TRUE, 0, NULL, NULL, &start, &child)) return 1;
        WaitForSingleObject(child.hProcess, 30000);
        DWORD code = 0;
        GetExitCodeProcess(child.hProcess, &code);
        printf("child with %s bytes of room ended with 0x%lx\n", rooms[i], code);
    }
    return 0;
}
