# Receipt: Table 2 of De Leo & Pontani (2022), doi 10.1007/s42496-022-00122-9

**Verdict: does not reproduce under any reading we tried.** 0 of 4 rows pass the rule in
[CLAIMS.md](CLAIMS.md) under any of the 48 mirrored-thrust readings. This is a statement about the
printed table and our rerun of the paper's own model. It does not show that the authors' orbits do not
exist, and it says nothing about real spacecraft.

## Rerun it

```
python3 docs/science/paper-receipts/s42496/rerun.py
```

`rerun.py` runs `check.py` (about 13 minutes on 8 cores), then compares its output with the
recorded hash below. It exits 0 on MATCH, 1 on MISMATCH (printing the first differing line) and 2
if `check.py` itself changed since this receipt. `--compare FILE` checks an output saved earlier,
and `--control` alters one line of the recorded output to show that the comparison does detect a
change.

By hand:

```
python3 -I docs/science/paper-receipts/s42496/check.py > out.txt
shasum -a 256 docs/science/paper-receipts/s42496/check.py out.txt
```

- `check.py` SHA-256: `92b2cf8d1943584c110d63b173d64f9cfa565b2f2dccf847ff7bee7fe2d9d459`
  (re-pinned 2026-12-13: the 9 Dec folder rename changed only the path in its docstring)
- `expected-out.txt` holds the recorded output below; its SHA-256 is the output line next.
- output SHA-256: `8ee5f2322f82e85fecfafdfc4573ff79180a28e18341bda3be5b5fd8bca7c22e`
- Run with Python 3.9.6 on macOS arm64, standard library only, about 13 minutes on 8 cores
  (13:28 wall measured 2026-12-13).
  Another platform's maths library may change last digits, and so the output hash.
- ounce-core and its engines were not used; no chip comparison is claimed.

## Per row

Main reading (the text's): mu = 1/82.27, TU from G(m1+m2), C0 without thrust, signs and angle as
printed, mirrored thrust.

| Orbit | Paper T / D | Printed values: first x-axis return, P, D, miss after T | Nearest closing orbit found with C0 inside its rounding | Why it fails |
| --- | --- | --- | --- | --- |
| (a) | 27.4 d / 1033 km | 4.30 d, 27.19 d, 1018 km, 38,211 km | C0 = 3.16978: P 27.21 d (27.20-27.29 over mu and TU), D 1032 km, closes to < 1 m | period short by 0.11-0.20 d (limit 0.1) |
| (b) | 31.3 d / 5168 km | 2.16 d, 31.46 d, -150 km (below surface), 37,618 km | C0 = 3.20963: P 25.37 d, D 3820 km | period and distance |
| (c) | 54.3 d / 21,420 km | 7.94 d, 25.82 d, 17,275 km, 771,548 km | C0 = 2.99656: P 20.56 d, D 18,677 km | period and distance |
| (d) | 70.6 d / 10,790 km | 10.02 d, 93.29 d, 10,888 km, 222,551 km | only with the angle **negated**, C0 = 2.91436: P 69.10 d (69.09-69.46), D 10,888 km | period short by 1.1-1.5 d; the main reading has no closing orbit at all |

P is twice the time to the x-axis crossing nearest T/2. At printed values that crossing is not
orthogonal, so the orbit does not close there.

## Reading this fairly

- Orbit (a) is a near miss: a closed orbit exists inside the printed rounding of C0. So the 38,000 km
  miss at the printed numbers is not by itself a failure. That closed orbit is still about 15,000-17,000 km
  from its start at t = 27.4 d (11,000 km with the Earth-only TU), because its period is shorter.
- No reading at the printed values comes back within 5000 km of its start after the paper's T.
- The closest distance of (a) and (d) is the starting point itself, so it follows from x0, DU and the
  Moon radius. It is weak evidence for the orbit.
- The paper does not print DU, TU, the Moon radius, more digits of C0 and x0, or its integrator. Any of
  these could explain the gap in (a), and perhaps (d). The authors' initial states would settle it.

## Limits of this check

- C0 is sampled every 1e-4; two roots between neighbouring samples are missed.
- x0 is tried at three values only (printed and half a digit either side).
- Crossings 1..8 within 0.65 T + 1.5 d. The constant-thrust reading is run at printed values only.
- One integrator (Dormand-Prince 5(4)). Its own modified Jacobi integral drifts at most 6.65e-12
  (limit 1e-10); that checks integration accuracy, not that the equations were read correctly.
- Not independently reviewed. Tables 1 and 3 are not checked.

## Full output

```
Constants: DU=384400 km, R_moon=1737.4 km, a_lt=1.960e-04 m/s^2
  mu[paper]=0.0121550991
  mu[alt]=0.0121505856
  TU[GM]=375190.26 s
  TU[sidereal]=375699.81 s
  TU[posthoc]=377490.63 s

=== Part 1: printed values used exactly, every reading ===
t1 = first return to the x-axis; k = crossing nearest T/2; P = 2*t(k);
x'(k) must be 0 for a periodic orbit; D = closest distance above the Moon;
miss = distance from the start after the paper's T.

Orbit (a): C0=3.17 alpha=0 x0=0.99505 vy0>0 | paper D=1033 km, T=27.4 d
  mu=paper TU=GM       C0=ballistic vy0=table   alpha=table   thrust=mirror | vy0=+1.776431 t1= 4.302 d k= 5 P= 27.19 d x'(k)=    -5.78 m/s D=    1018 km miss=    38211 km
  mu=paper TU=GM       C0=ballistic vy0=table   alpha=negated thrust=mirror | vy0=+1.776431 t1= 4.302 d k= 5 P= 27.19 d x'(k)=    -5.78 m/s D=    1018 km miss=    38211 km
  mu=paper TU=GM       C0=ballistic vy0=flipped alpha=table   thrust=mirror | vy0=-1.776431 t1= 0.838 d k=11 P= 28.07 d x'(k)=  +187.05 m/s D=    -340 km miss=    29388 km
  mu=paper TU=GM       C0=ballistic vy0=flipped alpha=negated thrust=mirror | vy0=-1.776431 t1= 0.838 d k=11 P= 28.07 d x'(k)=  +187.05 m/s D=    -340 km miss=    29388 km
  mu=paper TU=GM       C0=modified  vy0=table   alpha=table   thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=GM       C0=modified  vy0=table   alpha=negated thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=GM       C0=modified  vy0=flipped alpha=table   thrust=mirror | vy0=-1.816191 t1= 1.271 d k= 2 P= 36.44 d x'(k)=  -119.67 m/s D=     583 km miss=   314517 km
  mu=paper TU=GM       C0=modified  vy0=flipped alpha=negated thrust=mirror | vy0=-1.816191 t1= 1.271 d k= 2 P= 36.44 d x'(k)=  -119.67 m/s D=     583 km miss=   314517 km
  mu=paper TU=sidereal C0=ballistic vy0=table   alpha=table   thrust=mirror | vy0=+1.776431 t1= 4.304 d k= 5 P= 27.20 d x'(k)=    -6.41 m/s D=    1028 km miss=    38998 km
  mu=paper TU=sidereal C0=ballistic vy0=table   alpha=negated thrust=mirror | vy0=+1.776431 t1= 4.304 d k= 5 P= 27.20 d x'(k)=    -6.41 m/s D=    1028 km miss=    38998 km
  mu=paper TU=sidereal C0=ballistic vy0=flipped alpha=table   thrust=mirror | vy0=-1.776431 t1= 0.839 d k=11 P= 28.10 d x'(k)=  +186.20 m/s D=    -336 km miss=    30132 km
  mu=paper TU=sidereal C0=ballistic vy0=flipped alpha=negated thrust=mirror | vy0=-1.776431 t1= 0.839 d k=11 P= 28.10 d x'(k)=  +186.20 m/s D=    -336 km miss=    30132 km
  mu=paper TU=sidereal C0=modified  vy0=table   alpha=table   thrust=mirror | vy0=+1.816297 t1=18.014 d k= 1 P= 36.03 d x'(k)=  -133.32 m/s D=    -844 km miss=   287919 km
  mu=paper TU=sidereal C0=modified  vy0=table   alpha=negated thrust=mirror | vy0=+1.816297 t1=18.014 d k= 1 P= 36.03 d x'(k)=  -133.32 m/s D=    -844 km miss=   287919 km
  mu=paper TU=sidereal C0=modified  vy0=flipped alpha=table   thrust=mirror | vy0=-1.816297 t1= 1.274 d k= 2 P= 36.49 d x'(k)=  -117.92 m/s D=     657 km miss=   316444 km
  mu=paper TU=sidereal C0=modified  vy0=flipped alpha=negated thrust=mirror | vy0=-1.816297 t1= 1.274 d k= 2 P= 36.49 d x'(k)=  -117.92 m/s D=     657 km miss=   316444 km
  mu=paper TU=posthoc  C0=ballistic vy0=table   alpha=table   thrust=mirror | vy0=+1.776431 t1= 4.311 d k= 5 P= 27.26 d x'(k)=    -8.62 m/s D=     928 km miss=    41207 km
  mu=paper TU=posthoc  C0=ballistic vy0=table   alpha=negated thrust=mirror | vy0=+1.776431 t1= 4.311 d k= 5 P= 27.26 d x'(k)=    -8.62 m/s D=     928 km miss=    41207 km
  mu=paper TU=posthoc  C0=ballistic vy0=flipped alpha=table   thrust=mirror | vy0=-1.776431 t1= 0.843 d k=11 P= 28.21 d x'(k)=  +183.23 m/s D=    -324 km miss=    32418 km
  mu=paper TU=posthoc  C0=ballistic vy0=flipped alpha=negated thrust=mirror | vy0=-1.776431 t1= 0.843 d k=11 P= 28.21 d x'(k)=  +183.23 m/s D=    -324 km miss=    32418 km
  mu=paper TU=posthoc  C0=modified  vy0=table   alpha=table   thrust=mirror | vy0=+1.816674 t1=18.166 d k= 1 P= 36.33 d x'(k)=  -136.83 m/s D=    -716 km miss=   300342 km
  mu=paper TU=posthoc  C0=modified  vy0=table   alpha=negated thrust=mirror | vy0=+1.816674 t1=18.166 d k= 1 P= 36.33 d x'(k)=  -136.83 m/s D=    -716 km miss=   300342 km
  mu=paper TU=posthoc  C0=modified  vy0=flipped alpha=table   thrust=mirror | vy0=-1.816674 t1= 1.285 d k= 2 P= 36.65 d x'(k)=  -111.78 m/s D=     899 km miss=   322841 km
  mu=paper TU=posthoc  C0=modified  vy0=flipped alpha=negated thrust=mirror | vy0=-1.816674 t1= 1.285 d k= 2 P= 36.65 d x'(k)=  -111.78 m/s D=     899 km miss=   322841 km
  mu=alt   TU=GM       C0=ballistic vy0=table   alpha=table   thrust=mirror | vy0=+1.776679 t1= 4.299 d k= 5 P= 27.18 d x'(k)=    -6.86 m/s D=    1031 km miss=    40177 km
  mu=alt   TU=GM       C0=ballistic vy0=table   alpha=negated thrust=mirror | vy0=+1.776679 t1= 4.299 d k= 5 P= 27.18 d x'(k)=    -6.86 m/s D=    1031 km miss=    40177 km
  mu=alt   TU=GM       C0=ballistic vy0=flipped alpha=table   thrust=mirror | vy0=-1.776679 t1= 0.838 d k=11 P= 28.06 d x'(k)=  +186.54 m/s D=    -340 km miss=    29243 km
  mu=alt   TU=GM       C0=ballistic vy0=flipped alpha=negated thrust=mirror | vy0=-1.776679 t1= 0.838 d k=11 P= 28.06 d x'(k)=  +186.54 m/s D=    -340 km miss=    29243 km
  mu=alt   TU=GM       C0=modified  vy0=table   alpha=table   thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=GM       C0=modified  vy0=table   alpha=negated thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=GM       C0=modified  vy0=flipped alpha=table   thrust=mirror | vy0=-1.816433 t1= 1.271 d k= 2 P= 36.44 d x'(k)=  -119.63 m/s D=     584 km miss=   314536 km
  mu=alt   TU=GM       C0=modified  vy0=flipped alpha=negated thrust=mirror | vy0=-1.816433 t1= 1.271 d k= 2 P= 36.44 d x'(k)=  -119.63 m/s D=     584 km miss=   314536 km
  mu=alt   TU=sidereal C0=ballistic vy0=table   alpha=table   thrust=mirror | vy0=+1.776679 t1= 4.301 d k= 5 P= 27.20 d x'(k)=    -7.49 m/s D=    1031 km miss=    40816 km
  mu=alt   TU=sidereal C0=ballistic vy0=table   alpha=negated thrust=mirror | vy0=+1.776679 t1= 4.301 d k= 5 P= 27.20 d x'(k)=    -7.49 m/s D=    1031 km miss=    40816 km
  mu=alt   TU=sidereal C0=ballistic vy0=flipped alpha=table   thrust=mirror | vy0=-1.776679 t1= 0.839 d k=11 P= 28.10 d x'(k)=  +185.69 m/s D=    -337 km miss=    29994 km
  mu=alt   TU=sidereal C0=ballistic vy0=flipped alpha=negated thrust=mirror | vy0=-1.776679 t1= 0.839 d k=11 P= 28.10 d x'(k)=  +185.69 m/s D=    -337 km miss=    29994 km
  mu=alt   TU=sidereal C0=modified  vy0=table   alpha=table   thrust=mirror | vy0=+1.816539 t1=18.014 d k= 1 P= 36.03 d x'(k)=  -133.24 m/s D=    -847 km miss=   287940 km
  mu=alt   TU=sidereal C0=modified  vy0=table   alpha=negated thrust=mirror | vy0=+1.816539 t1=18.014 d k= 1 P= 36.03 d x'(k)=  -133.24 m/s D=    -847 km miss=   287940 km
  mu=alt   TU=sidereal C0=modified  vy0=flipped alpha=table   thrust=mirror | vy0=-1.816539 t1= 1.274 d k= 2 P= 36.49 d x'(k)=  -117.88 m/s D=     657 km miss=   316462 km
  mu=alt   TU=sidereal C0=modified  vy0=flipped alpha=negated thrust=mirror | vy0=-1.816539 t1= 1.274 d k= 2 P= 36.49 d x'(k)=  -117.88 m/s D=     657 km miss=   316462 km
  mu=alt   TU=posthoc  C0=ballistic vy0=table   alpha=table   thrust=mirror | vy0=+1.776679 t1= 4.309 d k= 5 P= 27.26 d x'(k)=    -9.70 m/s D=     772 km miss=    42626 km
  mu=alt   TU=posthoc  C0=ballistic vy0=table   alpha=negated thrust=mirror | vy0=+1.776679 t1= 4.309 d k= 5 P= 27.26 d x'(k)=    -9.70 m/s D=     772 km miss=    42626 km
  mu=alt   TU=posthoc  C0=ballistic vy0=flipped alpha=table   thrust=mirror | vy0=-1.776679 t1= 0.843 d k=11 P= 28.21 d x'(k)=  +182.72 m/s D=    -325 km miss=    32304 km
  mu=alt   TU=posthoc  C0=ballistic vy0=flipped alpha=negated thrust=mirror | vy0=-1.776679 t1= 0.843 d k=11 P= 28.21 d x'(k)=  +182.72 m/s D=    -325 km miss=    32304 km
  mu=alt   TU=posthoc  C0=modified  vy0=table   alpha=table   thrust=mirror | vy0=+1.816916 t1=18.167 d k= 1 P= 36.33 d x'(k)=  -136.75 m/s D=    -720 km miss=   300362 km
  mu=alt   TU=posthoc  C0=modified  vy0=table   alpha=negated thrust=mirror | vy0=+1.816916 t1=18.167 d k= 1 P= 36.33 d x'(k)=  -136.75 m/s D=    -720 km miss=   300362 km
  mu=alt   TU=posthoc  C0=modified  vy0=flipped alpha=table   thrust=mirror | vy0=-1.816916 t1= 1.285 d k= 2 P= 36.65 d x'(k)=  -111.74 m/s D=     899 km miss=   322858 km
  mu=alt   TU=posthoc  C0=modified  vy0=flipped alpha=negated thrust=mirror | vy0=-1.816916 t1= 1.285 d k= 2 P= 36.65 d x'(k)=  -111.74 m/s D=     899 km miss=   322858 km
  mu=paper TU=GM       C0=ballistic vy0=table   alpha=table   thrust=constant | vy0=+1.776431 t1= 4.302 d k= 5 P= 27.19 d x'(k)=    -5.78 m/s D=    1018 km miss=    38211 km
  mu=paper TU=GM       C0=ballistic vy0=table   alpha=negated thrust=constant | vy0=+1.776431 t1= 4.302 d k= 5 P= 27.19 d x'(k)=    -5.78 m/s D=    1018 km miss=    38211 km
  mu=paper TU=GM       C0=ballistic vy0=flipped alpha=table   thrust=constant | vy0=-1.776431 t1= 0.838 d k=11 P= 28.07 d x'(k)=  +187.05 m/s D=    -340 km miss=    29388 km
  mu=paper TU=GM       C0=ballistic vy0=flipped alpha=negated thrust=constant | vy0=-1.776431 t1= 0.838 d k=11 P= 28.07 d x'(k)=  +187.05 m/s D=    -340 km miss=    29388 km
  mu=paper TU=GM       C0=modified  vy0=table   alpha=table   thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=GM       C0=modified  vy0=table   alpha=negated thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=GM       C0=modified  vy0=flipped alpha=table   thrust=constant | vy0=-1.816191 t1= 1.271 d k= 2 P= 36.44 d x'(k)=  -119.67 m/s D=     583 km miss=   314517 km
  mu=paper TU=GM       C0=modified  vy0=flipped alpha=negated thrust=constant | vy0=-1.816191 t1= 1.271 d k= 2 P= 36.44 d x'(k)=  -119.67 m/s D=     583 km miss=   314517 km
  mu=paper TU=sidereal C0=ballistic vy0=table   alpha=table   thrust=constant | vy0=+1.776431 t1= 4.304 d k= 5 P= 27.20 d x'(k)=    -6.41 m/s D=    1028 km miss=    38998 km
  mu=paper TU=sidereal C0=ballistic vy0=table   alpha=negated thrust=constant | vy0=+1.776431 t1= 4.304 d k= 5 P= 27.20 d x'(k)=    -6.41 m/s D=    1028 km miss=    38998 km
  mu=paper TU=sidereal C0=ballistic vy0=flipped alpha=table   thrust=constant | vy0=-1.776431 t1= 0.839 d k=11 P= 28.10 d x'(k)=  +186.20 m/s D=    -336 km miss=    30132 km
  mu=paper TU=sidereal C0=ballistic vy0=flipped alpha=negated thrust=constant | vy0=-1.776431 t1= 0.839 d k=11 P= 28.10 d x'(k)=  +186.20 m/s D=    -336 km miss=    30132 km
  mu=paper TU=sidereal C0=modified  vy0=table   alpha=table   thrust=constant | vy0=+1.816297 t1=18.014 d k= 1 P= 36.03 d x'(k)=  -133.32 m/s D=    -844 km miss=   287919 km
  mu=paper TU=sidereal C0=modified  vy0=table   alpha=negated thrust=constant | vy0=+1.816297 t1=18.014 d k= 1 P= 36.03 d x'(k)=  -133.32 m/s D=    -844 km miss=   287919 km
  mu=paper TU=sidereal C0=modified  vy0=flipped alpha=table   thrust=constant | vy0=-1.816297 t1= 1.274 d k= 2 P= 36.49 d x'(k)=  -117.92 m/s D=     657 km miss=   316444 km
  mu=paper TU=sidereal C0=modified  vy0=flipped alpha=negated thrust=constant | vy0=-1.816297 t1= 1.274 d k= 2 P= 36.49 d x'(k)=  -117.92 m/s D=     657 km miss=   316444 km
  mu=paper TU=posthoc  C0=ballistic vy0=table   alpha=table   thrust=constant | vy0=+1.776431 t1= 4.311 d k= 5 P= 27.26 d x'(k)=    -8.62 m/s D=     928 km miss=    41207 km
  mu=paper TU=posthoc  C0=ballistic vy0=table   alpha=negated thrust=constant | vy0=+1.776431 t1= 4.311 d k= 5 P= 27.26 d x'(k)=    -8.62 m/s D=     928 km miss=    41207 km
  mu=paper TU=posthoc  C0=ballistic vy0=flipped alpha=table   thrust=constant | vy0=-1.776431 t1= 0.843 d k=11 P= 28.21 d x'(k)=  +183.23 m/s D=    -324 km miss=    32418 km
  mu=paper TU=posthoc  C0=ballistic vy0=flipped alpha=negated thrust=constant | vy0=-1.776431 t1= 0.843 d k=11 P= 28.21 d x'(k)=  +183.23 m/s D=    -324 km miss=    32418 km
  mu=paper TU=posthoc  C0=modified  vy0=table   alpha=table   thrust=constant | vy0=+1.816674 t1=18.166 d k= 1 P= 36.33 d x'(k)=  -136.83 m/s D=    -716 km miss=   300342 km
  mu=paper TU=posthoc  C0=modified  vy0=table   alpha=negated thrust=constant | vy0=+1.816674 t1=18.166 d k= 1 P= 36.33 d x'(k)=  -136.83 m/s D=    -716 km miss=   300342 km
  mu=paper TU=posthoc  C0=modified  vy0=flipped alpha=table   thrust=constant | vy0=-1.816674 t1= 1.285 d k= 2 P= 36.65 d x'(k)=  -111.78 m/s D=     899 km miss=   322841 km
  mu=paper TU=posthoc  C0=modified  vy0=flipped alpha=negated thrust=constant | vy0=-1.816674 t1= 1.285 d k= 2 P= 36.65 d x'(k)=  -111.78 m/s D=     899 km miss=   322841 km
  mu=alt   TU=GM       C0=ballistic vy0=table   alpha=table   thrust=constant | vy0=+1.776679 t1= 4.299 d k= 5 P= 27.18 d x'(k)=    -6.86 m/s D=    1031 km miss=    40177 km
  mu=alt   TU=GM       C0=ballistic vy0=table   alpha=negated thrust=constant | vy0=+1.776679 t1= 4.299 d k= 5 P= 27.18 d x'(k)=    -6.86 m/s D=    1031 km miss=    40177 km
  mu=alt   TU=GM       C0=ballistic vy0=flipped alpha=table   thrust=constant | vy0=-1.776679 t1= 0.838 d k=11 P= 28.06 d x'(k)=  +186.54 m/s D=    -340 km miss=    29243 km
  mu=alt   TU=GM       C0=ballistic vy0=flipped alpha=negated thrust=constant | vy0=-1.776679 t1= 0.838 d k=11 P= 28.06 d x'(k)=  +186.54 m/s D=    -340 km miss=    29243 km
  mu=alt   TU=GM       C0=modified  vy0=table   alpha=table   thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=GM       C0=modified  vy0=table   alpha=negated thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=GM       C0=modified  vy0=flipped alpha=table   thrust=constant | vy0=-1.816433 t1= 1.271 d k= 2 P= 36.44 d x'(k)=  -119.63 m/s D=     584 km miss=   314536 km
  mu=alt   TU=GM       C0=modified  vy0=flipped alpha=negated thrust=constant | vy0=-1.816433 t1= 1.271 d k= 2 P= 36.44 d x'(k)=  -119.63 m/s D=     584 km miss=   314536 km
  mu=alt   TU=sidereal C0=ballistic vy0=table   alpha=table   thrust=constant | vy0=+1.776679 t1= 4.301 d k= 5 P= 27.20 d x'(k)=    -7.49 m/s D=    1031 km miss=    40816 km
  mu=alt   TU=sidereal C0=ballistic vy0=table   alpha=negated thrust=constant | vy0=+1.776679 t1= 4.301 d k= 5 P= 27.20 d x'(k)=    -7.49 m/s D=    1031 km miss=    40816 km
  mu=alt   TU=sidereal C0=ballistic vy0=flipped alpha=table   thrust=constant | vy0=-1.776679 t1= 0.839 d k=11 P= 28.10 d x'(k)=  +185.69 m/s D=    -337 km miss=    29994 km
  mu=alt   TU=sidereal C0=ballistic vy0=flipped alpha=negated thrust=constant | vy0=-1.776679 t1= 0.839 d k=11 P= 28.10 d x'(k)=  +185.69 m/s D=    -337 km miss=    29994 km
  mu=alt   TU=sidereal C0=modified  vy0=table   alpha=table   thrust=constant | vy0=+1.816539 t1=18.014 d k= 1 P= 36.03 d x'(k)=  -133.24 m/s D=    -847 km miss=   287940 km
  mu=alt   TU=sidereal C0=modified  vy0=table   alpha=negated thrust=constant | vy0=+1.816539 t1=18.014 d k= 1 P= 36.03 d x'(k)=  -133.24 m/s D=    -847 km miss=   287940 km
  mu=alt   TU=sidereal C0=modified  vy0=flipped alpha=table   thrust=constant | vy0=-1.816539 t1= 1.274 d k= 2 P= 36.49 d x'(k)=  -117.88 m/s D=     657 km miss=   316462 km
  mu=alt   TU=sidereal C0=modified  vy0=flipped alpha=negated thrust=constant | vy0=-1.816539 t1= 1.274 d k= 2 P= 36.49 d x'(k)=  -117.88 m/s D=     657 km miss=   316462 km
  mu=alt   TU=posthoc  C0=ballistic vy0=table   alpha=table   thrust=constant | vy0=+1.776679 t1= 4.309 d k= 5 P= 27.26 d x'(k)=    -9.70 m/s D=     772 km miss=    42626 km
  mu=alt   TU=posthoc  C0=ballistic vy0=table   alpha=negated thrust=constant | vy0=+1.776679 t1= 4.309 d k= 5 P= 27.26 d x'(k)=    -9.70 m/s D=     772 km miss=    42626 km
  mu=alt   TU=posthoc  C0=ballistic vy0=flipped alpha=table   thrust=constant | vy0=-1.776679 t1= 0.843 d k=11 P= 28.21 d x'(k)=  +182.72 m/s D=    -325 km miss=    32304 km
  mu=alt   TU=posthoc  C0=ballistic vy0=flipped alpha=negated thrust=constant | vy0=-1.776679 t1= 0.843 d k=11 P= 28.21 d x'(k)=  +182.72 m/s D=    -325 km miss=    32304 km
  mu=alt   TU=posthoc  C0=modified  vy0=table   alpha=table   thrust=constant | vy0=+1.816916 t1=18.167 d k= 1 P= 36.33 d x'(k)=  -136.75 m/s D=    -720 km miss=   300362 km
  mu=alt   TU=posthoc  C0=modified  vy0=table   alpha=negated thrust=constant | vy0=+1.816916 t1=18.167 d k= 1 P= 36.33 d x'(k)=  -136.75 m/s D=    -720 km miss=   300362 km
  mu=alt   TU=posthoc  C0=modified  vy0=flipped alpha=table   thrust=constant | vy0=-1.816916 t1= 1.285 d k= 2 P= 36.65 d x'(k)=  -111.74 m/s D=     899 km miss=   322858 km
  mu=alt   TU=posthoc  C0=modified  vy0=flipped alpha=negated thrust=constant | vy0=-1.816916 t1= 1.285 d k= 2 P= 36.65 d x'(k)=  -111.74 m/s D=     899 km miss=   322858 km

Orbit (b): C0=3.21 alpha=135 x0=1.07990 vy0>0 | paper D=5168 km, T=31.3 d
  mu=paper TU=GM       C0=ballistic vy0=table   alpha=table   thrust=mirror | vy0=+0.171510 t1= 2.157 d k= 8 P= 31.46 d x'(k)=  +573.87 m/s D=    -150 km miss=    37618 km
  mu=paper TU=GM       C0=ballistic vy0=table   alpha=negated thrust=mirror | vy0=+0.171510 t1= 1.960 d k= 8 P= 31.94 d x'(k)=   -53.25 m/s D=    -351 km miss=    36725 km
  mu=paper TU=GM       C0=ballistic vy0=flipped alpha=table   thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=GM       C0=ballistic vy0=flipped alpha=negated thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=GM       C0=modified  vy0=table   alpha=table   thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=GM       C0=modified  vy0=table   alpha=negated thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=GM       C0=modified  vy0=flipped alpha=table   thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=GM       C0=modified  vy0=flipped alpha=negated thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=sidereal C0=ballistic vy0=table   alpha=table   thrust=mirror | vy0=+0.171510 t1= 2.161 d k= 7 P= 31.06 d x'(k)=  +521.94 m/s D=     -56 km miss=    38179 km
  mu=paper TU=sidereal C0=ballistic vy0=table   alpha=negated thrust=mirror | vy0=+0.171510 t1= 1.962 d k= 8 P= 31.96 d x'(k)=   -54.17 m/s D=    -367 km miss=    35717 km
  mu=paper TU=sidereal C0=ballistic vy0=flipped alpha=table   thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=sidereal C0=ballistic vy0=flipped alpha=negated thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=sidereal C0=modified  vy0=table   alpha=table   thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=sidereal C0=modified  vy0=table   alpha=negated thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=sidereal C0=modified  vy0=flipped alpha=table   thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=sidereal C0=modified  vy0=flipped alpha=negated thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=posthoc  C0=ballistic vy0=table   alpha=table   thrust=mirror | vy0=+0.171510 t1= 2.172 d k= 7 P= 31.43 d x'(k)=  +514.81 m/s D=     113 km miss=    39833 km
  mu=paper TU=posthoc  C0=ballistic vy0=table   alpha=negated thrust=mirror | vy0=+0.171510 t1= 1.970 d k= 8 P= 32.03 d x'(k)=   -57.43 m/s D=    -423 km miss=    32492 km
  mu=paper TU=posthoc  C0=ballistic vy0=flipped alpha=table   thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=posthoc  C0=ballistic vy0=flipped alpha=negated thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=posthoc  C0=modified  vy0=table   alpha=table   thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=posthoc  C0=modified  vy0=table   alpha=negated thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=posthoc  C0=modified  vy0=flipped alpha=table   thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=posthoc  C0=modified  vy0=flipped alpha=negated thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=GM       C0=ballistic vy0=table   alpha=table   thrust=mirror | vy0=+0.171307 t1= 2.156 d k= 8 P= 31.38 d x'(k)=  +576.47 m/s D=    -189 km miss=    37204 km
  mu=alt   TU=GM       C0=ballistic vy0=table   alpha=negated thrust=mirror | vy0=+0.171307 t1= 1.959 d k= 8 P= 31.94 d x'(k)=   -52.26 m/s D=    -346 km miss=    37272 km
  mu=alt   TU=GM       C0=ballistic vy0=flipped alpha=table   thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=GM       C0=ballistic vy0=flipped alpha=negated thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=GM       C0=modified  vy0=table   alpha=table   thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=GM       C0=modified  vy0=table   alpha=negated thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=GM       C0=modified  vy0=flipped alpha=table   thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=GM       C0=modified  vy0=flipped alpha=negated thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=sidereal C0=ballistic vy0=table   alpha=table   thrust=mirror | vy0=+0.171307 t1= 2.159 d k= 8 P= 31.49 d x'(k)=  +574.46 m/s D=    -150 km miss=    37767 km
  mu=alt   TU=sidereal C0=ballistic vy0=table   alpha=negated thrust=mirror | vy0=+0.171307 t1= 1.961 d k= 8 P= 31.96 d x'(k)=   -53.19 m/s D=    -362 km miss=    36242 km
  mu=alt   TU=sidereal C0=ballistic vy0=flipped alpha=table   thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=sidereal C0=ballistic vy0=flipped alpha=negated thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=sidereal C0=modified  vy0=table   alpha=table   thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=sidereal C0=modified  vy0=table   alpha=negated thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=sidereal C0=modified  vy0=flipped alpha=table   thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=sidereal C0=modified  vy0=flipped alpha=negated thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=posthoc  C0=ballistic vy0=table   alpha=table   thrust=mirror | vy0=+0.171307 t1= 2.170 d k= 7 P= 31.36 d x'(k)=  +518.08 m/s D=      62 km miss=    39497 km
  mu=alt   TU=posthoc  C0=ballistic vy0=table   alpha=negated thrust=mirror | vy0=+0.171307 t1= 1.969 d k= 8 P= 32.04 d x'(k)=   -56.43 m/s D=    -418 km miss=    32948 km
  mu=alt   TU=posthoc  C0=ballistic vy0=flipped alpha=table   thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=posthoc  C0=ballistic vy0=flipped alpha=negated thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=posthoc  C0=modified  vy0=table   alpha=table   thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=posthoc  C0=modified  vy0=table   alpha=negated thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=posthoc  C0=modified  vy0=flipped alpha=table   thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=posthoc  C0=modified  vy0=flipped alpha=negated thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=GM       C0=ballistic vy0=table   alpha=table   thrust=constant | vy0=+0.171510 t1= 2.157 d k= 8 P= 31.46 d x'(k)=  +573.87 m/s D=    -150 km miss=    48600 km
  mu=paper TU=GM       C0=ballistic vy0=table   alpha=negated thrust=constant | vy0=+0.171510 t1= 1.960 d k= 8 P= 31.94 d x'(k)=   -53.25 m/s D=    -351 km miss=    20722 km
  mu=paper TU=GM       C0=ballistic vy0=flipped alpha=table   thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=GM       C0=ballistic vy0=flipped alpha=negated thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=GM       C0=modified  vy0=table   alpha=table   thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=GM       C0=modified  vy0=table   alpha=negated thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=GM       C0=modified  vy0=flipped alpha=table   thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=GM       C0=modified  vy0=flipped alpha=negated thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=sidereal C0=ballistic vy0=table   alpha=table   thrust=constant | vy0=+0.171510 t1= 2.161 d k= 7 P= 31.06 d x'(k)=  +521.94 m/s D=    -108 km miss=    48431 km
  mu=paper TU=sidereal C0=ballistic vy0=table   alpha=negated thrust=constant | vy0=+0.171510 t1= 1.962 d k= 8 P= 31.96 d x'(k)=   -54.17 m/s D=    -367 km miss=    18693 km
  mu=paper TU=sidereal C0=ballistic vy0=flipped alpha=table   thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=sidereal C0=ballistic vy0=flipped alpha=negated thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=sidereal C0=modified  vy0=table   alpha=table   thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=sidereal C0=modified  vy0=table   alpha=negated thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=sidereal C0=modified  vy0=flipped alpha=table   thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=sidereal C0=modified  vy0=flipped alpha=negated thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=posthoc  C0=ballistic vy0=table   alpha=table   thrust=constant | vy0=+0.171510 t1= 2.172 d k= 7 P= 31.43 d x'(k)=  +514.81 m/s D=      56 km miss=    42489 km
  mu=paper TU=posthoc  C0=ballistic vy0=table   alpha=negated thrust=constant | vy0=+0.171510 t1= 1.970 d k= 8 P= 32.03 d x'(k)=   -57.43 m/s D=    -423 km miss=    11907 km
  mu=paper TU=posthoc  C0=ballistic vy0=flipped alpha=table   thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=posthoc  C0=ballistic vy0=flipped alpha=negated thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=posthoc  C0=modified  vy0=table   alpha=table   thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=posthoc  C0=modified  vy0=table   alpha=negated thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=posthoc  C0=modified  vy0=flipped alpha=table   thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=posthoc  C0=modified  vy0=flipped alpha=negated thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=GM       C0=ballistic vy0=table   alpha=table   thrust=constant | vy0=+0.171307 t1= 2.156 d k= 8 P= 31.38 d x'(k)=  +576.47 m/s D=    -189 km miss=    48408 km
  mu=alt   TU=GM       C0=ballistic vy0=table   alpha=negated thrust=constant | vy0=+0.171307 t1= 1.959 d k= 8 P= 31.94 d x'(k)=   -52.26 m/s D=    -346 km miss=    22119 km
  mu=alt   TU=GM       C0=ballistic vy0=flipped alpha=table   thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=GM       C0=ballistic vy0=flipped alpha=negated thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=GM       C0=modified  vy0=table   alpha=table   thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=GM       C0=modified  vy0=table   alpha=negated thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=GM       C0=modified  vy0=flipped alpha=table   thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=GM       C0=modified  vy0=flipped alpha=negated thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=sidereal C0=ballistic vy0=table   alpha=table   thrust=constant | vy0=+0.171307 t1= 2.159 d k= 8 P= 31.49 d x'(k)=  +574.46 m/s D=    -150 km miss=    48567 km
  mu=alt   TU=sidereal C0=ballistic vy0=table   alpha=negated thrust=constant | vy0=+0.171307 t1= 1.961 d k= 8 P= 31.96 d x'(k)=   -53.19 m/s D=    -362 km miss=    20082 km
  mu=alt   TU=sidereal C0=ballistic vy0=flipped alpha=table   thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=sidereal C0=ballistic vy0=flipped alpha=negated thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=sidereal C0=modified  vy0=table   alpha=table   thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=sidereal C0=modified  vy0=table   alpha=negated thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=sidereal C0=modified  vy0=flipped alpha=table   thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=sidereal C0=modified  vy0=flipped alpha=negated thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=posthoc  C0=ballistic vy0=table   alpha=table   thrust=constant | vy0=+0.171307 t1= 2.170 d k= 7 P= 31.36 d x'(k)=  +518.08 m/s D=       7 km miss=    44011 km
  mu=alt   TU=posthoc  C0=ballistic vy0=table   alpha=negated thrust=constant | vy0=+0.171307 t1= 1.969 d k= 8 P= 32.04 d x'(k)=   -56.43 m/s D=    -418 km miss=    13212 km
  mu=alt   TU=posthoc  C0=ballistic vy0=flipped alpha=table   thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=posthoc  C0=ballistic vy0=flipped alpha=negated thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=posthoc  C0=modified  vy0=table   alpha=table   thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=posthoc  C0=modified  vy0=table   alpha=negated thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=posthoc  C0=modified  vy0=flipped alpha=table   thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=posthoc  C0=modified  vy0=flipped alpha=negated thrust=constant | no result (Moon impact, no start speed or no crossing)

Orbit (c): C0=3.00 alpha=90 x0=0.79661 vy0>0 | paper D=21420 km, T=54.3 d
  mu=paper TU=GM       C0=ballistic vy0=table   alpha=table   thrust=mirror | vy0=+0.452280 t1= 7.938 d k= 3 P= 25.82 d x'(k)=  +200.85 m/s D=   17275 km miss=   771548 km
  mu=paper TU=GM       C0=ballistic vy0=table   alpha=negated thrust=mirror | vy0=+0.452280 t1= 6.490 d k= 4 P= 57.42 d x'(k)=  -216.43 m/s D=    2845 km miss=  1443630 km
  mu=paper TU=GM       C0=ballistic vy0=flipped alpha=table   thrust=mirror | vy0=-0.452280 t1= 3.654 d k= 6 P= 53.75 d x'(k)=  +167.32 m/s D=   71773 km miss=    22103 km
  mu=paper TU=GM       C0=ballistic vy0=flipped alpha=negated thrust=mirror | vy0=-0.452280 t1= 3.761 d k= 6 P= 52.89 d x'(k)=  +591.74 m/s D=   71773 km miss=    36146 km
  mu=paper TU=GM       C0=modified  vy0=table   alpha=table   thrust=mirror | vy0=+0.452280 t1= 7.938 d k= 3 P= 25.82 d x'(k)=  +200.85 m/s D=   17275 km miss=   771548 km
  mu=paper TU=GM       C0=modified  vy0=table   alpha=negated thrust=mirror | vy0=+0.452280 t1= 6.490 d k= 4 P= 57.42 d x'(k)=  -216.43 m/s D=    2845 km miss=  1443630 km
  mu=paper TU=GM       C0=modified  vy0=flipped alpha=table   thrust=mirror | vy0=-0.452280 t1= 3.654 d k= 6 P= 53.75 d x'(k)=  +167.32 m/s D=   71773 km miss=    22103 km
  mu=paper TU=GM       C0=modified  vy0=flipped alpha=negated thrust=mirror | vy0=-0.452280 t1= 3.761 d k= 6 P= 52.89 d x'(k)=  +591.74 m/s D=   71773 km miss=    36146 km
  mu=paper TU=sidereal C0=ballistic vy0=table   alpha=table   thrust=mirror | vy0=+0.452280 t1= 7.951 d k= 3 P= 25.85 d x'(k)=  +200.77 m/s D=   17306 km miss=   772316 km
  mu=paper TU=sidereal C0=ballistic vy0=table   alpha=negated thrust=mirror | vy0=+0.452280 t1= 6.498 d k= 2 P= 57.49 d x'(k)=  -215.00 m/s D=    2876 km miss=  1434851 km
  mu=paper TU=sidereal C0=ballistic vy0=flipped alpha=table   thrust=mirror | vy0=-0.452280 t1= 3.658 d k= 6 P= 53.83 d x'(k)=  +165.89 m/s D=   71773 km miss=    23428 km
  mu=paper TU=sidereal C0=ballistic vy0=flipped alpha=negated thrust=mirror | vy0=-0.452280 t1= 3.766 d k= 6 P= 52.96 d x'(k)=  +590.95 m/s D=   71773 km miss=    38923 km
  mu=paper TU=sidereal C0=modified  vy0=table   alpha=table   thrust=mirror | vy0=+0.452280 t1= 7.951 d k= 3 P= 25.85 d x'(k)=  +200.77 m/s D=   17306 km miss=   772316 km
  mu=paper TU=sidereal C0=modified  vy0=table   alpha=negated thrust=mirror | vy0=+0.452280 t1= 6.498 d k= 2 P= 57.49 d x'(k)=  -215.00 m/s D=    2876 km miss=  1434851 km
  mu=paper TU=sidereal C0=modified  vy0=flipped alpha=table   thrust=mirror | vy0=-0.452280 t1= 3.658 d k= 6 P= 53.83 d x'(k)=  +165.89 m/s D=   71773 km miss=    23428 km
  mu=paper TU=sidereal C0=modified  vy0=flipped alpha=negated thrust=mirror | vy0=-0.452280 t1= 3.766 d k= 6 P= 52.96 d x'(k)=  +590.95 m/s D=   71773 km miss=    38923 km
  mu=paper TU=posthoc  C0=ballistic vy0=table   alpha=table   thrust=mirror | vy0=+0.452280 t1= 7.995 d k= 3 P= 25.95 d x'(k)=  +200.59 m/s D=   17402 km miss=   774877 km
  mu=paper TU=posthoc  C0=ballistic vy0=table   alpha=negated thrust=mirror | vy0=+0.452280 t1= 6.526 d k= 2 P= 57.76 d x'(k)=  -209.84 m/s D=    2989 km miss=  1403085 km
  mu=paper TU=posthoc  C0=ballistic vy0=flipped alpha=table   thrust=mirror | vy0=-0.452280 t1= 3.675 d k= 6 P= 54.09 d x'(k)=  +160.85 m/s D=   71773 km miss=    30518 km
  mu=paper TU=posthoc  C0=ballistic vy0=flipped alpha=negated thrust=mirror | vy0=-0.452280 t1= 3.785 d k= 6 P= 53.21 d x'(k)=  +588.17 m/s D=   71773 km miss=    48416 km
  mu=paper TU=posthoc  C0=modified  vy0=table   alpha=table   thrust=mirror | vy0=+0.452280 t1= 7.995 d k= 3 P= 25.95 d x'(k)=  +200.59 m/s D=   17402 km miss=   774877 km
  mu=paper TU=posthoc  C0=modified  vy0=table   alpha=negated thrust=mirror | vy0=+0.452280 t1= 6.526 d k= 2 P= 57.76 d x'(k)=  -209.84 m/s D=    2989 km miss=  1403085 km
  mu=paper TU=posthoc  C0=modified  vy0=flipped alpha=table   thrust=mirror | vy0=-0.452280 t1= 3.675 d k= 6 P= 54.09 d x'(k)=  +160.85 m/s D=   71773 km miss=    30518 km
  mu=paper TU=posthoc  C0=modified  vy0=flipped alpha=negated thrust=mirror | vy0=-0.452280 t1= 3.785 d k= 6 P= 53.21 d x'(k)=  +588.17 m/s D=   71773 km miss=    48416 km
  mu=alt   TU=GM       C0=ballistic vy0=table   alpha=table   thrust=mirror | vy0=+0.452252 t1= 7.940 d k= 3 P= 25.82 d x'(k)=  +200.87 m/s D=   17272 km miss=   771581 km
  mu=alt   TU=GM       C0=ballistic vy0=table   alpha=negated thrust=mirror | vy0=+0.452252 t1= 6.492 d k= 2 P= 57.42 d x'(k)=  -215.31 m/s D=    2870 km miss=  1437860 km
  mu=alt   TU=GM       C0=ballistic vy0=flipped alpha=table   thrust=mirror | vy0=-0.452252 t1= 3.653 d k= 6 P= 53.75 d x'(k)=  +167.37 m/s D=   71775 km miss=    22111 km
  mu=alt   TU=GM       C0=ballistic vy0=flipped alpha=negated thrust=mirror | vy0=-0.452252 t1= 3.761 d k= 6 P= 52.89 d x'(k)=  +591.74 m/s D=   71775 km miss=    36153 km
  mu=alt   TU=GM       C0=modified  vy0=table   alpha=table   thrust=mirror | vy0=+0.452252 t1= 7.940 d k= 3 P= 25.82 d x'(k)=  +200.87 m/s D=   17272 km miss=   771581 km
  mu=alt   TU=GM       C0=modified  vy0=table   alpha=negated thrust=mirror | vy0=+0.452252 t1= 6.492 d k= 2 P= 57.42 d x'(k)=  -215.31 m/s D=    2870 km miss=  1437860 km
  mu=alt   TU=GM       C0=modified  vy0=flipped alpha=table   thrust=mirror | vy0=-0.452252 t1= 3.653 d k= 6 P= 53.75 d x'(k)=  +167.37 m/s D=   71775 km miss=    22111 km
  mu=alt   TU=GM       C0=modified  vy0=flipped alpha=negated thrust=mirror | vy0=-0.452252 t1= 3.761 d k= 6 P= 52.89 d x'(k)=  +591.74 m/s D=   71775 km miss=    36153 km
  mu=alt   TU=sidereal C0=ballistic vy0=table   alpha=table   thrust=mirror | vy0=+0.452252 t1= 7.953 d k= 3 P= 25.85 d x'(k)=  +200.80 m/s D=   17303 km miss=   772348 km
  mu=alt   TU=sidereal C0=ballistic vy0=table   alpha=negated thrust=mirror | vy0=+0.452252 t1= 6.500 d k= 2 P= 57.50 d x'(k)=  -213.86 m/s D=    2901 km miss=  1428993 km
  mu=alt   TU=sidereal C0=ballistic vy0=flipped alpha=table   thrust=mirror | vy0=-0.452252 t1= 3.658 d k= 6 P= 53.83 d x'(k)=  +165.93 m/s D=   71775 km miss=    23436 km
  mu=alt   TU=sidereal C0=ballistic vy0=flipped alpha=negated thrust=mirror | vy0=-0.452252 t1= 3.766 d k= 6 P= 52.96 d x'(k)=  +590.95 m/s D=   71775 km miss=    38930 km
  mu=alt   TU=sidereal C0=modified  vy0=table   alpha=table   thrust=mirror | vy0=+0.452252 t1= 7.953 d k= 3 P= 25.85 d x'(k)=  +200.80 m/s D=   17303 km miss=   772348 km
  mu=alt   TU=sidereal C0=modified  vy0=table   alpha=negated thrust=mirror | vy0=+0.452252 t1= 6.500 d k= 2 P= 57.50 d x'(k)=  -213.86 m/s D=    2901 km miss=  1428993 km
  mu=alt   TU=sidereal C0=modified  vy0=flipped alpha=table   thrust=mirror | vy0=-0.452252 t1= 3.658 d k= 6 P= 53.83 d x'(k)=  +165.93 m/s D=   71775 km miss=    23436 km
  mu=alt   TU=sidereal C0=modified  vy0=flipped alpha=negated thrust=mirror | vy0=-0.452252 t1= 3.766 d k= 6 P= 52.96 d x'(k)=  +590.95 m/s D=   71775 km miss=    38930 km
  mu=alt   TU=posthoc  C0=ballistic vy0=table   alpha=table   thrust=mirror | vy0=+0.452252 t1= 7.997 d k= 3 P= 25.95 d x'(k)=  +200.62 m/s D=   17399 km miss=   774907 km
  mu=alt   TU=posthoc  C0=ballistic vy0=table   alpha=negated thrust=mirror | vy0=+0.452252 t1= 6.528 d k= 2 P= 57.77 d x'(k)=  -208.64 m/s D=    3014 km miss=  1396911 km
  mu=alt   TU=posthoc  C0=ballistic vy0=flipped alpha=table   thrust=mirror | vy0=-0.452252 t1= 3.675 d k= 6 P= 54.09 d x'(k)=  +160.89 m/s D=   71775 km miss=    30524 km
  mu=alt   TU=posthoc  C0=ballistic vy0=flipped alpha=negated thrust=mirror | vy0=-0.452252 t1= 3.785 d k= 6 P= 53.21 d x'(k)=  +588.17 m/s D=   71775 km miss=    48423 km
  mu=alt   TU=posthoc  C0=modified  vy0=table   alpha=table   thrust=mirror | vy0=+0.452252 t1= 7.997 d k= 3 P= 25.95 d x'(k)=  +200.62 m/s D=   17399 km miss=   774907 km
  mu=alt   TU=posthoc  C0=modified  vy0=table   alpha=negated thrust=mirror | vy0=+0.452252 t1= 6.528 d k= 2 P= 57.77 d x'(k)=  -208.64 m/s D=    3014 km miss=  1396911 km
  mu=alt   TU=posthoc  C0=modified  vy0=flipped alpha=table   thrust=mirror | vy0=-0.452252 t1= 3.675 d k= 6 P= 54.09 d x'(k)=  +160.89 m/s D=   71775 km miss=    30524 km
  mu=alt   TU=posthoc  C0=modified  vy0=flipped alpha=negated thrust=mirror | vy0=-0.452252 t1= 3.785 d k= 6 P= 53.21 d x'(k)=  +588.17 m/s D=   71775 km miss=    48423 km
  mu=paper TU=GM       C0=ballistic vy0=table   alpha=table   thrust=constant | vy0=+0.452280 t1= 7.938 d k= 3 P= 25.82 d x'(k)=  +200.85 m/s D=   17275 km miss=   963927 km
  mu=paper TU=GM       C0=ballistic vy0=table   alpha=negated thrust=constant | vy0=+0.452280 t1= 6.490 d k= 4 P= 57.42 d x'(k)=  -216.43 m/s D=    2845 km miss=  1082218 km
  mu=paper TU=GM       C0=ballistic vy0=flipped alpha=table   thrust=constant | vy0=-0.452280 t1= 3.654 d k= 6 P= 53.75 d x'(k)=  +167.32 m/s D=   71773 km miss=    35096 km
  mu=paper TU=GM       C0=ballistic vy0=flipped alpha=negated thrust=constant | vy0=-0.452280 t1= 3.761 d k= 6 P= 52.89 d x'(k)=  +591.74 m/s D=   71773 km miss=    43905 km
  mu=paper TU=GM       C0=modified  vy0=table   alpha=table   thrust=constant | vy0=+0.452280 t1= 7.938 d k= 3 P= 25.82 d x'(k)=  +200.85 m/s D=   17275 km miss=   963927 km
  mu=paper TU=GM       C0=modified  vy0=table   alpha=negated thrust=constant | vy0=+0.452280 t1= 6.490 d k= 4 P= 57.42 d x'(k)=  -216.43 m/s D=    2845 km miss=  1082218 km
  mu=paper TU=GM       C0=modified  vy0=flipped alpha=table   thrust=constant | vy0=-0.452280 t1= 3.654 d k= 6 P= 53.75 d x'(k)=  +167.32 m/s D=   71773 km miss=    35096 km
  mu=paper TU=GM       C0=modified  vy0=flipped alpha=negated thrust=constant | vy0=-0.452280 t1= 3.761 d k= 6 P= 52.89 d x'(k)=  +591.74 m/s D=   71773 km miss=    43905 km
  mu=paper TU=sidereal C0=ballistic vy0=table   alpha=table   thrust=constant | vy0=+0.452280 t1= 7.951 d k= 3 P= 25.85 d x'(k)=  +200.77 m/s D=   17306 km miss=   974643 km
  mu=paper TU=sidereal C0=ballistic vy0=table   alpha=negated thrust=constant | vy0=+0.452280 t1= 6.498 d k= 2 P= 57.49 d x'(k)=  -215.00 m/s D=    2876 km miss=  1072949 km
  mu=paper TU=sidereal C0=ballistic vy0=flipped alpha=table   thrust=constant | vy0=-0.452280 t1= 3.658 d k= 6 P= 53.83 d x'(k)=  +165.89 m/s D=   71773 km miss=    37470 km
  mu=paper TU=sidereal C0=ballistic vy0=flipped alpha=negated thrust=constant | vy0=-0.452280 t1= 3.766 d k= 6 P= 52.96 d x'(k)=  +590.95 m/s D=   71773 km miss=    45709 km
  mu=paper TU=sidereal C0=modified  vy0=table   alpha=table   thrust=constant | vy0=+0.452280 t1= 7.951 d k= 3 P= 25.85 d x'(k)=  +200.77 m/s D=   17306 km miss=   974643 km
  mu=paper TU=sidereal C0=modified  vy0=table   alpha=negated thrust=constant | vy0=+0.452280 t1= 6.498 d k= 2 P= 57.49 d x'(k)=  -215.00 m/s D=    2876 km miss=  1072949 km
  mu=paper TU=sidereal C0=modified  vy0=flipped alpha=table   thrust=constant | vy0=-0.452280 t1= 3.658 d k= 6 P= 53.83 d x'(k)=  +165.89 m/s D=   71773 km miss=    37470 km
  mu=paper TU=sidereal C0=modified  vy0=flipped alpha=negated thrust=constant | vy0=-0.452280 t1= 3.766 d k= 6 P= 52.96 d x'(k)=  +590.95 m/s D=   71773 km miss=    45709 km
  mu=paper TU=posthoc  C0=ballistic vy0=table   alpha=table   thrust=constant | vy0=+0.452280 t1= 7.995 d k= 3 P= 25.95 d x'(k)=  +200.59 m/s D=   17402 km miss=  1012972 km
  mu=paper TU=posthoc  C0=ballistic vy0=table   alpha=negated thrust=constant | vy0=+0.452280 t1= 6.526 d k= 2 P= 57.76 d x'(k)=  -209.84 m/s D=    2989 km miss=  1039640 km
  mu=paper TU=posthoc  C0=ballistic vy0=flipped alpha=table   thrust=constant | vy0=-0.452280 t1= 3.675 d k= 6 P= 54.09 d x'(k)=  +160.85 m/s D=   71773 km miss=    46688 km
  mu=paper TU=posthoc  C0=ballistic vy0=flipped alpha=negated thrust=constant | vy0=-0.452280 t1= 3.785 d k= 6 P= 53.21 d x'(k)=  +588.17 m/s D=   71773 km miss=    53357 km
  mu=paper TU=posthoc  C0=modified  vy0=table   alpha=table   thrust=constant | vy0=+0.452280 t1= 7.995 d k= 3 P= 25.95 d x'(k)=  +200.59 m/s D=   17402 km miss=  1012972 km
  mu=paper TU=posthoc  C0=modified  vy0=table   alpha=negated thrust=constant | vy0=+0.452280 t1= 6.526 d k= 2 P= 57.76 d x'(k)=  -209.84 m/s D=    2989 km miss=  1039640 km
  mu=paper TU=posthoc  C0=modified  vy0=flipped alpha=table   thrust=constant | vy0=-0.452280 t1= 3.675 d k= 6 P= 54.09 d x'(k)=  +160.85 m/s D=   71773 km miss=    46688 km
  mu=paper TU=posthoc  C0=modified  vy0=flipped alpha=negated thrust=constant | vy0=-0.452280 t1= 3.785 d k= 6 P= 53.21 d x'(k)=  +588.17 m/s D=   71773 km miss=    53357 km
  mu=alt   TU=GM       C0=ballistic vy0=table   alpha=table   thrust=constant | vy0=+0.452252 t1= 7.940 d k= 3 P= 25.82 d x'(k)=  +200.87 m/s D=   17272 km miss=   964211 km
  mu=alt   TU=GM       C0=ballistic vy0=table   alpha=negated thrust=constant | vy0=+0.452252 t1= 6.492 d k= 2 P= 57.42 d x'(k)=  -215.31 m/s D=    2870 km miss=  1076434 km
  mu=alt   TU=GM       C0=ballistic vy0=flipped alpha=table   thrust=constant | vy0=-0.452252 t1= 3.653 d k= 6 P= 53.75 d x'(k)=  +167.37 m/s D=   71775 km miss=    35101 km
  mu=alt   TU=GM       C0=ballistic vy0=flipped alpha=negated thrust=constant | vy0=-0.452252 t1= 3.761 d k= 6 P= 52.89 d x'(k)=  +591.74 m/s D=   71775 km miss=    43912 km
  mu=alt   TU=GM       C0=modified  vy0=table   alpha=table   thrust=constant | vy0=+0.452252 t1= 7.940 d k= 3 P= 25.82 d x'(k)=  +200.87 m/s D=   17272 km miss=   964211 km
  mu=alt   TU=GM       C0=modified  vy0=table   alpha=negated thrust=constant | vy0=+0.452252 t1= 6.492 d k= 2 P= 57.42 d x'(k)=  -215.31 m/s D=    2870 km miss=  1076434 km
  mu=alt   TU=GM       C0=modified  vy0=flipped alpha=table   thrust=constant | vy0=-0.452252 t1= 3.653 d k= 6 P= 53.75 d x'(k)=  +167.37 m/s D=   71775 km miss=    35101 km
  mu=alt   TU=GM       C0=modified  vy0=flipped alpha=negated thrust=constant | vy0=-0.452252 t1= 3.761 d k= 6 P= 52.89 d x'(k)=  +591.74 m/s D=   71775 km miss=    43912 km
  mu=alt   TU=sidereal C0=ballistic vy0=table   alpha=table   thrust=constant | vy0=+0.452252 t1= 7.953 d k= 3 P= 25.85 d x'(k)=  +200.80 m/s D=   17303 km miss=   974937 km
  mu=alt   TU=sidereal C0=ballistic vy0=table   alpha=negated thrust=constant | vy0=+0.452252 t1= 6.500 d k= 2 P= 57.50 d x'(k)=  -213.86 m/s D=    2901 km miss=  1067083 km
  mu=alt   TU=sidereal C0=ballistic vy0=flipped alpha=table   thrust=constant | vy0=-0.452252 t1= 3.658 d k= 6 P= 53.83 d x'(k)=  +165.93 m/s D=   71775 km miss=    37475 km
  mu=alt   TU=sidereal C0=ballistic vy0=flipped alpha=negated thrust=constant | vy0=-0.452252 t1= 3.766 d k= 6 P= 52.96 d x'(k)=  +590.95 m/s D=   71775 km miss=    45715 km
  mu=alt   TU=sidereal C0=modified  vy0=table   alpha=table   thrust=constant | vy0=+0.452252 t1= 7.953 d k= 3 P= 25.85 d x'(k)=  +200.80 m/s D=   17303 km miss=   974937 km
  mu=alt   TU=sidereal C0=modified  vy0=table   alpha=negated thrust=constant | vy0=+0.452252 t1= 6.500 d k= 2 P= 57.50 d x'(k)=  -213.86 m/s D=    2901 km miss=  1067083 km
  mu=alt   TU=sidereal C0=modified  vy0=flipped alpha=table   thrust=constant | vy0=-0.452252 t1= 3.658 d k= 6 P= 53.83 d x'(k)=  +165.93 m/s D=   71775 km miss=    37475 km
  mu=alt   TU=sidereal C0=modified  vy0=flipped alpha=negated thrust=constant | vy0=-0.452252 t1= 3.766 d k= 6 P= 52.96 d x'(k)=  +590.95 m/s D=   71775 km miss=    45715 km
  mu=alt   TU=posthoc  C0=ballistic vy0=table   alpha=table   thrust=constant | vy0=+0.452252 t1= 7.997 d k= 3 P= 25.95 d x'(k)=  +200.62 m/s D=   17399 km miss=  1013305 km
  mu=alt   TU=posthoc  C0=ballistic vy0=table   alpha=negated thrust=constant | vy0=+0.452252 t1= 6.528 d k= 2 P= 57.77 d x'(k)=  -208.64 m/s D=    3014 km miss=  1033482 km
  mu=alt   TU=posthoc  C0=ballistic vy0=flipped alpha=table   thrust=constant | vy0=-0.452252 t1= 3.675 d k= 6 P= 54.09 d x'(k)=  +160.89 m/s D=   71775 km miss=    46692 km
  mu=alt   TU=posthoc  C0=ballistic vy0=flipped alpha=negated thrust=constant | vy0=-0.452252 t1= 3.785 d k= 6 P= 53.21 d x'(k)=  +588.17 m/s D=   71775 km miss=    53361 km
  mu=alt   TU=posthoc  C0=modified  vy0=table   alpha=table   thrust=constant | vy0=+0.452252 t1= 7.997 d k= 3 P= 25.95 d x'(k)=  +200.62 m/s D=   17399 km miss=  1013305 km
  mu=alt   TU=posthoc  C0=modified  vy0=table   alpha=negated thrust=constant | vy0=+0.452252 t1= 6.528 d k= 2 P= 57.77 d x'(k)=  -208.64 m/s D=    3014 km miss=  1033482 km
  mu=alt   TU=posthoc  C0=modified  vy0=flipped alpha=table   thrust=constant | vy0=-0.452252 t1= 3.675 d k= 6 P= 54.09 d x'(k)=  +160.89 m/s D=   71775 km miss=    46692 km
  mu=alt   TU=posthoc  C0=modified  vy0=flipped alpha=negated thrust=constant | vy0=-0.452252 t1= 3.785 d k= 6 P= 53.21 d x'(k)=  +588.17 m/s D=   71775 km miss=    53361 km

Orbit (d): C0=2.91 alpha=315 x0=0.95500 vy0<0 | paper D=10790 km, T=70.6 d
  mu=paper TU=GM       C0=ballistic vy0=table   alpha=table   thrust=mirror | vy0=-0.885980 t1=10.021 d k= 3 P= 93.29 d x'(k)=  +395.35 m/s D=   10888 km miss=   222551 km
  mu=paper TU=GM       C0=ballistic vy0=table   alpha=negated thrust=mirror | vy0=-0.885980 t1=11.309 d k= 2 P= 33.71 d x'(k)=  +155.23 m/s D=   10888 km miss=   434245 km
  mu=paper TU=GM       C0=ballistic vy0=flipped alpha=table   thrust=mirror | vy0=+0.885980 t1= 2.650 d k= 2 P= 47.35 d x'(k)=   +18.00 m/s D=   10888 km miss=   345433 km
  mu=paper TU=GM       C0=ballistic vy0=flipped alpha=negated thrust=mirror | vy0=+0.885980 t1= 2.863 d k= 3 P= 78.09 d x'(k)=   +19.75 m/s D=   10888 km miss=   430085 km
  mu=paper TU=GM       C0=modified  vy0=table   alpha=table   thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=GM       C0=modified  vy0=table   alpha=negated thrust=mirror | vy0=-0.939095 t1= 8.755 d k= 3 P= 78.94 d x'(k)=    +5.32 m/s D=   10888 km miss=   169170 km
  mu=paper TU=GM       C0=modified  vy0=flipped alpha=table   thrust=mirror | vy0=+0.939095 t1= 3.201 d k= 3 P= 72.72 d x'(k)=  +169.39 m/s D=   10888 km miss=  1479449 km
  mu=paper TU=GM       C0=modified  vy0=flipped alpha=negated thrust=mirror | vy0=+0.939095 t1= 3.420 d k= 3 P= 72.40 d x'(k)=  +421.89 m/s D=   10888 km miss=  3074268 km
  mu=paper TU=sidereal C0=ballistic vy0=table   alpha=table   thrust=mirror | vy0=-0.885980 t1=10.037 d k= 3 P= 93.45 d x'(k)=  +395.43 m/s D=   10888 km miss=   216631 km
  mu=paper TU=sidereal C0=ballistic vy0=table   alpha=negated thrust=mirror | vy0=-0.885980 t1=11.333 d k= 2 P= 33.63 d x'(k)=  +155.84 m/s D=   10888 km miss=   444179 km
  mu=paper TU=sidereal C0=ballistic vy0=flipped alpha=table   thrust=mirror | vy0=+0.885980 t1= 2.653 d k= 2 P= 47.40 d x'(k)=   +17.50 m/s D=   10888 km miss=   279752 km
  mu=paper TU=sidereal C0=ballistic vy0=flipped alpha=negated thrust=mirror | vy0=+0.885980 t1= 2.867 d k= 3 P= 78.18 d x'(k)=   +21.10 m/s D=   10888 km miss=   440414 km
  mu=paper TU=sidereal C0=modified  vy0=table   alpha=table   thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=sidereal C0=modified  vy0=table   alpha=negated thrust=mirror | vy0=-0.939235 t1= 8.765 d k= 3 P= 79.02 d x'(k)=    +3.81 m/s D=   10888 km miss=   169747 km
  mu=paper TU=sidereal C0=modified  vy0=flipped alpha=table   thrust=mirror | vy0=+0.939235 t1= 3.206 d k= 3 P= 72.81 d x'(k)=  +170.39 m/s D=   10888 km miss=  1481651 km
  mu=paper TU=sidereal C0=modified  vy0=flipped alpha=negated thrust=mirror | vy0=+0.939235 t1= 3.427 d k= 3 P= 72.49 d x'(k)=  +422.87 m/s D=   10888 km miss=  3072828 km
  mu=paper TU=posthoc  C0=ballistic vy0=table   alpha=table   thrust=mirror | vy0=-0.885980 t1=10.090 d k= 3 P= 94.00 d x'(k)=  +395.81 m/s D=   10888 km miss=   199827 km
  mu=paper TU=posthoc  C0=ballistic vy0=table   alpha=negated thrust=mirror | vy0=-0.885980 t1=11.419 d k= 2 P= 33.37 d x'(k)=  +158.07 m/s D=   10888 km miss=   479398 km
  mu=paper TU=posthoc  C0=ballistic vy0=flipped alpha=table   thrust=mirror | vy0=+0.885980 t1= 2.665 d k= 2 P= 47.60 d x'(k)=   +15.74 m/s D=   10888 km miss=    60432 km
  mu=paper TU=posthoc  C0=ballistic vy0=flipped alpha=negated thrust=mirror | vy0=+0.885980 t1= 2.882 d k= 3 P= 78.49 d x'(k)=   +25.82 m/s D=   10888 km miss=   477321 km
  mu=paper TU=posthoc  C0=modified  vy0=table   alpha=table   thrust=mirror | vy0=-0.939730 t1= 8.551 d k= 5 P= 46.42 d x'(k)=  +748.76 m/s D=    -635 km miss=   802808 km
  mu=paper TU=posthoc  C0=modified  vy0=table   alpha=negated thrust=mirror | vy0=-0.939730 t1= 8.802 d k= 3 P= 79.30 d x'(k)=    -1.41 m/s D=    8949 km miss=   177113 km
  mu=paper TU=posthoc  C0=modified  vy0=flipped alpha=table   thrust=mirror | vy0=+0.939730 t1= 3.225 d k= 3 P= 73.11 d x'(k)=  +173.89 m/s D=   10888 km miss=  1489188 km
  mu=paper TU=posthoc  C0=modified  vy0=flipped alpha=negated thrust=mirror | vy0=+0.939730 t1= 3.448 d k= 3 P= 72.81 d x'(k)=  +426.30 m/s D=   10888 km miss=  3067783 km
  mu=alt   TU=GM       C0=ballistic vy0=table   alpha=table   thrust=mirror | vy0=-0.885779 t1=10.019 d k= 3 P= 93.26 d x'(k)=  +394.65 m/s D=   10890 km miss=   226796 km
  mu=alt   TU=GM       C0=ballistic vy0=table   alpha=negated thrust=mirror | vy0=-0.885779 t1=11.304 d k= 2 P= 33.75 d x'(k)=  +155.16 m/s D=   10890 km miss=   428970 km
  mu=alt   TU=GM       C0=ballistic vy0=flipped alpha=table   thrust=mirror | vy0=+0.885779 t1= 2.650 d k= 2 P= 47.35 d x'(k)=   +17.97 m/s D=   10890 km miss=   342498 km
  mu=alt   TU=GM       C0=ballistic vy0=flipped alpha=negated thrust=mirror | vy0=+0.885779 t1= 2.863 d k= 3 P= 78.09 d x'(k)=   +19.82 m/s D=   10890 km miss=   430320 km
  mu=alt   TU=GM       C0=modified  vy0=table   alpha=table   thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=GM       C0=modified  vy0=table   alpha=negated thrust=mirror | vy0=-0.938904 t1= 8.753 d k= 3 P= 78.92 d x'(k)=    +3.61 m/s D=   10890 km miss=   168610 km
  mu=alt   TU=GM       C0=modified  vy0=flipped alpha=table   thrust=mirror | vy0=+0.938904 t1= 3.202 d k= 3 P= 72.72 d x'(k)=  +169.45 m/s D=   10890 km miss=  1479905 km
  mu=alt   TU=GM       C0=modified  vy0=flipped alpha=negated thrust=mirror | vy0=+0.938904 t1= 3.421 d k= 3 P= 72.40 d x'(k)=  +421.97 m/s D=   10890 km miss=  3074716 km
  mu=alt   TU=sidereal C0=ballistic vy0=table   alpha=table   thrust=mirror | vy0=-0.885779 t1=10.034 d k= 3 P= 93.42 d x'(k)=  +394.72 m/s D=   10890 km miss=   220688 km
  mu=alt   TU=sidereal C0=ballistic vy0=table   alpha=negated thrust=mirror | vy0=-0.885779 t1=11.328 d k= 2 P= 33.67 d x'(k)=  +155.76 m/s D=   10890 km miss=   438923 km
  mu=alt   TU=sidereal C0=ballistic vy0=flipped alpha=table   thrust=mirror | vy0=+0.885779 t1= 2.654 d k= 2 P= 47.40 d x'(k)=   +17.47 m/s D=   10890 km miss=   276834 km
  mu=alt   TU=sidereal C0=ballistic vy0=flipped alpha=negated thrust=mirror | vy0=+0.885779 t1= 2.868 d k= 3 P= 78.18 d x'(k)=   +21.18 m/s D=   10890 km miss=   440655 km
  mu=alt   TU=sidereal C0=modified  vy0=table   alpha=table   thrust=mirror | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=sidereal C0=modified  vy0=table   alpha=negated thrust=mirror | vy0=-0.939045 t1= 8.763 d k= 3 P= 79.00 d x'(k)=    +2.11 m/s D=   10890 km miss=   169331 km
  mu=alt   TU=sidereal C0=modified  vy0=flipped alpha=table   thrust=mirror | vy0=+0.939045 t1= 3.207 d k= 3 P= 72.81 d x'(k)=  +170.46 m/s D=   10890 km miss=  1482104 km
  mu=alt   TU=sidereal C0=modified  vy0=flipped alpha=negated thrust=mirror | vy0=+0.939045 t1= 3.427 d k= 3 P= 72.49 d x'(k)=  +422.95 m/s D=   10890 km miss=  3073274 km
  mu=alt   TU=posthoc  C0=ballistic vy0=table   alpha=table   thrust=mirror | vy0=-0.885779 t1=10.087 d k= 3 P= 93.96 d x'(k)=  +395.10 m/s D=   10890 km miss=   202858 km
  mu=alt   TU=posthoc  C0=ballistic vy0=table   alpha=negated thrust=mirror | vy0=-0.885779 t1=11.414 d k= 2 P= 33.40 d x'(k)=  +157.97 m/s D=   10890 km miss=   474229 km
  mu=alt   TU=posthoc  C0=ballistic vy0=flipped alpha=table   thrust=mirror | vy0=+0.885779 t1= 2.665 d k= 2 P= 47.60 d x'(k)=   +15.72 m/s D=   10890 km miss=    58042 km
  mu=alt   TU=posthoc  C0=ballistic vy0=flipped alpha=negated thrust=mirror | vy0=+0.885779 t1= 2.882 d k= 3 P= 78.49 d x'(k)=   +25.89 m/s D=   10890 km miss=   477580 km
  mu=alt   TU=posthoc  C0=modified  vy0=table   alpha=table   thrust=mirror | vy0=-0.939539 t1= 8.549 d k= 5 P= 46.40 d x'(k)=  +749.41 m/s D=    -565 km miss=   806721 km
  mu=alt   TU=posthoc  C0=modified  vy0=table   alpha=negated thrust=mirror | vy0=-0.939539 t1= 8.800 d k= 3 P= 79.28 d x'(k)=    -3.09 m/s D=    6789 km miss=   177266 km
  mu=alt   TU=posthoc  C0=modified  vy0=flipped alpha=table   thrust=mirror | vy0=+0.939539 t1= 3.225 d k= 3 P= 73.11 d x'(k)=  +173.96 m/s D=   10890 km miss=  1489631 km
  mu=alt   TU=posthoc  C0=modified  vy0=flipped alpha=negated thrust=mirror | vy0=+0.939539 t1= 3.449 d k= 3 P= 72.81 d x'(k)=  +426.38 m/s D=   10890 km miss=  3068224 km
  mu=paper TU=GM       C0=ballistic vy0=table   alpha=table   thrust=constant | vy0=-0.885980 t1=10.021 d k= 3 P= 93.29 d x'(k)=  +395.35 m/s D=   10888 km miss=   560414 km
  mu=paper TU=GM       C0=ballistic vy0=table   alpha=negated thrust=constant | vy0=-0.885980 t1=11.309 d k= 2 P= 33.71 d x'(k)=  +155.23 m/s D=   10888 km miss=  2036893 km
  mu=paper TU=GM       C0=ballistic vy0=flipped alpha=table   thrust=constant | vy0=+0.885980 t1= 2.650 d k= 2 P= 47.35 d x'(k)=   +18.00 m/s D=   10888 km miss=   606539 km
  mu=paper TU=GM       C0=ballistic vy0=flipped alpha=negated thrust=constant | vy0=+0.885980 t1= 2.863 d k= 3 P= 78.09 d x'(k)=   +19.75 m/s D=   10888 km miss=   359609 km
  mu=paper TU=GM       C0=modified  vy0=table   alpha=table   thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=GM       C0=modified  vy0=table   alpha=negated thrust=constant | vy0=-0.939095 t1= 8.755 d k= 3 P= 78.94 d x'(k)=    +5.32 m/s D=   10888 km miss=   246313 km
  mu=paper TU=GM       C0=modified  vy0=flipped alpha=table   thrust=constant | vy0=+0.939095 t1= 3.201 d k= 3 P= 72.72 d x'(k)=  +169.39 m/s D=   10888 km miss=  1782676 km
  mu=paper TU=GM       C0=modified  vy0=flipped alpha=negated thrust=constant | vy0=+0.939095 t1= 3.420 d k= 3 P= 72.40 d x'(k)=  +421.89 m/s D=   10888 km miss=  2793283 km
  mu=paper TU=sidereal C0=ballistic vy0=table   alpha=table   thrust=constant | vy0=-0.885980 t1=10.037 d k= 3 P= 93.45 d x'(k)=  +395.43 m/s D=   10888 km miss=   560029 km
  mu=paper TU=sidereal C0=ballistic vy0=table   alpha=negated thrust=constant | vy0=-0.885980 t1=11.333 d k= 2 P= 33.63 d x'(k)=  +155.84 m/s D=   10888 km miss=  2103652 km
  mu=paper TU=sidereal C0=ballistic vy0=flipped alpha=table   thrust=constant | vy0=+0.885980 t1= 2.653 d k= 2 P= 47.40 d x'(k)=   +17.50 m/s D=   10888 km miss=   604269 km
  mu=paper TU=sidereal C0=ballistic vy0=flipped alpha=negated thrust=constant | vy0=+0.885980 t1= 2.867 d k= 3 P= 78.18 d x'(k)=   +21.10 m/s D=   10888 km miss=   361570 km
  mu=paper TU=sidereal C0=modified  vy0=table   alpha=table   thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=sidereal C0=modified  vy0=table   alpha=negated thrust=constant | vy0=-0.939235 t1= 8.765 d k= 3 P= 79.02 d x'(k)=    +3.81 m/s D=   10888 km miss=   245364 km
  mu=paper TU=sidereal C0=modified  vy0=flipped alpha=table   thrust=constant | vy0=+0.939235 t1= 3.206 d k= 3 P= 72.81 d x'(k)=  +170.39 m/s D=   10888 km miss=  1784374 km
  mu=paper TU=sidereal C0=modified  vy0=flipped alpha=negated thrust=constant | vy0=+0.939235 t1= 3.427 d k= 3 P= 72.49 d x'(k)=  +422.87 m/s D=   10888 km miss=  2792020 km
  mu=paper TU=posthoc  C0=ballistic vy0=table   alpha=table   thrust=constant | vy0=-0.885980 t1=10.090 d k= 3 P= 94.00 d x'(k)=  +395.81 m/s D=   10888 km miss=   559020 km
  mu=paper TU=posthoc  C0=ballistic vy0=table   alpha=negated thrust=constant | vy0=-0.885980 t1=11.419 d k= 2 P= 33.37 d x'(k)=  +158.07 m/s D=   10888 km miss=  2395765 km
  mu=paper TU=posthoc  C0=ballistic vy0=flipped alpha=table   thrust=constant | vy0=+0.885980 t1= 2.665 d k= 2 P= 47.60 d x'(k)=   +15.74 m/s D=   10888 km miss=   595346 km
  mu=paper TU=posthoc  C0=ballistic vy0=flipped alpha=negated thrust=constant | vy0=+0.885980 t1= 2.882 d k= 3 P= 78.49 d x'(k)=   +25.82 m/s D=   10888 km miss=   372690 km
  mu=paper TU=posthoc  C0=modified  vy0=table   alpha=table   thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=paper TU=posthoc  C0=modified  vy0=table   alpha=negated thrust=constant | vy0=-0.939730 t1= 8.802 d k= 3 P= 79.30 d x'(k)=    -1.41 m/s D=   10888 km miss=   248809 km
  mu=paper TU=posthoc  C0=modified  vy0=flipped alpha=table   thrust=constant | vy0=+0.939730 t1= 3.225 d k= 3 P= 73.11 d x'(k)=  +173.89 m/s D=   10888 km miss=  1790273 km
  mu=paper TU=posthoc  C0=modified  vy0=flipped alpha=negated thrust=constant | vy0=+0.939730 t1= 3.448 d k= 3 P= 72.81 d x'(k)=  +426.30 m/s D=   10888 km miss=  2787496 km
  mu=alt   TU=GM       C0=ballistic vy0=table   alpha=table   thrust=constant | vy0=-0.885779 t1=10.019 d k= 3 P= 93.26 d x'(k)=  +394.65 m/s D=   10890 km miss=   561363 km
  mu=alt   TU=GM       C0=ballistic vy0=table   alpha=negated thrust=constant | vy0=-0.885779 t1=11.304 d k= 2 P= 33.75 d x'(k)=  +155.16 m/s D=   10890 km miss=  2003288 km
  mu=alt   TU=GM       C0=ballistic vy0=flipped alpha=table   thrust=constant | vy0=+0.885779 t1= 2.650 d k= 2 P= 47.35 d x'(k)=   +17.97 m/s D=   10890 km miss=   606411 km
  mu=alt   TU=GM       C0=ballistic vy0=flipped alpha=negated thrust=constant | vy0=+0.885779 t1= 2.863 d k= 3 P= 78.09 d x'(k)=   +19.82 m/s D=   10890 km miss=   359370 km
  mu=alt   TU=GM       C0=modified  vy0=table   alpha=table   thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=GM       C0=modified  vy0=table   alpha=negated thrust=constant | vy0=-0.938904 t1= 8.753 d k= 3 P= 78.92 d x'(k)=    +3.61 m/s D=   10890 km miss=   246251 km
  mu=alt   TU=GM       C0=modified  vy0=flipped alpha=table   thrust=constant | vy0=+0.938904 t1= 3.202 d k= 3 P= 72.72 d x'(k)=  +169.45 m/s D=   10890 km miss=  1783115 km
  mu=alt   TU=GM       C0=modified  vy0=flipped alpha=negated thrust=constant | vy0=+0.938904 t1= 3.421 d k= 3 P= 72.40 d x'(k)=  +421.97 m/s D=   10890 km miss=  2793736 km
  mu=alt   TU=sidereal C0=ballistic vy0=table   alpha=table   thrust=constant | vy0=-0.885779 t1=10.034 d k= 3 P= 93.42 d x'(k)=  +394.72 m/s D=   10890 km miss=   561018 km
  mu=alt   TU=sidereal C0=ballistic vy0=table   alpha=negated thrust=constant | vy0=-0.885779 t1=11.328 d k= 2 P= 33.67 d x'(k)=  +155.76 m/s D=   10890 km miss=  2067320 km
  mu=alt   TU=sidereal C0=ballistic vy0=flipped alpha=table   thrust=constant | vy0=+0.885779 t1= 2.654 d k= 2 P= 47.40 d x'(k)=   +17.47 m/s D=   10890 km miss=   604135 km
  mu=alt   TU=sidereal C0=ballistic vy0=flipped alpha=negated thrust=constant | vy0=+0.885779 t1= 2.868 d k= 3 P= 78.18 d x'(k)=   +21.18 m/s D=   10890 km miss=   361353 km
  mu=alt   TU=sidereal C0=modified  vy0=table   alpha=table   thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=sidereal C0=modified  vy0=table   alpha=negated thrust=constant | vy0=-0.939045 t1= 8.763 d k= 3 P= 79.00 d x'(k)=    +2.11 m/s D=   10890 km miss=   245290 km
  mu=alt   TU=sidereal C0=modified  vy0=flipped alpha=table   thrust=constant | vy0=+0.939045 t1= 3.207 d k= 3 P= 72.81 d x'(k)=  +170.46 m/s D=   10890 km miss=  1784811 km
  mu=alt   TU=sidereal C0=modified  vy0=flipped alpha=negated thrust=constant | vy0=+0.939045 t1= 3.427 d k= 3 P= 72.49 d x'(k)=  +422.95 m/s D=   10890 km miss=  2792472 km
  mu=alt   TU=posthoc  C0=ballistic vy0=table   alpha=table   thrust=constant | vy0=-0.885779 t1=10.087 d k= 3 P= 93.96 d x'(k)=  +395.10 m/s D=   10890 km miss=   560141 km
  mu=alt   TU=posthoc  C0=ballistic vy0=table   alpha=negated thrust=constant | vy0=-0.885779 t1=11.414 d k= 2 P= 33.40 d x'(k)=  +157.97 m/s D=   10890 km miss=  2347133 km
  mu=alt   TU=posthoc  C0=ballistic vy0=flipped alpha=table   thrust=constant | vy0=+0.885779 t1= 2.665 d k= 2 P= 47.60 d x'(k)=   +15.72 m/s D=   10890 km miss=   595186 km
  mu=alt   TU=posthoc  C0=ballistic vy0=flipped alpha=negated thrust=constant | vy0=+0.885779 t1= 2.882 d k= 3 P= 78.49 d x'(k)=   +25.89 m/s D=   10890 km miss=   372549 km
  mu=alt   TU=posthoc  C0=modified  vy0=table   alpha=table   thrust=constant | no result (Moon impact, no start speed or no crossing)
  mu=alt   TU=posthoc  C0=modified  vy0=table   alpha=negated thrust=constant | vy0=-0.939539 t1= 8.800 d k= 3 P= 79.28 d x'(k)=    -3.09 m/s D=   10890 km miss=   248664 km
  mu=alt   TU=posthoc  C0=modified  vy0=flipped alpha=table   thrust=constant | vy0=+0.939539 t1= 3.225 d k= 3 P= 73.11 d x'(k)=  +173.96 m/s D=   10890 km miss=  1790701 km
  mu=alt   TU=posthoc  C0=modified  vy0=flipped alpha=negated thrust=constant | vy0=+0.939539 t1= 3.449 d k= 3 P= 72.81 d x'(k)=  +426.38 m/s D=   10890 km miss=  2787942 km

=== Part 2: C0 free within its printed rounding, mirror thrust ===
101 samples over C0 +/- 0.005; every sign change of x' at crossings 1..8 is solved.
Listed: every orthogonal crossing at the printed x0, then any PASS at x0 +/- half a digit.
PASS = |P-T| <= 0.1 d and |D-D_paper| <= 1 %.

Orbit (a): paper C0=3.17 x0=0.99505 D=1033 km T=27.4 d
  mu=paper TU=GM       C0=ballistic vy0=table   alpha=table   thrust=mirror | x0=0.995050 C0=3.16978205 k=5 P=27.207 d D=1032 km miss(own P)=0.000 km miss(paper T)=16469 km no
  mu=paper TU=GM       C0=ballistic vy0=table   alpha=negated thrust=mirror | x0=0.995050 C0=3.16978205 k=5 P=27.207 d D=1032 km miss(own P)=0.000 km miss(paper T)=16469 km no
  mu=paper TU=GM       C0=ballistic vy0=flipped alpha=table   thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=paper TU=GM       C0=ballistic vy0=flipped alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=paper TU=GM       C0=modified  vy0=table   alpha=table   thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=paper TU=GM       C0=modified  vy0=table   alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=paper TU=GM       C0=modified  vy0=flipped alpha=table   thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=paper TU=GM       C0=modified  vy0=flipped alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=paper TU=sidereal C0=ballistic vy0=table   alpha=table   thrust=mirror | x0=0.995050 C0=3.16975779 k=5 P=27.226 d D=1032 km miss(own P)=0.000 km miss(paper T)=15425 km no
  mu=paper TU=sidereal C0=ballistic vy0=table   alpha=negated thrust=mirror | x0=0.995050 C0=3.16975779 k=5 P=27.226 d D=1032 km miss(own P)=0.000 km miss(paper T)=15425 km no
  mu=paper TU=sidereal C0=ballistic vy0=flipped alpha=table   thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=paper TU=sidereal C0=ballistic vy0=flipped alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=paper TU=sidereal C0=modified  vy0=table   alpha=table   thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=paper TU=sidereal C0=modified  vy0=table   alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=paper TU=sidereal C0=modified  vy0=flipped alpha=table   thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=paper TU=sidereal C0=modified  vy0=flipped alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=paper TU=posthoc  C0=ballistic vy0=table   alpha=table   thrust=mirror | x0=0.995050 C0=3.16967207 k=5 P=27.291 d D=1032 km miss(own P)=0.000 km miss(paper T)=11256 km no
  mu=paper TU=posthoc  C0=ballistic vy0=table   alpha=negated thrust=mirror | x0=0.995050 C0=3.16967207 k=5 P=27.291 d D=1032 km miss(own P)=0.000 km miss(paper T)=11256 km no
  mu=paper TU=posthoc  C0=ballistic vy0=flipped alpha=table   thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=paper TU=posthoc  C0=ballistic vy0=flipped alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=paper TU=posthoc  C0=modified  vy0=table   alpha=table   thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=paper TU=posthoc  C0=modified  vy0=table   alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=paper TU=posthoc  C0=modified  vy0=flipped alpha=table   thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=paper TU=posthoc  C0=modified  vy0=flipped alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=GM       C0=ballistic vy0=table   alpha=table   thrust=mirror | x0=0.995050 C0=3.16974227 k=5 P=27.205 d D=1031 km miss(own P)=0.000 km miss(paper T)=16569 km no
  mu=alt   TU=GM       C0=ballistic vy0=table   alpha=negated thrust=mirror | x0=0.995050 C0=3.16974227 k=5 P=27.205 d D=1031 km miss(own P)=0.000 km miss(paper T)=16569 km no
  mu=alt   TU=GM       C0=ballistic vy0=flipped alpha=table   thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=GM       C0=ballistic vy0=flipped alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=GM       C0=modified  vy0=table   alpha=table   thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=GM       C0=modified  vy0=table   alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=GM       C0=modified  vy0=flipped alpha=table   thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=GM       C0=modified  vy0=flipped alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=sidereal C0=ballistic vy0=table   alpha=table   thrust=mirror | x0=0.995050 C0=3.16971801 k=5 P=27.224 d D=1031 km miss(own P)=0.000 km miss(paper T)=15530 km no
  mu=alt   TU=sidereal C0=ballistic vy0=table   alpha=negated thrust=mirror | x0=0.995050 C0=3.16971801 k=5 P=27.224 d D=1031 km miss(own P)=0.000 km miss(paper T)=15530 km no
  mu=alt   TU=sidereal C0=ballistic vy0=flipped alpha=table   thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=sidereal C0=ballistic vy0=flipped alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=sidereal C0=modified  vy0=table   alpha=table   thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=sidereal C0=modified  vy0=table   alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=sidereal C0=modified  vy0=flipped alpha=table   thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=sidereal C0=modified  vy0=flipped alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=posthoc  C0=ballistic vy0=table   alpha=table   thrust=mirror | x0=0.995050 C0=3.16963227 k=5 P=27.289 d D=1031 km miss(own P)=0.000 km miss(paper T)=11385 km no
  mu=alt   TU=posthoc  C0=ballistic vy0=table   alpha=negated thrust=mirror | x0=0.995050 C0=3.16963227 k=5 P=27.289 d D=1031 km miss(own P)=0.000 km miss(paper T)=11385 km no
  mu=alt   TU=posthoc  C0=ballistic vy0=flipped alpha=table   thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=posthoc  C0=ballistic vy0=flipped alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=posthoc  C0=modified  vy0=table   alpha=table   thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=posthoc  C0=modified  vy0=table   alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=posthoc  C0=modified  vy0=flipped alpha=table   thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=posthoc  C0=modified  vy0=flipped alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)

Orbit (b): paper C0=3.21 x0=1.07990 D=5168 km T=31.3 d
  mu=paper TU=GM       C0=ballistic vy0=table   alpha=table   thrust=mirror | x0=1.079900 C0=3.20962568 k=6 P=25.370 d D=3820 km miss(own P)=0.000 km miss(paper T)=46300 km no
  mu=paper TU=GM       C0=ballistic vy0=table   alpha=negated thrust=mirror | x0=1.079900 C0=3.21243505 k=8 P=32.363 d D=-33 km miss(own P)=0.000 km miss(paper T)=18158 km no
  mu=paper TU=GM       C0=ballistic vy0=flipped alpha=table   thrust=mirror | no orthogonal crossing (0/101 samples reach the x-axis)
  mu=paper TU=GM       C0=ballistic vy0=flipped alpha=negated thrust=mirror | no orthogonal crossing (70/101 samples reach the x-axis)
  mu=paper TU=GM       C0=modified  vy0=table   alpha=table   thrust=mirror | no orthogonal crossing (0/101 samples reach the x-axis)
  mu=paper TU=GM       C0=modified  vy0=table   alpha=negated thrust=mirror | no orthogonal crossing (0/101 samples reach the x-axis)
  mu=paper TU=GM       C0=modified  vy0=flipped alpha=table   thrust=mirror | no orthogonal crossing (0/101 samples reach the x-axis)
  mu=paper TU=GM       C0=modified  vy0=flipped alpha=negated thrust=mirror | no orthogonal crossing (0/101 samples reach the x-axis)
  mu=paper TU=sidereal C0=ballistic vy0=table   alpha=table   thrust=mirror | x0=1.079900 C0=3.20780196 k=7 P=39.087 d D=3142 km miss(own P)=0.021 km miss(paper T)=66280 km no
  mu=paper TU=sidereal C0=ballistic vy0=table   alpha=table   thrust=mirror | x0=1.079900 C0=3.20968389 k=6 P=25.380 d D=3802 km miss(own P)=0.000 km miss(paper T)=45792 km no
  mu=paper TU=sidereal C0=ballistic vy0=table   alpha=negated thrust=mirror | x0=1.079900 C0=3.21248286 k=8 P=32.388 d D=-43 km miss(own P)=0.000 km miss(paper T)=18725 km no
  mu=paper TU=sidereal C0=ballistic vy0=flipped alpha=table   thrust=mirror | no orthogonal crossing (0/101 samples reach the x-axis)
  mu=paper TU=sidereal C0=ballistic vy0=flipped alpha=negated thrust=mirror | no orthogonal crossing (70/101 samples reach the x-axis)
  mu=paper TU=sidereal C0=modified  vy0=table   alpha=table   thrust=mirror | no orthogonal crossing (0/101 samples reach the x-axis)
  mu=paper TU=sidereal C0=modified  vy0=table   alpha=negated thrust=mirror | no orthogonal crossing (0/101 samples reach the x-axis)
  mu=paper TU=sidereal C0=modified  vy0=flipped alpha=table   thrust=mirror | no orthogonal crossing (0/101 samples reach the x-axis)
  mu=paper TU=sidereal C0=modified  vy0=flipped alpha=negated thrust=mirror | no orthogonal crossing (0/101 samples reach the x-axis)
  mu=paper TU=posthoc  C0=ballistic vy0=table   alpha=table   thrust=mirror | x0=1.079900 C0=3.20988792 k=6 P=25.416 d D=3741 km miss(own P)=0.000 km miss(paper T)=43749 km no
  mu=paper TU=posthoc  C0=ballistic vy0=table   alpha=negated thrust=mirror | x0=1.079900 C0=3.21265029 k=8 P=32.479 d D=-81 km miss(own P)=0.000 km miss(paper T)=20821 km no
  mu=paper TU=posthoc  C0=ballistic vy0=flipped alpha=table   thrust=mirror | no orthogonal crossing (0/101 samples reach the x-axis)
  mu=paper TU=posthoc  C0=ballistic vy0=flipped alpha=negated thrust=mirror | no orthogonal crossing (70/101 samples reach the x-axis)
  mu=paper TU=posthoc  C0=modified  vy0=table   alpha=table   thrust=mirror | no orthogonal crossing (0/101 samples reach the x-axis)
  mu=paper TU=posthoc  C0=modified  vy0=table   alpha=negated thrust=mirror | no orthogonal crossing (0/101 samples reach the x-axis)
  mu=paper TU=posthoc  C0=modified  vy0=flipped alpha=table   thrust=mirror | no orthogonal crossing (0/101 samples reach the x-axis)
  mu=paper TU=posthoc  C0=modified  vy0=flipped alpha=negated thrust=mirror | no orthogonal crossing (0/101 samples reach the x-axis)
  mu=alt   TU=GM       C0=ballistic vy0=table   alpha=table   thrust=mirror | x0=1.079900 C0=3.20771433 k=7 P=39.058 d D=3164 km miss(own P)=0.001 km miss(paper T)=66377 km no
  mu=alt   TU=GM       C0=ballistic vy0=table   alpha=table   thrust=mirror | x0=1.079900 C0=3.20958035 k=6 P=25.369 d D=3818 km miss(own P)=0.000 km miss(paper T)=46334 km no
  mu=alt   TU=GM       C0=ballistic vy0=table   alpha=negated thrust=mirror | x0=1.079900 C0=3.21239067 k=8 P=32.361 d D=-34 km miss(own P)=0.000 km miss(paper T)=18103 km no
  mu=alt   TU=GM       C0=ballistic vy0=flipped alpha=table   thrust=mirror | no orthogonal crossing (0/101 samples reach the x-axis)
  mu=alt   TU=GM       C0=ballistic vy0=flipped alpha=negated thrust=mirror | no orthogonal crossing (69/101 samples reach the x-axis)
  mu=alt   TU=GM       C0=modified  vy0=table   alpha=table   thrust=mirror | no orthogonal crossing (0/101 samples reach the x-axis)
  mu=alt   TU=GM       C0=modified  vy0=table   alpha=negated thrust=mirror | no orthogonal crossing (0/101 samples reach the x-axis)
  mu=alt   TU=GM       C0=modified  vy0=flipped alpha=table   thrust=mirror | no orthogonal crossing (0/101 samples reach the x-axis)
  mu=alt   TU=GM       C0=modified  vy0=flipped alpha=negated thrust=mirror | no orthogonal crossing (0/101 samples reach the x-axis)
  mu=alt   TU=sidereal C0=ballistic vy0=table   alpha=table   thrust=mirror | x0=1.079900 C0=3.20963853 k=6 P=25.379 d D=3800 km miss(own P)=0.000 km miss(paper T)=45829 km no
  mu=alt   TU=sidereal C0=ballistic vy0=table   alpha=negated thrust=mirror | x0=1.079900 C0=3.21243846 k=8 P=32.386 d D=-45 km miss(own P)=0.000 km miss(paper T)=18669 km no
  mu=alt   TU=sidereal C0=ballistic vy0=flipped alpha=table   thrust=mirror | no orthogonal crossing (0/101 samples reach the x-axis)
  mu=alt   TU=sidereal C0=ballistic vy0=flipped alpha=negated thrust=mirror | no orthogonal crossing (69/101 samples reach the x-axis)
  mu=alt   TU=sidereal C0=modified  vy0=table   alpha=table   thrust=mirror | no orthogonal crossing (0/101 samples reach the x-axis)
  mu=alt   TU=sidereal C0=modified  vy0=table   alpha=negated thrust=mirror | no orthogonal crossing (0/101 samples reach the x-axis)
  mu=alt   TU=sidereal C0=modified  vy0=flipped alpha=table   thrust=mirror | no orthogonal crossing (0/101 samples reach the x-axis)
  mu=alt   TU=sidereal C0=modified  vy0=flipped alpha=negated thrust=mirror | no orthogonal crossing (0/101 samples reach the x-axis)
  mu=alt   TU=posthoc  C0=ballistic vy0=table   alpha=table   thrust=mirror | x0=1.079900 C0=3.20790290 k=7 P=39.185 d D=3058 km miss(own P)=0.011 km miss(paper T)=65900 km no
  mu=alt   TU=posthoc  C0=ballistic vy0=table   alpha=table   thrust=mirror | x0=1.079900 C0=3.20984248 k=6 P=25.415 d D=3739 km miss(own P)=0.000 km miss(paper T)=43795 km no
  mu=alt   TU=posthoc  C0=ballistic vy0=table   alpha=negated thrust=mirror | x0=1.079900 C0=3.21260581 k=8 P=32.476 d D=-82 km miss(own P)=0.000 km miss(paper T)=20761 km no
  mu=alt   TU=posthoc  C0=ballistic vy0=flipped alpha=table   thrust=mirror | no orthogonal crossing (0/101 samples reach the x-axis)
  mu=alt   TU=posthoc  C0=ballistic vy0=flipped alpha=negated thrust=mirror | no orthogonal crossing (70/101 samples reach the x-axis)
  mu=alt   TU=posthoc  C0=modified  vy0=table   alpha=table   thrust=mirror | no orthogonal crossing (0/101 samples reach the x-axis)
  mu=alt   TU=posthoc  C0=modified  vy0=table   alpha=negated thrust=mirror | no orthogonal crossing (0/101 samples reach the x-axis)
  mu=alt   TU=posthoc  C0=modified  vy0=flipped alpha=table   thrust=mirror | no orthogonal crossing (0/101 samples reach the x-axis)
  mu=alt   TU=posthoc  C0=modified  vy0=flipped alpha=negated thrust=mirror | no orthogonal crossing (0/101 samples reach the x-axis)

Orbit (c): paper C0=3.00 x0=0.79661 D=21420 km T=54.3 d
  mu=paper TU=GM       C0=ballistic vy0=table   alpha=table   thrust=mirror | x0=0.796610 C0=2.99656376 k=2 P=20.560 d D=18677 km miss(own P)=0.000 km miss(paper T)=1342073 km no
  mu=paper TU=GM       C0=ballistic vy0=table   alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=paper TU=GM       C0=ballistic vy0=flipped alpha=table   thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=paper TU=GM       C0=ballistic vy0=flipped alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=paper TU=GM       C0=modified  vy0=table   alpha=table   thrust=mirror | x0=0.796610 C0=2.99656376 k=2 P=20.560 d D=18677 km miss(own P)=0.000 km miss(paper T)=1342073 km no
  mu=paper TU=GM       C0=modified  vy0=table   alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=paper TU=GM       C0=modified  vy0=flipped alpha=table   thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=paper TU=GM       C0=modified  vy0=flipped alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=paper TU=sidereal C0=ballistic vy0=table   alpha=table   thrust=mirror | x0=0.796610 C0=2.99671002 k=2 P=20.584 d D=18626 km miss(own P)=0.000 km miss(paper T)=1341200 km no
  mu=paper TU=sidereal C0=ballistic vy0=table   alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=paper TU=sidereal C0=ballistic vy0=flipped alpha=table   thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=paper TU=sidereal C0=ballistic vy0=flipped alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=paper TU=sidereal C0=modified  vy0=table   alpha=table   thrust=mirror | x0=0.796610 C0=2.99671002 k=2 P=20.584 d D=18626 km miss(own P)=0.000 km miss(paper T)=1341200 km no
  mu=paper TU=sidereal C0=modified  vy0=table   alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=paper TU=sidereal C0=modified  vy0=flipped alpha=table   thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=paper TU=sidereal C0=modified  vy0=flipped alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=paper TU=posthoc  C0=ballistic vy0=table   alpha=table   thrust=mirror | x0=0.796610 C0=2.99722524 k=2 P=20.670 d D=18448 km miss(own P)=0.000 km miss(paper T)=1336918 km no
  mu=paper TU=posthoc  C0=ballistic vy0=table   alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=paper TU=posthoc  C0=ballistic vy0=flipped alpha=table   thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=paper TU=posthoc  C0=ballistic vy0=flipped alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=paper TU=posthoc  C0=modified  vy0=table   alpha=table   thrust=mirror | x0=0.796610 C0=2.99722524 k=2 P=20.670 d D=18448 km miss(own P)=0.000 km miss(paper T)=1336918 km no
  mu=paper TU=posthoc  C0=modified  vy0=table   alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=paper TU=posthoc  C0=modified  vy0=flipped alpha=table   thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=paper TU=posthoc  C0=modified  vy0=flipped alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=GM       C0=ballistic vy0=table   alpha=table   thrust=mirror | x0=0.796610 C0=2.99657664 k=2 P=20.563 d D=18668 km miss(own P)=0.000 km miss(paper T)=1341129 km no
  mu=alt   TU=GM       C0=ballistic vy0=table   alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=GM       C0=ballistic vy0=flipped alpha=table   thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=GM       C0=ballistic vy0=flipped alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=GM       C0=modified  vy0=table   alpha=table   thrust=mirror | x0=0.796610 C0=2.99657664 k=2 P=20.563 d D=18668 km miss(own P)=0.000 km miss(paper T)=1341129 km no
  mu=alt   TU=GM       C0=modified  vy0=table   alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=GM       C0=modified  vy0=flipped alpha=table   thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=GM       C0=modified  vy0=flipped alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=sidereal C0=ballistic vy0=table   alpha=table   thrust=mirror | x0=0.796610 C0=2.99672292 k=2 P=20.587 d D=18618 km miss(own P)=0.000 km miss(paper T)=1340207 km no
  mu=alt   TU=sidereal C0=ballistic vy0=table   alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=sidereal C0=ballistic vy0=flipped alpha=table   thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=sidereal C0=ballistic vy0=flipped alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=sidereal C0=modified  vy0=table   alpha=table   thrust=mirror | x0=0.796610 C0=2.99672292 k=2 P=20.587 d D=18618 km miss(own P)=0.000 km miss(paper T)=1340207 km no
  mu=alt   TU=sidereal C0=modified  vy0=table   alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=sidereal C0=modified  vy0=flipped alpha=table   thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=sidereal C0=modified  vy0=flipped alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=posthoc  C0=ballistic vy0=table   alpha=table   thrust=mirror | x0=0.796610 C0=2.99723820 k=2 P=20.673 d D=18440 km miss(own P)=0.000 km miss(paper T)=1335745 km no
  mu=alt   TU=posthoc  C0=ballistic vy0=table   alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=posthoc  C0=ballistic vy0=flipped alpha=table   thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=posthoc  C0=ballistic vy0=flipped alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=posthoc  C0=modified  vy0=table   alpha=table   thrust=mirror | x0=0.796610 C0=2.99723820 k=2 P=20.673 d D=18440 km miss(own P)=0.000 km miss(paper T)=1335745 km no
  mu=alt   TU=posthoc  C0=modified  vy0=table   alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=posthoc  C0=modified  vy0=flipped alpha=table   thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=posthoc  C0=modified  vy0=flipped alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)

Orbit (d): paper C0=2.91 x0=0.95500 D=10790 km T=70.6 d
  mu=paper TU=GM       C0=ballistic vy0=table   alpha=table   thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=paper TU=GM       C0=ballistic vy0=table   alpha=negated thrust=mirror | x0=0.955000 C0=2.91224205 k=3 P=55.870 d D=3101 km miss(own P)=0.011 km miss(paper T)=602522 km no
  mu=paper TU=GM       C0=ballistic vy0=table   alpha=negated thrust=mirror | x0=0.955000 C0=2.91435840 k=5 P=69.098 d D=10888 km miss(own P)=0.003 km miss(paper T)=76126 km no
  mu=paper TU=GM       C0=ballistic vy0=flipped alpha=table   thrust=mirror | x0=0.955000 C0=2.90685124 k=2 P=46.938 d D=10888 km miss(own P)=0.000 km miss(paper T)=1446968 km no
  mu=paper TU=GM       C0=ballistic vy0=flipped alpha=negated thrust=mirror | x0=0.955000 C0=2.91339261 k=3 P=78.543 d D=10888 km miss(own P)=0.000 km miss(paper T)=412126 km no
  mu=paper TU=GM       C0=modified  vy0=table   alpha=table   thrust=mirror | x0=0.955000 C0=2.91203487 k=3 P=29.942 d D=10888 km miss(own P)=0.000 km miss(paper T)=278969 km no
  mu=paper TU=GM       C0=modified  vy0=table   alpha=negated thrust=mirror | x0=0.955000 C0=2.90967631 k=3 P=78.878 d D=10888 km miss(own P)=0.001 km miss(paper T)=167652 km no
  mu=paper TU=GM       C0=modified  vy0=table   alpha=negated thrust=mirror | x0=0.955000 C0=2.90992295 k=2 P=53.353 d D=10888 km miss(own P)=0.000 km miss(paper T)=677805 km no
  mu=paper TU=GM       C0=modified  vy0=flipped alpha=table   thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=paper TU=GM       C0=modified  vy0=flipped alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=paper TU=sidereal C0=ballistic vy0=table   alpha=table   thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=paper TU=sidereal C0=ballistic vy0=table   alpha=negated thrust=mirror | x0=0.955000 C0=2.91211563 k=3 P=55.910 d D=3096 km miss(own P)=0.005 km miss(paper T)=600584 km no
  mu=paper TU=sidereal C0=ballistic vy0=table   alpha=negated thrust=mirror | x0=0.955000 C0=2.91421843 k=5 P=69.177 d D=10888 km miss(own P)=0.008 km miss(paper T)=72966 km no
  mu=paper TU=sidereal C0=ballistic vy0=flipped alpha=table   thrust=mirror | x0=0.955000 C0=2.90693357 k=2 P=47.005 d D=10888 km miss(own P)=0.000 km miss(paper T)=1446741 km no
  mu=paper TU=sidereal C0=ballistic vy0=flipped alpha=negated thrust=mirror | x0=0.955000 C0=2.91363598 k=3 P=78.665 d D=10888 km miss(own P)=0.001 km miss(paper T)=420179 km no
  mu=paper TU=sidereal C0=modified  vy0=table   alpha=table   thrust=mirror | x0=0.955000 C0=2.91260072 k=3 P=29.989 d D=10888 km miss(own P)=0.000 km miss(paper T)=266879 km no
  mu=paper TU=sidereal C0=modified  vy0=table   alpha=negated thrust=mirror | x0=0.955000 C0=2.90976763 k=3 P=78.974 d D=10888 km miss(own P)=0.001 km miss(paper T)=168956 km no
  mu=paper TU=sidereal C0=modified  vy0=table   alpha=negated thrust=mirror | x0=0.955000 C0=2.90995754 k=2 P=53.420 d D=10888 km miss(own P)=0.000 km miss(paper T)=680513 km no
  mu=paper TU=sidereal C0=modified  vy0=flipped alpha=table   thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=paper TU=sidereal C0=modified  vy0=flipped alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=paper TU=posthoc  C0=ballistic vy0=table   alpha=table   thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=paper TU=posthoc  C0=ballistic vy0=table   alpha=negated thrust=mirror | x0=0.955000 C0=2.91166709 k=3 P=56.052 d D=3077 km miss(own P)=0.003 km miss(paper T)=593336 km no
  mu=paper TU=posthoc  C0=ballistic vy0=table   alpha=negated thrust=mirror | x0=0.955000 C0=2.91372321 k=5 P=69.457 d D=10888 km miss(own P)=0.012 km miss(paper T)=61501 km no
  mu=paper TU=posthoc  C0=ballistic vy0=flipped alpha=table   thrust=mirror | x0=0.955000 C0=2.90722415 k=2 P=47.243 d D=10888 km miss(own P)=0.000 km miss(paper T)=1445014 km no
  mu=paper TU=posthoc  C0=ballistic vy0=flipped alpha=negated thrust=mirror | x0=0.955000 C0=2.91449590 k=3 P=79.094 d D=10888 km miss(own P)=0.000 km miss(paper T)=448771 km no
  mu=paper TU=posthoc  C0=modified  vy0=table   alpha=table   thrust=mirror | x0=0.955000 C0=2.91459351 k=3 P=30.154 d D=10888 km miss(own P)=0.000 km miss(paper T)=233517 km no
  mu=paper TU=posthoc  C0=modified  vy0=table   alpha=negated thrust=mirror | x0=0.955000 C0=2.91007783 k=2 P=53.653 d D=10888 km miss(own P)=0.000 km miss(paper T)=689198 km no
  mu=paper TU=posthoc  C0=modified  vy0=table   alpha=negated thrust=mirror | x0=0.955000 C0=2.91008645 k=3 P=79.312 d D=10888 km miss(own P)=0.000 km miss(paper T)=176971 km no
  mu=paper TU=posthoc  C0=modified  vy0=flipped alpha=table   thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=paper TU=posthoc  C0=modified  vy0=flipped alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=GM       C0=ballistic vy0=table   alpha=table   thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=GM       C0=ballistic vy0=table   alpha=negated thrust=mirror | x0=0.955000 C0=2.91229861 k=3 P=55.864 d D=3103 km miss(own P)=0.000 km miss(paper T)=602788 km no
  mu=alt   TU=GM       C0=ballistic vy0=table   alpha=negated thrust=mirror | x0=0.955000 C0=2.91441535 k=5 P=69.087 d D=10890 km miss(own P)=0.006 km miss(paper T)=76538 km no
  mu=alt   TU=GM       C0=ballistic vy0=flipped alpha=table   thrust=mirror | x0=0.955000 C0=2.90685607 k=2 P=46.939 d D=10890 km miss(own P)=0.000 km miss(paper T)=1446998 km no
  mu=alt   TU=GM       C0=ballistic vy0=flipped alpha=negated thrust=mirror | x0=0.955000 C0=2.91340518 k=3 P=78.544 d D=10890 km miss(own P)=0.000 km miss(paper T)=412175 km no
  mu=alt   TU=GM       C0=modified  vy0=table   alpha=table   thrust=mirror | x0=0.955000 C0=2.91217440 k=3 P=29.943 d D=10890 km miss(own P)=0.000 km miss(paper T)=278577 km no
  mu=alt   TU=GM       C0=modified  vy0=table   alpha=negated thrust=mirror | x0=0.955000 C0=2.90977957 k=3 P=78.877 d D=10890 km miss(own P)=0.001 km miss(paper T)=167610 km no
  mu=alt   TU=GM       C0=modified  vy0=table   alpha=negated thrust=mirror | x0=0.955000 C0=2.91002712 k=2 P=53.353 d D=10890 km miss(own P)=0.000 km miss(paper T)=677757 km no
  mu=alt   TU=GM       C0=modified  vy0=flipped alpha=table   thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=GM       C0=modified  vy0=flipped alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=sidereal C0=ballistic vy0=table   alpha=table   thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=sidereal C0=ballistic vy0=table   alpha=negated thrust=mirror | x0=0.955000 C0=2.91217225 k=3 P=55.904 d D=3098 km miss(own P)=0.002 km miss(paper T)=600857 km no
  mu=alt   TU=sidereal C0=ballistic vy0=table   alpha=negated thrust=mirror | x0=0.955000 C0=2.91427545 k=5 P=69.166 d D=10890 km miss(own P)=0.000 km miss(paper T)=73385 km no
  mu=alt   TU=sidereal C0=ballistic vy0=flipped alpha=table   thrust=mirror | x0=0.955000 C0=2.90693839 k=2 P=47.006 d D=10890 km miss(own P)=0.000 km miss(paper T)=1446769 km no
  mu=alt   TU=sidereal C0=ballistic vy0=flipped alpha=negated thrust=mirror | x0=0.955000 C0=2.91364852 k=3 P=78.666 d D=10890 km miss(own P)=0.001 km miss(paper T)=420227 km no
  mu=alt   TU=sidereal C0=modified  vy0=table   alpha=table   thrust=mirror | x0=0.955000 C0=2.91274018 k=3 P=29.990 d D=10890 km miss(own P)=0.000 km miss(paper T)=266501 km no
  mu=alt   TU=sidereal C0=modified  vy0=table   alpha=negated thrust=mirror | x0=0.955000 C0=2.90987094 k=3 P=78.973 d D=10890 km miss(own P)=0.001 km miss(paper T)=168912 km no
  mu=alt   TU=sidereal C0=modified  vy0=table   alpha=negated thrust=mirror | x0=0.955000 C0=2.91006179 k=2 P=53.419 d D=10890 km miss(own P)=0.000 km miss(paper T)=680467 km no
  mu=alt   TU=sidereal C0=modified  vy0=flipped alpha=table   thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=sidereal C0=modified  vy0=flipped alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=posthoc  C0=ballistic vy0=table   alpha=table   thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=posthoc  C0=ballistic vy0=table   alpha=negated thrust=mirror | x0=0.955000 C0=2.91172396 k=3 P=56.046 d D=3079 km miss(own P)=0.011 km miss(paper T)=593635 km no
  mu=alt   TU=posthoc  C0=ballistic vy0=table   alpha=negated thrust=mirror | x0=0.955000 C0=2.91378047 k=5 P=69.446 d D=10890 km miss(own P)=0.000 km miss(paper T)=61948 km no
  mu=alt   TU=posthoc  C0=ballistic vy0=flipped alpha=table   thrust=mirror | x0=0.955000 C0=2.90722889 k=2 P=47.244 d D=10890 km miss(own P)=0.000 km miss(paper T)=1445037 km no
  mu=alt   TU=posthoc  C0=ballistic vy0=flipped alpha=negated thrust=mirror | x0=0.955000 C0=2.91450835 k=3 P=79.096 d D=10890 km miss(own P)=0.000 km miss(paper T)=448821 km no
  mu=alt   TU=posthoc  C0=modified  vy0=table   alpha=table   thrust=mirror | x0=0.955000 C0=2.91473272 k=3 P=30.155 d D=10890 km miss(own P)=0.000 km miss(paper T)=233317 km no
  mu=alt   TU=posthoc  C0=modified  vy0=table   alpha=negated thrust=mirror | x0=0.955000 C0=2.91018236 k=2 P=53.652 d D=10890 km miss(own P)=0.000 km miss(paper T)=689154 km no
  mu=alt   TU=posthoc  C0=modified  vy0=table   alpha=negated thrust=mirror | x0=0.955000 C0=2.91018994 k=3 P=79.311 d D=10890 km miss(own P)=0.000 km miss(paper T)=176921 km no
  mu=alt   TU=posthoc  C0=modified  vy0=flipped alpha=table   thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)
  mu=alt   TU=posthoc  C0=modified  vy0=flipped alpha=negated thrust=mirror | no orthogonal crossing (101/101 samples reach the x-axis)

=== Summary: rows passing under each reading ===
  mu=paper TU=GM       C0=ballistic vy0=table   alpha=table   thrust=mirror | 0/4 
  mu=paper TU=GM       C0=ballistic vy0=table   alpha=negated thrust=mirror | 0/4 
  mu=paper TU=GM       C0=ballistic vy0=flipped alpha=table   thrust=mirror | 0/4 
  mu=paper TU=GM       C0=ballistic vy0=flipped alpha=negated thrust=mirror | 0/4 
  mu=paper TU=GM       C0=modified  vy0=table   alpha=table   thrust=mirror | 0/4 
  mu=paper TU=GM       C0=modified  vy0=table   alpha=negated thrust=mirror | 0/4 
  mu=paper TU=GM       C0=modified  vy0=flipped alpha=table   thrust=mirror | 0/4 
  mu=paper TU=GM       C0=modified  vy0=flipped alpha=negated thrust=mirror | 0/4 
  mu=paper TU=sidereal C0=ballistic vy0=table   alpha=table   thrust=mirror | 0/4 
  mu=paper TU=sidereal C0=ballistic vy0=table   alpha=negated thrust=mirror | 0/4 
  mu=paper TU=sidereal C0=ballistic vy0=flipped alpha=table   thrust=mirror | 0/4 
  mu=paper TU=sidereal C0=ballistic vy0=flipped alpha=negated thrust=mirror | 0/4 
  mu=paper TU=sidereal C0=modified  vy0=table   alpha=table   thrust=mirror | 0/4 
  mu=paper TU=sidereal C0=modified  vy0=table   alpha=negated thrust=mirror | 0/4 
  mu=paper TU=sidereal C0=modified  vy0=flipped alpha=table   thrust=mirror | 0/4 
  mu=paper TU=sidereal C0=modified  vy0=flipped alpha=negated thrust=mirror | 0/4 
  mu=paper TU=posthoc  C0=ballistic vy0=table   alpha=table   thrust=mirror | 0/4 
  mu=paper TU=posthoc  C0=ballistic vy0=table   alpha=negated thrust=mirror | 0/4 
  mu=paper TU=posthoc  C0=ballistic vy0=flipped alpha=table   thrust=mirror | 0/4 
  mu=paper TU=posthoc  C0=ballistic vy0=flipped alpha=negated thrust=mirror | 0/4 
  mu=paper TU=posthoc  C0=modified  vy0=table   alpha=table   thrust=mirror | 0/4 
  mu=paper TU=posthoc  C0=modified  vy0=table   alpha=negated thrust=mirror | 0/4 
  mu=paper TU=posthoc  C0=modified  vy0=flipped alpha=table   thrust=mirror | 0/4 
  mu=paper TU=posthoc  C0=modified  vy0=flipped alpha=negated thrust=mirror | 0/4 
  mu=alt   TU=GM       C0=ballistic vy0=table   alpha=table   thrust=mirror | 0/4 
  mu=alt   TU=GM       C0=ballistic vy0=table   alpha=negated thrust=mirror | 0/4 
  mu=alt   TU=GM       C0=ballistic vy0=flipped alpha=table   thrust=mirror | 0/4 
  mu=alt   TU=GM       C0=ballistic vy0=flipped alpha=negated thrust=mirror | 0/4 
  mu=alt   TU=GM       C0=modified  vy0=table   alpha=table   thrust=mirror | 0/4 
  mu=alt   TU=GM       C0=modified  vy0=table   alpha=negated thrust=mirror | 0/4 
  mu=alt   TU=GM       C0=modified  vy0=flipped alpha=table   thrust=mirror | 0/4 
  mu=alt   TU=GM       C0=modified  vy0=flipped alpha=negated thrust=mirror | 0/4 
  mu=alt   TU=sidereal C0=ballistic vy0=table   alpha=table   thrust=mirror | 0/4 
  mu=alt   TU=sidereal C0=ballistic vy0=table   alpha=negated thrust=mirror | 0/4 
  mu=alt   TU=sidereal C0=ballistic vy0=flipped alpha=table   thrust=mirror | 0/4 
  mu=alt   TU=sidereal C0=ballistic vy0=flipped alpha=negated thrust=mirror | 0/4 
  mu=alt   TU=sidereal C0=modified  vy0=table   alpha=table   thrust=mirror | 0/4 
  mu=alt   TU=sidereal C0=modified  vy0=table   alpha=negated thrust=mirror | 0/4 
  mu=alt   TU=sidereal C0=modified  vy0=flipped alpha=table   thrust=mirror | 0/4 
  mu=alt   TU=sidereal C0=modified  vy0=flipped alpha=negated thrust=mirror | 0/4 
  mu=alt   TU=posthoc  C0=ballistic vy0=table   alpha=table   thrust=mirror | 0/4 
  mu=alt   TU=posthoc  C0=ballistic vy0=table   alpha=negated thrust=mirror | 0/4 
  mu=alt   TU=posthoc  C0=ballistic vy0=flipped alpha=table   thrust=mirror | 0/4 
  mu=alt   TU=posthoc  C0=ballistic vy0=flipped alpha=negated thrust=mirror | 0/4 
  mu=alt   TU=posthoc  C0=modified  vy0=table   alpha=table   thrust=mirror | 0/4 
  mu=alt   TU=posthoc  C0=modified  vy0=table   alpha=negated thrust=mirror | 0/4 
  mu=alt   TU=posthoc  C0=modified  vy0=flipped alpha=table   thrust=mirror | 0/4 
  mu=alt   TU=posthoc  C0=modified  vy0=flipped alpha=negated thrust=mirror | 0/4 

Largest modified-Jacobi drift in any reported integration: 6.65e-12 (limit 1e-10): OK
```
