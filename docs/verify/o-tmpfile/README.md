# O_TMPFILE on /tmp: ounce-core against the real chip

The raw files for this page (programs, saved outputs, data) are in [ounce-artifacts `probes/o-tmpfile/`](https://github.com/hffgzktbcc-blip/ounce-artifacts/tree/main/probes/o-tmpfile), with checksums.

Recorded 9 December 2026 on one Apple M3 Mac. The "real chip" is an arm64 Linux container (`rust:1-bookworm` in Docker Desktop). One machine, one run per engine.

## What was wrong

`open("/tmp", O_TMPFILE | O_RDWR)` asks Linux for a hidden temporary file that has no name and goes away when it is closed. ounce-core answered "is a directory" (error 21), so any program that uses it stopped. It also let `O_TMPFILE | O_RDONLY` through as an ordinary directory open. This was an open catch in the war-room findings list (`proc_fs_prctl_splice_probe`).

## What changed

`openat` now understands arm64's `O_TMPFILE` (octal `20040000`). On `/tmp`, `/var/tmp` or a scratch directory it creates a nameless scratch file with zero links. It refuses a read-only `O_TMPFILE` (error 22), a regular file (error 20) and a missing path (error 2), as the chip does.

## Results

`probe.c` prints one line per check. `chip-output.txt` is what the real chip printed.

| Check | Chip | Before | After (interpreter, Tier-3, Tier-4) |
|---|---|---|---|
| open /tmp O_TMPFILE\|O_RDWR gives a descriptor | yes | no (error 21) | yes |
| write 10 bytes, seek back, read them back | `TMPFILE_OK` | could not run | `TMPFILE_OK` |
| fstat: size 10, 0 links, regular file | yes | could not run | yes |
| O_TMPFILE\|O_RDONLY refused | error 22 | opened (wrong) | error 22 |
| O_TMPFILE on a regular file refused | error 20 | error 20 | error 20 |
| O_TMPFILE on a missing path refused | error 2 | error 2 | error 2 |

All 10 output lines are byte for byte identical to the chip on all three engines after the change; before it, 10 lines differed on each engine (the `run-elf` status line goes to stderr and is not compared).

Unit test: `cargo test --lib o_tmpfile`.

## Rerun

```
curl -LO https://raw.githubusercontent.com/hffgzktbcc-blip/ounce-artifacts/main/probes/o-tmpfile/probe.c
zig cc -target aarch64-linux-musl -O2 -static probe.c -o probe.elf
docker run -i --rm --platform linux/arm64 rust:1-bookworm sh -c 'cat >/x; chmod +x /x; /x' < probe.elf
ounce-core run-elf probe.elf --cpu=interpreter   # also tier3, and tier4 with --features native-jit
```

## What this does not say

- Only the cases in the table were compared. `O_TMPFILE` on `/dev`, on a `--root` host directory, and giving the file a name later (`linkat` through `/proc/self/fd`) were not checked and are not supported.
- The scratch-file limit (4096 files; 256 when this was checked) applies to these files too.
- One Apple M3, one run per engine. The engines share one decoder, so agreement between them is a regression check, not independent evidence.
