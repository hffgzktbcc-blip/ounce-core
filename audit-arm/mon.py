#!/usr/bin/env python3
"""Run a command, sample its RSS every 0.5 s, stop at a time or RSS cap; print peak RSS, exit status, tail of stderr."""
import subprocess, sys, time, resource
cap_mib, secs = int(sys.argv[1]), float(sys.argv[2])
cmd = sys.argv[3:]
p = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
peak, t0, why = 0, time.time(), "exited"
while p.poll() is None:
    try:
        for ln in open(f"/proc/{p.pid}/status"):
            if ln.startswith("VmRSS:"): peak = max(peak, int(ln.split()[1]) // 1024)
    except FileNotFoundError: pass
    if peak > cap_mib: p.kill(); why = f"killed at RSS cap {cap_mib} MiB"; break
    if time.time() - t0 > secs: p.kill(); why = f"killed after {secs}s"; break
    time.sleep(0.5)
out, err = p.communicate()
print(f"{why}; rc={p.returncode}; peak_rss={peak} MiB; elapsed={time.time()-t0:.0f}s")
print("stdout:", out[-300:].decode('utf-8', 'replace'))
print("stderr:", err[-600:].decode('utf-8', 'replace'))
