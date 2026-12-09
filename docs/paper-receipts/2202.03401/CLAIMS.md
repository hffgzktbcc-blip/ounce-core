# Claims under check: transit ephemerides of hot Jupiters

Paper: E. S. Ivshina and J. N. Winn, "TESS Transit Timing of Hundreds of Hot Jupiters"
(2022), arXiv [2202.03401](https://arxiv.org/abs/2202.03401), CC BY 4.0.
PDF read for this check: SHA-256 `c07047683b2edb7b431b2b54f487519f43660cb2329fa624254f3b531bf68fc7`
(page numbers below are this PDF's).

Data: the authors' release, Zenodo [10.5281/zenodo.5904270](https://doi.org/10.5281/zenodo.5904270),
CC BY 4.0, `tt-master.zip` SHA-256 `e61dd108cd8138c004d6b1dc998a694e05e915bf9828b6e7c315b7aefadd6453`.

| File in the zip (`tt-master/3_database/`) | Holds | SHA-256 |
| --- | --- | --- |
| `table3.csv` | the claimed ephemerides | `368335b7355a007088a7853badcdb324a925408596b2ae3c2d90c847f1732fa4` |
| `table4.csv` | measured mid-transit times (new TESS and literature) | `1660b204ffb06f3d56f9260c5b9f65fbb1cb0b8e58d3cd7c0aa6062554b8231c` |

We read the release's CSV copies, not the journal's machine-readable tables.

## Why this paper

The paper first suggested, arXiv 2612.00701v1, exists but is a tutorial review (S. Blunt). We found
no fitted orbit with errors in the parts read (its HTML, partly summarised), and its code is promised
"upon acceptance". This one has numeric orbit claims, the measurements they were fitted to, public
code and a licence that allows a copy. The released code fits light curves; it does not contain the
ephemeris fit, so that fit is rebuilt here from the paper's text.

## What the paper states

| Id | Claim | Where |
| --- | --- | --- |
| C1 | 8,667 transit times for 382 planets | p. 1, p. 5 |
| C2 | median number of transit times per planet is 16 | p. 6 |
| C3 | per planet: N, chi², sigma0, P, its error, T0, its error | p. 9, "Ephemerides" table (full table machine-readable only) |
| C4 | printed sample row CoRoT-01: 67, 63.83, 0, 1.508968772, 8.3e-8, 2456268.99119, 0.00011 | p. 9 |
| C5 | period changes dP/dt (ms/yr): WASP-12 -30.27±1.11, WASP-4 -5.81±1.58, WASP-45 -262.57±28.35, CoRoT-2 -103.76±6.33, TrES-1 -18.36±3.73, TrES-5 -17.47±3.79 | p. 10 |
| C6 | WASP-161 -15.5±0.35 **s**/yr, WASP-99 -305.85±104.98, WASP-19 -3.54±1.18, XO-3 -182.08±12.96 ms/yr | p. 11 |

Method as stated (constant-period section, "Long-term period changes"; pp. 7-11):

- T_n = T0 + nP by least squares; reference transit near the median of the observed times.
- sigma0 is added in quadrature when chi² > N_dof, set so that chi² = N_dof. chi² in the table is the
  value with sigma0 = 0. P and T0 come from the fit with sigma0.
- A repeat fit with a 0.0003 d minimum error and isolated >5 sigma points given zero weight.
- WASP-161 and XO-6: ephemeris from TESS data only. HAT-P-19: one outlier (2458699.53657) dropped.
- Period change: T_n = T0 + nP + n²/(2P) · dP/dt. **As printed this is not dimensionally consistent**;
  the usual form is n² P/2 · dP/dt. Both are tried.

## Pass marks (written before the first run)

C1, C2: exact.

C3, per planet whose reference is "This work". All seven must pass under one reading:

| Quantity | Passes if the difference is at most |
| --- | --- |
| N | 0 |
| chi² | max(0.01, 1 % of claim) |
| sigma0 | max(0.00001 d, 5 % of claim) |
| P, T0 | max(half the last printed digit, 0.1 of the claimed error) |
| error of P, error of T0 | max(half the last printed digit, 10 % of claim) |

C4: the printed row equals the release row.

C5, C6: value within max(0.5 of the claimed error, 0.01 ms/yr) **and** error within 10 %.

Observations: the claimed P and T0, not refitted, against the measured times with their reported
errors. **matches observations** if chi² <= N_dof + 3·sqrt(2·N_dof), N_dof = N - 2 (the paper's own
flag threshold, p. 7-8). **does not match within reported errors** otherwise. **no observation exists**
if the release holds no time for the planet. **Could not check** if it holds fewer than 3.

These are the times the ephemerides were fitted to, so a match is not a test of prediction.

## Readings tried

- C3: error floor (none, 0.0003 d) x outliers (kept, >5 sigma dropped one at a time) x error scaling
  (formal covariance, covariance times reduced chi²) = 8 readings.
- C5, C6: the same 8 x sigma0 (not added, added) x equation (usual, as printed) = 32 readings.

Orbit numbers are counted from the claimed T0 and P, so the claimed values choose the cycle count.

## Added after the first run

No pass mark changed. Added: three more readings of C2 (median of the table's N column over all rows
and over the paper's own fits; median of release times over the planets it fitted), and a count of
how many non-matching rows the paper itself gives sigma0 > 0.
