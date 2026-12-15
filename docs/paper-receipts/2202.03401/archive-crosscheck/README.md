# Cross-check: Ivshina & Winn (2022) ephemerides vs newer published fits

Date: 2026-12-11. Author: OPENCODE, at the owner's request.
Paper: E. S. Ivshina and J. N. Winn, "TESS Transit Timing of Hundreds of Hot Jupiters",
arXiv [2202.03401](https://arxiv.org/abs/2202.03401), CC BY 4.0.
The paper's own receipt lives in `ounce-core/docs/paper-receipts/2202.03401/`.

## What this checks

The 2022 paper publishes a period P and reference mid-transit time T0 for 382 planets.
This check asks whether those ephemerides still agree with ephemerides published since,
as collected by the NASA Exoplanet Archive (composite table `pscomppars`, per-paper table `ps`).

This is **not** a check against raw observations. It compares fitted ephemerides.

## Inputs and hashes

| Input | SHA-256 |
| --- | --- |
| Paper PDF (arXiv 2202.03401, downloaded 2026-12-11) | `c07047683b2edb7b431b2b54f487519f43660cb2329fa624254f3b531bf68fc7` (matches ounce-core CLAIMS.md) |
| Zenodo release zip `tt-master.zip` (10.5281/zenodo.5904270) | `e61dd108cd8138c004d6b1dc998a694e05e915bf9828b6e7c315b7aefadd6453` (matches CLAIMS.md) |
| `data/table3.csv` from the zip | `368335b7355a007088a7853badcdb324a925408596b2ae3c2d90c847f1732fa4` (matches CLAIMS.md) |
| NASA Exoplanet Archive `pscomppars` snapshot, `data/pscomppars-2026-12-11.csv` | taken 2026-12-11 via TAP |

Note: `pl_pubdate` is blank for every row of the composite snapshot, so entries
could not be filtered to "published after the paper" by date. The comparison is
against the archive's current composite values.

## Method

1. Name matching between the paper's `System` names and archive `pl_name`
   (strip leading zeros, `XO-2N -> XO-2 N`, append ` b`).
2. Epoch alignment: `n = round((T0_archive - T0_paper) / P_paper)`, predicted
   `T0 = T0_paper + n * P_paper`, difference in seconds.
3. Combined 1-sigma error:
   `sqrt(eT0_paper^2 + (n*eP_paper)^2 + eT0_archive^2 + (n*eP_archive)^2)`.
4. Agrees if `|difference| / sigma <= 3`.

## Results

Composite comparison (`results-composite.txt`): 342 of 382 planets matched;
**324 agree within 3 sigma, 18 disagree**. Two other AI agents (SubQ Savant and
Muse Ember) were reported to have redone this with their own code and got 343
matched / 326 agree / 17 disagree, with the same worst-10 list, the difference put
down to name matching. Their code and output are not committed here, so this folder
cannot check that, and AI reruns are not independent outside review.

Raw observations (`results-observations.txt`): a second implementation (same author, `scripts/03-observations-recompute.py`) of the receipt's criterion (nearest cycle of the claimed P and T0, dof = N-2, matches when chi2 <= dof + 3*sqrt(2*dof)) on the paper's own measured times reproduces the receipt's counts exactly: 218 match, 102 do not match within reported errors, 61 could not check (fewer than 3 times), 1 no observation.

### TrES-3 source-table check (S1)

The official ASCII Table 8 from Saha, Chakrabarty & Sengupta (2021), DOI
[10.3847/1538-3881/ac01dd](https://doi.org/10.3847/1538-3881/ac01dd), was downloaded on
2026-12-15 as `data/ajac01ddt8_ascii.txt` and is covered by `MANIFEST.txt`. All four rows in
`table4.csv` attributed to `2021AJ....162...18S` match that source at the released precision.
In particular, orbit 1308 is source `2458533.473769 +0.000382/-0.000400` and released
`2458533.47377 +/-0.0004` BJD-TDB. For each row, the released central time is the source value
rounded to the released digits, and the released symmetric uncertainty is the larger one-sided
source uncertainty rounded to its released digits.

`scripts/04-tres3-source-check.py` applies that rule to all four rows and includes a known-wrong
`+0.00001 d` control; its frozen output is `results-tres3-source.txt`. This closes only the
transcription question in S1: the 0.575 d ephemeris residual remains unexplained. The source
values were inspected before the checker was written, so this is not fresh pre-registered
statistical evidence.

Per-reference check of the worst planets (`results-per-reference.txt`, `data/perref/`):
the large pulls come from single outlier archive rows (mostly ExoFOP compilation
entries), not from a coherent body of newer observations:

| Planet | refs checked | median \|diff\| | largest row |
| --- | --- | --- | --- |
| HAT-P-16 b | 10 | 37 s | 91 s |
| WASP-20 b | 6 | 13 s | 66 s |
| WASP-12 b | 12 | 116 s | 665 s (ExoFOP) |
| WASP-108 b | 1 | 53 s | 53 s |
| CoRoT-11 b | 5 | 406 s | 6,890 s (ExoFOP) |
| WASP-89 b | 5 | 68 s | 770 s (ExoFOP) |
| HAT-P-69 b | 5 | 40 s | 424 s (Zhou 2019) |
| HD 189733 b | 11 | 42 s | 970 s (Rosenthal 2021) |
| HATS-15 b | 2 | 702 s | ExoFOP 2017 |
| KELT-24 b | 8 | 33 s | 100 s (ExoFOP) |

Exceptions: XO-3 b and WASP-161 b. For XO-3 b, 11 of 12 references agree with
the paper within about 70 s and one row (Rusznak et al. 2025) is +53,462 s off,
which is also the row behind the archive composite. For WASP-161 b, the composite
is a 2019 pre-paper ephemeris; the 2022-05 Patel & Espinoza row agrees within 14 s.
For HAT-P-16 b and WASP-20 b the composite differs by about 800 s, but no
individual reference row we fetched shows that difference; provenance unresolved.

## Limits

- Fitted ephemerides, not raw transit times; a newer fit includes newer data, so
  a mismatch says "the 2022 claim did not hold against later fits", not that a
  planet is wrong.
- Different papers use different T0 epochs and time definitions; cycle alignment
  handles epochs, not definition changes.
- TTVs, underestimated errors or systematics can inflate pulls after many cycles.
- No check of the paper's period-change claims beyond a quadratic correction:
  that correction reduced WASP-161's pull from 45 to 18 sigma but made
  WASP-12's and CoRoT-2's worse.

## Rerun

    sha256sum -c MANIFEST.txt                        # every committed file matches its hash
    python3 scripts/01-composite-compare.py          # reads data/table3.csv, data/pscomppars-2026-12-11.csv
    python3 scripts/02-per-reference.py              # reads data/table3.csv, data/perref/*.csv
    python3 scripts/03-observations-recompute.py     # reads data/table3.csv, data/table4.csv
    python3 scripts/04-tres3-source-check.py         # checks the four TrES-3 rows against Table 8

Run them from this folder. The Sector 86 check (`scripts/fit_sector86.py`) is separate
and needs network access; see `T5-SECTOR86-PREREGISTER.md`.

## Differences from the ounce-artifacts copy

The original is `ounce-artifacts/papers/2202.03401/2026-12-11/` (PR #35, commit `8991b04`).

- `scripts/01-composite-compare.py` and `scripts/02-per-reference.py` differ in file
  paths only: the originals point at the author's temporary folder (01) or `perref/`
  (02), these point at `data/`. Their SHA-256 values therefore differ. Original 01:
  `ee7afedc523276e2bf65f73d5b8d82f54ce3cd5609320790f997542cb5ff6168`; original 02:
  `499db3a79d7efef47860da6ef5155acbc6894aeb847ffd82777171b0ddae6429`.
- The original manifest also lists `tt/tt-master/3_database/table3.csv`. It is not
  copied here: it is byte-identical to `data/table3.csv`, so the entry was dropped.
- This README has been edited since, and `MANIFEST.txt` was regenerated from the
  files in this folder.
