#include <stdio.h>
#include <signal.h>
#include <setjmp.h>
#include <stdint.h>
static sigjmp_buf jb;
static void h(int s){ siglongjmp(jb, s == SIGBUS ? 1 : 2); }
static unsigned char buf[64] __attribute__((aligned(64)));
/* One row per instruction, one column per offset into an aligned 16-byte block.
   '.' runs (a store-exclusive reports success), 'f' the store-exclusive reports failure,
   'X' SIGBUS, '?' another signal. */
#define T(name, text) do { printf("%-11s", name); \
  for (int off = 0; off < 16; off++) { \
    uint64_t a = (uint64_t)(buf + off), st = 0; \
    int r = sigsetjmp(jb, 1); \
    if (r == 0) { \
      asm volatile(text : "+r"(st) : "r"(a) : "x9", "x10", "x11", "x12", "x13", "memory"); \
      putchar(st ? 'f' : '.'); \
    } else putchar(r == 1 ? 'X' : '?'); \
    asm volatile("clrex"); \
  } putchar('\n'); } while (0)
/* Load alone. */
#define L(name, insn) T(name, insn " [%1]")
/* Load then store to the same address: the store has an armed monitor. */
#define P(name, ld, st) T(name, ld " [%1]\n\t" st " [%1]\n\tmov %w0, w10")
int main(void) {
  signal(SIGBUS, h); signal(SIGSEGV, h); signal(SIGILL, h);
  printf("offset     0123456789abcdef  (. = runs, f = store failed, X = SIGBUS)\n");
  L("ldxr_h", "ldxrh w9,"); L("ldxr_w", "ldxr w9,"); L("ldxr_x", "ldxr x9,");
  L("ldaxr_h", "ldaxrh w9,"); L("ldaxr_w", "ldaxr w9,"); L("ldaxr_x", "ldaxr x9,");
  L("ldxp_w", "ldxp w9, w11,"); L("ldxp_x", "ldxp x9, x11,");
  L("ldaxp_w", "ldaxp w9, w11,"); L("ldaxp_x", "ldaxp x9, x11,");
  P("stxr_h", "ldxrh w9,", "stxrh w10, w9,"); P("stxr_w", "ldxr w9,", "stxr w10, w9,");
  P("stxr_x", "ldxr x9,", "stxr w10, x9,");
  P("stlxr_h", "ldaxrh w9,", "stlxrh w10, w9,"); P("stlxr_w", "ldaxr w9,", "stlxr w10, w9,");
  P("stlxr_x", "ldaxr x9,", "stlxr w10, x9,");
  P("stxp_w", "ldxp w9, w11,", "stxp w10, w9, w11,"); P("stxp_x", "ldxp x9, x11,", "stxp w10, x9, x11,");
  P("stlxp_w", "ldaxp w9, w11,", "stlxp w10, w9, w11,"); P("stlxp_x", "ldaxp x9, x11,", "stlxp w10, x9, x11,");
  return 0;
}
