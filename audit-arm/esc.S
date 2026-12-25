// For each path: openat(AT_FDCWD, path, flags) ; read up to 40 bytes ; print "<idx> rc=<fd or -errno> <data>\n"
.text
.global _start
_start:
  adrp x19, paths
  add x19, x19, :lo12:paths
  mov x20, #0                  // index
next:
  ldrb w0, [x19]
  cbz w0, done
  // openat
  mov x0, #-100
  mov x1, x19
  ldr w2, [x19, #-0]          // dummy to keep layout; flags come from table below
  adrp x9, flags
  add x9, x9, :lo12:flags
  ldr w2, [x9, x20, lsl #2]
  mov x3, #0644
  mov x8, #56
  svc #0
  mov x21, x0
  // print index and rc
  mov x0, x20
  bl putnum
  mov x0, x21
  bl putnum
  tbnz x21, #63, skipread
  // read
  mov x0, x21
  adrp x1, rbuf
  add x1, x1, :lo12:rbuf
  mov x2, #40
  mov x8, #63
  svc #0
  mov x22, x0
  bl putnum_x22
  cmp x22, #0
  b.le skipread
  mov x0, #1
  adrp x1, rbuf
  add x1, x1, :lo12:rbuf
  mov x2, x22
  mov x8, #64
  svc #0
skipread:
  bl newline
  // advance x19 past NUL
1: ldrb w0, [x19], #1
  cbnz w0, 1b
  add x20, x20, #1
  b next
done:
  mov x0, #0
  mov x8, #93
  svc #0
putnum_x22:
  mov x0, x22
putnum:  // print signed decimal x0 then space
  stp x29, x30, [sp, #-48]!
  adrp x10, nbuf
  add x10, x10, :lo12:nbuf
  add x11, x10, #30
  mov w12, #' '
  strb w12, [x11]
  mov x13, x0
  cmp x13, #0
  cneg x14, x13, lt
  mov x15, #10
2: udiv x16, x14, x15
  msub x17, x16, x15, x14
  add w17, w17, #'0'
  sub x11, x11, #1
  strb w17, [x11]
  mov x14, x16
  cbnz x14, 2b
  tbz x13, #63, 3f
  mov w12, #'-'
  sub x11, x11, #1
  strb w12, [x11]
3: mov x0, #1
  mov x1, x11
  add x2, x10, #31
  sub x2, x2, x11
  mov x8, #64
  svc #0
  ldp x29, x30, [sp], #48
  ret
newline:
  mov x0, #1
  adrp x1, nl
  add x1, x1, :lo12:nl
  mov x2, #1
  mov x8, #64
  svc #0
  ret
.data
nl: .ascii "\n"
.balign 8
nbuf: .space 32
rbuf: .space 64
.balign 4
flags: .word 0,0,0,0,0,0,0,0,0,0,0,0,0,0,0x41,0x241,0,0,0,0,0x10000
paths:
  .asciz "/etc/hostname"
  .asciz "../../../../etc/hostname"
  .asciz "/../../../home/runner/esc25/outside/secret"
  .asciz "/abs"
  .asciz "/rel"
  .asciz "/dir/rel2"
  .asciz "/absdir/secret"
  .asciz "/up/up/up/home/runner/esc25/outside/secret"
  .asciz "/proc/self/root/etc/hostname"
  .asciz "/proc/self/cwd/../outside/secret"
  .asciz "/proc/self/exe"
  .asciz "/proc/self/environ"
  .asciz "/proc/self/cmdline"
  .asciz "/proc/self/maps"
  .asciz "/etc/newfile"
  .asciz "/tmp/x"
  .asciz "/dev/urandom"
  .asciz "/proc/1/environ"
  .asciz "/sys/class/net"
  .asciz "/home/runner/esc25/outside/secret"
  .asciz "/"
  .byte 0
