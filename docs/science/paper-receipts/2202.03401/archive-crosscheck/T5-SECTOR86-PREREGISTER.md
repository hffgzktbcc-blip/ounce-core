# T5 pre-registration: Sector 86 prospective check for XO-3 b

Written 2026-12-12, BEFORE downloading or fitting any Sector 86 data. Fixed per the
pre-registration rule: tolerance, target, sector, cadence, method and decision rule are
set now; the Sector 86 fit has not been seen.

## Target

- Planet: XO-3 b (TIC 8400842; MAST suggested TIC 185483304 returned 0 rows)
- Sector: 86 (TESS, 2024; SPOC light curves confirmed available via MAST search)
- Cadence: SPOC 120 s (same as the Sector 19 check in `2026-12-12/fit_xo3.py`)

## Paper ephemeris (from table3.csv, Ivshina & Winn 2022)

- P = 3.191524 d, sigma_P = 1e-6 d
- T0 = 2454178.58918 BJD_TDB, sigma_T0 = 0.00071 d

## Method (same as Sector 19 check, fit_xo3.py)

1. Query MAST for XO-3 SPOC TESS light curves; select Sector 86, 120 s cadence
2. Download PDCSAP_FLUX, remove NaNs, median-normalise
3. Convert BTJD -> BJD_TDB (+2457000)
4. Choose the transit cycle n with best coverage in a ±0.6 d window around the sector
   midpoint, per the paper ephemeris
5. Trapezoid fit (scipy least_squares, linear local baseline) on unflattened flux in the
   ±0.6 d window; initial t0 at the paper prediction, bounds ±0.2 d
6. Propagate fitted t0 to BJD_TDB; compute cycle n_check = round((t0_fit - T0_paper) / P)

## Decision rule (fixed now)

- Predicted time: T_pred = T0_paper + n_check * P_paper
- Prediction error: sigma_pred = sqrt(sigma_T0² + (n_check * sigma_P)²)
- Combined error: sigma_comb = sqrt(sigma_fit² + sigma_pred²)
- Difference: diff = t0_fit - T_pred
- **Match if |diff| / sigma_comb <= 3, else mismatch**
- Report: diff in seconds, sigma_comb in seconds, diff/sigma_comma, n_check, sector, cadence

## What this tests (T5 prospective prediction)

A raw TESS Sector 86 transit time (independent of the paper's fit) is consistent with the
2022 ephemeris extrapolated ~n cycles. This is prospective: Sector 86 was identified as
available but never fitted before this check.

## Not a TTV test

A single sector's transit times cannot measure period change or TTVs. This is a
consistency check of the paper's ephemeris against new data, same structure as the Sector 19
T4 check (RESULT.md 2026-12-12: −0.47σ, consistent).

## Rerun command

From `docs/paper-receipts/2202.03401/archive-crosscheck/` (or wherever the Sector 86 script
lives):

    python3 scripts/fit_sector86.py   # needs network access to MAST

## Note added 2026-12-14: git cannot show this came first

This file, `scripts/fit_sector86.py` and `sector86_result.json` were all added in the same
commit (`e5193c5d`, 2026-12-13). The statement above that it was written before the Sector 86
data was downloaded or fitted is the author's account only; the repository history cannot
confirm it. Read the Sector 86 result as a check with a stated rule, not as a proven
pre-registered prediction. The text above this note is unchanged.
