# F1 telemetry: FastF1-style processing under ounce-core

Extends the [lap simulator](../f1_lap.c) with telemetry processing. **The data is synthetic**
(`make_sample.py`: two cars, two laps each, on a point-mass model; positions lie on a circle of the lap's
length). It is not Formula 1 data and no timing-service data is stored here.

| File | What it is |
|---|---|
| `car.csv`, `pos.csv`, `laps.csv` | the sample, about 55 KB |
| `f1_telemetry.c` | C pipeline: lap slicing, distance integration, apexes, merge, car-to-car delta |
| `expected.txt` | its output on native AArch64 Linux |
| `f1_fastf1.py` | the same sample through the real `fastf1.core.Telemetry` (slice, distance, merge, resample) |
| `fastf1_expected.txt` | its output on native AArch64 Linux with FastF1 3.6.1, NumPy 2.5.5, pandas 2.3.3, SciPy 1.18.1 |

```
ZIG=/path/to/zig-0.17.1/zig OUNCE_CORE=target/release/ounce-core bash scripts/verify/f1_telemetry.sh
```

Checks: the C reference run equals `expected.txt`; its 12 lap, distance and time-at-distance lines equal
FastF1's, character for character; interpreter, Tier-3 and Tier-4 are byte-identical to the reference.

## Real FastF1 under ounce-core

Set `FASTF1_ROOT`, `FASTF1_PYTHON` and `FASTF1_SITE` (see the script) to run CPython 3.12 and FastF1 itself
on the emulator and compare with `fastf1_expected.txt`.

This part does **not** pass on `main` as of 7 Dec 2026: importing NumPy stops at `mbind`. It needs the open
Python stack ([#908](https://github.com/hffgzktbcc-blip/ounce-core/pull/908) to
[#921](https://github.com/hffgzktbcc-blip/ounce-core/pull/921)). The CI job for it runs only on manual
dispatch until that stack is merged. The run is slow: about 18.7 billion guest instructions per engine,
mostly Python imports.

One local run, 7 Dec 2026, with a build of the stack's tip (`origin/sci/dev-stdout`) and a
`python:3.12-slim-bookworm` AArch64 root file system: Tier-3 and Tier-4 output was byte-identical to
`fastf1_expected.txt`. The interpreter was not run on this part.

## Limits

- The `x-` lines of `f1_telemetry.c` are its own analysis; only emulator-against-native checks them.
- The C merge of positions is linear. FastF1 interpolates positions quadratically; the two are not compared.
- No network, no FastF1 cache, no session loading: only `Telemetry` methods on data built from the CSVs.
