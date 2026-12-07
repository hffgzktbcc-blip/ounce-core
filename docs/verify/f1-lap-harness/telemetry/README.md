# F1 telemetry: FastF1-style processing under ounce-core

Extends the [lap simulator](../f1_lap.c) with telemetry processing of **real race data**.

**Dataset:** real race data from the **2024 Bahrain Grand Prix, race session** (2 March 2024), drivers 1
(VER) and 4 (NOR), laps 2, 4 and 6: lap times, car telemetry (speed, RPM, gear, throttle, brake, DRS) and
positions, 4487 samples.

- Source: [TracingInsights/2024](https://github.com/TracingInsights/2024) (MIT) at commit `d1543a71`, a
  third-party export made with FastF1 from Formula 1 live timing. It is **not** a direct live-timing
  download: on 7 Dec 2026 `livetiming.formula1.com` answered HTTP 401 without an F1 account, with FastF1
  3.10.0 too, and the FastF1 mirror answered 404 for this session.
- The samples are FastF1 `Lap.get_telemetry()` rows: car and position streams already merged, with
  interpolated values between a stream's own samples. DRS is 0 or 1 in the export.
- `fetch_fastf1.py` downloads eight files, pins each URL and sha256 and caches them. Nothing is stored in
  this repository.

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

- Six laps from two cars, as processed by the exporter; the export is not checked against live timing.
- The `x-` lines of `f1_telemetry.c` are its own analysis; only emulator-against-native checks them.
- Car and position rows share timestamps in this export, so neither merge here has to fill gaps between
  the two streams. The C and FastF1 merge lines are not compared with each other.
- The older lap simulator `../f1_lap.c` is a model with chosen parameters, not recorded data.
