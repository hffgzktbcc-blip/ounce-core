#include <stdio.h>
#include <signal.h>
#include <setjmp.h>
#include <stdint.h>
static sigjmp_buf jb;
static void h(int s){ siglongjmp(jb,1); }
static unsigned char buf[64] __attribute__((aligned(64)));
#define T(name, asmstr) do{ printf("%-9s", name); for(int off=0;off<16;off++){ \
  uint64_t a=(uint64_t)(buf+off); \
  if(sigsetjmp(jb,1)==0){ asm volatile(asmstr :: "r"(a) : "x9","memory"); putchar('.'); } else putchar('X'); } putchar('\n'); }while(0)
int main(){
  signal(SIGBUS,h); signal(SIGSEGV,h);
  printf("offset   0123456789abcdef  (. = runs, X = faults)\n");
  T("ldapr_h","ldaprh w9,[%0]"); T("ldapr_w","ldapr w9,[%0]"); T("ldapr_x","ldapr x9,[%0]");
  T("ldapur_h","ldapurh w9,[%0]"); T("ldapur_w","ldapur w9,[%0]"); T("ldapur_x","ldapur x9,[%0]");
  T("stlur_h","stlurh w9,[%0]"); T("stlur_w","stlur w9,[%0]"); T("stlur_x","stlur x9,[%0]");
  T("ldar_h","ldarh w9,[%0]"); T("ldar_w","ldar w9,[%0]"); T("ldar_x","ldar x9,[%0]");
  T("stlr_h","stlrh w9,[%0]"); T("stlr_w","stlr w9,[%0]"); T("stlr_x","stlr x9,[%0]");
  return 0; }
