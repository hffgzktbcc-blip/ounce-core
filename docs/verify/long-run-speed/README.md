# Long-run speed: ounce-core against the same program running on the chip

Recorded 9 December 2026 on one Apple M3 Mac (macOS, Docker Desktop, arm64 Linux containers). One machine, one program, one afternoon. Other jobs were running, so the load average was about 6 during the final runs (the first runs saw 12 to 17 and were much slower and noisier; they are not used here).

Binary: `ounce-core` v1.0.1 release build with `--features native-jit` from `main` at 6c19d58.

Program: the `lucas-lehmer` [paper check](../paper-checks/lucas-lehmer/check.sh), built as a static AArch64 ELF with the flags in [`papers/common/lib.sh`](../paper-checks/common/lib.sh). ELF SHA-256 `d64f0059d895fda98c09dbe0f36a717d88267916ac003fed57b31f940acd9da3`. It runs 470,102,283 guest instructions (the Tier-4 report counts 441,531,322 of them as native and 28,570,961 as fallback). Its output matched `expected.txt` byte for byte on all three engines and in Docker.

## What was measured

| Run | Time for the whole program |
|---|---|
| ounce-core Tier-4, 5 runs | 2.8 to 3.2 s, median 2.95 s (CPU time) |
| ounce-core Tier-3, 5 runs | 3.5 to 9.5 s, median 4.15 s (CPU time; the two slow runs came first, while the machine was busier) |
| ounce-core interpreter, 5 runs | 8.0 to 11.4 s, median 9.4 s (CPU time) |
| The same ELF run directly on the chip inside `docker run --platform linux/arm64 alpine`, 100 runs in one container | about 40 ms per run |

## What this says in plain words

- On this one 470-million-instruction program, ounce-core is far slower than the chip. Tier-4 took about 2.9 s against about 0.04 s, roughly 70 times slower. Tier-3 was about 100 times slower and the interpreter about 230 times slower.
- The startup result ([startup-memory](../startup-memory/README.md)) still holds, but it does not carry over to big jobs. A lab with a long, compute-heavy job gets an answer much faster from Docker or from the machine itself. What ounce-core adds is a run you can repeat and check against a named reference, not speed.
- The older figure in [LIMITS.md](../../LIMITS.md) (interpreter about 10 million instructions per second, from a heavily loaded machine) is in the same range as the interpreter here (470 M in about 9 s is about 50 million per second on a quieter machine).

## What this does not say

- One program. A loop of integer arithmetic. Other programs (memory-heavy, SIMD, system-call-heavy) will give different ratios. Could not check.
- Tier-4 timing moved between 2.4 s and 7.1 s in earlier runs on a busy machine, so a quiet machine may be faster than the numbers above. Not repeated on a quiet machine.
- The native time is a difference of two container runs (101 runs against 1 run), because one run is too short to time on its own. It is an estimate, not a precise figure.
- Docker Desktop runs Linux containers in a small VM on the same chip. The same program is native AArch64 there, not emulated. It is not a comparison against Linux on bare metal or against x86.
- Not compared on Linux or Windows hosts. conda not installed, not compared.
- The first attempts to mount the ELF into the container failed in this environment (permission error), so the ELF was piped in through stdin instead. The few KB copied are not part of the timing difference above.

## Rerun

```
cargo build --release --locked --features native-jit
bash docs/verify/paper-checks/lucas-lehmer/check.sh /tmp/ll-out target/release/ounce-core   # builds /tmp/ll-out/prog.elf
for c in interpreter tier3 tier4; do /usr/bin/time -l target/release/ounce-core run-elf /tmp/ll-out/prog.elf --cpu=$c >/dev/null; done
# native: pipe the ELF into one container and run it 101 times, then once; subtract and divide by 100
N=101; docker run -i --rm --platform linux/arm64 alpine:latest sh -c "cat > /tmp/p.elf; chmod +x /tmp/p.elf; i=0; while [ \$i -lt $N ]; do /tmp/p.elf >/dev/null; i=\$((i+1)); done" < /tmp/ll-out/prog.elf
```

`check.sh` needs `clang` and `ld.lld` (or the Rust toolchain's `rust-lld`, which `lib.sh` finds for you). The ELF hash above is for the one built on this Mac, so a different compiler version may give a different hash and a slightly different time.
