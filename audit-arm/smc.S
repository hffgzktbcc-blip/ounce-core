// Self-modifying code: run f 300 times (hot), patch f's first instruction (mov w0,#1 -> mov w0,#2),
// do the cache maintenance Linux user code must do, call f again. Prints the two results.
// Also patch WITHOUT maintenance into g and report what runs (allowed either way on hardware).
.text
.global _start
_start:
  // make the code page writable: mprotect(page_of_f, 4096, RWX)
  adrp x0, f
  mov x1, #4096
  mov x2, #7
  mov x8, #226
  svc #0
  mov x20, #300
1: bl f
  mov w21, w0
  subs x20, x20, #1
  b.ne 1b
  // patch f: mov w0, #2  = 0x52800040
  adrp x9, f
  add x9, x9, :lo12:f
  movz w10, #0x0040
  movk w10, #0x5280, lsl #16
  str w10, [x9]
  dc cvau, x9
  dsb ish
  ic ivau, x9
  dsb ish
  isb
  bl f
  mov w22, w0
  // second patch in the same hot block, mid-function: patch g's 2nd insn (add w0,w0,#1 -> add w0,w0,#5)
  mov x20, #300
2: bl g
  subs x20, x20, #1
  b.ne 2b
  bl g
  mov w23, w0
  adrp x9, g
  add x9, x9, :lo12:g
  add x9, x9, #4
  movz w10, #0x1400          // add w0, w0, #5 = 0x11001400
  movk w10, #0x1100, lsl #16
  str w10, [x9]
  dc cvau, x9
  dsb ish
  ic ivau, x9
  dsb ish
  isb
  bl g
  mov w24, w0
  // print: '0'+w21 '0'+w22 '0'+w23 '0'+w24
  adrp x1, out
  add x1, x1, :lo12:out
  add w21, w21, #'0'
  strb w21, [x1]
  add w22, w22, #'0'
  strb w22, [x1, #1]
  add w23, w23, #'0'
  strb w23, [x1, #2]
  add w24, w24, #'0'
  strb w24, [x1, #3]
  mov w2, #'\n'
  strb w2, [x1, #4]
  mov x0, #1
  mov x2, #5
  mov x8, #64
  svc #0
  mov x0, #0
  mov x8, #93
  svc #0
.balign 4096
f:
  mov w0, #1
  ret
g:
  mov w0, #1
  add w0, w0, #1
  ret
.data
out: .space 8
