# F1 telemetry: FastF1-style processing under ounce-core

Extends the [lap simulator](../f1_lap.c) with telemetry processing of **real race data**.

**Dataset:** [OpenF1](https://openf1.org/), 2024 Bahrain Grand Prix race (`session_key` 9472), drivers 1
and 4, laps 2 to 4: car data (speed, RPM, gear, throttle, brake, DRS), positions and lap times.
OpenF1 publishes it under CC BY-NC-SA 4.0, so none of it is stored in this repository.
`fetch_openf1.py` downloads six responses, pins each by sha256 and caches them. If OpenF1 changes a
response, the check fails and says which. Formula 1's own static timing files answered HTTP 401 on
7 Dec 2026, so FastF1's session loader is not used.

```
ZIG=/path/to/zig-0.17.1/zig OUNCE_CORE=target/release/ounce-core bash scripts/verify/f1_telemetry.sh
```

- `f1_telemetry.c` (C, original): lap slicing, distance integration, apexes, position merge, car-to-car
  delta. Interpreter, Tier-3 and Tier-4 must be byte-identical to the native AArch64 run.
- `f1_fastf1.py`: the same data through the real `fastf1.core.Telemetry` (slice, distance, merge,
  resample). With FastF1 3.6.1 available, the C program's lap, distance and time-at-distance lines must
  equal FastF1's, character for character.

No expected output is committed; the expectation is always a native run in the same invocation.

## Real FastF1 under ounce-core

Set `FASTF1_PYTHON` and `FASTF1_SITE` (see the script) to run CPython and FastF1 themselves on the
emulator. This does **not** pass on `main` as of 7 Dec 2026: importing NumPy stops at `mbind`. It needs the
open Python stack ([#908](https://github.com/hffgzktbcc-blip/ounce-core/pull/908) to
[#921](https://github.com/hffgzktbcc-blip/ounce-core/pull/921), or the equivalent
[#916](https://github.com/hffgzktbcc-blip/ounce-core/pull/916) for `mbind`). CI runs it only on manual
dispatch. It is slow: over 18 billion guest instructions per engine, mostly Python imports.

## Limits

- Six laps from two cars. Car data and positions arrive at a few hertz.
- The `x-` lines of `f1_telemetry.c` are its own analysis; only emulator-against-native checks them.
- The C merge of positions is linear. FastF1 interpolates positions quadratically; the two are not compared.
- The older lap simulator `../f1_lap.c` is a model with chosen parameters, not recorded data.
