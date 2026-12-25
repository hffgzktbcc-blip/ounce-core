// A hot loop faults on iteration 250; the SIGSEGV handler prints the saved pc, x19, x20, x21 and fault address.
.text
.global _start
_start:
  adrp x1, act
  add x1, x1, :lo12:act
  adrp x2, handler
  add x2, x2, :lo12:handler
  str x2, [x1]            // sa_handler
  mov x3, #4              // SA_SIGINFO
  str x3, [x1, #8]        // sa_flags
  mov x0, #11
  mov x2, #0
  mov x3, #8
  mov x8, #134            // rt_sigaction
  svc #0
  mov x19, #0
  mov x20, #7
  mov x21, #0x10
loop:
  add x20, x20, x19, lsl #3
  eor x20, x20, x20, ror #13
  add x19, x19, #1
  cmp x19, #250
  b.ne 2f
fault:
  ldr x22, [x21]          // faults
2: mul x20, x20, x19
  cmp x19, #300
  b.lo loop
  mov x0, #9
  mov x8, #93
  svc #0
handler:                  // x0=sig x1=siginfo x2=ucontext
  ldr x10, [x1, #16]      // si_addr
  add x11, x2, #176
  ldr x12, [x11, #8+31*8+8] // pc
  ldr x13, [x11, #8+19*8]
  ldr x14, [x11, #8+20*8]
  ldr x15, [x11, #8+21*8]
  adrp x16, fault
  add x16, x16, :lo12:fault
  sub x12, x12, x16       // pc relative to the faulting insn: expect 0
  adrp x1, out
  add x1, x1, :lo12:out
  stp x12, x13, [x1]
  stp x14, x15, [x1, #16]
  str x10, [x1, #32]
  mov x0, #1
  mov x2, #40
  mov x8, #64
  svc #0
  mov x0, #0
  mov x8, #93
  svc #0
.data
.balign 16
act: .space 64
out: .space 64
