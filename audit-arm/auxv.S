// Walk the initial stack to auxv and print AT_HWCAP (16), AT_HWCAP2 (26), AT_HWCAP3 (29) as raw 8-byte values.
.text
.global _start
_start:
  mov x9, sp
  ldr x10, [x9]            // argc
  add x9, x9, #8
  add x9, x9, x10, lsl #3  // skip argv
  add x9, x9, #8           // NULL
1: ldr x11, [x9], #8       // skip envp
  cbnz x11, 1b
  adrp x12, out
  add x12, x12, :lo12:out
2: ldp x13, x14, [x9], #16
  cbz x13, 3f
  cmp x13, #16
  b.ne 4f
  str x14, [x12]
4: cmp x13, #26
  b.ne 5f
  str x14, [x12, #8]
5: cmp x13, #29
  b.ne 2b
  str x14, [x12, #16]
  b 2b
3: mov x0, #1
  mov x1, x12
  mov x2, #24
  mov x8, #64
  svc #0
  mov x0, #0
  mov x8, #93
  svc #0
.data
.balign 8
out: .space 24
