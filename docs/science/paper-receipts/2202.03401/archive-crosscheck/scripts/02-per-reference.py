import csv, re, os

T3 = "data/table3.csv"
t3 = {r["System"]: r for r in csv.DictReader(open(T3))}

# archive name -> paper name
pairs = {
    "HAT-P-16 b": "HAT-P-16", "WASP-20 b": "WASP-020", "WASP-12 b": "WASP-012",
    "WASP-108 b": "WASP-108", "CoRoT-11 b": "CoRoT-11", "WASP-89 b": "WASP-089",
    "HAT-P-69 b": "HAT-P-69", "HD 189733 b": "HD_189733", "HATS-15 b": "HATS-15",
    "KELT-24 b": "KELT-24", "XO-3 b": "XO-3", "WASP-161 b": "WASP-161",
}

for arch, pname in pairs.items():
    path = "data/perref/" + arch.replace(" ", "_") + ".csv"
    if not os.path.exists(path):
        continue
    r0 = t3[pname]
    P0, T0 = float(r0["Period (days)"]), float(r0["T0 (BJD TDB)"])
    good = []
    for r in csv.DictReader(open(path)):
        try:
            P = float(r["pl_orbper"]); T = float(r["pl_tranmid"])
        except (ValueError, TypeError):
            continue
        n = round((T - T0) / P0)
        d = (T - (T0 + n * P0)) * 86400
        ref = re.sub(r"<[^>]+>", "", r["pl_refname"] or "")[:45]
        good.append((r["pl_pubdate"], n, d, P, ref))
    good.sort(reverse=True)
    print(f"=== {arch} (paper {pname}: P={P0} T0={T0}) rows with P+T0: {len(good)}")
    for pub, n, d, P, ref in good[:14]:
        flag = "  <-- >3sig if composite" if abs(d) > 300 else ""
        print(f"  {pub:8s} n={n:6d} diff={d:+10.1f}s P={P:.9f} {ref}{flag}")
    if good:
        ds = sorted(abs(g[2]) for g in good)
        print(f"  median |diff| = {ds[len(ds)//2]:.1f}s, max = {ds[-1]:.1f}s")
