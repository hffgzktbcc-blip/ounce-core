# Claims under check: RECOVERY dexamethasone trial

Paper: RECOVERY Collaborative Group, "Dexamethasone in Hospitalized Patients with Covid-19",
N Engl J Med 2021, PubMed [32678530](https://pubmed.ncbi.nlm.nih.gov/32678530/),
DOI [10.1056/NEJMoa2021436](https://doi.org/10.1056/NEJMoa2021436).
The paper is under the publisher's copyright and is not open access, so nothing is copied from it.
Only the numbers printed in its PubMed abstract are used, as facts, and checked.

## What the abstract states

| Id | Claim | Checked here? |
| --- | --- | --- |
| C1 | 2104 patients assigned to dexamethasone, 4321 to usual care | printed back, nothing to recompute |
| C2 | 482 deaths in the dexamethasone group, printed as 22.9% | yes: 482 / 2104 |
| C3 | 1110 deaths in the usual-care group, printed as 25.7% | yes: 1110 / 4321 |
| C4 | age-adjusted rate ratio 0.83 (0.75 to 0.93), P<0.001 | **no**: needs each patient's age |
| C5 | three respiratory-support groups, percentages and rate ratios only | **no**: the abstract gives no counts |

## What is computed besides

The plain (unadjusted) risk ratio, its 95% interval, the risk difference and a chi-square test on
the 2 x 2 table of C2 and C3. These are **information only**. They are not the paper's headline
number, which is adjusted for age, so a difference from 0.83 and from P<0.001 is expected and is
not a failure.

## Pass marks, fixed before the first run

- C2, C3: the percentage rounded half up to one decimal equals the printed one.
- Everything else prints a number or "could not check"; none of it carries a pass mark.
