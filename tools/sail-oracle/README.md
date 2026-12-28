# sail-oracle: Arm's Sail model as a second reference for single SVE words

The engines share one decoder, so agreeing with each other says nothing about decoding. This runs the same random
SVE words and register values as `fuzz_host --family sve` through the C snapshot of Arm's Sail model
([rems-project/sail-arm](https://github.com/rems-project/sail-arm), `arm-v9.4-a`, pinned) and lets
`ounce-core fuzz-replay` compare. It needs no AArch64 SVE hardware.

```sh
bash tools/sail-oracle/build.sh /tmp/sail          # downloads pinned sources; GMP=<prefix> if GMP is not installed
cargo build --release --locked
/tmp/sail/sail_host --family sve --seed 20261213 --count 5000 | target/release/ounce-core fuzz-replay --engine tier3 -
```

In the replay output "host" means the Sail model here, not a chip.

## First result (13 Dec 2026, [run-20261213.txt](run-20261213.txt))

| seed | words | compared | exact match | mismatch | model ran, emulator lacks | model gave no result |
|---|---|---|---|---|---|---|
| 20261213 | 5,000 | 1,687 | 1,687 | 0 | 984 | 49 |
| 20261214 | 5,000 | 1,655 | 1,655 | 0 | 987 | 44 |

Interpreter and Tier-3 gave the same counts. The emulator ran no word the model calls UNDEFINED.

## Against a real chip (13 Dec 2026, [chip-20261213.txt](chip-20261213.txt))

The same words and register values, run on a real chip and in the model, compared by [compare.py](compare.py)
(NZCV, FPSR, X, V, P, and whether the word is UNDEFINED). The emulator is not involved.

| seed | chip (run) | both ran it, identical | value mismatch | both UNDEFINED | model ran, chip UNDEFINED | chip ran, model UNDEFINED | model gave no result | not run on either |
|---|---|---|---|---|---|---|---|---|
| 20261213 | Neoverse-V3 (49152438909) | 2,513 | 0 | 2,278 | 158 | 2 | 46 | 3 |
| 20261214 | Neoverse-N2 (49152442077) | 2,499 | 0 | 2,314 | 143 | 0 | 43 | 1 |

- The 301 words the model runs and the chips refuse disassemble to instructions newer than these chips: `PSEL`,
  the predicate-pair and predicate-as-counter `WHILE` forms, quadword reductions and permutes, and others. Setting
  `cpu.has_arm_v9-0` does not switch those off in the model, so "model ran it" does not mean the chip has it.
- The 2 words only the V3 runs are `PMULLB Zd.Q` (`451c68bb`, `451369a8`), which the model calls UNDEFINED as configured.
- All 89 words with no model result are UNDEFINED on the chip.
- In the same two runs the emulator (Tier-3 and Tier-4) matched the chip on every word it ran (1,687 and 1,655).
  The chip ran 828 and 844 words that the emulator does not.

To repeat: run `nightly-fuzz.yml` by hand with `runner: ubuntu-24.04-arm`, `family: sve`, `sail: true` and `words`
20000 or fewer. The step fails on any disagreement, so with these seeds it ends red.

## With the chip's features (28 Dec 2026, [chip-20261228.txt](chip-20261228.txt))

The wrapper now sets the model's feature table from the chip's `/proc/cpuinfo` (on another machine,
`SAIL_CHIP_FEATURES` with the same words; with neither, the model is left as configured). The same two seeds:

| seed | chip (run) | both ran it, identical | value mismatch | both UNDEFINED | model ran, chip UNDEFINED | chip ran, model UNDEFINED | model gave no result |
|---|---|---|---|---|---|---|---|
| 20261213 | Neoverse-N2 (52206033697) | 2,513 | 0 | 2,445 | 5 | 2 | 32 |
| 20261214 | Neoverse-N2 (52206035908) | 2,499 | 0 | 2,457 | 5 | 0 | 38 |

The 12 words left are flaws in how the pinned model decodes, which no feature setting changes:

- 10 are BFloat16 arithmetic (`BFMLA`, `BFMLS`, `BFMAX`, `BFMINNM`, size 00), which the chip refuses. The model
  decodes them as 8-bit floating point: with no active element it does nothing and reports them as run, and with one
  it asserts.
- 2 are `PMULLB Zd.Q`, which the chip runs. The model takes its `.H`/`.D` decode first, which is UNDEFINED for that
  size. `PMULLT Zd.Q` goes the same way.

This N2 runs `PMULLB Zd.Q` although its `/proc/cpuinfo` does not list `svepmull`, so the file is not the whole of what a
chip runs. In both runs the emulator (Tier-3 and Tier-4) matched the chip on every word it ran (2,209 and 2,203).

## Limits

- The model is a reference, not a chip. The comparison with real chips above covers two seeds of 5,000 words.
- Vector length 128 only: Ounce-Core's experimental 256-bit mode is not compared here. FPCR is 0.
- No SVE loads or stores, FFR users or SP forms (the generator leaves them out, as on hardware).
- "Model gave no result": the model stopped on one of its own assertions (mostly in `instrs64_sve.sail`), took an
  SME access trap (`ESR_EL3` EC 0x1D), or the word uses SP. Each is a `K` line. Some assertions come from the decoding
  flaw above; the rest have not been looked into.
- Built and run on macOS arm64 and Linux aarch64 (the `ubuntu-24.04-arm` runner). The model is 166 MB of generated C: about 2.5 minutes and 5 GB of memory to compile.
