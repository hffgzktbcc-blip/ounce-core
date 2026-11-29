# Heavyweight workloads, 29 Nov 2026

Four memory-heavy programs run under `ounce-core run-elf` and natively on the same AArch64 Linux machine. Every engine's stdout was byte-identical to the native run. This is a **correctness-at-scale** record: it says the engines compute the same bytes as hardware on large inputs. It makes no speed claim.

[`scripts/verify/heavy.sh`](../../../scripts/verify/heavy.sh) builds each program from a first-party driver in this folder as one static `aarch64-linux-musl` ELF (Zig 0.17.1, `-O2`). Inputs are generated inside the program, so nothing large is committed or downloaded beyond the two pinned sources.

| Workload | What it does | Full size | Small size |
|---|---|---|---|
| `zstd` | Round trip of generated text through [facebook/zstd](https://github.com/facebook/zstd) at `9d728bb08622963fa95fbb0c788ac13162829916` | 256 MiB in, 87,866,297 bytes compressed | 16 MiB |
| `sqlite` | In-memory [SQLite](https://www.sqlite.org/) 3.50.4 (amalgamation sha256 `1d3049dd…b032`): rows inserted, two indexes, aggregate, join and order-by queries | 500,000 rows | 32,000 rows |
| `linalg` | 1024×1024 double matrix multiply and LU factorisation, with bit-exact FNV digests of the results | n = 1024 | n = 256 |
| `sort` | 32 Mi random 64-bit keys (256 MiB) sorted by `qsort` and by a radix sort, which must agree | 33,554,432 keys | 2,097,152 keys |

Each workload ran at full size natively and on **Tier-4**, and at 1/16 size natively and on the **interpreter and Tier-3**. All engine runs used `--deterministic`.

## Result

GitHub `ubuntu-24.04-arm`, [differential run 46289617789](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46289617789) (`target=heavy`, branch `claude/heavy-workloads` at `b9a028bc`), verdict `pass`. The reference is the same ELF run natively on the runner.

| Workload | Size | Engine | Guest instructions | stdout |
|---|---|---|---|---|
| zstd | 256 MiB | Tier-4 | 67,519,910,152 | identical (sha256 `ed4d472a…1ed2`) |
| zstd | 16 MiB | interpreter, Tier-3 | 4,219,601,197 | identical (`a662fd0a…ce13`) |
| sqlite | 500k rows | Tier-4 | 16,827,097,781 | identical (`9fefce27…012a`) |
| sqlite | 32k rows | interpreter, Tier-3 | 1,116,445,437 | identical (`6baad870…cb9`) |
| linalg | 1024 | Tier-4 | 3,647,718,890 | identical (`539f42ff…486`) |
| linalg | 256 | interpreter, Tier-3 | 64,280,507 | identical (`04f9ef12…27e`) |
| sort | 32 Mi keys | Tier-4 | 43,357,972,694 | identical (`9e54818d…7f4`) |
| sort | 2 Mi keys | interpreter, Tier-3 | 2,433,962,125 | identical (`4e391ee0…85c`) |

Every run exited 0. The interpreter and Tier-3 retired the same instruction count on each small workload. The ten engine runs retired 147,021,278,049 guest instructions in total.

To rerun it:

```sh
gh api -X POST repos/hffgzktbcc-blip/ounce-core/actions/workflows/differential.yml/dispatches \
  -f ref=main -f 'inputs[target]=heavy' -f 'inputs[runners]=linux-arm'
```

Locally, on an AArch64 Linux host (elsewhere set `QEMU=qemu-aarch64`, a weaker reference):

```sh
cargo build --release --locked --features native-jit
ZIG=/path/to/zig-0.17.1/zig scripts/verify/heavy.sh            # all four
ZIG=/path/to/zig-0.17.1/zig scripts/verify/heavy.sh linalg     # one workload
```

## What this does not show

- **Not every engine at full size.** The interpreter and Tier-3 ran the 1/16 sizes only; one CI job cannot fit their full-size runs. Only Tier-4 ran the full sizes.
- **Not speed.** The job took about 55 minutes in total. That figure is shared CI time, not a benchmark, and no speed comparison is made.
- **One machine type, one run, one build.** GitHub's `ubuntu-24.04-arm`, Zig 0.17.1 `-O2`, musl. Other compilers, flags or libcs were not tried. A maintainer-side run, not an outside reproduction.
- **Not "any" big program.** It is these four drivers and inputs. Each stays under `run-elf`'s memory limits ([LIMITS.md](../../LIMITS.md)): 1 GiB of `mmap` in total, 512 MiB per `mmap` call and 512 MiB of `brk` growth. Larger programs fail with `ENOMEM` there.
- **Single-threaded.** None of the four uses threads, so this says nothing about guest-thread scheduling at scale.
