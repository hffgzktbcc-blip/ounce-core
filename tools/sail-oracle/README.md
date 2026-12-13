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

## Limits

- The model is a reference, not a chip. It has not been compared with real hardware through this adapter.
- Vector length 128 only, the one Ounce-Core models. FPCR is 0.
- No SVE loads or stores, FFR users or SP forms (the generator leaves them out, as on hardware).
- "Model gave no result": the model stopped on one of its own assertions (mostly in `instrs64_sve.sail`), took an
  SME access trap (`ESR_EL3` EC 0x1D), or the word uses SP. Each is a `K` line; why the assertions fire has not been looked into.
- Built and run on macOS arm64 only. The model is 166 MB of generated C: about 2.5 minutes and 5 GB of memory to compile.
