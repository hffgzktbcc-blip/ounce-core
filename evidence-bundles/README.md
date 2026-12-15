# Public Evidence Bundles

This directory contains public evidence bundles for paper receipts verified by ounce-core.

## 2202.03401 - Ephemerides of Ivshina & Winn (2022)

**File:** `2202.03401-evidence-bundle.zip` (1,241,569 bytes, about 1.2 MB)
**SHA-256:** `69fd0225b4a3461afaf46f7887a31a979e874ccac04d573c8ce324dc2740e179`

### Download, check, run

```bash
shasum -a 256 2202.03401-evidence-bundle.zip   # compare with the SHA-256 above
unzip 2202.03401-evidence-bundle.zip
bash verify.sh                                 # run from the unzipped folder
```

`verify.sh` prints PASS, FAIL or COULD NOT CHECK per step and a final
count line. Exit 0 means every step passed, 1 means a step failed, and
2 means nothing failed but something could not be checked here.
It runs the two SHA-256 manifests (41 files, then 33 files), the
`check.py` hash and output hash, the sweep, the three
archive-crosscheck scripts, the Sector 86 control (needs numpy and
scipy already installed; it installs nothing), and
`rerun.sh --control`. It needs no network: `check.py` and `sweep.py`
run against the bundled `archive-crosscheck/data` tables. Allow about
a minute.

### Contents

The zip contains the 42 tracked files under
`docs/paper-receipts/2202.03401/` (including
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
- **EVIDENCE_BUNDLE_MANIFEST.txt** - SHA-256 for the other 41 receipt files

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
cd docs/paper-receipts/2202.03401
shasum -a 256 -c EVIDENCE_BUNDLE_MANIFEST.txt
python3 -I check.py archive-crosscheck/data > out.txt
shasum -a 256 check.py out.txt
# check.py SHA-256: 8ba11dc63c172681fcd254ff11aa269ae0a616c641e98dc67d84d4d12d879286
# output SHA-256:  febec7dc66598b96f30bc6c4a4389e21e64c23345dcca6181cdc43a9ceb93c96
python3 -I sweep.py | diff - sweep.txt
bash rerun.sh --control
```

Running `check.py` with no folder argument downloads the paper's
release tables from Zenodo instead of using the bundled copies; the
output hash is the same either way because the tables match by hash.

### What this bundle cannot check

- The machine check (emulator vs chip) is a record in `RECEIPT.md`
  only. The bundle contains no emulator, so `verify.sh` cannot re-run it.
- The full Sector 86 fit needs the raw MAST download and lightkurve.
  The bundled control only refits a saved window.
- Light-curve detrending was not checked; the checks start from the
  released mid-transit times.

### Results Summary

| Check | Result |
|-------|--------|
| Machine Check (emulator vs chip) | All three engines match the chip (Tier-3, Tier-4, interpreter) |
| Science Check: refit | 247/324 rows pass all marks; 67 more pass P/T0 only |
| Science Check: observations | 218/382 match; 102 don't match (98 have sigma0>0); 61 CNC |
| Sensitivity Sweep: P/T0 predict 2030 transit | 291/324 survive all methods; 33 depend on method; 0 fail all |
| Sensitivity Sweep: period changes | WASP-12, WASP-4 survive all 16 readings; 8 depend on method |
| Controls (no period change) | 0/200 trials detected (limit 10): **passed** |
| Controls (sign negated) | 0 planets survive: **passed** |
| Detrending | Could not check (starts from released mid-times) |

### Leads from Sweep

- **S1, TrES-3:** One released time (epoch 1308) is 0.575 d from ephemeris, moves 2030 prediction by 15σ (21 min)
- **S2, WASP-4:** Detection needs authors' TESS times (47/122); without them -5.67 ± 2.60 ms/yr
- **S3, eight method-dependent planets:** Each needs specific sources named in sweep.txt

### Date

Bundle created: 2026-12-15
Based on: ounce-core main branch at 75da4bf0803849ea37486432905555a3ccc5a7e5