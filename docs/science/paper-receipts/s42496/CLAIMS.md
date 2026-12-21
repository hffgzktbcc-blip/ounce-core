# Claims under check: low-thrust periodic orbits (Earth-Moon CR3BP)

Paper: L. De Leo and M. Pontani, "Low-Thrust Orbit Dynamics and Periodic Trajectories in the
Earth-Moon System", *Aerotecnica Missili & Spazio* (2022) 101:171-183,
<https://doi.org/10.1007/s42496-022-00122-9> (open access, CC BY 4.0).
PDF read for this check: SHA-256 `6258bae55543acd607d6764fe66c790fa241c4a0d443982e64b469d3af25fe81`.

Page numbers are the journal's. This checks only the paper's own model.

## What the paper states

| Item | Statement | Where |
| --- | --- | --- |
| Mass ratio | mu = m2/(m1+m2) = 1/82.27; origin at the barycentre, x-axis through both primaries | p. 172, section 2 |
| Thrust vector | a_lt [cos a cos b, sin a cos b, sin b]; a from the x-axis in the (x,y) plane (planar orbits: b = 0) | p. 172, Eq. (1), Fig. 2 |
| Units | DU = distance between primaries; 1/TU = their angular velocity | p. 173, section 2.1 |
| Equations | x'' = 2y' + Ox + a_x; y'' = -2x' + Oy + a_y | p. 173, Eq. (3) |
| Potential | O = (x²+y²)/2 + (1-mu)/r1 + mu/r2, r1 from (-mu,0), r2 from (1-mu,0) | p. 173, Eq. (4) |
| Thrust size | a_lt = 2e-5 g0, g0 = 9.8 m/s², constant | p. 173, section 2.1 |
| Modified Jacobi integral | C = 2O + 2(a_x x + a_y y + a_z z) - v² | p. 173, Eq. (8) |
| Mirror rule | the returning arc is (x, -y) run backwards in time with thrust angle -a | pp. 176-177, Proposition 1, Eqs. (11)-(13) |
| C0 | "the value of the Jacobi integral in the absence of low-thrust propulsion", i.e. C0 = 2O - v² | p. 177, section 4.2 |
| Start | on the x-axis at x0, velocity orthogonal to it | pp. 177-178, section 4.2 |
| Search | angles every 15 degrees, at most 6 x-axis crossings | p. 177, section 4 |
| Thrust angle in tables | the angle of the arc before the midway orthogonal crossing (said for Table 1; assumed for Table 2) | p. 178, section 4.3 |

## Table 2 (p. 181), orbits of Fig. 14 (p. 180)

| Orbit | C0 (DU²/TU²) | a (deg) | x0 (DU) | y0' | D_moon (km) | T (day) |
| --- | --- | --- | --- | --- | --- | --- |
| (a) | 3.17 | 0 | 0.99505 | > 0 | 1033 | 27.4 |
| (b) | 3.21 | 135 | 1.0799 | > 0 | 5168 | 31.3 |
| (c) | 3.00 | 90 | 0.79661 | > 0 | 21,420 | 54.3 |
| (d) | 2.91 | 315 | 0.95500 | < 0 | 10,790 | 70.6 |

D_moon is the minimum distance from the lunar surface; T is the repetition period.

Not checked here: Table 1 (p. 180, six Earth-Moon cycling orbits), Table 3 (p. 182), the capture and
escape example (section 3) and the coverage study.

## What the paper does not print (our assumptions)

- DU in km: we use 384,400.
- Moon radius: we use 1737.4 km.
- TU in seconds: two values are tried, sqrt(DU³/G(m1+m2)) with GM = 403,503.2355 km³/s², and the
  sidereal month 27.321661 d / 2 pi.
- Integrator, its tolerance, and the digits of C0 and x0 beyond those printed.

A consistency check on the first two: x0 of orbit (a), with mu = 1/82.27, lies 1032 km above the lunar
surface, against the printed 1033 km.

## Pass rule (fixed before the first run)

A row **reproduces** under a reading if, with x0 as printed, some C0 that rounds to the printed C0
gives an orthogonal x-axis crossing (|x'| < 1e-8 DU/TU, thrust switched to -a there) with
|period - T| <= 0.1 day and |closest distance - D_moon| <= 1 %. The paper as a whole reproduces only if
all four rows pass under one reading that matches the text.

## Readings tried

Every combination of:

| Choice | Values | Matches the text? |
| --- | --- | --- |
| mu | 1/82.27; 0.0121505856 | first only |
| TU | from G(m1+m2); from the sidereal month; from the Earth's GM alone | first two; the third was added **after** the first run |
| C0 | no-thrust Jacobi value; Eq. (8) with thrust | first only |
| Sign of y0' | as in Table 2; flipped | first only |
| Thrust angle | as in Table 2; negated (table angle taken as the arc after the midway crossing, or measured clockwise) | first; negated was added after the first run |
| Thrust history | mirrored (a, then -a); constant a | mirrored |

Two things were widened after the first run, besides the two additions above: roots are listed at every
crossing 1..8 whatever their period, and x0 is also tried half a printed digit either side. The pass
rule's limits did not change. Neither widening produced a passing row.
