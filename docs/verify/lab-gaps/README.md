# Lab gaps: what a program that needs a network or several processes sees in ounce-core

The raw files for this page (programs, saved outputs, data) are in [ounce-artifacts `probes/lab-gaps/`](https://github.com/hffgzktbcc-blip/ounce-artifacts/tree/main/probes/lab-gaps), with checksums.

Recorded 9 December 2026 on one Apple M3 Mac (macOS, Docker Desktop, arm64 Linux containers), with `ounce-core` v1.0.1 built with `--features native-jit` from `main` at 6bc27b9. One machine, one small program, one afternoon.

This page answers one question: a lab already runs its code in Docker or conda, so which of the things it takes for granted does ounce-core not give it? [LIMITS.md](../../LIMITS.md) says so in words. This page shows it with a program you can rerun.

## The test

[`probe.c`](https://github.com/hffgzktbcc-blip/ounce-artifacts/blob/main/probes/lab-gaps/probe.c) is a 28-line C program that tries, one after another: opening network sockets (IPv4, IPv6, local), a connected socket pair, a pipe, a thread, a new process (`fork` and `waitpid`), shared memory, and it asks how many CPUs it can see. It prints one line per try. It was built as a static AArch64 ELF with `zig cc -target aarch64-linux-musl -O2 -static` (ELF SHA-256 `a0775b202cce8b86dbc98b357fdf13589e19e718e32dda8d080808317c1ab61e`) and run in an `alpine` arm64 container ([`docker-arm64.txt`](https://github.com/hffgzktbcc-blip/ounce-artifacts/blob/main/probes/lab-gaps/docker-arm64.txt)) and on ounce-core ([`ounce-core.txt`](https://github.com/hffgzktbcc-blip/ounce-artifacts/blob/main/probes/lab-gaps/ounce-core.txt)).

## What came back

| Does the program get... | Docker (real arm64 Linux) | ounce-core |
|---|---|---|
| a network socket (IPv4, IPv6) | yes | no, "Address family not supported" |
| a local (Unix) socket by itself | yes | no, same refusal (only a connected pair from `socketpair` works) |
| a connected socket pair | yes | yes |
| a pipe | yes | yes |
| a thread | yes | yes |
| a second process (`fork`, `waitpid`) | yes, child exit status 7 read back | no, "Function not implemented" |
| shared memory between threads (`mmap`) | yes | yes |
| more than one CPU | 2 | 1 |

The interpreter, the middle engine (Tier-3) and the fastest engine (Tier-4) printed the same bytes, so none of this depends on which engine you pick. The one other difference is that ounce-core also prints a warning on stderr when `fork` is refused: `guest tried to start a process (clone flags 0x11); fork is not supported, clone returned ENOSYS`.

## What this says in plain words

- **Network: a program that downloads data, talks to a database or runs a web server cannot run here at all.** It stops at the first `socket` call. A lab that fetches its inputs at run time has to ship them inside the root folder first. (For example, Paper Check #2 downloads its data zip, so its data had to be staged by hand.)
- **MPI: real MPI programs cannot run.** The usual launcher (`mpirun`) starts several processes with `fork`, and they talk over sockets or shared memory between processes. Both are missing here. This probe does not run MPI itself; it shows that the two things MPI is built on are refused. Could not check an actual MPI program, since none is installed in the test setup.
- **Threads work.** A program that uses several threads (the OpenMP style) can run, but ounce-core runs them one after another on one host thread, which is why it reports 1 CPU and why it gets no speed-up from several cores.
- Programs that stay in one process, read files and write results are the ones that fit. That matches what the three earlier measurements found: the [startup](../startup-memory/README.md) is faster than Docker, and the [long-run speed](../long-run-speed/README.md) is much slower.

## What this does not say

- It does not say these will stay missing. This page only records the state on 9 December.
- One small program, one Mac. It checks whether each call is refused, not how well each one behaves when it works (for example, how a pipe behaves under heavy load).
- The Docker column is a Linux VM on the same chip. A real cluster node could differ.
- x86 and GPU gaps are not measured here. They follow from the design (ARM64 only, no GPU), not from this probe.

## Rerun

```
cargo build --release --locked --features native-jit
curl -LO https://raw.githubusercontent.com/hffgzktbcc-blip/ounce-artifacts/main/probes/lab-gaps/probe.c
zig cc -target aarch64-linux-musl -O2 -static probe.c -o /tmp/probe.elf
for c in interpreter tier3 tier4; do target/release/ounce-core run-elf /tmp/probe.elf --cpu=$c 2>/dev/null; done
docker run -i --rm --platform linux/arm64 alpine:latest sh -c 'cat >/p; chmod +x /p; /p' < /tmp/probe.elf
```

Compare the output with [`ounce-core.txt`](https://github.com/hffgzktbcc-blip/ounce-artifacts/blob/main/probes/lab-gaps/ounce-core.txt) and [`docker-arm64.txt`](https://github.com/hffgzktbcc-blip/ounce-artifacts/blob/main/probes/lab-gaps/docker-arm64.txt). A different compiler version gives a different ELF hash but should give the same lines.
