#!/usr/bin/env python3
"""Write the SYNTHETIC telemetry sample: car.csv, pos.csv, laps.csv (two cars, two laps each).

Not real Formula 1 data. A point-mass lap on the ten-sector track of ../f1_lap.c, sampled at the
irregular few-hertz rates that live-timing car data and position data have, with car and position
timestamps that do not line up. Standard library only; the committed CSVs are its output.
"""
import math

TRACK = [(780, 0), (190, 95), (420, 0), (240, 130), (310, 210), (650, 0), (160, 68), (360, 180), (520, 0), (210, 115)]
STEP = 1.0  # metres
LAPS = 2


class Lcg:
    def __init__(self, seed):
        self.s = seed

    def below(self, n):
        self.s = (self.s * 6364136223846793005 + 1442695040888963407) % 2**64
        return (self.s >> 33) % n


def profile(grip):
    """Speed (m/s), x, y at every metre of one lap.

    Positions lie on a circle whose circumference is the lap length, so path length agrees with
    distance. The corner radii shape the speed only.
    """
    radius = [r for length, r in TRACK for _ in range(int(length / STEP))]
    big = len(radius) * STEP / (2 * math.pi)
    xs = [big * math.cos(i * STEP / big) for i in range(len(radius))]
    ys = [big * math.sin(i * STEP / big) for i in range(len(radius))]
    v = [min(92.0, math.sqrt(grip * 9.81 * r)) if r else 92.0 for r in radius]
    n = len(v)
    for _ in range(2):  # braking pass then traction pass, twice so the lap wraps
        for i in range(n - 1, -1, -1):
            v[i] = min(v[i], math.sqrt(v[(i + 1) % n] ** 2 + 2 * 38.0 * STEP))
        for i in range(n):
            u = v[i - 1]
            v[i] = min(v[i], math.sqrt(u * u + 2 * min(13.0, 740000 / (798 * max(u, 20.0))) * STEP))
    return v, xs, ys


def main():
    car = ["Driver,SessionTimeMs,Speed,RPM,nGear,Throttle,Brake,DRS"]
    pos = ["Driver,SessionTimeMs,X,Y,Z,Status"]
    laps = ["Driver,LapNumber,StartMs,EndMs"]
    for driver, grip, seed in (("1", 3.30, 1), ("4", 3.22, 4)):
        v, xs, ys = profile(grip)
        n = len(v)
        times = [0.0]  # time at every metre over all laps
        for i in range(n * LAPS):
            times.append(times[-1] + STEP / v[i % n])
        t0 = 3600.0
        for lap in range(LAPS):
            laps.append("%s,%d,%d,%d" % (driver, lap + 1, round((t0 + times[lap * n]) * 1000),
                                        round((t0 + times[(lap + 1) * n]) * 1000)))
        rng = Lcg(seed)

        def at(t):  # metre index at time t (seconds from the start)
            lo, hi = 0, len(times) - 1
            while hi - lo > 1:
                mid = (lo + hi) // 2
                lo, hi = (mid, hi) if times[mid] <= t else (lo, mid)
            return lo, (t - times[lo]) / (times[hi] - times[lo])

        end = int(times[-1] * 1000)
        t = 37
        while t < end:
            i, _ = at(t / 1000)
            u, w = v[i % n], v[(i + 5) % n]
            kmh = int(u * 3.6) + rng.below(3) - 1
            gear = min(8, max(1, 1 + int((kmh - 60) / 40)))
            brake = int(w < u - 0.5)
            throttle = 0 if brake else (100 if w > u + 0.02 or u > 91 else 55 + rng.below(20))
            rpm = 9000 + (kmh * 97) % 3000 + rng.below(100)
            drs = 12 if TRACK[0][0] > (i % n) > 150 else 8
            car.append("%s,%d,%d,%d,%d,%d,%d,%d" % (driver, 3600000 + t, kmh, rpm, gear, throttle, brake, drs))
            t += 220 + rng.below(60)
        t = 11
        while t < end:
            i, f = at(t / 1000)
            a, b = i % n, (i + 1) % n
            pos.append("%s,%d,%.1f,%.1f,%.1f,OnTrack" % (
                driver, 3600000 + t, 10 * (xs[a] + f * (xs[b] - xs[a])), 10 * (ys[a] + f * (ys[b] - ys[a])),
                50 + rng.below(5)))
            t += 200 + rng.below(80)
    for name, rows in (("car.csv", car), ("pos.csv", pos), ("laps.csv", laps)):
        with open(name, "w", newline="") as fh:
            fh.write("\n".join(rows) + "\n")


if __name__ == "__main__":
    main()
