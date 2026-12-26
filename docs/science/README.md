# Science you can check

This is the front door to the evidence. Each section says what the check is, where to rerun it, and what it does **not** show. Misses are published too.

| I want to see... | Start here |
|---|---|
| Published vectors and results rebuilt and checked | [Known-answer checks](#published-known-answer-checks-110-programs) and [paper receipts](#paper-receipts-four-full-write-ups) |
| Satellite orbit maths (SGP4) | [SGP4](#sgp4-satellite-orbits) |
| Tests against real ARM chips | [Hardware fuzzing](#hardware-fuzzing) |
| A physics simulation (Hawking analogue) | [Analogue Hawking](#analogue-hawking-radiation) |
| A quantum simulation (atoms) | [Rydberg blockade](#rydberg-atom-blockade) |
| Dated receipts for every run | [ounce-artifacts site map](https://github.com/hffgzktbcc-blip/ounce-artifacts/blob/main/SITEMAP.md) |

To rerun results with only the release download, see [three copy-paste checks](../REPRODUCE.md#three-checks-with-the-release-download-no-rust-build).

The headline table with outcomes is in the [README](../../README.md#science-you-can-check). Read [LIMITS](../LIMITS.md) for what none of this proves.

## Published known-answer checks: 110 programs

[`docs/verify/paper-checks/`](../verify/paper-checks/README.md) holds small ARM64 programs with published expected values, compared with a native build. **This is not a count of 110 paper reproductions.** Specification/reference vectors (RFCs, standards, format specifications, OEIS, Crypto++ and reference implementations) are distinct from checks of numeric results printed in papers; three AI entries are own-C machine checks only. Run them all with `docs/verify/paper-checks/run_all.sh`. The check README and each `paper.json` identify the evidence for every entry.

## Paper receipts: four full write-ups

[`docs/science/paper-receipts/`](paper-receipts/) holds the newer, more careful format: a `RECEIPT.md` that separates the **Machine Check** (does the program give the same numbers on a real chip, or against a recorded hash) from the **Science Check** (do the paper's numbers come out), including what could not be checked. Running the program under ounce-core's engines is optional in a receipt: when it is done, engine agreement is regression evidence only (the engines share one decoder), and a receipt without an emulator run is still a receipt, as in [s42496](paper-receipts/s42496/RECEIPT.md).

- [RECOVERY dexamethasone trial](paper-receipts/32678530/RECEIPT.md)
- [Exoplanet transit ephemerides](paper-receipts/2202.03401/RECEIPT.md) — hash-pinned files inside this folder keep their pre-move `docs/paper-receipts/...` text paths (`RECEIPT.md`, `rerun.sh`, `SWEEP.md`, `EVIDENCE_BUNDLE_MANIFEST.txt`, `archive-crosscheck/`) so their SHA-256 manifests remain intact; from the repository root run `bash docs/science/paper-receipts/2202.03401/rerun.sh` (or `bash evidence-bundles/cold-check.sh` offline)
- [Orbit table (legacy receipt, 0 of 4 rows pass its rule)](paper-receipts/s42496/RECEIPT.md) — pinned `s42496/check.py` likewise keeps `docs/paper-receipts/s42496/check.py` in its docstring; from the repository root run `python3 docs/science/paper-receipts/s42496/rerun.py` (or `python3 -I docs/science/paper-receipts/s42496/check.py`)
- [Hydrogen molecule energy](paper-receipts/0907.3642/RECEIPT.md): a classical calculation with OpenFermion (no quantum hardware) comes within 1e-4 Ha of the value printed in arXiv:0907.3642. ounce-core and QEMU print the same bytes; the reference is QEMU, not a real chip.

The raw run archives are in [ounce-artifacts](https://github.com/hffgzktbcc-blip/ounce-artifacts).

## SGP4 satellite orbits

The standard satellite prediction model, run on real element sets and compared byte for byte with a native run on a real ARM server chip. This checks the emulator, not how accurate SGP4 is.

- Evidence: [`docs/verify/sgp4-bigtech/`](../verify/sgp4-bigtech/) (pins, expected output, run logs) and [the bigtech note](../verify/bigtech-2026-11-23.md).
- Scripts: [`scripts/verify/sgp4.sh`](../../scripts/verify/sgp4.sh) and [`sgp4_ulp.py`](../../scripts/verify/sgp4_ulp.py).
- Receipt: [RESULTS.md in ounce-artifacts](https://github.com/hffgzktbcc-blip/ounce-artifacts/blob/main/spacetrack-sgp4/2026-12-02/RESULTS.md).

## Hardware fuzzing

Random instruction words run on real chips (Apple M3, Neoverse-N2) and in the emulator, with every difference reported.

- Method and results: [instruction fuzzer](../verify/insn-fuzzer/README.md).
- Tools: [`tools/hwcheck`](../../tools/hwcheck/), [`tools/stepcheck`](../../tools/stepcheck/), [`tools/testfloat`](../../tools/testfloat/) (Berkeley TestFloat).
- Real-chip program comparisons: [`docs/verify/differential.json`](../verify/differential.json) and the [verify index](../verify/README.md).

## Rydberg atom blockade

A classical computer simulation of 2 and 6 neutral atoms driven by a laser pulse, compared with Pasqal's free cloud
simulator `EMU_FREE`. No quantum hardware. The [receipt](paper-receipts/pasqal-rydberg/RECEIPT.md) gives the scripts,
their hashes and what cannot be rerun.

## Analogue Hawking radiation

A classical computer simulation of a fluid-flow analogue of a black-hole horizon. No quantum hardware, not real black holes. How the small run was done under ounce-core: [OUNCE_RUN.md](../../tools/analogue-hawking/OUNCE_RUN.md), with the scripts beside it. The large run was done natively, outside the emulator. Archive: [ounce-artifacts](https://github.com/hffgzktbcc-blip/ounce-artifacts/tree/main/analogue-hawking). No script in this repository builds the ARM64 Python folder the small run needs, so you cannot rerun that one from here. The full-length run (t = 150) can be rerun on an ARM64 machine: see the last section of [OUNCE_RUN.md](../../tools/analogue-hawking/OUNCE_RUN.md).
