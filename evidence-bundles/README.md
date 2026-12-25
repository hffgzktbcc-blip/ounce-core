# Public Evidence Bundles

This directory contains public evidence bundles for paper receipts verified by ounce-core.

## 2202.03401 - Ephemerides of Ivshina & Winn (2022)

**File:** `2202.03401-evidence-bundle.zip` (1,255,002 bytes, about 1.2 MB)
**SHA-256:** `7c76be1e1fa9b3a1c3349f41e7a3fe87e6984e36f9da7870841822b658444a59`

### Download, check, run

One command, from the top of a checkout of this repository:

```bash
bash evidence-bundles/cold-check.sh
```

It checks the zip's SHA-256 against the pin above, unzips it into a fresh
temporary folder, runs the bundle's `verify.sh` there, and runs a negative
control on one byte of a tampered input table that must fail (a check that
cannot fail is not a check). Exit codes: 0 = everything passed and the
control failed as it must, 1 = a check or the control did not behave,
2 = nothing failed but a step could not be checked (for example
numpy/scipy missing for the Sector 86 control).

The same command in a fresh container. The check itself runs with no
network; only the image build fetches numpy and scipy:

```bash
docker build -f evidence-bundles/Dockerfile -t tess-cold-check .
docker run --rm --network none tess-cold-check
```

The manual steps, if you want to see each part:

```bash
shasum -a 256 2202.03401-evidence-bundle.zip   # compare with the SHA-256 above; Linux spelling: sha256sum 2202.03401-evidence-bundle.zip
unzip 2202.03401-evidence-bundle.zip
bash verify.sh                                 # run from the unzipped folder
```

`verify.sh` prints PASS, FAIL or COULD NOT CHECK per step and a final
count line. Exit 0 means every step passed, 1 means a step failed, and
2 means nothing failed but something could not be checked here.
It runs the two SHA-256 manifests (44 files, then 36 files), the
`check.py` hash and output hash, the sweep, the three
archive-crosscheck scripts, the Sector 86 control, and
`rerun.sh --control`. It needs no network: `check.py` and `sweep.py`
run against the bundled `archive-crosscheck/data` tables.
Expected run times: `verify.sh` about a minute; `check.py` about 10 s
offline (see below); the sweep about 30-50 s.
The two Sector 86 scripts need numpy and scipy already installed
(the full fit also needs lightkurve and astropy; `verify.sh` installs
nothing). When numpy or scipy is missing, `verify.sh` reports
COULD NOT CHECK for the Sector 86 control.

### Contents

The zip contains the 42 tracked files under
`docs/science/paper-receipts/2202.03401/` (including
`EVIDENCE_BUNDLE_MANIFEST.txt`), plus `README.txt` and `verify.sh` at
the zip root. In the receipt folder:

- **RECEIPT.md** - Main receipt documenting machine check (emulator vs chip), science checks (refit and observations), and rerun evidence
- **SWEEP.md** - Sensitivity sweep rules and results (written before first run)
- **sweep.py** - Sensitivity sweep script (standard library only)
- **sweep.txt** - Full sweep output
- **check.py** - Verification script that reproduces the paper's numbers
- **rerun.sh** - One-command rerun script with negative controls
- **CLAIMS.md** - Per-claim results table
- **archive-crosscheck/** - Independent cross-check against NASA Exoplanet Archive and authors' release
  - Data files: `table3.csv`, `table4.csv`, `pscomppars-2026-12-11.csv`, per-reference CSVs
  - Scripts and results for composite, per-reference, and observations checks
  - Sector 86 TESS control
- **EVIDENCE_BUNDLE_MANIFEST.txt** - SHA-256 for the other 44 receipt files

Rebuild the zip byte-for-byte from a checkout of this repository
(standard library only; entries are stored, not compressed, so the
bytes do not depend on a zlib version):

```bash
python3 evidence-bundles/build.py
python3 evidence-bundles/build.py --check   # rebuild in memory; exit 1 if it differs
```

### Verification (manual steps, inside the receipt folder)

```bash
unzip 2202.03401-evidence-bundle.zip
cd docs/science/paper-receipts/2202.03401
shasum -a 256 -c EVIDENCE_BUNDLE_MANIFEST.txt   # Linux spelling: sha256sum -c ...
python3 -I check.py archive-crosscheck/data > out.txt
shasum -a 256 check.py out.txt                  # Linux spelling: sha256sum ...
# check.py SHA-256: 8ba11dc63c172681fcd254ff11aa269ae0a616c641e98dc67d84d4d12d879286
# output SHA-256:  febec7dc66598b96f30bc6c4a4389e21e64c23345dcca6181cdc43a9ceb93c96
python3 -I sweep.py | diff - sweep.txt
bash rerun.sh --control
```

The main way to run `check.py` is the offline form above,
`python3 -I check.py archive-crosscheck/data` (about 10 s, no
download). Running `check.py` with no folder argument instead
downloads 27 MB from Zenodo; the output hash is the same either way
because the tables match by hash. Offline, the no-argument form stops
with a `URLError` traceback and exit 1, so use the offline form or the
one command at the top.
The sweep takes about 30-50 s; `diff` printing nothing means it
matched `sweep.txt`.
`bash rerun.sh --control` only tests the hash-comparison logic in
`rerun.sh`; it does not rerun `check.py` or the sweep.

### What this bundle cannot check

- The machine check (emulator vs chip) is a record in `RECEIPT.md`
  only. The bundle contains no emulator, so `verify.sh` cannot re-run it.
- The two Sector 86 scripts need numpy and scipy
  (`sector86_control.py` needs numpy and scipy; the full fit in
  `fit_sector86.py` also needs lightkurve and astropy). The full fit
  also needs the raw MAST download; the bundled control only refits a
  saved window. `verify.sh` reports COULD NOT CHECK for the control
  when numpy or scipy is missing.
- Light-curve detrending was not checked; the checks start from the
  released mid-transit times.

### Known issue: the TrES-2 A "no observation exists" line is a spelling mismatch

The receipt says TrES-2 A has "no observation exists" and "fewer than 2
distinct transits" (`RECEIPT.md` line 287, and the "1" in the tallies).
That comes from a name mismatch, not from missing data: `table3.csv`
spells the planet `TrES-2 A` (with a space) and `table4.csv` spells it
`TrES-2A` (no space). `check.py` joins the two tables on the exact
name, so it found 0 observation rows. `table4.csv` holds 136 `TrES-2A`
rows (lines 3569 onward); `table3.csv` line 198 says N = 135.

Checked 20 Dec 2026 with a throwaway calculation (not part of the
bundle; `check.py` and the pinned files are unchanged): joining the two
spellings and applying the receipt's own criterion (nearest cycle of the
claimed P and T0, dof = N - 2, match when chi2 <= dof + 3*sqrt(2*dof))
gives chi2 692.8 on dof 134 against a limit of 183.1, so TrES-2 A would
read "does not match within reported errors", not "no observation
exists". The refit column for that row was not recomputed. The
receipt is left as published, because its files are hash-pinned and a
receipt is not edited silently; the fix (normalise the name in
`check.py`, regenerate the outputs and the pins, disclose the change) is
a separate, owner-visible change.

### Results Summary

| Check | Result |
|-------|--------|
| Machine Check (emulator vs chip) | All three engines match the chip (Tier-3, Tier-4, interpreter) |
| Science Check: refit | 247/324 rows pass all marks; 67 more pass P/T0 only; 10 pass neither all marks nor P/T0 only (they miss P or T0 too) |
| Science Check: observations | 218/382 match; 102 don't match (98 have sigma0>0); 61 CNC; 1 has no observation (a spelling mismatch, see Known issue above) |
| Sensitivity Sweep: P/T0 predict 2030 transit | 291/324 survive all methods; 33 depend on method; 0 fail all |
| Sensitivity Sweep: period changes | WASP-12, WASP-4 survive all 16 readings; 8 depend on method |
| Controls (no period change) | 0/200 trials detected (limit 10): **passed** |
| Controls (sign negated) | 0 planets survive: **passed** |
| Detrending | Could not check (starts from released mid-times) |

### Leads from Sweep

- **S1, TrES-3:** One released time (epoch 1308) is 0.575 d from ephemeris, moves 2030 prediction by 15.1 sigma (20.8 min)
- **S2, WASP-4:** Detection needs authors' TESS times (47/122); without them -5.67 ± 2.60 ms/yr
- **S3, eight method-dependent planets:** Each needs specific sources named in sweep.txt

### Date

Bundle created: 2026-12-15
Based on: ounce-core main branch at 75da4bf0803849ea37486432905555a3ccc5a7e5