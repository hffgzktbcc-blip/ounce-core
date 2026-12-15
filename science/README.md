# Science you can check

This is the front door to the evidence. Each section says what the check is, where to rerun it, and what it does **not** show. Misses are published too.

| I want to see... | Start here |
|---|---|
| Published vectors and results rebuilt and checked | [Known-answer checks](#published-known-answer-checks-108-programs) and [paper receipts](#paper-receipts-three-full-write-ups) |
| Satellite orbit maths (SGP4) | [SGP4](#sgp4-satellite-orbits) |
| Tests against real ARM chips | [Hardware fuzzing](#hardware-fuzzing) |
| A physics simulation (Hawking analogue) | [Analogue Hawking](#analogue-hawking-radiation) |
| Dated receipts for every run | [ounce-artifacts site map](https://github.com/hffgzktbcc-blip/ounce-artifacts/blob/main/SITEMAP.md) |

To rerun results with only the release download, see [three copy-paste checks](../docs/REPRODUCE.md#three-checks-with-the-release-download-no-rust-build).

The headline table with outcomes is in the [README](../README.md#science-you-can-check). Read [LIMITS](../docs/LIMITS.md) for what none of this proves.

## Published known-answer checks: 108 programs

[`docs/verify/paper-checks/`](../docs/verify/paper-checks/README.md) holds small ARM64 programs with published expected values, compared with a native build. **This is not a count of 108 paper reproductions.** Specification/reference vectors (RFCs, standards, format specifications, OEIS, Crypto++ and reference implementations) are distinct from checks of numeric results printed in papers; three AI entries are own-C machine checks only. Run them all with `docs/verify/paper-checks/run_all.sh`. The check README and each `paper.json` identify the evidence for every entry.

## Paper receipts: three full write-ups

[`docs/paper-receipts/`](../docs/paper-receipts/) holds the newer, more careful format: a `RECEIPT.md` that separates the **Machine Check** (does the program give the same numbers on a real chip, or against a recorded hash) from the **Science Check** (do the paper's numbers come out), including what could not be checked. Running the program under ounce-core's engines is optional in a receipt: when it is done, engine agreement is regression evidence only (the engines share one decoder), and a receipt without an emulator run is still a receipt, as in [s42496](../docs/paper-receipts/s42496/RECEIPT.md).

- [RECOVERY dexamethasone trial](../docs/paper-receipts/32678530/RECEIPT.md)
- [Exoplanet transit ephemerides: public evidence bundle](../docs/paper-receipts/2202.03401/EVIDENCE_BUNDLE.md) ([receipt](../docs/paper-receipts/2202.03401/RECEIPT.md))
- [Orbit table (legacy receipt, 0 of 4 rows pass its rule)](../docs/paper-receipts/s42496/RECEIPT.md)

The raw run archives are in [ounce-artifacts](https://github.com/hffgzktbcc-blip/ounce-artifacts).

## SGP4 satellite orbits

The standard satellite prediction model, run on real element sets and compared byte for byte with a native run on a real ARM server chip. This checks the emulator, not how accurate SGP4 is.

- Evidence: [`docs/verify/sgp4-bigtech/`](../docs/verify/sgp4-bigtech/) (pins, expected output, run logs) and [the bigtech note](../docs/verify/bigtech-2026-11-23.md).
- Scripts: [`scripts/verify/sgp4.sh`](../scripts/verify/sgp4.sh) and [`sgp4_ulp.py`](../scripts/verify/sgp4_ulp.py).
- Receipt: [RESULTS.md in ounce-artifacts](https://github.com/hffgzktbcc-blip/ounce-artifacts/blob/main/spacetrack-sgp4/2026-12-02/RESULTS.md).

## Hardware fuzzing

Random instruction words run on real chips (Apple M3, Neoverse-N2) and in the emulator, with every difference reported.

- Method and results: [instruction fuzzer](../docs/verify/insn-fuzzer/README.md).
- Tools: [`tools/hwcheck`](../tools/hwcheck/), [`tools/stepcheck`](../tools/stepcheck/), [`tools/testfloat`](../tools/testfloat/) (Berkeley TestFloat).
- Real-chip program comparisons: [`docs/verify/differential.json`](../docs/verify/differential.json) and the [verify index](../docs/verify/README.md).

## Analogue Hawking radiation

A classical computer simulation of a fluid-flow analogue of a black-hole horizon. No quantum hardware, not real black holes. How the small run was done under ounce-core: [OUNCE_RUN.md](../tools/analogue-hawking/OUNCE_RUN.md), with the scripts beside it. The large run was done natively, outside the emulator. Archive: [ounce-artifacts](https://github.com/hffgzktbcc-blip/ounce-artifacts/tree/main/analogue-hawking). No script in this repository builds the ARM64 Python folder the small run needs, so you cannot rerun it from here yet.
