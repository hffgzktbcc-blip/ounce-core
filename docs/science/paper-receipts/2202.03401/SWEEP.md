# Sensitivity sweep: do the conclusions survive other method choices? (2202.03401)

This is the robustness check (T3) for the [receipt](RECEIPT.md). The receipt asks "do the paper's
numbers come out?". This asks "do its conclusions still hold if the fit is done another reasonable
way?". It does not ask whether the orbits are right in nature.

## Rules (written before the sweep was first run)

The receipt's base results were already known when these were written (C3 counts, and the closest
reading for each period change). The sweep's spread, the leave-one-out results and the controls were
not. The commit that adds these rules comes before the commit that adds `sweep.py`.

Inputs: the pinned `table3.csv` and `table4.csv` (hashes checked by `check.py`, which is not edited).

### Choices swept

| Choice | Values | Where it comes from |
| --- | --- | --- |
| Error floor | none, 0.0003 d | the paper's repeat fit |
| Outliers | kept, >5 sigma dropped | the paper's repeat fit |
| Extra scatter sigma0 | added when chi2 > dof, not added | the paper adds it; leaving it out is the plain fit |
| Error bars | formal, scaled by sqrt(reduced chi2) | common practice; the paper does not say |

The period-change equation is not swept: the usual form is used. The form printed in the paper is
dimensionally inconsistent and reproduced none of the ten values (see the receipt).

### Conclusion A: a period is changing (ten planets, C5 and C6; 16 readings each)

- **direction holds**: the refitted dP/dt has the claimed sign.
- **detected**: the sign holds and |dP/dt| is at least 3 times its error.
- A planet **survives** if it is detected in all 16 readings, **depends on method** if in some,
  **does not survive** if in none.
- The paper's own figures for WASP-99 (2.9 sigma) sit just under this line.

### Conclusion B: the published P and T0 predict transits (324 rows the paper fitted; 8 readings)

Error bars do not move a fitted value, so scaled errors are left out here.

- Predict the mid-time of the transit nearest 2030-01-01 (BJD 2462502.5) from the claimed P, T0 and
  from the refit.
- The claimed 1 sigma at that transit is sqrt(eT0^2 + (n*eP)^2).
- A row **survives** if the two predictions differ by at most that in all readings, **depends on
  method** if in some, **does not survive** if in none.

### Leave one source out (conclusion A; reported separately, a data choice and not a method choice)

With the paper's main fit (no floor, no clipping, sigma0 added, formal errors), drop all times from
one source (column 7 of `table4.csv`) at a time. Name every source whose removal turns "detected"
into not detected. A planet that was not detected to begin with is reported as such.

### Controls (the sweep must be able to fail)

1. **No period change:** for each of the ten planets, keep the real epochs and errors but replace the
   times with a constant period plus random scatter of size sqrt(error^2 + sigma0^2), seeds 0-19
   (200 trials). The control **passes** if at most 10 trials (5 %) are detected in all 16 readings.
2. **Wrong sign:** with every claimed dP/dt negated, **no** planet may survive.

If either control fails, conclusion A is reported as undetermined.

### Not covered

**Detrending is not swept.** The mid-times come from light curves that were detrended before timing;
this check starts from the released mid-times. It is `could_not_check`.

## Results (first run 2026-12-14)

Everything above this heading is unchanged since before the run. Full output: [sweep.txt](sweep.txt).

| Question | Answer |
| --- | --- |
| Do the published P and T0 predict the 2030 transit? | **Mostly yes.** 291 of 324 rows in all 8 readings, 33 depend on method, 0 fail in all. |
| Is the period changing: WASP-12, WASP-4? | **Yes under all 16 readings.** |
| Is the period changing: WASP-45, CoRoT-2, TrES-1, TrES-5, WASP-161, WASP-99, WASP-19, XO-3? | **Depends on method.** The sign holds in all 16 readings; 3 sigma does not. |
| Does any single source carry a detection? (added after the first run) | **Yes, for 8 planets.** With the fit closest to the paper's, only WASP-12 stays detected whichever source is dropped; WASP-99 is under 3 sigma with all of them. |
| Control: no period change | passed: 0 of 200 trials detected in all 16 readings (limit 10) |
| Control: claimed sign negated | passed: 0 planets survive |
| Detrending of the light curves | **Could not check.** |

"Depends on method" does not mean the change is false. It means the reader has to accept a
particular choice to get a 3 sigma result.

One miss in the rules: they called the fit with sigma0 "the paper's main fit". That is what the
paper does for constant periods, but its ten period changes reproduce without sigma0 (see the
receipt). So the leave-one-out run the rules asked for starts with 8 of 10 planets already
undetected. It is kept in `sweep.txt`, and the sigma0 split and a second leave-one-out (0.0003 d
floor, no sigma0) were added after the first run and are labelled there.

## Leads

- **S1, TrES-3:** one released time (epoch 1308, BJD 2458533.47377, from 2021AJ....162...18S) is
  0.575 d from the ephemeris. With it kept (no clipping), the 2030 prediction moves by up to
  15 claimed sigma (21 min). Source check (2026-12-15): Saha et al.'s Table 8 reports
  `2458533.473769 +0.000382/-0.000400`, which rounds to the released value and uncertainty. All
  four released rows from this source match at their released precision; see the
  [source-table check](archive-crosscheck/README.md#tres-3-source-table-check-s1). The value is
  therefore not a transcription error. State: source checked; the residual's cause remains open.
- **S2, WASP-4:** in the floor-only fit the detection needs the authors' own TESS times (47 of 122);
  without them it is -5.67 +/- 2.60 ms/yr. State: open.
- **S3, the eight method-dependent planets:** for each, `sweep.txt` names the sources the detection
  needs. Next: check those times against their papers. State: open.

## Rerun it

```
python3 -I docs/paper-receipts/2202.03401/sweep.py | diff - docs/paper-receipts/2202.03401/sweep.txt
```

About 25 s on an Apple M3, standard library only, no download. Not run inside ounce-core. Not
independently reviewed.
