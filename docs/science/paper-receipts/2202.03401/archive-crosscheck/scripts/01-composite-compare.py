import csv, math, re, sys

T3 = "data/table3.csv"
PS = "data/pscomppars-2026-12-11.csv"

def norm(name):
    s = name.strip().replace("_", " ")
    s = re.sub(r"-0+(\d)", r"-\1", s)            # WASP-046 -> WASP-46
    s = re.sub(r"^(XO-\d)([NS])$", r"\1 \2", s)  # XO-2N -> XO-2 N
    if not s.endswith(" b") and not re.search(r" [A-Z]$", s):
        s += " b"
    return s

paper = {}
with open(T3) as f:
    for r in csv.DictReader(f):
        try:
            paper[r["System"]] = dict(
                P=float(r["Period (days)"]), eP=float(r["P error"] or 0),
                T0=float(r["T0 (BJD TDB)"]), eT0=float(r["T0 error"] or 0),
                N=int(r["N"]), chi2=float(r["Chi-square"]),
                ref=r["Reference"].strip())
        except (ValueError, KeyError):
            pass

cur = {}
with open(PS) as f:
    for r in csv.DictReader(f):
        try:
            if not r["pl_orbper"] or not r["pl_tranmid"]:
                continue
            cur[r["pl_name"]] = dict(
                P=float(r["pl_orbper"]), eP=float(r["pl_orbpererr1"] or 0),
                T0=float(r["pl_tranmid"]), eT0=float(r["pl_tranmiderr1"] or 0),
                pub=r["pl_pubdate"] or "", ref="")
        except ValueError:
            continue

rows = []
nomatch = []
for name, p in paper.items():
    c = cur.get(norm(name))
    if not c:
        nomatch.append(name)
        continue
    if c["pub"] and c["pub"] <= "2022-04":
        continue  # not newer than the paper
    n = round((c["T0"] - p["T0"]) / p["P"])
    pred = p["T0"] + n * p["P"]
    diff = c["T0"] - pred
    sig = math.sqrt(p["eT0"]**2 + (n*p["eP"])**2 + c["eT0"]**2 + (n*c["eP"])**2)
    rows.append((abs(diff)/sig if sig else float("inf"), name, n, diff*86400, sig*86400, p, c))

rows.sort(reverse=True)
n_ok = sum(1 for r in rows if r[0] <= 3)
n_bad = sum(1 for r in rows if r[0] > 3)
print(f"paper planets: {len(paper)}, matched to a newer archive entry: {len(rows)}, no match: {len(nomatch)}")
print(f"agrees within 3 sigma: {n_ok}, disagrees >3 sigma: {n_bad}")
print("\nworst 12 (planet | cycles | diff s | sigma s | diff/sigma | archive pubdate):")
for r in rows[:12]:
    sig, name, n, d, s, p, c = r
    print(f"{name:22s} n={n:7d} diff={d:+10.1f} sig={s:8.1f} pull={sig:8.1f}  {c['pub']}")
print("\nno archive match (first 15):", ", ".join(nomatch[:15]))
