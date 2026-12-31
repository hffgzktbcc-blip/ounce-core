# The guest process model

How the Linux runner models processes and threads, as the code implements them, from reading
`src/linux/runner.rs`, `src/linux/syscalls.rs`, `src/linux/threads.rs`, `src/linux/signals.rs`,
`src/mmu/mod.rs` and `src/mmu/memory.rs` (process state lives in `syscalls.rs`; there is no separate
`process.rs`). [LIMITS.md](LIMITS.md) is the detailed reference for what it does not do.

## One picture

- A run starts as **one task**: the main process. It is pid 1, ppid 0, with one thread (the leader, tid 1).
  The main process is the guest's init, and it is always task 0 in the table.
- A **task** is one process (a Linux thread group), not one thread. `Task` is `{ mmu, proc, threads }`
  (`src/linux/runner.rs`): the address space belongs to the task, the descriptor and signal state to its
  `Process`, and the per-thread registers and waits to its `Threads`.
- The **task table** is `TaskTable { tasks, current, next_pid }`. Pids are handed out from 2 upward and are
  never reused (the counter only advances); the main process is 1. At most 1,024 live tasks (`MAX_LIVE_TASKS`,
  main process included) can exist at once; a fork past that cap fails with `EAGAIN`, and exited tasks free
  their slot.
- A **thread** (`src/linux/threads.rs`) is its tid, saved registers, `clear_child_tid`, an optional futex
  wait, an I/O-blocked flag, a child-wait flag, a vfork-wait child and `comm`. Memory, descriptors, cwd
  and signal handlers are the process's, shared by all its threads; each thread has its own signal mask. A process's first tid is its pid;
  pids and tids come from one counter and are never reused.
- **Scheduling**: one host thread runs every guest thread, one at a time. Tasks take turns, round-robin
  from the current one, and the CPU moves to another task when the running task has no runnable
  thread (all blocked), exits, or finishes a poll for another process while one is runnable: `wait4`
  or `waitid` with `WNOHANG` that found nothing, `sched_yield`, a completed sleep, an `rt_sigtimedwait`
  or signalfd `read` that returned `EAGAIN`, or a `kill(pid, 0)` that found the process. Within a task a thread runs
  until it blocks, yields, sleeps while another thread can run, gets `EAGAIN` from `rt_sigtimedwait` or a signalfd
  `read`, exits, or has had a turn of 20,000 instructions (`QUANTUM`) when the task has more than one
  thread. A process also gives way after 1,000,000 instructions (`PROCESS_QUANTUM`) while another can run.
  Without a seed, a `FUTEX_WAKE` also switches to a thread it wakes that is shut out of its lock: one that, on each
  of the last 64 wakes (`SHUT_OUT_WAKES`), found the futex word changed when it got the CPU and slept on it again, on
  the same value, within 2,000 instructions (`RETRY_TURN`). The count then starts again. LIMITS.md says what else looks
  like that.
- `exit` ends one thread; `exit_group` ends the whole process. When the leader has exited but other
  threads live, the process keeps running and the leader's status is reported when the last thread exits.
- A timed wait ends when its time is up, also while other threads run. When no task can run and no wait is timed,
  the run stops as a deadlock (`budget_exhausted`, status 73, diagnosis starting `deadlock:`).
- The main process's exit ends the run, as pid 1's exit ends a PID namespace. A child's exit records its
  status for its parent (unless the parent auto-reaps it) and lets another task run.

## fork

`clone` without `CLONE_THREAD` (what `fork`, `vfork` and `posix_spawn` call) creates a second task
(`TaskTable::fork_current`, `src/linux/runner.rs`). The parent gets the child's pid in `x0`, the child 0.

- **Address space**: `cow_copy` is `Memory::clone()` (`src/mmu/mod.rs`, `src/mmu/memory.rs`): page bytes
  are `Arc`-shared until either side writes (a write copies that page first), while the page table, its
  index, the mapping metadata and each page's flags are copied. A store in either process stays private, except
  in `MAP_SHARED` memory (below).
- **Process state**: `Process::forked` (`src/linux/syscalls.rs`) clones the whole `Process` under the new
  pid with `ppid` set to the parent, clears the child's children list, pending signals and interval
  timer, and bumps the reference count of every inherited open file description.
- **Open file descriptions are shared**: `SharedFiles` (`Rc`) holds each description once - offset,
  status flags, pipe/socket buffers, epoll interests, timer state - so offsets move together and pipe data
  written in one process is read in the other. The last close anywhere releases the description.
- **Descriptor tables are per process** (`files: BTreeMap<u32, Fd>`), and each descriptor has its own
  `O_CLOEXEC`, so an exec'd child closing its cloexec descriptors does not touch the parent's.
- **`/proc/self/exe`** (`/proc/<own pid>/exe`) is per process: the path string and the image (an `Rc`
  shared until that process execs).
- The child's single thread starts from the calling thread's registers with `x0 = 0`; the stack, TLS and
  clear-child-tid arguments are applied. `CLONE_PARENT_SETTID`/`CLONE_CHILD_SETTID` write the pid where
  asked (a bad pointer is `EFAULT`, and the pid stays spent).
- The child's exit signal is the clone flags' low byte (`SIGCHLD` for a fork, 0 for none), recorded with
  the child in the parent's list.
- Only `CLONE_VM` changes the child's address space; `CLONE_FS`, `CLONE_FILES` and `CLONE_SIGHAND` are
  accepted but the child gets copies. `clone3` is `ENOSYS`.

## Shared memory

- A `MAP_SHARED` page (anonymous, or of a file opened for writing) is a `SharedFrame` that each address space
  mapping it holds (`src/mmu/memory.rs`). Each space still has its own copy of the bytes. Only one task runs at
  a time, so when the CPU changes tasks the old one publishes the pages it stored to and the new one takes them
  over (`TaskTable::share_with`). A page is compared by its `Arc`, which a store replaces, so unwritten pages
  cost one pointer comparison. Fork, unmap, exit and exec publish too.
- A writable file mapping also keeps the file's bytes at the last merge, held with the frame, and is merged with
  the file at every system call and change of process (`Process::sync_shared`). `SharedFiles` finds the frame by
  inode and offset, so a process that maps the file itself shares it with the others.
- A shared futex on such a page is keyed by the frame and the offset (`src/linux/threads.rs`). A wake that the
  waking process's own threads do not use up is carried out in the other tasks by the runner, in table order.
- The engines' caches are flushed at every change of task, so code another process rewrote is compiled again.

## CLONE_VM and vfork

- `clone_vm` is a second `MmuHandle` for the same `Memory` (`Rc::clone`): a store or mapping change in
  either process is seen by both, as Linux shares one `mm` (`src/mmu/mod.rs`).
- `CLONE_VFORK`: the calling thread blocks (`vfork_child`) until the child execs or exits, as Linux's
  `wait_for_vfork_done`; another thread of the parent may still run. A failed exec does not release it;
  the child's exec (`wake_vfork_parent`) or exit (`wake_vfork_waiters`) does.
- The child's exec **detaches** it: `exec_task` gives the task a new `MmuHandle` over the new image, so
  the parent keeps the shared address space with whatever the child wrote before exec.
- The child's exit **drops only its handle** (the task leaves the table), so the parent's memory outlives
  it.
- `--cpu=native` cannot fork: its address space is one host window that cannot be copied.

## Signals and waits

- **Wait status** is Linux's raw value: `(code & 0xff) << 8` for a normal exit, the signal number for a
  signal death. `wait4` copies it verbatim; `waitid` decodes it (`CLD_EXITED` with `status >> 8`,
  `CLD_KILLED`/`CLD_DUMPED` with the signal). A zombie is only a status in its parent's child list - its
  task is gone - so a fork/wait loop keeps no dead child's memory.
- **`wait4`** (`sys_wait4`, `src/linux/syscalls.rs`): `pid > 0` matches that child and `pid <= 0` any
  child (the pid is not read as a process group, so 0 and -1 act alike); `WNOHANG` returns 0 when nothing
  has exited, no matching child is `ECHILD`, and otherwise the calling thread blocks until a child exits.
  `rusage` is zeroed; `WUNTRACED` and `WCONTINUED` also report a child that was stopped or continued.
- **`waitid`**: `P_ALL`, `P_PID`, `P_PGID` and `P_PIDFD` (for `P_PGID`, id 0 or the caller's pid matches every
  child: the caller's real group id is not compared; a `PIDFD_NONBLOCK` pidfd returns `EAGAIN` with a zeroed
  `siginfo` while its target runs, a bad/non-pidfd descriptor is `EBADF`, and a non-child pidfd is `ECHILD`). One of
  `WEXITED`/`WSTOPPED`/`WCONTINUED` is required, `WNOWAIT` leaves the child waitable, and `WNOHANG`
  returns 0 with a zeroed `siginfo`.
- **The exit signal**: when the child exits, the parent's clone exit signal is queued process-directed
  with `si_pid`, `si_status` and `CLD_EXITED`/`CLD_KILLED`; a standard signal coalesces as on Linux. It is
  delivered at the parent's **next system-call or slice boundary** - after a blocking `wait4` returns and reaps, so
  a handler runs then. Default and `SIG_IGN` drop it, a blocked one stays pending, and a handler is framed
  on any thread that does not block it.
- **Delivery boundary**: raised signals are delivered after a system call returns (or after
  `rt_sigreturn`), on a thread switch, or before the next engine slice. A handled signal ends a waiting `read`, `write`, `flock`,
  `ppoll`, `pselect6` or `epoll_pwait` with `EINTR` (`read`, `write` and `flock` run again under `SA_RESTART`); a
  blocked `futex` wait is not interrupted. A call blocked in `rt_sigtimedwait` or in a `read` of a signalfd is also
  woken by a signal it waits for, and takes it without running a handler.
- The limits: each thread has its own signal mask (inherited on `clone`), `sigaltstack` (starts `SS_DISABLE`), and
  `tgkill`/`tkill` queue; robust futex lists are walked when a thread exits and when its process exits, is killed or
  execs; PI futexes work between the threads of one process; for `SIGCHLD`, `SIG_IGN` auto-reaps an exiting child
  silently, while `SA_NOCLDWAIT` auto-reaps it and still queues `SIGCHLD`; `rusage` is zeroed.

## Orphans

When a process other than the main one exits, `remove_task` reparents its children to the nearest ancestor
that is a child subreaper (`find_reaper`), else to init:

- Every child record still in its list - running children and zombies alike - moves to the reaper's list with
  `exit_signal` reset to `SIGCHLD`, whatever the clone asked for, as Linux's `reparent_leader` does
  (so an orphan cannot kill the reaper with a clone signal).
- Every task whose `ppid` was the dead process now reports the reaper's pid (1 for init), so `getppid` follows.
- An adopted zombie follows the reaper's `SIGCHLD` disposition, as Linux's `reparent_leader` calls
  `do_notify_parent` for it: with the default or a handler it queues `SIGCHLD` on the reaper (and wakes
  its child waiters, so it can `wait4` it), `SA_NOCLDWAIT` still queues it but the zombie is reaped, and
  `SIG_IGN` reaps it with no signal.
- `prctl(PR_SET_CHILD_SUBREAPER, flag)` sets `Process::child_subreaper`; `PR_GET_CHILD_SUBREAPER` writes it
  to an `int`. `find_reaper` walks up from the dead process's parent, as Linux's `find_new_reaper`, and takes
  the first live subreaper, else init. The flag is per process: a forked child starts with it off, `execve`
  keeps it. Pid namespaces are not modelled.
- `prctl(PR_SET_PDEATHSIG)` is kept per thread. Each task records which thread of its parent made it (`Task::born_of`);
  `TaskTable::signal_orphans` sends the signal when that thread ends.

## exec

`execve`/`execveat` in the current task (`exec_task`, `src/linux/runner.rs`):

- **Survives**: pid, ppid, children, working directory, `--root`, signal mask, descriptors without
  `O_CLOEXEC` (over the same shared descriptions), and the process's place in the task table.
- **Replaced**: a new address space (so a `CLONE_VM` child detaches), brk and mappings, the registers,
  and `/proc/self/exe`'s path and image. `O_CLOEXEC` descriptors close, caught handlers return to default
  (ignored ones stay ignored), pending signals are dropped and the alternate stack is disabled.
- A failed load returns its errno and changes nothing: every thread of the old image keeps running.
- **Multi-threaded exec**: the calling thread survives as the leader (`gettid` is the pid again), every
  other thread is terminated however it was blocked, and their tids are not reused.
- A vfork child's successful exec wakes the sleeping parent.

## kill, tgkill and process groups

- `kill(pid, sig)` with a positive pid of another live task queues the signal there: the runner resolves
  the pid, since the syscall layer sees only its own task (`TaskTable::resolve_kill`). A zombie child's
  pid answers 0 and drops the signal; a pid that neither lives nor lingers is `ESRCH`; sig 0 is an
  existence check.
- A default-terminate action (`SIGKILL` included, which no handler can take) acts at once: the target
  dies, its parent reaps the signal's raw status and gets the `CLD_KILLED` exit signal; if the target is
  the main process, the run ends with `128 + signal`. A handler or a blocked signal waits for the
  target's next syscall boundary. So does a signal that a thread of the target takes with
  `rt_sigtimedwait` or reads from a signalfd: one it blocks, or one whose default action would dump core or stop.
- `rt_sigqueueinfo` takes the same route and delivers the sender's `siginfo`.
- `kill(0, sig)` signals only the caller's own process. Process groups are not modelled for signal
  delivery: every negative pid (including -1) is `ESRCH`. `getpgid` and `getsid` answer the caller's
  group and session for 0 or its own pid (its pid at first, its parent's after a fork, moved by
  `setpgid`/`setsid`) and `ESRCH` for another pid.
- `setsid` and `setpgid` act on the caller only. `setsid` makes it a session and group leader (`EPERM`
  if it already leads a group); `setpgid` joins its own group or starts one named by its pid (`EPERM`
  for a session leader, `EINVAL` for a negative pgid, `ESRCH` for a pid that is neither itself nor its
  child). Aimed at a child, or at another group, `setpgid` stops the run as unimplemented: the syscall
  layer cannot see the task table. A forked child starts in its parent's group and session.
- `tgkill`/`tkill` target the named live thread of the caller's process (with its own signal mask,
  `sigaltstack`, and queue); `kill`/`rt_sigqueueinfo` with a live thread id remain process-directed.

## Job control

- A default stop action (`SIGSTOP`, `SIGTSTP`, `SIGTTIN`, `SIGTTOU`), for a signal from itself or another process,
  sets `Process::stopped`. The scheduler passes over a stopped task, so no thread of it runs and none of its timed
  waits expires; other signals stay pending, and `SIGKILL` still ends it.
- Sending `SIGCONT`, blocked, ignored or caught, clears it at once and drops pending stop signals; sending a stop
  signal drops a pending `SIGCONT` (`Process::prepare_signal`).
- Each change leaves a `JobEvent`, which the runner hands to the parent before the next slice
  (`TaskTable::report_job_events`): the child record holds it for `WUNTRACED`/`WCONTINUED`, a blocked wait wakes,
  and `SIGCHLD` is queued unless the parent ignores it or set `SA_NOCLDSTOP`.

## Not modelled

The short list: process groups and sessions beyond the caller's own process (`kill` by group,
`setpgid` of a child), stops sent by a terminal, ptrace,
pid namespaces, descriptor-table sharing (`CLONE_FILES` is accepted but
ignored), `CLONE_FS`/`CLONE_SIGHAND` sharing, fork under `--cpu=native`,
and pid reuse. The detail - errnos, edge cases and what each limit means - is in [LIMITS.md](LIMITS.md),
under "Forked processes are copies, scheduled one at a time", "execve/execveat replace the process
image" and "Threads are scheduled, not parallel".
