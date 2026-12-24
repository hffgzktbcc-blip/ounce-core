# Nightly instruction sequences against real hardware

[`nightly-seqfuzz.yml`](../../../.github/workflows/nightly-seqfuzz.yml) runs [`tools/seqfuzz`](../../../tools/seqfuzz/README.md)
every night on GitHub's `ubuntu-24.04-arm` runner: 5,000 seeds of each profile (`basic`, `structured`, `stateful`,
`vector`, `atomic`, `vector-fp`), starting at the UTC date `YYYYMMDD` times 1000000, with `--minimise`, at most 400 s
for each of the first three and 700 s for each of the others. The reference is that runner's own chip.
([#1095](https://github.com/hffgzktbcc-blip/ounce-core/issues/1095) M5.)

## What a match means

For each agreeing seed, the chip, the interpreter, Tier-3 and Tier-4 wrote the same 8-byte digest of the final state.
It says nothing about other words, starting values or chips. The engines share one decoder, so their agreement with
each other is regression evidence only; the outside reference is the chip.

A run fails on any mismatch or `could_not_check`, on a profile that printed no `RESULT` line, and if Tier-4 compiled
none of the words. A failed run opens one `nightly-seqfuzz` issue, or comments on the open one, with the chip, the run
URL, the `RESULT` lines and the first `replay:` lines of each profile.

## Coverage and exclusions

The generated instructions and what is left out, each with its reason, are listed in the tool README:
[What is covered](../../../tools/seqfuzz/README.md#what-is-covered) and
[What is not covered](../../../tools/seqfuzz/README.md#what-is-not-covered).

## Replay a seed

On AArch64 Linux, from the repository root, with the arguments from the `replay:` line:

```
cargo build --release --locked --features native-jit
cargo run --release --locked --manifest-path tools/seqfuzz/Cargo.toml -- \
  --ounce target/release/ounce-core --profile P --seed S --count 1 --len L --minimise
```

A replay shows that chip's result, which can differ from the runner's where behaviour is left to the implementation.

## Recorded runs

Rows are added by hand through pull requests; the workflow never commits. Every run, including ones not listed here,
is in the [workflow history](https://github.com/hffgzktbcc-blip/ounce-core/actions/workflows/nightly-seqfuzz.yml)
(logs and summaries expire).

| Date (UTC) | Run id | CPU part | Profile | Agree / mismatch / could_not_check | Tier-4 native share |
| :--- | :--- | :--- | :--- | :--- | :--- |
| 2026-12-24 | [51595981538](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/51595981538) | 0xd49 (Neoverse-N2) | `basic` | 5000 / 0 / 0 | 79.7% |
| 2026-12-24 | [51595981538](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/51595981538) | 0xd49 (Neoverse-N2) | `structured` | 5000 / 0 / 0 | 88.1% |
| 2026-12-24 | [51595981538](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/51595981538) | 0xd49 (Neoverse-N2) | `stateful` | 5000 / 0 / 0 | 49.3% |
