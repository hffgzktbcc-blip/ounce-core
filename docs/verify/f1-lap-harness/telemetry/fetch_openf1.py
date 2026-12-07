#!/usr/bin/env python3
"""Fetch REAL race telemetry from OpenF1 and write car.csv, pos.csv and laps.csv.

Usage: fetch_openf1.py CACHE_DIR OUT_DIR

Data: 2024 Bahrain Grand Prix race (OpenF1 session_key 9472), drivers 1 and 4, laps 2 to 4.
https://openf1.org/ publishes it under CC BY-NC-SA 4.0, so none of it is stored in this repository.
Each response is cached in CACHE_DIR and must match its pinned sha256; a changed response fails.
Values are copied, not altered: timestamps become milliseconds since the session start, and brake
(0 or 100 at the source) becomes 0 or 1, the form FastF1 uses. Standard library only.
"""
import datetime
import hashlib
import json
import os
import sys
import time
import urllib.parse
import urllib.request

API = "https://api.openf1.org/v1/"
SESSION = 9472
T0 = datetime.datetime.fromisoformat("2024-03-02T15:00:00+00:00")
WINDOW = "date>=2024-03-02T15:05:15&date<2024-03-02T15:10:25"
PINS = {
    ("laps", 1): "aa6ba48e74986a00d451286bd15f344e0da616539eed185fcc880b57f4d2f761",
    ("car_data", 1): "96bacdffcef99b785410a69faf5b1262ac2740cbf584898787338a130d381d8f",
    ("location", 1): "831acd9e5c9fbe091deed7d5fd75449e3cc76ad2f70dc98941789f018740eb97",
    ("laps", 4): "93dfb0dad5a47122b0526dce559e4cdf3b722874251f88a3f3b012e3804671ea",
    ("car_data", 4): "afee5c8069d7e7a0f52a38771ca5d250a3c4fdf2b509bd6f84a90ecc73d4129c",
    ("location", 4): "7370bdff417833f222381566067228c5be363c7ef677012bdd0845b17d7138c5",
}


def url(kind, driver):
    query = "session_key=%d&driver_number=%d&" % (SESSION, driver)
    query += "lap_number>=2&lap_number<=4" if kind == "laps" else WINDOW
    return API + kind + "?" + urllib.parse.quote(query, safe="=&:-_")


def fetch(cache, kind, driver):
    path = os.path.join(cache, "%s-%d.json" % (kind, driver))
    if not os.path.exists(path):
        request = urllib.request.Request(url(kind, driver), headers={"User-Agent": "telemetry-verify"})
        with urllib.request.urlopen(request, timeout=60) as response:
            body = response.read()
        with open(path + ".part", "wb") as fh:
            fh.write(body)
        os.replace(path + ".part", path)
        time.sleep(2.5)  # the free tier allows 30 requests a minute
    with open(path, "rb") as fh:
        body = fh.read()
    got = hashlib.sha256(body).hexdigest()
    if got != PINS[kind, driver]:
        sys.exit("sha256 of %s is %s, pinned %s" % (url(kind, driver), got, PINS[kind, driver]))
    return json.loads(body)


def ms(stamp):
    return (datetime.datetime.fromisoformat(stamp) - T0) // datetime.timedelta(milliseconds=1)


def main(cache, out):
    os.makedirs(cache, exist_ok=True)
    os.makedirs(out, exist_ok=True)
    car = ["Driver,SessionTimeMs,Speed,RPM,nGear,Throttle,Brake,DRS"]
    pos = ["Driver,SessionTimeMs,X,Y,Z"]
    laps = ["Driver,LapNumber,StartMs,EndMs"]
    for driver in (1, 4):
        for lap in sorted(fetch(cache, "laps", driver), key=lambda r: r["lap_number"]):
            start = ms(lap["date_start"])
            laps.append("%d,%d,%d,%d" % (driver, lap["lap_number"], start, start + round(lap["lap_duration"] * 1000)))
        for r in sorted(fetch(cache, "car_data", driver), key=lambda r: ms(r["date"])):
            car.append("%d,%d,%d,%d,%d,%d,%d,%d" % (driver, ms(r["date"]), r["speed"], r["rpm"], r["n_gear"],
                                                 r["throttle"], r["brake"] > 0, r["drs"]))
        for r in sorted(fetch(cache, "location", driver), key=lambda r: ms(r["date"])):
            pos.append("%d,%d,%d,%d,%d" % (driver, ms(r["date"]), r["x"], r["y"], r["z"]))
    for name, rows in (("car.csv", car), ("pos.csv", pos), ("laps.csv", laps)):
        with open(os.path.join(out, name), "w", newline="") as fh:
            fh.write("\n".join(rows) + "\n")
    print("OpenF1 session %d: %d car, %d position, %d lap rows" % (SESSION, len(car) - 1, len(pos) - 1, len(laps) - 1))


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    main(sys.argv[1], sys.argv[2])
