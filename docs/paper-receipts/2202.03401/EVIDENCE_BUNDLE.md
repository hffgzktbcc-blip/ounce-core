# Public evidence bundle: Ivshina & Winn (2022), arXiv 2202.03401

This directory is the public evidence bundle for the paper check of E. S. Ivshina and
J. N. Winn, *TESS Transit Timing of Hundreds of Hot Jupiters* (2022),
[arXiv:2202.03401](https://arxiv.org/abs/2202.03401). The paper is CC BY 4.0. The
released transit-time data used by the receipt are from Zenodo record
[5904270](https://zenodo.org/records/5904270), also CC BY 4.0.

The bundle is a map for investigation, not a verdict. It does not say that the orbits
are correct in nature, and it does not combine the Machine Check with the Science
Check into one green result.

## What is in the bundle

| Evidence | File(s) | What it records |
| --- | --- | --- |
| Main receipt | [RECEIPT.md](RECEIPT.md), [CLAIMS.md](CLAIMS.md) | The claim-level T1-T5 status, pass marks, verdicts, leads and limits. |
| Sensitivity sweep | [SWEEP.md](SWEEP.md), `sweep.py`, `sweep.txt` | Which results survive 8 or 16 documented method readings, plus two controls. |
| Native and emulated reruns | [RECEIPT.md](RECEIPT.md#rerun-it), `rerun.sh`, `check.py` | The output pin, real-chip and emulated runs, and the negative control for the output comparison. |
| Archive cross-check | [archive-crosscheck/](archive-crosscheck/) | 342 matched archive rows, 324 agree within 3 sigma and 18 disagree, the ephemeris-versus-refit conflict, and the separate Sector 86 preregistration. |
| Hash inventory | [EVIDENCE_BUNDLE_MANIFEST.txt](EVIDENCE_BUNDLE_MANIFEST.txt), `verify_bundle.py` | A SHA-256 pin for every other file in this directory. The verifier is read-only. |

The paper PDF, the Zenodo zip and the emulated Ubuntu rootfs are not stored in this
repository. Their URLs and available hashes are recorded in `RECEIPT.md` and
`CLAIMS.md`; the rootfs image digest is not recorded, so the emulated command in the
receipt is a template rather than a complete copy-pasteable environment.

## Checks a reader can run

From the repository root:

```sh
# Verify that every bundle file matches its pinned SHA-256 and that none is unlisted.
python3 docs/paper-receipts/2202.03401/verify_bundle.py

# Exercise the verifier's three failure paths: changed, missing, and unlisted files.
python3 -m unittest -v scripts/test_evidence_bundle.py

# Rerun the main receipt. This downloads the pinned 27 MB Zenodo release.
bash docs/paper-receipts/2202.03401/rerun.sh

# Show that the comparison can fail: the recorded output must match, altered copies
# must not.
bash docs/paper-receipts/2202.03401/rerun.sh --control

# Rerun the sensitivity sweep and compare it with the committed output.
python3 -I docs/paper-receipts/2202.03401/sweep.py | diff - docs/paper-receipts/2202.03401/sweep.txt
```

The archive cross-check's own commands and hashes are in
[archive-crosscheck/README.md](archive-crosscheck/README.md).

## What is not checked here

- **Outsider adjudication is not done.** No independent outside scientist has
  adjudicated this bundle. The two other AI reruns mentioned in the archive README
  have no committed code or outputs and are not independent review.
- **The Sector 86 prospective fit was not rerun from this checkout.** Its historical
  result and preregistration are retained and pinned in `archive-crosscheck/`, but the
  fit needs a network download and is not part of the main one-command rerun.
- **Newer archive rows are fitted ephemerides, not new raw transit observations.**
  The 18 disagreements are therefore leads about the published ephemerides, not
  independent confirmations or refutations of the planets' orbits.
- **The paper's ephemeris-fitting code is not in its release.** The receipt rebuilds
  the fit from the paper's text and records every method deviation.

## Current plain-English result

- **Execution replay (T1): yes, for the pinned output.** The recorded 58,165-byte
  output is byte-identical on the Apple M3 and under the emulator; the pinned AArch64
  Linux runner rerun also matched.
- **Numerical reproduction (T2): no, as a single all-row result.** 247 of 324 refitted
  rows pass all seven marks under at least one reading; no single reading passes all
  rows. The claimed ephemerides match the released times for 218 of 382 rows, do not
  match within the reported errors for 102, could not be checked for 61, and have no
  observation for 1.
- **Robustness (T3): mixed.** 291 of 324 rows survive all eight readings and 33
  depend on the method. Two of ten period changes survive all 16 readings; the other
  eight depend on the method. Both sweep controls passed.
- **Independent data (T4): could not check as raw-observation confirmation.** The
  archive comparison uses newer fitted ephemerides, not new raw observations.
- **Prospective prediction (T5): could not check from this checkout.** The Sector 86
  rule and historical result are retained, but that fit was not rerun here.

Exact counts, definitions and limitations live in `RECEIPT.md`, `CLAIMS.md`,
`SWEEP.md` and `archive-crosscheck/RESULTS.md`. Every mismatch remains visible as a
lead rather than being filtered out.
