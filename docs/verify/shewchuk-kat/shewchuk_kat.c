/* shewchuk_kat.c: deterministic known-answer driver over Shewchuk's robust
 * geometric predicates (predicates.c, public domain, pinned by sha256 in
 * docs/verify/differential.json). 90,000 cases in total: 22,500 each of
 * orient2d, incircle, orient3d and insphere over deterministically generated
 * points (uniform, exactly representable, and near-degenerate mixes, so the
 * adaptive exact paths are exercised). Every result is printed as exact hex
 * (%a), so any bit-level difference between engines or hosts shows up.
 * Written for ounce-core, MIT, no third-party source in this file. */
#include <stdint.h>
#include <stdio.h>

typedef double REAL;
extern REAL orient2d(REAL *, REAL *, REAL *);
extern REAL orient3d(REAL *, REAL *, REAL *, REAL *);
extern REAL incircle(REAL *, REAL *, REAL *, REAL *);
extern REAL insphere(REAL *, REAL *, REAL *, REAL *, REAL *);
extern void exactinit(void);

static uint64_t rng_state = 0x243F6A8885A308D3ULL;

static uint64_t splitmix64(void) {
  uint64_t z = (rng_state += 0x9E3779B97F4A7C15ULL);
  z = (z ^ (z >> 30)) * 0xBF58476D1CE4E5B9ULL;
  z = (z ^ (z >> 27)) * 0x94D049BB133111EBULL;
  return z ^ (z >> 31);
}

/* uniform in [-1, 1) */
static double next_uniform(void) {
  return (double)(splitmix64() >> 11) * (1.0 / 4503599627370496.0) - 1.0;
}

/* exactly representable small integers or odd-mantissa powers of two */
static double next_exact_small(void) {
  if (splitmix64() & 1)
    return (double)((int64_t)(splitmix64() % 129) - 64);
  int e = (int)(splitmix64() % 33) - 32;
  double m = (double)(1 + (splitmix64() % 1024)) * 0.0009765625;
  return e >= 0 ? m * (double)(1ULL << e) : m / (double)(1ULL << -e);
}

/* one coordinate: uniform, exact-small, or base plus a tiny offset */
static double next_point(double base) {
  switch (splitmix64() % 3) {
  case 0:
    return next_uniform();
  case 1:
    return next_exact_small();
  default: {
    int e = -20 - (int)(splitmix64() % 33);
    double eps = (double)(1 + (splitmix64() % 1023)) * 0.0009765625;
    if (e >= 0)
      eps *= (double)(1ULL << e);
    else
      eps /= (double)(1ULL << -e);
    return base + ((splitmix64() & 1) ? eps : -eps);
  }
  }
}

int main(void) {
  enum { PER = 22500, TOTAL = 4 * PER };
  exactinit();
  for (int i = 0; i < PER; i++) {
    double a2[2], b2[2], c2[2], d2[2];
    double a3[3], b3[3], c3[3], d3[3], e3[3];
    a2[0] = next_point(0.0);
    a2[1] = next_point(0.0);
    b2[0] = next_point(a2[0]);
    b2[1] = next_point(a2[1]);
    c2[0] = next_point(b2[0]);
    c2[1] = next_point(b2[1]);
    d2[0] = next_point(c2[0]);
    d2[1] = next_point(c2[1]);
    for (int k = 0; k < 3; k++) {
      a3[k] = next_point(0.0);
      b3[k] = next_point(a3[k]);
      c3[k] = next_point(b3[k]);
      d3[k] = next_point(c3[k]);
      e3[k] = next_point(d3[k]);
    }
    printf("%06d o2 %a\n", i, orient2d(a2, b2, c2));
    printf("%06d ic %a\n", i, incircle(a2, b2, c2, d2));
    printf("%06d o3 %a\n", i, orient3d(a3, b3, c3, d3));
    printf("%06d is %a\n", i, insphere(a3, b3, c3, d3, e3));
  }
  printf("done %d cases\n", TOTAL);
  return 0;
}
