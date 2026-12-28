#!/usr/bin/env python3
"""Time ounce-core's engines on static AArch64 Linux guest programs and check every run's output.

    tier_times.py --guests DIR --engines tier3,tier4 [--ounce PATH] [--runs 5] --out times.json

DIR holds NAME.elf and NAME.stdout, what the ELF printed when run directly on AArch64 Linux. An engine is a --cpu value
of run-elf, or "direct" to run the ELF itself (AArch64 Linux only). Every run must exit 0 and print exactly NAME.stdout,
on the engine asked for. Rounds are interleaved, engine by engine, so a slow spell of the machine reaches all of them.
"""
import argparse
import json
import platform
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument('--guests', required=True, type=Path)
    ap.add_argument('--engines', required=True)
    ap.add_argument('--ounce', type=Path,
                    default=Path('target/release') / ('ounce-core.exe' if sys.platform == 'win32' else 'ounce-core'))
    ap.add_argument('--runs', type=int, default=5)
    ap.add_argument('--out', required=True, type=Path)
    args = ap.parse_args()
    engines = args.engines.split(',')
    guests = sorted(args.guests.resolve().glob('*.elf'))
    if not guests or args.runs < 1:
        sys.exit('tier_times: no guests, or no runs')
    samples, native_share, failures = {}, {}, []
    with tempfile.TemporaryDirectory() as tmp:
        report = Path(tmp) / 'report.json'
        for _ in range(args.runs):
            for guest in guests:
                want = guest.with_suffix('.stdout').read_bytes()
                for engine in engines:
                    if engine == 'direct':
                        guest.chmod(0o755)
                        cmd = [str(guest)]
                    else:
                        report.unlink(missing_ok=True)
                        cmd = [str(args.ounce.resolve()), 'run-elf', str(guest), f'--cpu={engine}',
                               f'--report-json={report}']
                        if engine != 'native':
                            cmd.append('--max-insns=1000000000000')
                    start = time.perf_counter()
                    done = subprocess.run(cmd, capture_output=True, timeout=1800, check=False)
                    samples.setdefault((guest.stem, engine), []).append((time.perf_counter() - start) * 1000)
                    if done.returncode != 0 or done.stdout != want:
                        same = 'matches' if done.stdout == want else 'differs'
                        failures.append(f'{guest.stem} on {engine}: exit {done.returncode}, output {same}: '
                                        f'{done.stderr[-300:]!r}')
                    elif engine != 'direct':
                        got = json.loads(report.read_text(encoding='utf-8'))
                        if got['silent_fallback']:
                            failures.append(f'{guest.stem} on {engine}: ran on another engine')
                        if engine == 'tier4' and got['insns_executed']:
                            native_share[guest.stem] = got['insns_native'] / got['insns_executed']
    host = f'{platform.system()} {platform.machine()}, {platform.processor() or "processor not named"}'
    if sys.platform == 'linux':
        parts = {line.split()[-1] for line in Path('/proc/cpuinfo').read_text().splitlines()
                 if line.startswith('CPU part')}
        host = f'{platform.system()} {platform.machine()}, CPU part {" ".join(sorted(parts))}'
    print(f'### {host}: median of {args.runs} runs, ms (least to most)\n')
    print('| guest | ' + ' | '.join(engines) + ' | Tier-4 instructions run as host code |')
    print('|---|' + '---|' * (len(engines) + 1))
    for guest in guests:
        cells = []
        for engine in engines:
            ms = samples[(guest.stem, engine)]
            cells.append(f'{statistics.median(ms):,.1f} ({min(ms):,.1f} to {max(ms):,.1f})')
        share = f'{native_share[guest.stem]:.1%}' if guest.stem in native_share else '-'
        print(f'| {guest.stem} | ' + ' | '.join(cells) + f' | {share} |')
    args.out.write_text(json.dumps({'host': host, 'runs': args.runs, 'failures': failures,
                                    'ms': {f'{g}/{e}': v for (g, e), v in samples.items()},
                                    'tier4_native_share': native_share}, indent=2) + '\n', encoding='utf-8')
    for failure in failures:
        print(f'FAILED {failure}')
    sys.exit(1 if failures else 0)


if __name__ == '__main__':
    main()
