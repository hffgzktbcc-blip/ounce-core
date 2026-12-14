# Receipt: ephemerides of Ivshina & Winn (2022), arXiv 2202.03401

| Box | Result |
| --- | --- |
| **Machine Check** | **All three engines match the chip.** Run inside ounce-core (Ubuntu 24.04 arm64 root with Python 3.12), `check.py` printed the same 432 lines (58,165 bytes) as the same script in the same root on a real Apple M3 (Docker arm64) on the plain interpreter, Tier-3 and Tier-4: `cmp` exit 0 each time. Tier-4 (`--features native-jit`): 97,203,503,380 instructions, 4,573 system calls, about 45 min. Plain interpreter: 97,137,321,365 instructions, 4,655 system calls, 81 min. Tier-3: the same counts, 83 min. The instruction and system-call counts differ a little between Tier-4 and the other two (about 0.07% and 82 calls); the output does not, and the reason was not looked into. The engines share one decoder, so this is regression evidence only. Mac and emulator are both ARM64. |
| **Science Check, refit** | 247 of 324 fitted rows pass all seven marks under at least one reading; 67 more pass P and T0 but miss another quantity; 10 miss P or T0 too. No single reading passes all rows (best: 244). |
| **Science Check, observations** | The claimed P and T0 **match observations** for 218 of 382 rows, **do not match within reported errors** for 102 (the paper gives sigma0 > 0, its extra-scatter term, for 98 of them), **Could not check** for 61, **no observation exists** for 1. |
| **Newer observations** | **Could not check.** None were tested. |

These compare numbers with the paper and with the measured times in the authors' own release. The
observations are the ones the ephemerides were fitted to, so a match does not test prediction, and
nothing here says the orbits are right in nature. The mid-times were not re-measured from light curves.

## Per claim

Pass marks and readings are in [CLAIMS.md](CLAIMS.md).
Whether the conclusions survive other method choices is a separate check: [SWEEP.md](SWEEP.md).

| Claim | Result |
| --- | --- |
| C1: 8,667 times, 382 planets | reproduces |
| C2: median 16 times per planet | reproduces only over the planets the paper fitted (a reading added after the first run); over all 382 the median is 14 |
| C3: ephemeris table | per row in the output below |
| C4: printed CoRoT-01 row | does not reproduce: error of T0 is 0.00011 in print, 0.00012 in the release |
| C5, C6: ten period changes | 9 reproduce, each under the usual equation and never under the printed one. WASP-12 does not reproduce under any of 32 readings: closest -30.41 ± 1.28 against -30.27 ± 1.11 ms/yr (value 0.13 of the claimed error away; error bar 15 % larger, limit 10 %) |

The nine that reproduce do not all do so under one reading: the 0.0003 d error floor is needed for
some. The paper does not say per system which choice it used.

## Rerun it

```
python3 -I docs/paper-receipts/2202.03401/check.py > out.txt     # downloads 27 MB from Zenodo
shasum -a 256 docs/paper-receipts/2202.03401/check.py out.txt
```

- Date: 2026-12-08 23:00 SAST. Machine: Apple M3, arm64, macOS 26.6.2, Python 3.9.6, standard library only, about 10 s of computing.
- `check.py` SHA-256: `8ba11dc63c172681fcd254ff11aa269ae0a616c641e98dc67d84d4d12d879286`
- output SHA-256: `febec7dc66598b96f30bc6c4a4389e21e64c23345dcca6181cdc43a9ceb93c96`
- Input SHA-256: the first two lines of the output; the zip's is in CLAIMS.md and checked on download.
- Run twice (once from a local copy of the two CSVs, once downloading): identical output.
- CLAIMS.md SHA-256 before the first run: `4803ca730f3bacb9d2d89961cb9b481189f1cf21087c89ae1283c6c1f42f36d4` (the file has since gained only its last section).

## Pins (2026-12-14)

- PDF SHA-256: `c07047683b2edb7b431b2b54f487519f43660cb2329fa624254f3b531bf68fc7` - downloaded from arXiv on 2026-12-14 and hashed again; it equals the pin in CLAIMS.md. The PDF itself is not stored in the repo.
- `check.py` SHA-256: `8ba11dc63c172681fcd254ff11aa269ae0a616c641e98dc67d84d4d12d879286` - `rerun.sh` refuses to run if the file changes.
- output SHA-256: `febec7dc66598b96f30bc6c4a4389e21e64c23345dcca6181cdc43a9ceb93c96` - the pin `rerun.sh` compares against; the full output above hashes to it.

## Rerun evidence (2026-12-14)

- `bash docs/paper-receipts/2202.03401/rerun.sh` on this Mac (Darwin arm64, Python 3.9.6), fresh download of the Zenodo release: **MATCH, exit 0** - the output is byte-identical to the pin.
- `bash docs/paper-receipts/2202.03401/rerun.sh --control`: **4/4 cases behaved as expected** - the recorded output MATCHes the pin, and a number changed by 50%, a one-word change and a dropped line each come back MISMATCH. A comparison that cannot fail is not a check.
- This run speaks to the Machine Check only (T1: output identity on real arm64 hardware). It does not re-check the Science Check marks (T2-T5), which are per claim above.
- On AArch64 Linux the same rerun is recorded in CI: the `Paper receipt 2202.03401` workflow runs this script on `ubuntu-24.04-arm` on every change to this folder, and run [#49225564143](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/49225564143) (merge of PR #1400, 2026-12-14) printed `host: Linux aarch64  python: Python 3.12.3` and MATCH with the same pin. The 2026-12-09 machine check below is the separate emulator-vs-chip record.

## Machine Check run (2026-12-09)

- ounce-core at `9c6b54f`, `run-elf <root>/usr/bin/python3.12 --cpu=tier4 --root=<root> --deterministic --max-insns=1000000000000 -- -I /work/check.py /work/data`. The two CSVs came from the Zenodo zip (hash as in CLAIMS.md) and were copied into `/work/data` first, because ounce-core has no network.
- Reference: `python3 -I check.py` in the same root under Docker linux/arm64 on the M3. Same output hash as the macOS Python 3.9.6 run above.
- Plain interpreter and Tier-3 (run later the same day, same `9c6b54f` build, same root, `--cpu=interpreter` and `--cpu=tier3`, one run each, a busy Mac): both finished with exit 0 and printed the same 432 lines (58,165 bytes) as the M3 reference (`cmp` exit 0). The Tier-4 line above is from the earlier run.
- The guest asked for `epoll` once; ounce-core returned `ENOSYS` and Python carried on.

## Limits of this check

- The paper's ephemeris-fitting code is not in its release; the fit here is rebuilt from its text.
- "Isolated" outliers is read as: drop the worst point while it is over 5 sigma.
- The claimed T0 and P choose the cycle count of each measured time.
- Times labelled plain BJD are used as BJD TDB, as the paper says it did.
- Not independently reviewed.

## Full output

```
input table3.csv sha256 368335b7355a007088a7853badcdb324a925408596b2ae3c2d90c847f1732fa4
input table4.csv sha256 1660b204ffb06f3d56f9260c5b9f65fbb1cb0b8e58d3cd7c0aa6062554b8231c

== C1, C2: counts ==
C1 times: claim 8667, release rows 8667 (unusable: 0): reproduces
C1 planets: claim 382, names in table4 382, rows in table3 382: reproduces
C2 median times per planet: claim 16, release 14.0: does not reproduce
C2 added reading (N column, all rows of table3): 14.0: does not reproduce
C2 added reading (N column, rows fitted by the paper): 16.0: reproduces
C2 added reading (release times, planets fitted by the paper): 16: reproduces

== C4: printed sample row against the release ==
differences (quantity, printed, release): [('eT0', '0.00011', '0.00012')] -> does not reproduce

== C3: ephemerides, refitted. Readings are index:Floor,Clip,Scaled errors ==
== and the claimed P, T0 against the observations ==
CoRoT-01 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 69.4, dof 65)
CoRoT-02 | fit: does not reproduce under any of 8; closest 4:F-- misses N+sigma0+P+eP+T0+eT0 (N 118, chi2 2451.57, s0 0.00260, dP -0.50 eP, dT0 -0.13 eT0) | claim vs data: does not match within reported errors (chi2 8539.7, dof 116)
CoRoT-05 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 8.7, dof 32)
CoRoT-06 | fit: does not reproduce under any of 8; closest 0:--- misses chi2+sigma0+eP+eT0 (N 6, chi2 33.95, s0 0.00163, dP -0.09 eP, dT0 -0.05 eT0) | claim vs data: does not match within reported errors (chi2 130.8, dof 4)
CoRoT-09 | fit: does not reproduce under any of 8; closest 4:F-- misses eT0 (N 2, chi2 0.00, s0 0.00000, dP -0.00 eP, dT0 +0.00 eT0) | claim vs data: Could not check (2 times)
CoRoT-10 | fit: undetermined (copied from 2010A&A...520A..65B, not a fit by this paper) | claim vs data: Could not check (1 times)
CoRoT-11 | fit: undetermined (copied from 2012A&A...543L...5G, not a fit by this paper) | claim vs data: Could not check (1 times)
CoRoT-14 | fit: undetermined (copied from 2011A&A...528A..97T, not a fit by this paper) | claim vs data: Could not check (1 times)
EPIC_201498078 | fit: does not reproduce under any of 8; closest 0:--- misses chi2 (N 5, chi2 5.91, s0 0.00124, dP -0.01 eP, dT0 -0.01 eT0) | claim vs data: matches observations (chi2 6.5, dof 3)
EPIC_211442297 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 0.6, dof 2)
HAT-P-01 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 24.0, dof 15)
HAT-P-02 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 16.4, dof 11)
HAT-P-03 | fit: does not reproduce under any of 8; closest 4:F-- misses sigma0 (N 27, chi2 26.25, s0 0.00009, dP +0.01 eP, dT0 -0.03 eT0) | claim vs data: matches observations (chi2 26.4, dof 25)
HAT-P-04 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 26.6, dof 14)
HAT-P-05 | fit: does not reproduce under any of 8; closest 0:--- misses N+chi2+sigma0+P+T0 (N 41, chi2 96.12, s0 0.00057, dP -0.12 eP, dT0 +0.21 eT0) | claim vs data: does not match within reported errors (chi2 96.1, dof 39)
HAT-P-06 | fit: does not reproduce under any of 8; closest 0:--- misses chi2 (N 15, chi2 27.70, s0 0.00065, dP +0.02 eP, dT0 -0.02 eT0) | claim vs data: does not match within reported errors (chi2 28.4, dof 13)
HAT-P-07 | fit: does not reproduce under any of 8; closest 0:--- misses chi2 (N 53, chi2 95.09, s0 0.00070, dP +0.01 eP, dT0 +0.01 eT0) | claim vs data: does not match within reported errors (chi2 96.4, dof 51)
HAT-P-08 | fit: does not reproduce under any of 8; closest 0:--- misses chi2 (N 40, chi2 206.25, s0 0.00244, dP +0.02 eP, dT0 -0.01 eT0) | claim vs data: does not match within reported errors (chi2 219.3, dof 38)
HAT-P-09 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: does not match within reported errors (chi2 40.6, dof 16)
HAT-P-11 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 24.2, dof 16)
HAT-P-12 | fit: reproduces under 4:F--,5:F-S | claim vs data: does not match within reported errors (chi2 423.5, dof 75)
HAT-P-13 | fit: does not reproduce under any of 8; closest 0:--- misses chi2 (N 41, chi2 95.86, s0 0.00187, dP +0.02 eP, dT0 -0.01 eT0) | claim vs data: does not match within reported errors (chi2 100.0, dof 39)
HAT-P-14 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 38.3, dof 22)
HAT-P-15 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 0.0, dof 1)
HAT-P-16 | fit: reproduces under 4:F--,5:F-S | claim vs data: does not match within reported errors (chi2 135.4, dof 32)
HAT-P-17 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 0.8, dof 1)
HAT-P-18 | fit: does not reproduce under any of 8; closest 0:--- misses chi2 (N 12, chi2 22.85, s0 0.00095, dP +0.02 eP, dT0 -0.00 eT0) | claim vs data: matches observations (chi2 23.1, dof 10)
HAT-P-19 | fit: does not reproduce under any of 8; closest 4:F-- misses N+chi2+sigma0 (N 20, chi2 39.85, s0 0.00038, dP -0.01 eP, dT0 -0.01 eT0) | claim vs data: does not match within reported errors (chi2 74.3, dof 18)
HAT-P-20 | fit: reproduces under 4:F--,5:F-S | claim vs data: does not match within reported errors (chi2 215.6, dof 31)
HAT-P-21 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 4.7, dof 4)
HAT-P-22 | fit: does not reproduce under any of 8; closest 4:F-- misses chi2 (N 9, chi2 6.58, s0 0.00000, dP -0.02 eP, dT0 +0.04 eT0) | claim vs data: matches observations (chi2 12.6, dof 7)
HAT-P-23 | fit: reproduces under 4:F--,6:FC- | claim vs data: matches observations (chi2 24.4, dof 36)
HAT-P-24 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 17.3, dof 17)
HAT-P-25 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 41.1, dof 31)
HAT-P-26 | fit: does not reproduce under any of 8; closest 4:F-- misses chi2+sigma0 (N 21, chi2 72.38, s0 0.00084, dP -0.07 eP, dT0 -0.01 eT0) | claim vs data: does not match within reported errors (chi2 4118.5, dof 19)
HAT-P-27 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 8.6, dof 8)
HAT-P-28 | fit: undetermined (copied from 2021ExA...tmp..101K, not a fit by this paper) | claim vs data: Could not check (1 times)
HAT-P-29 | fit: does not reproduce under any of 8; closest 0:--- misses chi2+sigma0 (N 17, chi2 172.22, s0 0.00509, dP -0.01 eP, dT0 +0.01 eT0) | claim vs data: does not match within reported errors (chi2 217.1, dof 15)
HAT-P-30 | fit: does not reproduce under any of 8; closest 0:--- misses chi2+sigma0 (N 21, chi2 191.75, s0 0.00103, dP +0.01 eP, dT0 -0.02 eT0) | claim vs data: does not match within reported errors (chi2 205.9, dof 19)
HAT-P-31 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 20.8, dof 15)
HAT-P-32 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: does not match within reported errors (chi2 75.3, dof 41)
HAT-P-33 | fit: reproduces under 4:F--,5:F-S | claim vs data: does not match within reported errors (chi2 118.3, dof 22)
HAT-P-34 | fit: does not reproduce under any of 8; closest 0:--- misses chi2+sigma0+eP+eT0 (N 15, chi2 243.25, s0 0.00668, dP -0.02 eP, dT0 +0.04 eT0) | claim vs data: does not match within reported errors (chi2 520.8, dof 13)
HAT-P-35 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 28.3, dof 14)
HAT-P-36 | fit: does not reproduce under any of 8; closest 0:--- misses chi2+P+T0 (N 52, chi2 87.06, s0 0.00050, dP +0.12 eP, dT0 -0.26 eT0) | claim vs data: does not match within reported errors (chi2 87.1, dof 50)
HAT-P-37 | fit: does not reproduce under any of 8; closest 0:--- misses chi2 (N 9, chi2 9.69, s0 0.00041, dP -0.02 eP, dT0 -0.02 eT0) | claim vs data: matches observations (chi2 9.8, dof 7)
HAT-P-38 | fit: does not reproduce under any of 8; closest 0:--- misses chi2+sigma0+eP+T0+eT0 (N 11, chi2 27.30, s0 0.00100, dP +0.07 eP, dT0 +0.13 eT0) | claim vs data: does not match within reported errors (chi2 111.9, dof 9)
HAT-P-39 | fit: undetermined (copied from 2012AJ....144..139H, not a fit by this paper) | claim vs data: Could not check (1 times)
HAT-P-40 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 1.9, dof 3)
HAT-P-41 | fit: undetermined (copied from 2020AJ....159..204W, not a fit by this paper) | claim vs data: Could not check (1 times)
HAT-P-42 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 13.6, dof 11)
HAT-P-43 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 24.8, dof 19)
HAT-P-44 | fit: does not reproduce under any of 8; closest 0:--- misses chi2 (N 18, chi2 28.07, s0 0.00085, dP -0.03 eP, dT0 +0.02 eT0) | claim vs data: matches observations (chi2 29.8, dof 16)
HAT-P-45 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 3.8, dof 5)
HAT-P-46 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 0.2, dof 3)
HAT-P-47 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 0.8, dof 3)
HAT-P-48 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 0.1, dof 3)
HAT-P-49 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 13.7, dof 15)
HAT-P-50 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 10.6, dof 13)
HAT-P-51 | fit: undetermined (copied from 2015AJ....150..168H, not a fit by this paper) | claim vs data: Could not check (1 times)
HAT-P-52 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 18.8, dof 23)
HAT-P-53 | fit: undetermined (copied from 2021ExA...tmp..101K, not a fit by this paper) | claim vs data: Could not check (1 times)
HAT-P-54 | fit: does not reproduce under any of 8; closest 0:--- misses chi2 (N 11, chi2 85.81, s0 0.00128, dP -0.02 eP, dT0 -0.00 eT0) | claim vs data: does not match within reported errors (chi2 88.2, dof 9)
HAT-P-55 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 11.9, dof 11)
HAT-P-56 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 1.6, dof 7)
HAT-P-57 | fit: undetermined (copied from 2015AJ....150..197H, not a fit by this paper) | claim vs data: Could not check (1 times)
HAT-P-58 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 0.9, dof 4)
HAT-P-59 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 90.1, dof 65)
HAT-P-60 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 4.3, dof 3)
HAT-P-61 | fit: undetermined (copied from 2021AJ....162....7B, not a fit by this paper) | claim vs data: Could not check (1 times)
HAT-P-62 | fit: undetermined (copied from 2021AJ....162....7B, not a fit by this paper) | claim vs data: Could not check (1 times)
HAT-P-63 | fit: undetermined (copied from 2021AJ....162....7B, not a fit by this paper) | claim vs data: Could not check (1 times)
HAT-P-64 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 10.8, dof 10)
HAT-P-65 | fit: undetermined (copied from 2016AJ....152..182H, not a fit by this paper) | claim vs data: Could not check (1 times)
HAT-P-66 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 3.1, dof 7)
HAT-P-67 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 19.0, dof 9)
HAT-P-69 | fit: reproduces under 0:---,1:--S,4:F--,5:F-S | claim vs data: does not match within reported errors (chi2 62.8, dof 8)
HAT-P-70 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 9.0, dof 16)
HATS-01 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 17.3, dof 11)
HATS-02 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 41.8, dof 30)
HATS-03 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 6.6, dof 6)
HATS-04 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 16.4, dof 18)
HATS-05 | fit: reproduces under 4:F--,6:FC- | claim vs data: matches observations (chi2 4.9, dof 9)
HATS-06 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 23.8, dof 19)
HATS-07 | fit: undetermined (copied from 2015ApJ...813..111B, not a fit by this paper) | claim vs data: Could not check (1 times)
HATS-09 | fit: undetermined (copied from 2018AJ....155..119B, not a fit by this paper) | claim vs data: Could not check (1 times)
HATS-10 | fit: undetermined (copied from 2015AJ....150...33B, not a fit by this paper) | claim vs data: Could not check (1 times)
HATS-11 | fit: undetermined (copied from 2018AJ....155..119B, not a fit by this paper) | claim vs data: Could not check (1 times)
HATS-12 | fit: undetermined (copied from 2018AJ....155..119B, not a fit by this paper) | claim vs data: Could not check (1 times)
HATS-13 | fit: reproduces under 0:---,2:-C-,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 10.9, dof 13)
HATS-14 | fit: reproduces under 0:---,2:-C-,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 13.2, dof 16)
HATS-15 | fit: undetermined (copied from 2016PASP..128g4401C, not a fit by this paper) | claim vs data: Could not check (1 times)
HATS-16 | fit: does not reproduce under any of 8; closest 0:--- misses chi2 (N 19, chi2 41.77, s0 0.00325, dP -0.00 eP, dT0 +0.00 eT0) | claim vs data: does not match within reported errors (chi2 42.8, dof 17)
HATS-17 | fit: does not reproduce under any of 8; closest 0:--- misses chi2 (N 5, chi2 6.57, s0 0.00258, dP -0.01 eP, dT0 +0.02 eT0) | claim vs data: matches observations (chi2 6.7, dof 3)
HATS-18 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 54.0, dof 50)
HATS-19 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 6.3, dof 12)
HATS-20 | fit: undetermined (copied from 2016arXiv160700322B, not a fit by this paper) | claim vs data: Could not check (1 times)
HATS-21 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 13.8, dof 7)
HATS-22 | fit: reproduces under 4:F--,6:FC- | claim vs data: matches observations (chi2 4.2, dof 7)
HATS-23 | fit: undetermined (copied from 2017MNRAS.468..835B, not a fit by this paper) | claim vs data: Could not check (1 times)
HATS-24 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: does not match within reported errors (chi2 95.4, dof 40)
HATS-25 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 7.2, dof 7)
HATS-26 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 16.8, dof 16)
HATS-27 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 6.5, dof 11)
HATS-28 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 7.9, dof 7)
HATS-29 | fit: undetermined (copied from 2016AJ....152..108E, not a fit by this paper) | claim vs data: Could not check (1 times)
HATS-30 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 38.3, dof 28)
HATS-31 | fit: undetermined (copied from 2016AJ....152..161D, not a fit by this paper) | claim vs data: Could not check (1 times)
HATS-32 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 16.5, dof 13)
HATS-33 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 28.1, dof 20)
HATS-34 | fit: undetermined (copied from 2021MNRAS.501.5393L, not a fit by this paper) | claim vs data: Could not check (1 times)
HATS-35 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 19.1, dof 12)
HATS-36 | fit: undetermined (copied from 2018AJ....155..119B, not a fit by this paper) | claim vs data: Could not check (1 times)
HATS-37A | fit: undetermined (copied from 2020AJ....160..222J, not a fit by this paper) | claim vs data: Could not check (1 times)
HATS-38 | fit: does not reproduce under any of 8; closest 0:--- misses sigma0 (N 10, chi2 8.01, s0 0.00010, dP -0.01 eP, dT0 +0.00 eT0) | claim vs data: matches observations (chi2 8.0, dof 8)
HATS-39 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 3.6, dof 3)
HATS-40 | fit: undetermined (copied from 2018MNRAS.477.3406B, not a fit by this paper) | claim vs data: Could not check (1 times)
HATS-41 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 8.8, dof 14)
HATS-42 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 15.5, dof 19)
HATS-43 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 16.7, dof 16)
HATS-44 | fit: undetermined (copied from 2018AJ....155..112B, not a fit by this paper) | claim vs data: Could not check (1 times)
HATS-45 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 9.9, dof 14)
HATS-46 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 8.9, dof 12)
HATS-47 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 10.8, dof 9)
HATS-48 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 5.4, dof 14)
HATS-50 | fit: undetermined (copied from 2018AJ....155...79H, not a fit by this paper) | claim vs data: Could not check (1 times)
HATS-51 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 27.8, dof 27)
HATS-52 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 13.4, dof 12)
HATS-53 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 5.8, dof 10)
HATS-54 | fit: undetermined (copied from 2019AJ....158...63E, not a fit by this paper) | claim vs data: Could not check (1 times)
HATS-55 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 2.7, dof 4)
HATS-56 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 1.8, dof 4)
HATS-57 | fit: does not reproduce under any of 8; closest 4:F-- misses chi2 (N 24, chi2 30.39, s0 0.00035, dP -0.02 eP, dT0 +0.03 eT0) | claim vs data: matches observations (chi2 32.5, dof 22)
HATS-58 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 2.9, dof 4)
HATS-59 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 2.3, dof 3)
HATS-60 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 12.9, dof 13)
HATS-61 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 2.5, dof 1)
HATS-62 | fit: undetermined (copied from 2019AJ....157...55H, not a fit by this paper) | claim vs data: Could not check (1 times)
HATS-63 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 11.4, dof 14)
HATS-64 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 4.7, dof 2)
HATS-65 | fit: undetermined (copied from 2019AJ....157...55H, not a fit by this paper) | claim vs data: Could not check (1 times)
HATS-67 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 4.9, dof 12)
HATS-68 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 25.4, dof 22)
HATS-69 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 4.8, dof 9)
HATS-70 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 35.4, dof 23)
HATS-71 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 25.5, dof 23)
HATS-72 | fit: reproduces under 4:F--,6:FC- | claim vs data: matches observations (chi2 1.0, dof 3)
HD_003167c | fit: undetermined (copied from 2017AJ....154..122C, not a fit by this paper) | claim vs data: Could not check (1 times)
HD_017156 | fit: does not reproduce under any of 8; closest 4:F-- misses sigma0 (N 11, chi2 9.55, s0 0.00011, dP +0.03 eP, dT0 -0.00 eT0) | claim vs data: does not match within reported errors (chi2 25.7, dof 9)
HD_097658 | fit: does not reproduce under any of 8; closest 0:--- misses chi2+sigma0+P+T0 (N 18, chi2 33.34, s0 0.00049, dP -0.25 eP, dT0 -0.14 eT0) | claim vs data: does not match within reported errors (chi2 42.4, dof 16)
HD_189733 | fit: reproduces under 4:F--,6:FC- | claim vs data: does not match within reported errors (chi2 105.0, dof 22)
K2-237 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 12.2, dof 8)
KELT-03 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: does not match within reported errors (chi2 60.5, dof 28)
KELT-04 | fit: does not reproduce under any of 8; closest 0:--- misses chi2 (N 19, chi2 115.94, s0 0.00207, dP +0.00 eP, dT0 +0.00 eT0) | claim vs data: does not match within reported errors (chi2 117.4, dof 17)
KELT-06 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: does not match within reported errors (chi2 55.1, dof 17)
KELT-07 | fit: does not reproduce under any of 8; closest 0:--- misses chi2 (N 26, chi2 54.51, s0 0.00049, dP +0.03 eP, dT0 +0.01 eT0) | claim vs data: does not match within reported errors (chi2 56.5, dof 24)
KELT-08 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 13.8, dof 11)
KELT-09 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: does not match within reported errors (chi2 89.3, dof 39)
KELT-10 | fit: does not reproduce under any of 8; closest 0:--- misses chi2+sigma0 (N 8, chi2 21.73, s0 0.00141, dP +0.04 eP, dT0 -0.02 eT0) | claim vs data: does not match within reported errors (chi2 25.7, dof 6)
KELT-11 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 1.7, dof 3)
KELT-15 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 38.8, dof 30)
KELT-16 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 64.7, dof 66)
KELT-17 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 20.4, dof 9)
KELT-18 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 37.9, dof 34)
KELT-19 | fit: does not reproduce under any of 8; closest 0:--- misses chi2 (N 16, chi2 33.31, s0 0.00101, dP -0.00 eP, dT0 -0.01 eT0) | claim vs data: does not match within reported errors (chi2 33.7, dof 14)
KELT-20 | fit: reproduces under 4:F--,5:F-S | claim vs data: does not match within reported errors (chi2 93.0, dof 34)
KELT-21 | fit: does not reproduce under any of 8; closest 0:--- misses chi2 (N 26, chi2 71.98, s0 0.00102, dP +0.02 eP, dT0 -0.01 eT0) | claim vs data: does not match within reported errors (chi2 73.4, dof 24)
KELT-23 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: does not match within reported errors (chi2 112.6, dof 71)
KELT-24 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 39.6, dof 24)
KELT-25 | fit: does not reproduce under any of 8; closest 0:--- misses chi2+sigma0 (N 15, chi2 173.02, s0 0.00152, dP +0.01 eP, dT0 -0.00 eT0) | claim vs data: does not match within reported errors (chi2 188.5, dof 13)
Kepler-448 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: does not match within reported errors (chi2 1193.5, dof 70)
KPS-1 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 25.6, dof 27)
MASCARA-4 | fit: reproduces under 4:F--,6:FC- | claim vs data: matches observations (chi2 18.8, dof 15)
NGTS-01 | fit: undetermined (copied from 2018MNRAS.475.4467B, not a fit by this paper) | claim vs data: Could not check (1 times)
NGTS-02 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: does not match within reported errors (chi2 23.6, dof 8)
NGTS-03A | fit: undetermined (copied from 2018MNRAS.478.4720G, not a fit by this paper) | claim vs data: Could not check (1 times)
NGTS-06 | fit: undetermined (copied from 2019MNRAS.489.4125V, not a fit by this paper) | claim vs data: Could not check (1 times)
NGTS-08 | fit: undetermined (copied from 2020MNRAS.491.2834C, not a fit by this paper) | claim vs data: Could not check (1 times)
NGTS-09 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 7.7, dof 3)
NGTS-10 | fit: undetermined (copied from 2020MNRAS.493..126M, not a fit by this paper) | claim vs data: Could not check (1 times)
NGTS-11b | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 0.8, dof 1)
NGTS-11c | fit: does not reproduce under any of 8; closest 0:--- misses chi2 (N 4, chi2 0.71, s0 0.00000, dP -0.00 eP, dT0 +0.03 eT0) | claim vs data: matches observations (chi2 0.7, dof 2)
NGTS-12 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 1.0, dof 2)
OGLE-TR-056 | fit: does not reproduce under any of 8; closest 0:--- misses chi2 (N 27, chi2 93.56, s0 0.00117, dP +0.01 eP, dT0 +0.00 eT0) | claim vs data: does not match within reported errors (chi2 94.7, dof 25)
OGLE-TR-113 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: does not match within reported errors (chi2 66.7, dof 22)
Qatar-1 | fit: does not reproduce under any of 8; closest 0:--- misses N+chi2+sigma0+P+eP+T0+eT0 (N 179, chi2 2386.32, s0 0.00054, dP -0.97 eP, dT0 +1.13 eT0) | claim vs data: does not match within reported errors (chi2 2624.3, dof 177)
Qatar-10 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: does not match within reported errors (chi2 251.1, dof 186)
Qatar-2 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: does not match within reported errors (chi2 139.4, dof 32)
Qatar-3 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 5.9, dof 5)
Qatar-4 | fit: does not reproduce under any of 8; closest 0:--- misses chi2 (N 16, chi2 25.68, s0 0.00060, dP -0.02 eP, dT0 -0.02 eT0) | claim vs data: matches observations (chi2 25.9, dof 14)
Qatar-5 | fit: does not reproduce under any of 8; closest 0:--- misses chi2+sigma0+P+eP+T0+eT0 (N 13, chi2 34.03, s0 0.00151, dP +0.15 eP, dT0 -0.15 eT0) | claim vs data: does not match within reported errors (chi2 582.2, dof 11)
Qatar-6 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 1.1, dof 4)
Qatar-7 | fit: reproduces under 4:F--,6:FC- | claim vs data: matches observations (chi2 0.3, dof 2)
Qatar-8 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 40.2, dof 32)
Qatar-9 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 21.9, dof 28)
TrES-1 | fit: reproduces under 4:F--,5:F-S | claim vs data: does not match within reported errors (chi2 398.6, dof 59)
TrES-2 A | fit: undetermined (fewer than 2 distinct transits) | claim vs data: no observation exists
TrES-3 | fit: does not reproduce under any of 8; closest 6:FC- misses N+chi2+sigma0+eP+eT0 (N 245, chi2 570.55, s0 0.00055, dP +0.07 eP, dT0 +0.14 eT0) | claim vs data: does not match within reported errors (chi2 2070721.5, dof 247)
TrES-4 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 18.1, dof 26)
TrES-5 | fit: does not reproduce under any of 8; closest 2:-C- misses chi2+sigma0+eP+eT0 (N 72, chi2 174.13, s0 0.00059, dP +0.09 eP, dT0 +0.06 eT0) | claim vs data: does not match within reported errors (chi2 7844.5, dof 71)
WASP-001 | fit: does not reproduce under any of 8; closest 0:--- misses chi2 (N 36, chi2 66.91, s0 0.00117, dP +0.01 eP, dT0 +0.00 eT0) | claim vs data: does not match within reported errors (chi2 70.5, dof 34)
WASP-002 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: does not match within reported errors (chi2 126.2, dof 37)
WASP-003 | fit: reproduces under 4:F--,5:F-S | claim vs data: does not match within reported errors (chi2 264.0, dof 98)
WASP-004 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: does not match within reported errors (chi2 390.2, dof 120)
WASP-005 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: does not match within reported errors (chi2 122.3, dof 61)
WASP-006 | fit: reproduces under 4:F--,6:FC- | claim vs data: matches observations (chi2 32.0, dof 23)
WASP-007 | fit: does not reproduce under any of 8; closest 0:--- misses chi2+sigma0+P+eP+T0+eT0 (N 6, chi2 11.10, s0 0.00080, dP +0.19 eP, dT0 -0.23 eT0) | claim vs data: does not match within reported errors (chi2 21.4, dof 4)
WASP-008 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 0.1, dof 1)
WASP-010 | fit: does not reproduce under any of 8; closest 0:--- misses chi2 (N 41, chi2 114.91, s0 0.00053, dP +0.03 eP, dT0 +0.05 eT0) | claim vs data: does not match within reported errors (chi2 118.7, dof 39)
WASP-011 | fit: reproduces under 4:F--,5:F-S | claim vs data: does not match within reported errors (chi2 80.3, dof 26)
WASP-012 | fit: does not reproduce under any of 8; closest 0:--- misses chi2 (N 147, chi2 725.16, s0 0.00074, dP +0.03 eP, dT0 +0.05 eT0) | claim vs data: does not match within reported errors (chi2 754.4, dof 145)
WASP-013 | fit: does not reproduce under any of 8; closest 0:--- misses chi2 (N 11, chi2 49.36, s0 0.00128, dP -0.00 eP, dT0 -0.01 eT0) | claim vs data: does not match within reported errors (chi2 50.4, dof 9)
WASP-014 | fit: reproduces under 0:---,1:--S | claim vs data: does not match within reported errors (chi2 111.9, dof 14)
WASP-015 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 13.0, dof 8)
WASP-016 | fit: reproduces under 4:F--,5:F-S | claim vs data: does not match within reported errors (chi2 101.3, dof 15)
WASP-017 | fit: does not reproduce under any of 8; closest 0:--- misses chi2+sigma0+eP+eT0 (N 31, chi2 536.25, s0 0.00362, dP -0.02 eP, dT0 +0.01 eT0) | claim vs data: does not match within reported errors (chi2 541.3, dof 29)
WASP-018 | fit: does not reproduce under any of 8; closest 4:F-- misses N+chi2 (N 104, chi2 49.93, s0 0.00000, dP +0.04 eP, dT0 -0.06 eT0) | claim vs data: matches observations (chi2 99.8, dof 102)
WASP-019 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: does not match within reported errors (chi2 730.9, dof 139)
WASP-020 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 8.3, dof 9)
WASP-021 | fit: does not reproduce under any of 8; closest 0:--- misses chi2 (N 17, chi2 118.20, s0 0.00211, dP +0.01 eP, dT0 +0.01 eT0) | claim vs data: does not match within reported errors (chi2 131.2, dof 15)
WASP-022 | fit: does not reproduce under any of 8; closest 0:--- misses chi2 (N 16, chi2 32.70, s0 0.00075, dP -0.01 eP, dT0 +0.04 eT0) | claim vs data: does not match within reported errors (chi2 36.8, dof 14)
WASP-023 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: does not match within reported errors (chi2 40.0, dof 19)
WASP-024 | fit: reproduces under 4:F--,5:F-S | claim vs data: does not match within reported errors (chi2 102.3, dof 30)
WASP-025 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 15.2, dof 10)
WASP-026 | fit: does not reproduce under any of 8; closest 0:--- misses chi2 (N 14, chi2 27.89, s0 0.00052, dP -0.09 eP, dT0 +0.07 eT0) | claim vs data: does not match within reported errors (chi2 41.7, dof 12)
WASP-028 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: does not match within reported errors (chi2 105.8, dof 52)
WASP-029 | fit: reproduces under 4:F--,6:FC- | claim vs data: matches observations (chi2 10.0, dof 12)
WASP-031 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 17.7, dof 17)
WASP-032 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 13.2, dof 15)
WASP-033 | fit: reproduces under 0:---,1:--S | claim vs data: does not match within reported errors (chi2 233.8, dof 27)
WASP-034 | fit: does not reproduce under any of 8; closest 0:--- misses chi2+sigma0 (N 15, chi2 78.48, s0 0.00233, dP -0.01 eP, dT0 -0.02 eT0) | claim vs data: does not match within reported errors (chi2 88.0, dof 13)
WASP-035 | fit: reproduces under 4:F--,6:FC- | claim vs data: matches observations (chi2 10.1, dof 14)
WASP-036 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: does not match within reported errors (chi2 133.7, dof 75)
WASP-037 | fit: does not reproduce under any of 8; closest 0:--- misses chi2 (N 13, chi2 22.80, s0 0.00128, dP +0.02 eP, dT0 -0.02 eT0) | claim vs data: matches observations (chi2 24.1, dof 11)
WASP-038 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 5.4, dof 4)
WASP-039 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 8.7, dof 5)
WASP-041 | fit: does not reproduce under any of 8; closest 4:F-- misses chi2 (N 34, chi2 78.75, s0 0.00045, dP -0.03 eP, dT0 +0.04 eT0) | claim vs data: does not match within reported errors (chi2 180.3, dof 32)
WASP-042 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 21.9, dof 18)
WASP-043 | fit: reproduces under 4:F--,5:F-S | claim vs data: does not match within reported errors (chi2 1154.7, dof 165)
WASP-044 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: does not match within reported errors (chi2 84.6, dof 29)
WASP-045 | fit: does not reproduce under any of 8; closest 0:--- misses chi2+sigma0 (N 24, chi2 350.49, s0 0.00159, dP -0.06 eP, dT0 +0.07 eT0) | claim vs data: does not match within reported errors (chi2 486.5, dof 22)
WASP-046 | fit: does not reproduce under any of 8; closest 0:--- misses chi2 (N 87, chi2 2823.47, s0 0.00168, dP +0.03 eP, dT0 -0.06 eT0) | claim vs data: does not match within reported errors (chi2 3544.5, dof 85)
WASP-047b | fit: does not reproduce under any of 8; closest 0:--- misses chi2 (N 21, chi2 61.38, s0 0.00045, dP +0.10 eP, dT0 -0.02 eT0) | claim vs data: does not match within reported errors (chi2 66.5, dof 19)
WASP-048 | fit: does not reproduce under any of 8; closest 0:--- misses chi2 (N 98, chi2 462.19, s0 0.00169, dP +0.01 eP, dT0 -0.03 eT0) | claim vs data: does not match within reported errors (chi2 603.6, dof 96)
WASP-049 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 18.5, dof 19)
WASP-050 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 25.6, dof 23)
WASP-052 | fit: does not reproduce under any of 8; closest 4:F-- misses chi2+sigma0 (N 51, chi2 159.50, s0 0.00086, dP +0.08 eP, dT0 +0.05 eT0) | claim vs data: does not match within reported errors (chi2 305.6, dof 49)
WASP-053 | fit: reproduces under 4:F--,6:FC- | claim vs data: matches observations (chi2 3.3, dof 11)
WASP-054 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 4.6, dof 3)
WASP-055 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: does not match within reported errors (chi2 66.7, dof 19)
WASP-056 | fit: does not reproduce under any of 8; closest 0:--- misses chi2 (N 11, chi2 44.78, s0 0.00215, dP +0.01 eP, dT0 -0.00 eT0) | claim vs data: does not match within reported errors (chi2 45.3, dof 9)
WASP-057 | fit: does not reproduce under any of 8; closest 0:--- misses chi2+sigma0+P+eT0 (N 30, chi2 126.57, s0 0.00157, dP -0.16 eP, dT0 -0.04 eT0) | claim vs data: does not match within reported errors (chi2 283.6, dof 28)
WASP-058 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 27.4, dof 26)
WASP-059 | fit: undetermined (copied from 2013A&A...549A.134H, not a fit by this paper) | claim vs data: Could not check (1 times)
WASP-060 | fit: does not reproduce under any of 8; closest 0:--- misses chi2 (N 5, chi2 3.82, s0 0.00053, dP +0.00 eP, dT0 +0.01 eT0) | claim vs data: matches observations (chi2 3.9, dof 3)
WASP-061 | fit: reproduces under 4:F--,6:FC- | claim vs data: matches observations (chi2 8.2, dof 11)
WASP-062 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 137.0, dof 127)
WASP-063 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 15.5, dof 17)
WASP-064 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 76.0, dof 65)
WASP-065 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 23.0, dof 22)
WASP-066 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 14.7, dof 9)
WASP-067 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: does not match within reported errors (chi2 20.8, dof 6)
WASP-068 | fit: undetermined (copied from 2014A&A...563A.143D, not a fit by this paper) | claim vs data: Could not check (1 times)
WASP-069 | fit: undetermined (copied from 2019AIPC.2178c0019B, not a fit by this paper) | claim vs data: Could not check (1 times)
WASP-070 A | fit: undetermined (copied from 2014MNRAS.445.1114A, not a fit by this paper) | claim vs data: Could not check (1 times)
WASP-071 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 11.3, dof 16)
WASP-072 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 37.3, dof 41)
WASP-073 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 9.5, dof 11)
WASP-074 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: does not match within reported errors (chi2 60.9, dof 7)
WASP-075 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: does not match within reported errors (chi2 26.6, dof 5)
WASP-076 | fit: reproduces under 4:F--,6:FC- | claim vs data: matches observations (chi2 44.5, dof 31)
WASP-077 | fit: reproduces under 4:F--,6:FC- | claim vs data: matches observations (chi2 48.9, dof 38)
WASP-078 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 24.3, dof 31)
WASP-079 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 19.3, dof 23)
WASP-080 | fit: reproduces under 4:F--,5:F-S | claim vs data: does not match within reported errors (chi2 4004.3, dof 26)
WASP-081 | fit: undetermined (copied from 2017MNRAS.467.1714T, not a fit by this paper) | claim vs data: Could not check (1 times)
WASP-082 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 5.5, dof 8)
WASP-083 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 4.1, dof 8)
WASP-084 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: does not match within reported errors (chi2 8.4, dof 2)
WASP-085 | fit: undetermined (copied from 2014arXiv1412.7761B, not a fit by this paper) | claim vs data: Could not check (1 times)
WASP-086 | fit: does not reproduce under any of 8; closest 0:--- misses chi2+sigma0+eP+eT0 (N 31, chi2 1359.68, s0 0.00656, dP +0.05 eP, dT0 -0.02 eT0) | claim vs data: does not match within reported errors (chi2 2837.9, dof 29)
WASP-087 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: does not match within reported errors (chi2 74.3, dof 39)
WASP-089 | fit: undetermined (copied from 2015AJ....150...18H, not a fit by this paper) | claim vs data: Could not check (1 times)
WASP-090 | fit: undetermined (copied from 2016A&A...585A.126W, not a fit by this paper) | claim vs data: Could not check (1 times)
WASP-091 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 19.7, dof 24)
WASP-092 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 28.6, dof 31)
WASP-093 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 9.2, dof 5)
WASP-094A | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 18.5, dof 11)
WASP-095 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 22.0, dof 20)
WASP-096 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 17.7, dof 16)
WASP-097 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 24.5, dof 21)
WASP-098 | fit: reproduces under 4:F--,6:FC- | claim vs data: matches observations (chi2 23.5, dof 22)
WASP-099 | fit: does not reproduce under any of 8; closest 0:--- misses chi2+sigma0 (N 12, chi2 18.48, s0 0.00056, dP -0.07 eP, dT0 +0.04 eT0) | claim vs data: matches observations (chi2 19.4, dof 10)
WASP-100 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 186.8, dof 192)
WASP-101 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 9.8, dof 11)
WASP-102 | fit: undetermined (copied from 2016arXiv160804225F, not a fit by this paper) | claim vs data: Could not check (1 times)
WASP-103 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 32.4, dof 29)
WASP-104 | fit: reproduces under 4:F--,6:FC- | claim vs data: does not match within reported errors (chi2 131.6, dof 79)
WASP-105 | fit: reproduces under 4:F--,6:FC- | claim vs data: matches observations (chi2 2.1, dof 8)
WASP-106 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 1.3, dof 3)
WASP-107 | fit: does not reproduce under any of 8; closest 4:F-- misses chi2 (N 4, chi2 1.48, s0 0.00000, dP +0.03 eP, dT0 +0.02 eT0) | claim vs data: does not match within reported errors (chi2 746.2, dof 2)
WASP-108 | fit: reproduces under 4:F--,6:FC- | claim vs data: matches observations (chi2 20.2, dof 24)
WASP-109 | fit: undetermined (copied from 2014arXiv1410.3449A, not a fit by this paper) | claim vs data: Could not check (1 times)
WASP-110 | fit: reproduces under 4:F--,6:FC- | claim vs data: matches observations (chi2 1.5, dof 5)
WASP-111 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 8.4, dof 17)
WASP-112 | fit: reproduces under 4:F--,6:FC- | claim vs data: matches observations (chi2 7.8, dof 11)
WASP-113 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 13.6, dof 11)
WASP-114 | fit: does not reproduce under any of 8; closest 0:--- misses eT0 (N 2, chi2 0.00, s0 0.00000, dP +0.00 eP, dT0 +0.01 eT0) | claim vs data: Could not check (2 times)
WASP-117 | fit: reproduces under 0:---,2:-C-,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 9.6, dof 11)
WASP-118 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 5.9, dof 7)
WASP-119 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 112.3, dof 109)
WASP-120 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 18.2, dof 23)
WASP-121 | fit: does not reproduce under any of 8; closest 6:FC- misses sigma0 (N 58, chi2 58.70, s0 0.00007, dP +0.00 eP, dT0 +0.03 eT0) | claim vs data: does not match within reported errors (chi2 215.3, dof 57)
WASP-122 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS | claim vs data: does not match within reported errors (chi2 87.0, dof 50)
WASP-123 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 8.2, dof 13)
WASP-124 | fit: reproduces under 4:F--,6:FC- | claim vs data: matches observations (chi2 3.4, dof 6)
WASP-126 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 139.5, dof 165)
WASP-127 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: does not match within reported errors (chi2 32.6, dof 11)
WASP-129 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 5.2, dof 6)
WASP-130 | fit: reproduces under 4:F--,6:FC- | claim vs data: matches observations (chi2 2.3, dof 3)
WASP-131 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 6.7, dof 3)
WASP-132 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 1.8, dof 5)
WASP-133 | fit: undetermined (copied from 2016A&A...591A..55M, not a fit by this paper) | claim vs data: Could not check (1 times)
WASP-134 | fit: undetermined (copied from 2018arXiv181209264A, not a fit by this paper) | claim vs data: Could not check (1 times)
WASP-135 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 9.5, dof 16)
WASP-136 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 16.4, dof 6)
WASP-137 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 6.4, dof 7)
WASP-138 | fit: does not reproduce under any of 8; closest 0:--- misses chi2+sigma0 (N 12, chi2 24.79, s0 0.00101, dP -0.07 eP, dT0 +0.10 eT0) | claim vs data: does not match within reported errors (chi2 40.4, dof 10)
WASP-139 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 17.9, dof 14)
WASP-140 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: does not match within reported errors (chi2 51.1, dof 28)
WASP-141 | fit: does not reproduce under any of 8; closest 0:--- misses chi2 (N 17, chi2 23.17, s0 0.00101, dP -0.02 eP, dT0 +0.00 eT0) | claim vs data: matches observations (chi2 24.0, dof 15)
WASP-142 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 16.0, dof 14)
WASP-143 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 8.5, dof 8)
WASP-144 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 25.4, dof 14)
WASP-145 | fit: reproduces under 0:---,2:-C-,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 10.0, dof 11)
WASP-146 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 22.2, dof 12)
WASP-147 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 11.5, dof 8)
WASP-148 | fit: does not reproduce under any of 8; closest 0:--- misses chi2+sigma0+P+eP+eT0 (N 15, chi2 1231.87, s0 0.00967, dP -0.10 eP, dT0 +0.10 eT0) | claim vs data: does not match within reported errors (chi2 1915.0, dof 13)
WASP-150 | fit: undetermined (copied from 2020AJ....159..255C, not a fit by this paper) | claim vs data: Could not check (1 times)
WASP-151 | fit: reproduces under 4:F--,6:FC- | claim vs data: matches observations (chi2 32.5, dof 17)
WASP-153 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 23.6, dof 21)
WASP-156 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 17.4, dof 20)
WASP-157 | fit: undetermined (copied from 2016PASP..128l4403M, not a fit by this paper) | claim vs data: Could not check (1 times)
WASP-158 | fit: undetermined (copied from 2019MNRAS.482.1379H, not a fit by this paper) | claim vs data: Could not check (1 times)
WASP-159 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 21.5, dof 19)
WASP-160 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 2.4, dof 5)
WASP-161 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 1.3, dof 6)
WASP-162 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 3.7, dof 3)
WASP-163 | fit: undetermined (copied from 2019AJ....157...43B, not a fit by this paper) | claim vs data: Could not check (1 times)
WASP-164 | fit: reproduces under 4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 6.9, dof 8)
WASP-165 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 8.4, dof 10)
WASP-167 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 33.0, dof 19)
WASP-168 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 32.3, dof 16)
WASP-169 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 4.8, dof 5)
WASP-170 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 12.1, dof 8)
WASP-171 | fit: does not reproduce under any of 8; closest 0:--- misses chi2 (N 16, chi2 17.65, s0 0.00134, dP -0.02 eP, dT0 +0.01 eT0) | claim vs data: matches observations (chi2 18.0, dof 14)
WASP-172 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 15.3, dof 11)
WASP-173 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 47.3, dof 34)
WASP-174 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 0.7, dof 3)
WASP-175 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 10.4, dof 7)
WASP-176 | fit: undetermined (copied from 2020AJ....159..255C, not a fit by this paper) | claim vs data: Could not check (1 times)
WASP-177 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 2.9, dof 3)
WASP-178 | fit: does not reproduce under any of 8; closest 0:--- misses eT0 (N 2, chi2 0.00, s0 0.00000, dP -0.01 eP, dT0 -0.02 eT0) | claim vs data: Could not check (2 times)
WASP-180 | fit: reproduces under 4:F--,6:FC- | claim vs data: matches observations (chi2 6.9, dof 12)
WASP-181 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 0.5, dof 6)
WASP-182 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 7.5, dof 5)
WASP-183 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 2.9, dof 3)
WASP-184 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 3.1, dof 2)
WASP-185 | fit: undetermined (copied from 2019MNRAS.490.1479H, not a fit by this paper) | claim vs data: Could not check (1 times)
WASP-186 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 11.4, dof 7)
WASP-187 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 2.8, dof 2)
WASP-189 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: Could not check (2 times)
WASP-190 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 6.4, dof 6)
WASP-192 | fit: reproduces under 0:---,2:-C-,4:F--,6:FC- | claim vs data: matches observations (chi2 5.7, dof 12)
Wendelstein-1 | fit: undetermined (copied from 2020A&A...639A.130O, not a fit by this paper) | claim vs data: Could not check (1 times)
XO-1 | fit: does not reproduce under any of 8; closest 4:F-- misses N (N 98, chi2 270.74, s0 0.00112, dP -0.00 eP, dT0 -0.00 eT0) | claim vs data: does not match within reported errors (chi2 329.7, dof 96)
XO-2N | fit: does not reproduce under any of 8; closest 0:--- misses chi2 (N 36, chi2 104.32, s0 0.00085, dP -0.03 eP, dT0 +0.01 eT0) | claim vs data: does not match within reported errors (chi2 112.4, dof 34)
XO-3 | fit: does not reproduce under any of 8; closest 0:--- misses chi2+sigma0 (N 41, chi2 328.04, s0 0.00275, dP -0.05 eP, dT0 +0.04 eT0) | claim vs data: does not match within reported errors (chi2 389.7, dof 39)
XO-4 | fit: does not reproduce under any of 8; closest 0:--- misses chi2 (N 27, chi2 112.24, s0 0.00408, dP -0.02 eP, dT0 +0.00 eT0) | claim vs data: does not match within reported errors (chi2 122.8, dof 25)
XO-5 | fit: does not reproduce under any of 8; closest 0:--- misses chi2+sigma0 (N 27, chi2 28.72, s0 0.00068, dP +0.07 eP, dT0 +0.04 eT0) | claim vs data: matches observations (chi2 35.3, dof 25)
XO-6 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 32.4, dof 22)
XO-7 | fit: reproduces under 0:---,1:--S,2:-C-,3:-CS,4:F--,5:F-S,6:FC-,7:FCS | claim vs data: matches observations (chi2 64.1, dof 44)

== C3 totals ==
rows fitted by the paper and refitted here: 324
  rows passing P and T0 only under at least one reading: 67
  rows passing all seven under at least one reading: 247
  rows passing neither all seven nor P+T0 under at least one reading: 10
per reading: rows passing all seven | P and T0 | N, chi2, sigma0, P, eP, T0, eT0
  0:---  162 | 271 | 315 188 253 280 272 282 288
  1:--S  110 | 271 | 315 188 253 280 221 282 226
  2:-C-  159 | 240 | 280 185 230 253 245 250 263
  3:-CS  107 | 240 | 280 185 230 253 194 250 201
  4:F--  244 | 311 | 315 252 292 312 311 313 307
  5:F-S  172 | 311 | 315 252 292 312 239 313 236
  6:FC-  231 | 283 | 286 238 268 288 286 286 283
  7:FCS  159 | 283 | 286 238 268 288 214 286 212
claimed P, T0 against observations, all 382 rows:
  Could not check: 61
  does not match within reported errors: 102
  matches observations: 218
  no observation exists: 1
  of the non-matching rows, the paper lists sigma0 > 0 (extra scatter) for 98 and 0 for 4
observations newer than the paper: none checked (Could not check)

== C5, C6: period change. Readings Floor,Clip,Scaled,sigma0,Printed equation ==
WASP-012 claim -30.27 +/- 1.11 ms/yr | does not reproduce under any of 32 | closest -CS0-: -30.41 +/- 1.28 (n=147 times)
WASP-004 claim -5.81 +/- 1.58 ms/yr | reproduces under F----,F--0-,FC---,FC-0- | closest F----: -5.82 +/- 1.54 (n=122 times)
WASP-045 claim -262.57 +/- 28.35 ms/yr | reproduces under F---- | closest F----: -263.90 +/- 28.66 (n=24 times)
CoRoT-02 claim -103.76 +/- 6.33 ms/yr | reproduces under -C---,F---- | closest F----: -103.90 +/- 6.38 (n=118 times)
TrES-1 claim -18.36 +/- 3.73 ms/yr | reproduces under F----,FC--- | closest F----: -18.32 +/- 3.60 (n=61 times)
TrES-5 claim -17.47 +/- 3.79 ms/yr | reproduces under -----,F---- | closest F----: -16.54 +/- 3.86 (n=73 times)
WASP-161 claim -15500.00 +/- 350.00 ms/yr | reproduces under -----,-C---,-C-0-,F----,FC---,FC-0- | closest -----: -15604.28 +/- 365.87 (n=9 times)
WASP-099 claim -305.85 +/- 104.98 ms/yr | reproduces under -----,--S--,--S0-,-C---,-CS--,-CS0-,F----,F-S--,F-S0-,FC---,FCS--,FCS0- | closest -----: -311.23 +/- 106.93 (n=12 times)
WASP-019 claim -3.54 +/- 1.18 ms/yr | reproduces under F----,FC--- | closest F----: -3.59 +/- 1.19 (n=141 times)
XO-3 claim -182.08 +/- 12.96 ms/yr | reproduces under -----,-C---,F----,FC--- | closest -----: -181.61 +/- 12.51 (n=41 times)
```
