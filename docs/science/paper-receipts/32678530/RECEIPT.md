# Receipt: 28-day deaths in the RECOVERY dexamethasone trial (NEJM 2021, PubMed 32678530)

| Box | Result |
| --- | --- |
| **Machine Check** | **Matched on all three engines.** A 38,231-instruction C program (`check.c`) printed the same 809 bytes in the plain interpreter, Tier-3 and Tier-4 as on a real Apple M3 (Docker arm64): `cmp` exit 0 each time, SHA-256 equal to the output file here. The engines share one decoder, so this is regression evidence only. The Mac and the emulator are both ARM64, and the program is small (it uses `libm` `log`, `exp`, `sqrt` and `erfc`, so it does exercise floating point). |
| **Science Check, counts** | **2 of 2 percentages reproduce.** 482 of 2104 is 22.9% and 1110 of 4321 is 25.7%, as the abstract prints. |
| **Science Check, headline** | **Could not check.** The abstract's age-adjusted rate ratio 0.83 (0.75 to 0.93), P<0.001 needs each patient's age. The plain risk ratio from the same counts is 0.892 (0.812 to 0.979), plain chi-square P = 0.015. It differs because the paper adjusts for age; that is not a finding against the paper. |
| **Science Check, subgroups** | **Could not check.** The abstract prints percentages and rate ratios for three respiratory-support groups, but no counts. |

This checks that the printed counts and percentages agree with each other, and that the arithmetic
is the same on the chip and in ounce-core. It does not check the trial, its randomisation, or whether
dexamethasone works. The numbers come from the abstract only; the paper itself was not read.

## Rerun it

```
zig cc -target aarch64-linux-musl -O2 -static -o check.elf docs/science/paper-receipts/32678530/check.c -lm
ounce-core run-elf check.elf --cpu=tier4 --deterministic > out.txt      # also --cpu=tier3, --cpu=interpreter
shasum -a 256 docs/science/paper-receipts/32678530/check.c out.txt
```

- Date: 2026-12-09. ounce-core at `347cd2e` (`--features native-jit` for Tier-4). Reference: the same ELF run in Docker `alpine:3` on linux/arm64 on an Apple M3 (the file was piped in, not mounted). zig 0.17.1.
- `check.c` SHA-256: `5e47509e49a97996a64dd7d7b8001ec47dd0d0ec6061cd90aa804ead7f7d63a2`
- `check.elf` SHA-256 (this build): `d56b6ab57ee8a71e32584ca9604c9c366cd6d25b9517f99e17568f4aaacb0556`
- Output SHA-256: `dd769a0d9bc152361bd59ace53d695a388e7a7e780b941c9c859826b90e717ac` (809 bytes, saved as `output.txt`)
- Independent cross-check: a few lines of Python 3 on the same counts give risk ratio 0.892 (0.812 to 0.979), chi-square 5.87, P = 0.01543, the same as the C program.
- Pass marks and what each claim is: [CLAIMS.md](CLAIMS.md).

## Limits of this check

- One tiny program, one Mac, one run per engine.
- Counts came from the abstract as shown on PubMed, not from the paper's tables.
- Not independently reviewed. No evidence PR in ounce-artifacts yet.

## Full output

```
Paper Check 3: RECOVERY dexamethasone, 28-day deaths, counts from the abstract
people: paper prints 2104 dexamethasone and 4321 usual care; total here 6425
dexamethasone group deaths: 482 of 2104 is 22.9%; paper prints 22.9% -> reproduces
usual care group deaths: 1110 of 4321 is 25.7%; paper prints 25.7% -> reproduces
unadjusted risk ratio (information only): 0.892, 95% interval 0.812 to 0.979
unadjusted risk difference (information only): 2.78 percentage points
unadjusted chi-square, 1 degree of freedom: 5.87, P = 0.01543 (information only)
paper's age-adjusted rate ratio 0.83 (0.75 to 0.93), P<0.001: could not check (needs each patient's age, which the abstract does not give)
paper's three respiratory-support groups: could not check (the abstract prints percentages and rate ratios but no counts)
```
