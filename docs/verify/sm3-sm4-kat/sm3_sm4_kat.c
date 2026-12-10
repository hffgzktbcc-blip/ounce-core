/* sm3-sm4-kat: every SM3 (hashing) and SM4 (cipher) instruction form, compared with a real Arm chip.
 *
 * The Apple M3 that ounce-core is usually compared with has neither extension, so these instructions had only
 * been checked against the published sample digests and ciphertexts. This program runs each of the 21 forms
 * 256 times, feeding every result back into the operands, and prints every result in hex. The starting values
 * are published ones: the SM3 initial value and constants (GB/T 32905-2016) and the SM4 sample key and system
 * parameter FK (GB/T 32907-2016).
 *
 * The reference is the Arm chip: the same ELF run natively on an AArch64 Linux host that offers SM3 and SM4.
 * On any other host it is qemu-aarch64 (scripts/verify_linux_elf.py, "elf_reference": "aarch64").
 *
 * Provenance: original work written for ounce-core (MIT), no third-party source.
 */

#include <stdio.h>

#if !defined(__aarch64__) || !defined(__linux__)
int main(void) {
    puts("sm3-sm4-kat needs an AArch64 Linux target");
    return 0;
}
#else

#include <arm_neon.h>
#include <sys/auxv.h>

#define ROUNDS 256

typedef uint32x4_t v;

#define OP(name, text)                                                                              \
    static v name(v d, v n, v m, v a) {                                                             \
        __asm__(".arch_extension sm4\n" text : "+w"(d) : "w"(n), "w"(m), "w"(a));                   \
        return d;                                                                                   \
    }

OP(ss1, "sm3ss1 %0.4s, %1.4s, %2.4s, %3.4s")
OP(tt1a_0, "sm3tt1a %0.4s, %1.4s, %2.s[0]")
OP(tt1a_1, "sm3tt1a %0.4s, %1.4s, %2.s[1]")
OP(tt1a_2, "sm3tt1a %0.4s, %1.4s, %2.s[2]")
OP(tt1a_3, "sm3tt1a %0.4s, %1.4s, %2.s[3]")
OP(tt1b_0, "sm3tt1b %0.4s, %1.4s, %2.s[0]")
OP(tt1b_1, "sm3tt1b %0.4s, %1.4s, %2.s[1]")
OP(tt1b_2, "sm3tt1b %0.4s, %1.4s, %2.s[2]")
OP(tt1b_3, "sm3tt1b %0.4s, %1.4s, %2.s[3]")
OP(tt2a_0, "sm3tt2a %0.4s, %1.4s, %2.s[0]")
OP(tt2a_1, "sm3tt2a %0.4s, %1.4s, %2.s[1]")
OP(tt2a_2, "sm3tt2a %0.4s, %1.4s, %2.s[2]")
OP(tt2a_3, "sm3tt2a %0.4s, %1.4s, %2.s[3]")
OP(tt2b_0, "sm3tt2b %0.4s, %1.4s, %2.s[0]")
OP(tt2b_1, "sm3tt2b %0.4s, %1.4s, %2.s[1]")
OP(tt2b_2, "sm3tt2b %0.4s, %1.4s, %2.s[2]")
OP(tt2b_3, "sm3tt2b %0.4s, %1.4s, %2.s[3]")
OP(partw1, "sm3partw1 %0.4s, %1.4s, %2.4s")
OP(partw2, "sm3partw2 %0.4s, %1.4s, %2.4s")
OP(sm4e, "sm4e %0.4s, %1.4s")
OP(sm4ekey, "sm4ekey %0.4s, %1.4s, %2.4s")

static const struct {
    const char *name;
    v (*run)(v, v, v, v);
} forms[] = {
    {"SM3SS1", ss1},
    {"SM3TT1A lane 0", tt1a_0},
    {"SM3TT1A lane 1", tt1a_1},
    {"SM3TT1A lane 2", tt1a_2},
    {"SM3TT1A lane 3", tt1a_3},
    {"SM3TT1B lane 0", tt1b_0},
    {"SM3TT1B lane 1", tt1b_1},
    {"SM3TT1B lane 2", tt1b_2},
    {"SM3TT1B lane 3", tt1b_3},
    {"SM3TT2A lane 0", tt2a_0},
    {"SM3TT2A lane 1", tt2a_1},
    {"SM3TT2A lane 2", tt2a_2},
    {"SM3TT2A lane 3", tt2a_3},
    {"SM3TT2B lane 0", tt2b_0},
    {"SM3TT2B lane 1", tt2b_1},
    {"SM3TT2B lane 2", tt2b_2},
    {"SM3TT2B lane 3", tt2b_3},
    {"SM3PARTW1", partw1},
    {"SM3PARTW2", partw2},
    {"SM4E", sm4e},
    {"SM4EKEY", sm4ekey},
};

int main(void) {
    static const uint32_t start[4][4] = {
        {0x7380166f, 0x4914b2b9, 0x172442d7, 0xda8a0600}, /* SM3 IV, words 0-3 */
        {0xa96f30bc, 0x163138aa, 0xe38dee4d, 0xb0fb0e4e}, /* SM3 IV, words 4-7 */
        {0x01234567, 0x89abcdef, 0xfedcba98, 0x76543210}, /* SM4 sample key */
        {0xa3b1bac6, 0x79cc4519, 0x7a879d8a, 0x56aa3350}, /* SM4 FK0, SM3 T0 and T1, SM4 FK1 */
    };
    unsigned long hwcap = getauxval(AT_HWCAP);
    int sm3 = (hwcap >> 18) & 1, sm4 = (hwcap >> 19) & 1;
    printf("offered to programs: SM3 %s, SM4 %s\n", sm3 ? "yes" : "no", sm4 ? "yes" : "no");
    if (!sm3 || !sm4) {
        puts("could not check: this machine does not offer both");
        return 1;
    }
    for (unsigned f = 0; f < sizeof forms / sizeof forms[0]; f++) {
        v d = vld1q_u32(start[0]), n = vld1q_u32(start[1]), m = vld1q_u32(start[2]), a = vld1q_u32(start[3]);
        for (int i = 0; i < ROUNDS; i++) {
            v out = forms[f].run(d, n, m, a);
            uint32_t w[4];
            vst1q_u32(w, out);
            printf("%s %d: %08x %08x %08x %08x\n", forms[f].name, i, w[0], w[1], w[2], w[3]);
            /* Rotate the operands and add the round number so every form keeps seeing new bits. */
            d = a;
            a = m;
            m = n;
            n = vaddq_u32(out, vdupq_n_u32((uint32_t)i));
        }
    }
    return 0;
}
#endif
