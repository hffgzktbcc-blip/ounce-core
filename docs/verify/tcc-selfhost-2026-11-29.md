# TinyCC self-host evidence, 29 Nov 2026

Official maintainer-side record that [TinyCC](https://github.com/TinyCC/tinycc) at `79ba990875c3c316f8cd06672896063e38f40887` compiles its own single-file build under `ounce-core run-elf`, producing a 902,626-byte AArch64 object whose sha256 is `f45e541e1b083699eb865b3b4fcf4d6c39e279febac3f25f1b4f07b9ef8b4447` on every run below. That hash matches the first committed linux-arm result in [`tcc-selfhost/README.md`](tcc-selfhost/README.md).

This is a maintainer-side record, not an outside reproduction. It shows identical output for this compiler, this input and these flags. It is not a general claim that `run-elf` runs any compiler or any C program.

The procedure, limits and the first linux-arm run (differential run [46284854475](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46284854475) at `157d547e`, later squash-merged as #676 / `cdb970be`) are described in [`tcc-selfhost/README.md`](tcc-selfhost/README.md). That page is also the source of the CI instruction count 144,808,379.

## Result

**10 of 10 host-level repeats matched the object hash:** 5 GitHub `linux-arm` dispatches (each: native reference plus interpreter, Tier-3 and Tier-4) and 5 Apple M3 repeats (15 engine runs, all rc=0). The Mac figures are maintainer-reported; the raw Mac logs are not in this repository.

- **Object:** 902,626 bytes, sha256 `f45e541e1b083699eb865b3b4fcf4d6c39e279febac3f25f1b4f07b9ef8b4447`, identical across engines and to the native or reported reference every time.
- **Syscalls:** 935 on every GitHub engine run, and 935 reported on the Mac.
- **Guest instructions:** 144,808,379 on every GitHub engine run, matching the first CI record. The Mac is reported as 144,808,279 on every engine run — **100 fewer, with the same object hash.** That difference is open and unexplained.
- **`tcc.elf` is not byte-stable.** The compiler under test is a static, non-PIE `aarch64-linux-musl` ELF built by Zig 0.17.1. Its sha256 differed on each of the five GitHub runs, and all five differ from the first CI hash `c75aa3bd45138545a6cdd357840fe7ad5accf59a82706e11fa042892cee9fd0e`. The Mac hash is reported as `94d57659…c95398` (full digest not recorded here) and also differs. The likely cause is unstripped build paths; that has not been proven. The object hash is the comparison that is stable.

## GitHub `linux-arm` (5/5, checked against the job logs)

Dispatched as `differential.yml` with `target=tcc` (job name `On-demand tcc (ubuntu-24.04-arm)`), `runners=linux-arm`, on `main` at [`dd70e7764d599fa9641cd2471fff123cfe33569e`](https://github.com/hffgzktbcc-blip/ounce-core/commit/dd70e7764d599fa9641cd2471fff123cfe33569e). All five runs completed successfully. Window: 17:11:07–17:13:47 UTC (19:11:07–19:13:47 SAST, Africa/Johannesburg).

- **Runner:** GitHub-hosted `ubuntu-24.04-arm`, image `20261122.193.1`, provisioner `20261111.635`.
- **Toolchain:** rustc 1.100.1 (`20ddd0171`, 2026-11-25), Zig 0.17.1. `ounce-core` was built with `cargo build --release --locked --features native-jit` and reported itself as v0.13.0.
- **Reference:** the same `tcc.elf` run natively on the runner (AArch64 Linux). The workflow also sets `ENGINES=interpreter tier3 tier4`. The `OPT=O1` dispatch default does not change this suite: `tcc.sh` builds the compiler with `zig cc -O2`, and TinyCC itself has no optimiser.
- **Script:** [`scripts/verify/tcc.sh`](../../scripts/verify/tcc.sh), TinyCC pin `79ba990875c3c316f8cd06672896063e38f40887`.

| Run | Verdict | `tcc.elf` sha256 | Interpreter | Tier-3 | Tier-4 | Script wall |
|---|---|---|---|---|---|---|
| [46288172252](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46288172252) | pass: identical | `ed9ab6798ecc14e2a229601b687065517d48915b60485547d568aa02f47db185` | 11 s, 144,808,379 insns | 9 s, 144,808,379 | 13 s, 144,808,379 | 81 s |
| [46288179246](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46288179246) | pass: identical | `2b314a90083ddc913a5953b45f3c12287b865a94dfce9f81759f09c9229c2c8f` | 11 s, 144,808,379 insns | 9 s, 144,808,379 | 14 s, 144,808,379 | 83 s |
| [46288186252](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46288186252) | pass: identical | `2a92dec9c1b25c03ba2b517510ff58d8548c78aec6d817012702faa1058e1a65` | 10 s, 144,808,379 insns | 10 s, 144,808,379 | 13 s, 144,808,379 | 85 s |
| [46288193064](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46288193064) | pass: identical | `dfc7e262772bbd0b6d993714875e0080613226df9279bc2a002f1798207ef220` | 11 s, 144,808,379 insns | 9 s, 144,808,379 | 14 s, 144,808,379 | 85 s |
| [46288199737](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46288199737) | pass: identical | `b1cda6e73359a049f7eff62a45e95cd74cec745193f281171242438c96f96c68` | 11 s, 144,808,379 insns | 9 s, 144,808,379 | 13 s, 144,808,379 | 81 s |

Every engine line was `rc=0 bytes=902626 … identical` with `syscalls=935`. Every native reference was `rc=0 bytes=902626` with the object hash above, in under 1 s.

To rerun the linux-arm path:

```sh
gh api -X POST repos/hffgzktbcc-blip/ounce-core/actions/workflows/differential.yml/dispatches \
  -f ref=main -f 'inputs[target]=tcc' -f 'inputs[runners]=linux-arm'
```

## Apple M3 (5 repeats, 15/15 engine runs, maintainer-reported)

Not independently checked here: the raw Mac logs were not available when this page was written.

- **Host:** Apple M3 MacBook, macOS 26.6.2, rustc 1.98.0.
- **ounce-core:** `main` [`63a126e9efcf7e74955d540b764d827391bc1590`](https://github.com/hffgzktbcc-blip/ounce-core/commit/63a126e9efcf7e74955d540b764d827391bc1590), built with `--features native-jit`. That commit already contains #676. It is an ancestor of `dd70e776` (three later commits: #682, #665, #667). None of those is an obvious cause of a 100-instruction difference, but that has not been proven.
- **TinyCC pin:** `79ba9908` (same pin as the script).
- **Result:** 5 repeats × 3 engines (interpreter, Tier-3, Tier-4) = 15/15 rc=0. Output object 902,626 bytes, sha256 `f45e541e1b083699eb865b3b4fcf4d6c39e279febac3f25f1b4f07b9ef8b4447` every time, matching CI and matching across engines. 144,808,279 instructions per run. 935 syscalls. Reported walls: interpreter ~7.6 s, Tier-3 ~6.0 s, Tier-4 ~7.8 s.
- **Local `tcc.elf`:** sha256 reported as `94d57659…c95398`, different from the first CI hash, attributed by the maintainer to an unstripped binary and likely debug paths.

`scripts/verify/tcc.sh` needs a native AArch64 Linux host or `QEMU=qemu-aarch64` as the reference, so the Mac steps were run by hand. **No committed script reproduces the Mac path.** That is a gap in this record.

## Open differences and limits

- The 100-instruction gap (Mac 144,808,279 vs linux-arm 144,808,379) is recorded, not explained. The output object is the same. Known pin differences that have not been isolated: rustc 1.98.0 vs 1.100.1, ounce-core `63a126e` vs `dd70e776`, and a different `tcc.elf` on every build.
- The compiler ELF hash is not reproducible from this script as written.
- Stage one only: the object is not linked into a second compiler and run.
- Maintainer-side only, not an outside reproduction.
