/* sve-signal: what a signal handler finds in its frame's sve_context, and what rt_sigreturn puts back into Z and P.
 * A real kernel and an emulator must print the same lines.
 *
 * Every register is loaded, `udf` raises SIGILL with no syscall in between, the handler reads and edits the frame and
 * overwrites Z, P and V, and after the return only the registers that changed are printed. Linux takes the low 128
 * bits of each Z from fpsimd_context and the rest, with P0..P15, from sve_context.
 *
 * Provenance: original work written for ounce-core (MIT), no third-party source.
 */
#define _GNU_SOURCE
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <ucontext.h>

#define ALL "0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31"
#define PREDICATES "0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15"

static uint8_t zin[32 * 256], zout[32 * 256], pin[16 * 32], pout[16 * 32];

static unsigned vector_length(void) {
    uint64_t n;
    __asm__ volatile(".arch_extension sve\n rdvl %0, #1" : "=r"(n));
    return (unsigned)n;
}

static void hex(const char *name, unsigned n, const void *bytes, unsigned len) {
    printf("%s%u=", name, n);
    for (unsigned i = 0; i < len; i++) printf("%02x", ((const uint8_t *)bytes)[i]);
    printf("\n");
}

static void on_ill(int sig, siginfo_t *info, void *context) {
    (void)sig;
    (void)info;
    ucontext_t *uc = context;
    uint8_t *record = (uint8_t *)uc->uc_mcontext.__reserved, *fpsimd = NULL, *sve = NULL;
    for (;;) {
        uint32_t magic, size;
        memcpy(&magic, record, 4);
        memcpy(&size, record + 4, 4);
        if (magic == 0 || size == 0) break;
        if (magic == 0x46508001u) fpsimd = record;
        if (magic == 0x53564501u) sve = record;
        record += size;
    }
    unsigned vl = vector_length();
    if (fpsimd == NULL || sve == NULL) {
        printf("no sve_context\n");
    } else {
        uint32_t size;
        uint16_t frame_vl;
        memcpy(&size, sve + 4, 4);
        memcpy(&frame_vl, sve + 8, 2);
        printf("sve_context size=%u vl=%u\n", size, frame_vl);
        uint8_t *z = sve + 16, *p = sve + 16 + 32 * vl, *v = fpsimd + 16;
        hex("frame z", 7, z + 7 * vl, vl);
        hex("frame v", 7, v + 7 * 16, 16);
        hex("frame p", 5, p + 5 * (vl / 8), vl / 8);
        memset(z + 3 * vl + 16, 0xee, vl - 16); /* z3 above V */
        memset(v + 3 * 16, 0x11, 16);
        memset(p + 6 * (vl / 8), 0x5a, vl / 8);
    }
    /* what only the frame can restore */
    __asm__ volatile(".arch_extension sve\n"
                     ".irp r," ALL "\n"
                     "mov z\\r\\().b, #0x55\n"
                     ".endr\n"
                     "ptrue p5.b\n"
                     "pfalse p6.b\n"
                     "movi v7.16b, #0x77");
    uc->uc_mcontext.pc += 4;
}

int main(void) {
    unsigned vl = vector_length();
    printf("vl=%u\n", vl);
    for (unsigned i = 0; i < sizeof zin; i++) zin[i] = (uint8_t)(i * 7 + i / 32);
    for (unsigned i = 0; i < sizeof pin; i++) pin[i] = (uint8_t)(i * 37 + 3);
    struct sigaction action;
    memset(&action, 0, sizeof action);
    action.sa_sigaction = on_ill;
    action.sa_flags = SA_SIGINFO;
    sigaction(SIGILL, &action, NULL);
    fflush(stdout);
    __asm__ volatile(".arch_extension sve\n"
                     ".irp r," ALL "\n"
                     "ldr z\\r, [%0, #\\r, mul vl]\n"
                     ".endr\n"
                     ".irp r," PREDICATES "\n"
                     "ldr p\\r, [%1, #\\r, mul vl]\n"
                     ".endr\n"
                     "udf #0\n"
                     ".irp r," ALL "\n"
                     "str z\\r, [%2, #\\r, mul vl]\n"
                     ".endr\n"
                     ".irp r," PREDICATES "\n"
                     "str p\\r, [%3, #\\r, mul vl]\n"
                     ".endr\n"
                     :
                     : "r"(zin), "r"(pin), "r"(zout), "r"(pout)
                     : "memory", "v0", "v1", "v2", "v3", "v4", "v5", "v6", "v7", "v8", "v9", "v10", "v11", "v12", "v13",
                       "v14", "v15", "v16", "v17", "v18", "v19", "v20", "v21", "v22", "v23", "v24", "v25", "v26", "v27",
                       "v28", "v29", "v30", "v31");
    for (unsigned r = 0; r < 32; r++)
        if (memcmp(zin + r * vl, zout + r * vl, vl)) hex("changed z", r, zout + r * vl, vl);
    for (unsigned r = 0; r < 16; r++)
        if (memcmp(pin + r * (vl / 8), pout + r * (vl / 8), vl / 8)) hex("changed p", r, pout + r * (vl / 8), vl / 8);
    return 0;
}
