/* Ask a real AArch64 Linux chip, one 32-bit word at a time, whether it refuses the word.
 *
 * Input (stdin): one hex word per line. Output: "<word> refused|ran".
 * "refused" means the chip raised SIGILL at the word itself. Anything else (it finished, faulted on
 * memory, trapped, branched away, or looped until the timer) means the chip decoded and ran it.
 *
 * Each word runs in its own forked child, between BRKs, with x0-x30 and SP pointing into a scratch
 * buffer, so a load, store or branch cannot harm the parent. Linux only.
 *
 * Build: cc -O2 -static chip_probe.c -o chip_probe
 */
#define _GNU_SOURCE
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/mman.h>
#include <sys/wait.h>
#include <ucontext.h>
#include <unistd.h>

#define BRK 0xd4200000u
#define CODE_BYTES 65536
#define SCRATCH_BYTES (1 << 20)

static uintptr_t word_at;

static void on_signal(int sig, siginfo_t *info, void *ctx) {
    (void)info;
    uintptr_t pc = ((ucontext_t *)ctx)->uc_mcontext.pc;
    _exit(sig == SIGILL && pc == word_at ? 2 : 0);
}

/* Point every register and SP at `data`, then jump to `code` (x17 holds the target). */
__attribute__((noreturn)) static void enter(uintptr_t code, uintptr_t data) {
    register uintptr_t x17 __asm__("x17") = code;
    register uintptr_t x16 __asm__("x16") = data;
    __asm__ volatile(
        "mov sp, x16\n"
        "mov x0, x16\n mov x1, x16\n mov x2, x16\n mov x3, x16\n mov x4, x16\n"
        "mov x5, x16\n mov x6, x16\n mov x7, x16\n mov x8, x16\n mov x9, x16\n"
        "mov x10, x16\n mov x11, x16\n mov x12, x16\n mov x13, x16\n mov x14, x16\n"
        "mov x15, x16\n mov x18, x16\n mov x19, x16\n mov x20, x16\n mov x21, x16\n"
        "mov x22, x16\n mov x23, x16\n mov x24, x16\n mov x25, x16\n mov x26, x16\n"
        "mov x27, x16\n mov x28, x16\n mov x29, x16\n mov x30, x16\n"
        "br x17\n" ::"r"(x16), "r"(x17));
    __builtin_unreachable();
}

int main(void) {
    uint32_t *code = mmap(NULL, CODE_BYTES, PROT_READ | PROT_WRITE | PROT_EXEC,
                          MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    uint8_t *scratch = mmap(NULL, SCRATCH_BYTES, PROT_READ | PROT_WRITE,
                            MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (code == MAP_FAILED || scratch == MAP_FAILED) {
        perror("mmap");
        return 1;
    }
    size_t middle = CODE_BYTES / sizeof *code / 2;
    for (size_t i = 0; i < CODE_BYTES / sizeof *code; i++) code[i] = BRK;
    word_at = (uintptr_t)&code[middle];

    static uint8_t alt[1 << 16];
    stack_t ss = {.ss_sp = alt, .ss_size = sizeof alt};
    sigaltstack(&ss, NULL);
    struct sigaction sa = {.sa_sigaction = on_signal, .sa_flags = SA_SIGINFO | SA_ONSTACK};
    int sigs[] = {SIGILL, SIGSEGV, SIGBUS, SIGTRAP, SIGFPE};
    for (unsigned i = 0; i < sizeof sigs / sizeof *sigs; i++) sigaction(sigs[i], &sa, NULL);

    unsigned word;
    while (scanf("%x", &word) == 1) {
        code[middle] = word;
        __builtin___clear_cache((char *)&code[middle], (char *)&code[middle + 1]);
        fflush(stdout);
        pid_t pid = fork();
        if (pid < 0) {
            perror("fork");
            return 1;
        }
        if (pid == 0) {
            alarm(1);
            enter(word_at, (uintptr_t)scratch + SCRATCH_BYTES / 2);
        }
        int status;
        waitpid(pid, &status, 0);
        int refused = WIFEXITED(status) && WEXITSTATUS(status) == 2;
        printf("%08x %s\n", word, refused ? "refused" : "ran");
    }
    return 0;
}
