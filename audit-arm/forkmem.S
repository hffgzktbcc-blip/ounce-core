// parent maps 512 MiB, touches it, then forks 12 children; each child rewrites every page
// (copy-on-write) and then yields forever. Host memory should grow ~12 x 512 MiB.
.text
.global _start
_start:
  mov x0, #0
  mov x1, #0x20000000        // 512 MiB
  mov x2, #3
  mov x3, #0x22
  mov x4, #-1
  mov x5, #0
  mov x8, #222               // mmap
  svc #0
  mov x19, x0
  bl touch
  mov x20, #12
forkloop:
  mov x0, #17                // SIGCHLD
  mov x1, #0
  mov x2, #0
  mov x3, #0
  mov x4, #0
  mov x8, #220               // clone (fork)
  svc #0
  cbz x0, child
  subs x20, x20, #1
  b.ne forkloop
parentspin:
  mov x8, #124               // sched_yield
  svc #0
  b parentspin
child:
  bl touch
childspin:
  mov x8, #124
  svc #0
  b childspin
touch:
  mov x9, #0
  mov x10, #0x20000000
1: strb w9, [x19, x9]
  add x9, x9, #4096
  cmp x9, x10
  b.lo 1b
  ret
