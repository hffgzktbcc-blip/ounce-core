/* Paper Check #3: RECOVERY dexamethasone trial, NEJM 2021, PMID 32678530,
 * DOI 10.1056/NEJMoa2021436. Uses only the counts and percentages printed in
 * the abstract (see CLAIMS.md). Prints one plain line per check. No input. */
#include <math.h>
#include <stdio.h>

/* round(1000 * d / n) in integers, half up: the percentage in tenths */
static long tenths(long d, long n) { return (2000 * d + n) / (2 * n); }

static void pct_check(const char *what, long d, long n, long printed_tenths) {
    long t = tenths(d, n);
    printf("%s: %ld of %ld is %ld.%ld%%; paper prints %ld.%ld%% -> %s\n", what, d, n,
           t / 10, t % 10, printed_tenths / 10, printed_tenths % 10,
           t == printed_tenths ? "reproduces" : "does not reproduce");
}

int main(void) {
    long n_dex = 2104, n_usual = 4321, d_dex = 482, d_usual = 1110;
    printf("Paper Check 3: RECOVERY dexamethasone, 28-day deaths, counts from the abstract\n");
    printf("people: paper prints 2104 dexamethasone and 4321 usual care; total here %ld\n",
           n_dex + n_usual);
    pct_check("dexamethasone group deaths", d_dex, n_dex, 229);
    pct_check("usual care group deaths", d_usual, n_usual, 257);

    double r1 = (double)d_dex / n_dex, r0 = (double)d_usual / n_usual;
    double rr = r1 / r0;
    double se = sqrt(1.0 / d_dex - 1.0 / n_dex + 1.0 / d_usual - 1.0 / n_usual);
    printf("unadjusted risk ratio (information only): %.3f, 95%% interval %.3f to %.3f\n", rr,
           exp(log(rr) - 1.96 * se), exp(log(rr) + 1.96 * se));
    printf("unadjusted risk difference (information only): %.2f percentage points\n",
           100.0 * (r0 - r1));

    double a = d_dex, b = n_dex - d_dex, c = d_usual, d = n_usual - d_usual;
    double n = a + b + c + d;
    double chi2 = n * (a * d - b * c) * (a * d - b * c) /
                  ((a + b) * (c + d) * (a + c) * (b + d));
    double p = erfc(sqrt(chi2 / 2.0));
    printf("unadjusted chi-square, 1 degree of freedom: %.2f, P = %.5f (information only)\n",
           chi2, p);
    printf("paper's age-adjusted rate ratio 0.83 (0.75 to 0.93), P<0.001: "
           "could not check (needs each patient's age, which the abstract does not give)\n");
    printf("paper's three respiratory-support groups: could not check "
           "(the abstract prints percentages and rate ratios but no counts)\n");
    return 0;
}
