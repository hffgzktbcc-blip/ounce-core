# TinyCC compiles itself under `run-elf`

A real C compiler, [TinyCC](https://github.com/TinyCC/tinycc) (mob branch, commit `79ba990875c3c316f8cd06672896063e38f40887`, 28 Nov 2026), runs under `ounce-core run-elf` and compiles its own source. The AArch64 object it writes is byte-for-byte identical to the same compiler run natively on GitHub's `ubuntu-24.04-arm` runner, on all three engines.

## Result (29 Nov 2026)

The first committed linux-arm run is in the table below. The official same-day evidence — five GitHub `linux-arm` repeats at `dd70e776` plus five maintainer-reported Apple M3 repeats at `63a126e`, all with this object hash — is recorded in [`../tcc-selfhost-2026-11-29.md`](../tcc-selfhost-2026-11-29.md). That page also records an open, unexplained 100-instruction difference (Mac 144,808,279 vs linux-arm 144,808,379) with the same output hash.

| Run | Exit | Object bytes | SHA-256 of the object | Guest instructions | Time |
|---|---|---|---|---|---|
| Native AArch64 Linux (reference) | 0 | 902,626 | `f45e541e1b083699eb865b3b4fcf4d6c39e279febac3f25f1b4f07b9ef8b4447` | — | under 1 s |
| `run-elf`, interpreter | 0 | 902,626 | identical | 144,808,379 | 11 s |
| `run-elf`, Tier-3 | 0 | 902,626 | identical | 144,808,379 | 9 s |
| `run-elf`, Tier-4 | 0 | 902,626 | identical | 144,808,379 | 14 s |

- **Run:** [differential run 46284854475](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46284854475) (`differential.yml`, `target=tcc`, `runners=linux-arm`). It ran at commit `157d547`, this PR's branch, which contains the `writev` fix from #673.
- **Runner:** `ubuntu-24.04-arm`, image `20261111.635`.
- **Toolchain:** rustc 1.100.1 (`20ddd0171`), Zig 0.17.1.
- **The compiler under test:** `tcc.elf` (sha256 `c75aa3bd45138545a6cdd357840fe7ad5accf59a82706e11fa042892cee9fd0e` on the runner), a static, non-PIE `aarch64-linux-musl` executable built by Zig. The native run and the three engine runs used this one file.
- **Local check:** on an x86-64 machine the same script, with `QEMU=qemu-aarch64` as the reference, gave the same object hash on all three engines.

This is a maintainer-side run on one runner type, not an outside reproduction. It shows identical output for this compiler, this input and these flags. It is not a general claim that `run-elf` runs any compiler or any C program.

## What runs

`scripts/verify/tcc.sh` does the whole run.

1. **Build the compiler under test once.** The script fetches TinyCC at the pinned commit and writes a fixed `config.h` (TinyCC's `configure` records the build host). It builds `tccdefs_.h` with TinyCC's own `c2str` tool, then compiles TinyCC's single-file build (`tcc.c` with `ONE_SOURCE=1`, targeting AArch64 Linux with musl) with `zig cc -target aarch64-linux-musl -O2`. It links that with the first-party [`tcc_driver.c`](tcc_driver.c) into one static ELF.
2. **Build its input tree:**
   - TinyCC's sources in `src/`;
   - TinyCC's own headers in `lib/tcc/include/`;
   - musl's AArch64 headers in `inc/musl/`, taken from Zig's bundled copy.
3. **Run the same ELF on the same command line, four times:**

   ```
   tcc -nostdinc -Ilib/tcc/include -Iinc/musl -Isrc -DONE_SOURCE=1 -c src/tcc.c -o /tmp/ounce-tcc-selfhost.o
   ```

   - **Natively:** from the input tree as the working directory.
   - **Under `ounce-core run-elf --deterministic --cpu=<engine> --max-insns=1000000000000 --root=<tree>`:** once each on the interpreter, Tier-3 and Tier-4, where the tree is the guest's `/`.
4. **Compare.** The driver calls TinyCC's real `main`, then writes the object file it produced to stdout. Under `run-elf` the object lives in the guest's in-memory `/tmp`. The script then compares each engine's bytes with the native run's using `cmp`.

To rerun it:

```sh
cargo build --release --locked --features native-jit
ZIG=/path/to/zig-0.17.1/zig OUNCE_CORE=target/release/ounce-core scripts/verify/tcc.sh   # on an AArch64 Linux host
QEMU=qemu-aarch64 ZIG=... OUNCE_CORE=... scripts/verify/tcc.sh                           # elsewhere, QEMU as the reference
```

Or dispatch it on GitHub:

```sh
gh api -X POST repos/hffgzktbcc-blip/ounce-core/actions/workflows/differential.yml/dispatches \
  -f ref=main -f 'inputs[target]=tcc' -f 'inputs[runners]=linux-arm'
```

## What it found

The first run, on `main` at `2bca0af`, did not match:
- TinyCC exited 0 under `run-elf`, but the object it wrote was empty. The native run wrote 902,626 bytes.
- `--trace-syscalls` showed every `writev` to the output file (fd 3) returning `-9` (`EBADF`). musl's `fwrite` flushes through `writev`, and TinyCC ignores the write errors.
- `run-elf`'s `writev` accepted only the literal descriptors 1 and 2.

That was fixed in [#673](https://github.com/hffgzktbcc-blip/ounce-core/pull/673) with a regression test. With the fix, all three engines match.

## Limits

- **Stage one only.** TinyCC compiles itself to an object file. That object is not linked into a second compiler and run, so there is no stage-two compiler built by the compiler under test.
- **One input and one set of flags:** `tcc.c` with `ONE_SOURCE`, `-c`, and no optimisation flags (TinyCC has no optimiser).
- **The compiler itself is built by Zig, not by TinyCC.**
- **One runner type:** GitHub `linux-arm` only, a maintainer-side run, not an outside reproduction.
- **The comparison is the object file's bytes.** TinyCC's warnings on stderr are not compared.
- **Licensing:** TinyCC is LGPL-2.1. It is fetched at run time and not committed here. `tcc_driver.c` is first-party (MIT).
