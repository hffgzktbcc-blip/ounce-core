#!/usr/bin/env python3
"""Fetch REAL race telemetry exported with FastF1 and write car.csv, pos.csv and laps.csv.

Usage: fetch_fastf1.py CACHE_DIR OUT_DIR

Data: 2024 Bahrain Grand Prix race (2 March 2024), drivers 1 (VER) and 4 (NOR), laps 2, 4 and 6.
Source: https://github.com/TracingInsights/2024 (MIT), a third-party export made with FastF1 from
Formula 1 live timing, pinned to one commit. The samples are FastF1 `Lap.get_telemetry()` rows: car
and position streams already merged, with interpolated values between a stream's own samples.
This is not a direct live-timing download. Each file is cached in CACHE_DIR and must match its pinned
sha256. Values are copied as exported; only times become integer milliseconds of session time.
Nothing is stored in this repository. Standard library only.
"""
import hashlib
import json
import os
import sys
import urllib.request

BASE = ("https://raw.githubusercontent.com/TracingInsights/2024/d1543a71370d9b617b627319f8ad80b2f85dfd5e/"
        "Bahrain%20Grand%20Prix/Race/")
DRIVERS = (("VER", 1), ("NOR", 4))
LAPS = (2, 4, 6)  # not consecutive, so slicing by time cannot pick up a neighbouring lap
PINS = {
    "VER/laptimes.json": "7d08c9003775a6a8a09bad627e6c054c4e7154a9e9cac39c9b0503c6944ff97f",
    "VER/2_tel.json": "b824f3e2f9e18900022cbff1c28f0908aabe833588ae9cc82ebc0bc3f42e4039",
    "VER/4_tel.json": "1a195b6dd671af016f687d41125c62138c402a789a1bf84e585cafb525c5bfb2",
    "VER/6_tel.json": "9672706e651f17020414f444c660d1ee90ea9a3b914c0fd9ef2876a079ae5d1f",
    "NOR/laptimes.json": "935ab42658d031693385ba3e01966f852d6f6ba71759ff2f2a21967ae5836d0e",
    "NOR/2_tel.json": "cf65353ca0a326a4be50221f4e2c71dcd3e88bc067de014ae0f30bca362c4724",
    "NOR/4_tel.json": "771f1a294c223f6eee219475472019004f8e3edcac40b508d651fd673de3ae57",
    "NOR/6_tel.json": "c93480a8b16119c5c369fc4fb51364ce2250b61a38b24b093028583ea70433af",
}


def fetch(cache, name):
    path = os.path.join(cache, name.replace("/", "-"))
    if not os.path.exists(path):
        request = urllib.request.Request(BASE + name, headers={"User-Agent": "telemetry-verify"})
        with urllib.request.urlopen(request, timeout=60) as response:
            body = response.read()
        with open(path + ".part", "wb") as fh:
            fh.write(body)
        os.replace(path + ".part", path)
    with open(path, "rb") as fh:
        body = fh.read()
    got = hashlib.sha256(body).hexdigest()
    if got != PINS[name]:
        sys.exit("sha256 of %s is %s, pinned %s" % (BASE + name, got, PINS[name]))
    return json.loads(body)


def ms(seconds):
    return round(seconds * 1000)


def main(cache, out):
    os.makedirs(cache, exist_ok=True)
    os.makedirs(out, exist_ok=True)
    car = ["Driver,SessionTimeMs,Speed,RPM,nGear,Throttle,Brake,DRS"]
    pos = ["Driver,SessionTimeMs,X,Y,Z"]
    laps = ["Driver,LapNumber,StartMs,EndMs"]
    for code, driver in DRIVERS:
        times = fetch(cache, code + "/laptimes.json")
        for lap in LAPS:
            i = times["lap"].index(lap)
            start = ms(times["lST"][i])  # session time at the start of the lap
            laps.append("%d,%d,%d,%d" % (driver, lap, start, start + ms(times["time"][i])))
            tel = fetch(cache, "%s/%d_tel.json" % (code, lap))["tel"]
            for k, t in enumerate(tel["time"]):  # seconds since the start of the lap
                at = start + ms(t)
                car.append("%d,%d,%r,%r,%d,%r,%d,%d" % (driver, at, tel["speed"][k], tel["rpm"][k], tel["gear"][k],
                                                     tel["throttle"][k], tel["brake"][k], tel["drs"][k]))
                pos.append("%d,%d,%r,%r,%r" % (driver, at, tel["x"][k], tel["y"][k], tel["z"][k]))
    for name, rows in (("car.csv", car), ("pos.csv", pos), ("laps.csv", laps)):
        with open(os.path.join(out, name), "w", newline="") as fh:
            fh.write("\n".join(rows) + "\n")
    print("2024 Bahrain GP race (FastF1 export): %d car, %d position, %d lap rows"
          % (len(car) - 1, len(pos) - 1, len(laps) - 1))


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    main(sys.argv[1], sys.argv[2])
