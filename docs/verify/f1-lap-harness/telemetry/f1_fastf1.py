"""Process real race telemetry (fetch_openf1.py) with the FastF1 3.6.1 Telemetry class and print results.

Usage: `python3 f1_fastf1.py <sample-dir> [site-packages-dir]`. No network and no cache:
only fastf1.core.Telemetry methods on data built from the CSV files.
"""
import sys
from types import SimpleNamespace

if len(sys.argv) > 2:  # a `pip install --target` directory holding FastF1 and its dependencies
    sys.path.insert(0, sys.argv[2])

import numpy as np
import pandas as pd
from fastf1.core import Telemetry

BASE = pd.Timestamp("2024-03-02 15:00:00")  # session start, UTC
# merge_channels and resample_channels only need the session's time zero.
SESSION = SimpleNamespace(t0_date=BASE)


def load(path, driver):
    df = pd.read_csv(path, dtype={"Driver": str})
    df = df[df["Driver"] == driver].drop(columns="Driver").reset_index(drop=True)
    session_time = pd.to_timedelta(df.pop("SessionTimeMs"), unit="ms")
    df.insert(0, "SessionTime", session_time)
    df.insert(1, "Date", BASE + session_time)
    df.insert(2, "Time", session_time)
    df["Source"] = "car" if "Speed" in df.columns else "pos"
    if "Brake" in df.columns:
        df["Brake"] = df["Brake"].astype(bool)
    return Telemetry(df, session=SESSION, driver=driver)


def main(sample):
    laps = pd.read_csv(sample + "/laps.csv", dtype={"Driver": str})
    for lap in laps.itertuples():
        car = load(sample + "/car.csv", lap.Driver)
        pos = load(sample + "/pos.csv", lap.Driver)
        start = pd.Timedelta(milliseconds=int(lap.StartMs))
        end = pd.Timedelta(milliseconds=int(lap.EndMs))
        one = car.slice_by_time(start, end)
        t = one.add_distance().add_relative_distance().add_differential_distance()
        print("lap driver=%s n=%d samples=%d time_ms=%d dist_m=%.6f vmax=%d vmin=%d" % (
            lap.Driver, lap.LapNumber, len(t), lap.EndMs - lap.StartMs, t["Distance"].iloc[-1],
            t["Speed"].max(), t["Speed"].min()))
        print("  rel_last=%.9f diff_sum=%.6f diff_max=%.6f" % (
            t["RelativeDistance"].iloc[-1], t["DifferentialDistance"].sum(), t["DifferentialDistance"].max()))
        m = pos.slice_by_time(start, end, pad=1, pad_side="both").merge_channels(
            car.slice_by_time(start, end, pad=1, pad_side="both"))
        print("  merged rows=%d X=%.6f Y=%.6f speed=%.6f rpm=%.6f gear=%d" % (
            len(m), m["X"].sum(), m["Y"].sum(), m["Speed"].sum(), m["RPM"].sum(), m["nGear"].sum()))
        r = m.resample_channels(rule="500ms")
        r = r.add_distance()
        print("  resampled rows=%d dist_m=%.6f speed_mean=%.6f" % (len(r), r["Distance"].iloc[-1], r["Speed"].mean()))
        grid = np.linspace(0.0, 4900.0, 8)
        at = np.interp(grid, t["Distance"].to_numpy(), t["Time"].dt.total_seconds().to_numpy())
        print("  t_at_700m " + " ".join("%.6f" % x for x in at))


if __name__ == "__main__":
    main(sys.argv[1] if len(sys.argv) > 1 else ".")
