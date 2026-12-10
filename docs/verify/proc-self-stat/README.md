# /proc/self/stat: ounce-core against the real chip

The raw files for this page (programs, saved outputs, data) are in [ounce-artifacts `probes/proc-self-stat/`](https://github.com/hffgzktbcc-blip/ounce-artifacts/tree/main/probes/proc-self-stat), with checksums.

Recorded 9 December 2026 on one Apple M3 Mac. The "real chip" is an arm64 Linux container (`rust:1-bookworm` in Docker Desktop). One machine, one run per engine.

## What was wrong

A program that asked about `/proc/self/stat` (the file Linux uses to describe the running process) was told "no such file" (error 2) by `stat`, `access` and `open`. The Apple M3 answers all three. The adaptive fuzzer caught it (war-room findings list, `learner_vfs_proc_dev`).

## What changed

`/proc/self/stat` now exists as a read-only proc file. It stats as a regular file with mode 444 and size 0, opens, and reads one line in Linux's layout: 52 fields, process number 1, the program's file name in brackets (cut to 15 characters, as Linux does), state `R`. Writing to it fails with error 22 after a successful open, as on the chip (the guest is root).

The numbers in the line are fixed, not live: times, memory sizes and addresses are all 0, and the process number is always 1. A program that reads the file gets a well-formed line, not a real measurement.

## Results

`probe.c` prints one line per check. `chip-output.txt` is what the real chip printed.

| Check | Chip | Before (main build, 13:52) | After (interpreter, Tier-3, Tier-4) |
|---|---|---|---|
| stat and access succeed | yes (0) | no (error 2) | yes |
| regular file, mode 444, size 0 | yes | no | yes |
| open for writing works, then a write fails with error 22 | yes | no (error 2) | yes |
| open for reading, read gives one line ending in a newline | yes | no | yes |
| name in the line is the program's file name | yes | could not run | yes |
| 52 fields, state letter R, pid is a number | yes | could not run | yes |

All 10 output lines are byte for byte identical to the chip on all three engines after the change. Before it, the program stopped after 5 lines on both engines I could run (interpreter and Tier-3; I did not run Tier-4 on the old build).

Unit test: `cargo test --lib proc_self_stat`.

## Rerun

```
curl -LO https://raw.githubusercontent.com/hffgzktbcc-blip/ounce-artifacts/main/probes/proc-self-stat/probe.c
zig cc -target aarch64-linux-musl -O2 -static probe.c -o probe.elf
docker run -i --rm --platform linux/arm64 rust:1-bookworm sh -c 'cat >/x; chmod +x /x; /x' < probe.elf
ounce-core run-elf probe.elf --cpu=interpreter   # also tier3, and tier4 with --features native-jit
```

## What this does not say

- Only `/proc/self/stat` is covered. `/proc/1/stat`, `/proc/self/status`, `/proc/self/maps` and the rest of `/proc` were not checked and are not added.
- The line is a fixed shape, so a program that parses the times or memory sizes sees zeros, where the chip shows real values.
- One Apple M3, one run per engine. The engines share one decoder, so agreement between them is a regression check, not independent evidence.
