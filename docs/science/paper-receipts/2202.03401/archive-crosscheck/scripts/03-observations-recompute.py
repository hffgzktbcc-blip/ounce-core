"""Independent recomputation of the receipt's 'claimed ephemeris vs measurements' counts.

Reads the paper's release tables (data/table3.csv claimed ephemerides, data/table4.csv
measured mid-transit times) and classifies each of the 382 planets:

  no observation exists | Could not check (<3 times) | matches | does not match

Criterion, as stated in the receipt: dof = N-2, chi2 = sum((residual / uncertainty)^2)
with the residual taken at the nearest cycle of the claimed P and T0, and
"matches" when chi2 <= dof + 3*sqrt(2*dof).

Special cases from the paper's stated method: WASP-161 and XO-6 use only its own
times; HAT-P-19 drops the single outlier 2458699.53657.

Run from this folder:  python3 scripts/03-observations-recompute.py
"""
import csv, math, collections

t3 = list(csv.DictReader(open("data/table3.csv")))
obs = collections.defaultdict(list)
for r in csv.DictReader(open("data/table4.csv")):
    try:
        t = float(r["T_mid"]); s = float(r["Uncertainty (days)"])
    except ValueError:
        continue
    if s > 0:
        obs[r["System"]].append((t, s, r["Reference"].strip()))

tally = collections.Counter()
for r in t3:
    name = r["System"]
    try:
        P = float(r["Period (days)"]); T0 = float(r["T0 (BJD TDB)"])
    except ValueError:
        continue
    times = obs.get(name, [])
    if name in ("WASP-161", "XO-6"):
        times = [x for x in times if x[2] == "This work"]
    if name == "HAT-P-19":
        times = [x for x in times if abs(x[0] - 2458699.53657) > 1e-6]
    if not times:
        tally["no observation exists"] += 1
        continue
    if len(times) < 3:
        tally["Could not check (<3 times)"] += 1
        continue
    chi = 0.0
    for t, s, _ in times:
        k = round((t - T0) / P)
        chi += ((t - (T0 + k * P)) / s) ** 2
    dof = len(times) - 2
    ok = chi <= dof + 3 * math.sqrt(2 * dof)
    tally["matches observations" if ok else "does not match within reported errors"] += 1

for k, v in tally.most_common():
    print(f"{v:4d}  {k}")
print("total", sum(tally.values()))
