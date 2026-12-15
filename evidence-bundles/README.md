# Public Evidence Bundles

This directory contains public evidence bundles for paper receipts verified by ounce-core.

## 2202.03401 - Ephemerides of Ivshina & Winn (2022)

**File:** `2202.03401-evidence-bundle.zip` (335 KB)
**SHA-256:** `497249e8def3ef0166156af0014c6f2fe08f237f7a1c262c115a85c90fbcc7c3`

### Contents

The bundle contains the complete verification package for arXiv:2202.03401:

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

### Verification

```bash
# Verify bundle integrity
shasum -a 256 2202.03401-evidence-bundle.zip

# Extract and run the receipt check
unzip 2202.03401-evidence-bundle.zip
cd docs/paper-receipts/2202.03401
python3 -I check.py > out.txt
shasum -a 256 check.py out.txt
# check.py SHA-256: 8ba11dc63c172681fcd254ff11aa269ae0a616c641e98dc67d84d4d12d879286
# output SHA-256:  febec7dc66598b96f30bc6c4a4389e21e64c23345dcca6181cdc43a9ceb93c96

# Run sensitivity sweep
python3 -I sweep.py | diff - sweep.txt

# Run with negative controls
bash rerun.sh --control
```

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
Based on: ounce-core main branch at aa8a1829 (includes PR #1412 sensitivity sweep, PR #1415 numpy-on-ARM64 check)