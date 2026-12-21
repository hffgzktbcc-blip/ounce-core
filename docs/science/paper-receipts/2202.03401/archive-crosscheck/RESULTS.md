# Archive cross-check rerun results - 2202.03401

Date: 2026-12-12. Rerun performed in ounce-core (Apple M3, macOS 26.6.2, Python 3.9.6,
standard library only).

## What was rerun

The cross-check scripts from `ounce-artifacts` PR #35 (merged commit `8991b04`),
committed into this repo at `docs/paper-receipts/2202.03401/archive-crosscheck/`. Scripts 01 and 02
had their input paths changed to `data/` when they were copied (see README.md), so their hashes
are not the PR #35 ones:

- `scripts/01-composite-compare.py` - paper ephemerides vs NASA Exoplanet Archive composite
- `scripts/02-per-reference.py` - per-reference check of worst planets
- `scripts/03-observations-recompute.py` - second implementation (same author) of the receipt's observation criterion

## Rerun results (same output as archived PR #35 results)

**Composite comparison** (`results-composite-rerun.txt`):
- 382 paper planets, 342 matched to a newer archive entry, 40 no match
- 324 agree within 3 sigma, 18 disagree > 3 sigma
- Worst pull: XO-3 b at +53,462 s (Rusznak et al. 2025 row drives the archive composite)

**Per-reference check** (`results-per-reference-rerun.txt`): matches the archived table
exactly (HAT-P-16, WASP-20, WASP-12, WASP-108, CoRoT-11, WASP-89, HAT-P-69, HD 189733,
HATS-15, KELT-24, XO-3, WASP-161). XO-3: 11 of 12 references agree within ~70 s; one row
(Rusznak et al. 2025) is +53,462 s off. WASP-161: composite is a 2019 pre-paper ephemeris;
Patel & Espinoza 2022 row agrees within 14 s.

**Observations recompute** (`results-observations-rerun.txt`):
- 218 match, 102 do not match within reported errors, 61 could not check (<3 times),
  1 no observation exists
- Matches the frozen receipt's C3-obs counts exactly

## Pinned inputs

| File | SHA-256 | Source |
| --- | --- | --- |
| `data/table3.csv` | `368335b7355a007088a7853badcdb324a925408596b2ae3c2d90c847f1732fa4` | Zenodo 10.5281/zenodo.5904270, `tt-master/3_database/table3.csv` |
| `data/table4.csv` | `1660b204ffb06f3d56f9260c5b9f65fbb1cb0b8e58d3cd7c0aa6062554b8231c` | Zenodo 10.5281/zenodo.5904270, `tt-master/3_database/table4.csv` |
| `data/pscomppars-2026-12-11.csv` | `79b602b12980cfdddfc09ee37c1adf575feef59f8294b54ac2d79015ae8a1aae` | NASA Exoplanet Archive pscomppars TAP snapshot, taken 2026-12-11 |
| `scripts/01-composite-compare.py` | `987d224ee961f5f7da6d57e7159afbe21466732195ec5893fcb267236a0932e1` | ounce-artifacts PR #35, input paths changed |
| `scripts/02-per-reference.py` | `e1381c1b3713b31103e3f9c7c851a4654042982f26d04f64990dc38a8ce26406` | ounce-artifacts PR #35, input paths changed |
| `scripts/03-observations-recompute.py` | `c0a1ca1a965bfe409aa03081433dd753cb1b3337e140f8a24d0a38f9c310c9b7` | ounce-artifacts PR #35 |

Note: `pl_pubdate` is blank for every row of the composite snapshot, so entries could not be
filtered to "published after the paper" by date. Comparison is against the archive's current
composite values.

## Rerun commands

From `archive-crosscheck/`:

    python3 scripts/01-composite-compare.py   # data/table3.csv + data/pscomppars-2026-12-11.csv
    python3 scripts/02-per-reference.py        # reads data/perref/*.csv
    python3 scripts/03-observations-recompute.py  # data/table3.csv + data/table4.csv

## Conclusion (T4)

The paper's published ephemerides agree with newer archive composite fits for 324 of 342
matched planets (18 disagree at >3 sigma), and the receipt's own observation-level criterion
recomputes exactly (218/102/61/1). These are comparisons against fitted ephemerides, not raw
observations, so a mismatch says "the 2022 claim did not hold against later fits" - it is not
a statement about any planet. T4 is `could_not_check` → partially reached: independent data
was tested, but it is archive composite data, not new observations.
