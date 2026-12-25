// mmap 2 pages, unmap the 2nd; in a hot loop store q0 at page_end-8 on iteration 250 (faults).
// SIGSEGV handler prints the 8 bytes before the page end (were they written?) and x19.
.text
.global _start
_start:
  adrp x1, act
  add x1, x1, :lo12:act
  adrp x2, handler
  add x2, x2, :lo12:handler
  str x2, [x1]
  mov x3, #4
  str x3, [x1, #8]
  mov x0, #11
  mov x2, #0
  mov x3, #8
  mov x8, #134
  svc #0
  mov x0, #0
  mov x1, #8192
  mov x2, #3
  mov x3, #0x22
  mov x4, #-1
  mov x5, #0
  mov x8, #222
  svc #0
  mov x21, x0
  add x0, x21, #4096
  mov x1, #4096
  mov x8, #215          // munmap
  svc #0
  mov x23, x0
  add x22, x21, #4088   // 8 bytes before the end of the mapped page
  str xzr, [x22]
  movi v0.16b, #0xab
  movi v1.16b, #0xcd
  mov x0, #-1
  mov x1, #-1
  sub x27, x22, #16
  mov x19, #0
loop:
  add x19, x19, #1
  cmp x19, #250
  b.ne 1f
  str q0, [x22]
1: cmp x19, #300
  b.lo loop
  mov x0, #9
  mov x8, #93
  svc #0
handler:
  ldr x26, [x2, #176+8+22*8]
  ldr x24, [x1, #16]
  ldr x25, [x2, #176+8+31*8+8]
  ldr x10, [x22]
  adrp x1, out
  add x1, x1, :lo12:out
  stp x10, x19, [x1]
  str x23, [x1, #16]
  stp x24, x25, [x1, #24]
  str x26, [x1, #40]
  mov x0, #1
  mov x2, #48
  mov x8, #64
  svc #0
  mov x0, #0
  mov x8, #93
  svc #0
.data
.balign 16
act: .space 64
out: .space 64
