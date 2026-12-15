#!/usr/bin/env python3
"""Instruction, syscall and wall-time benchmark for fork/vfork/execve workloads.

Guest programs (scripts/bench/guest/, built here with the same zig musl target as
scripts/verify_linux_elf.py):

  fork_wait    N sequential fork()/_exit children, each reaped with waitpid
  exec_chain   N execve()s of the same binary (helper copy), counting down in argv
  vfork_exec   N vfork() children that execve() a leaf helper, reaped by the parent
  spin         control: fixed arithmetic loop, no fork/exec/clone at all

Engines, each only when this host and build can run it (probed, never assumed):
  interpreter, tier3   ounce-core run-elf --cpu=... --deterministic; exact counts
  tier4                needs a --features native-jit build; counts are
                       nondeterministic (docs/LIMITS.md), so wall time only is
                       comparable and its counts are reported, never budgeted
  native               --cpu=native, needs --features nce. Per docs/LIMITS.md it
                       cannot fork or exec (one host address-space window), so
                       those workloads are probed once and, when unsupported,
                       recorded as unsupported-by-design instead of failing;
                       macOS also refuses low-address ET_EXEC, hence -static-pie
  native-host          the ELF run directly: Linux aarch64 only; outside oracle
  qemu                 qemu-aarch64 from PATH; outside oracle when no native host

PRE-REGISTERED RULE (written before the baseline run; change it only in a commit
that says why, together with a fresh baseline recorded from a parent build):

  R1 exact budgets. For each workload the interpreter and Tier-3 must execute
     exactly the same guest instructions and syscalls as each other, no more
     than baseline * (1 + --budget/100) instructions (default --budget 2, the
     house headroom in tests/insn-budgets.json), and exactly the baseline
     syscall count. Same guest ELF bytes (sha256 pinned in the baseline) and
     the same bare-filename argv[0] on every host make counts host-independent,
     so there is no tolerance beyond the stated percent. A host-side process-creation change (deep copy vs copy-on-write,
     ELF loading, open-file-description sharing) should move wall time, not
     guest instructions; R1 only absorbs intended guest-visible changes, which
     then need a PR explanation and a re-recorded baseline.
  R2 correctness against an outside oracle. Every engine run's stdout and exit
     status must match the reference: native AArch64 Linux host first, else
     qemu-aarch64, else the fixed expected strings, in which case the run is a
     SELF-COMPARISON (engines share one decoder) and exits non-zero unless
     --allow-self-comparison labels it. The interpreter is never a reference.
  R3 controls. spin is the no-effect control: R1 applies to it too, so a
     spin-only budget move means a global change (decoder/runner/startup), not
     process creation. Negative controls: exec_chain with a bogus helper path
     exits 4 printing FAIL, which R2 must catch; checking against a halved
     baseline must fail R1 (both exercised when the baseline was recorded).
  R4 wall time is context, never a budget. Median wall per engine over
     --repeats interleaved samples (engine order rotated per repeat, warmups
     excluded), reported as a ratio to the outside oracle when one exists.
     Only --timeout fails a run. State the slowdown plainly; do not hide it.

Usage:
  record a baseline from a parent build:
    exec_chain_bench.py --out DIR --record-baseline BASE.json --allow-self-comparison
  check a candidate build against it:
    exec_chain_bench.py --out DIR --baseline BASE.json --budget 2
"""
import argparse
import hashlib
import json
import math
import os
import platform
import re
import resource
import shutil
import statistics
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
GUEST_DIR = Path(__file__).resolve().parent / 'guest'
SCHEMA = 'ounce.exec-chain-baseline.v1'
WORKLOADS = ('fork_wait', 'exec_chain', 'vfork_exec', 'spin')
FORK_EXEC_WORKLOADS = frozenset({'fork_wait', 'exec_chain', 'vfork_exec'})
EXACT_ENGINES = ('interpreter', 'tier3')
OUNCE_ENGINES = ('interpreter', 'tier3', 'tier4', 'native')
ORACLE_ENGINES = ('native-host', 'qemu')
STDERR_ENGINE_NAME = {'interpreter': 'Interpreter', 'tier3': 'Tier-3',
                      'tier4': 'Tier-4', 'native': 'Native'}
DEFAULT_PARAMS = {'fork_wait': {'n': 256}, 'exec_chain': {'steps': 64},
                  'vfork_exec': {'n': 128}, 'spin': {'iters': 5_000_000}}
RUNELF_LINE = re.compile(rb'^\[run-elf\] engine=(\S+) instructions=(\S+) syscalls=(\d+)$', re.M)
TIMEOUT = 300


def die(message):
    print(f'exec_chain_bench: {message}', file=sys.stderr)
    raise SystemExit(2)


def sha256(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


def budget_limit(baseline, percent):
    """Largest measured count that still passes R1 for a baseline count."""
    return baseline + math.ceil(baseline * percent / 100)


def percent_delta(measured, baseline):
    return 100.0 * (measured - baseline) / baseline if baseline else 0.0


def spin_sum(n):
    """Replicates guest/spin.c uint64 arithmetic to predict its stdout."""
    mask = (1 << 64) - 1
    x = 0x9E3779B97F4A7C15
    for i in range(n):
        x ^= x >> 12
        x = (x ^ ((x << 25) & mask)) & mask
        x ^= x >> 27
        x = (x + i) & mask
    return x


def expected_stdout(workload, params):
    if workload == 'fork_wait':
        return f"fork-wait ok n={params['n']}\n".encode()
    if workload == 'exec_chain':
        return f"exec-chain ok total={params['steps']}\n".encode()
    if workload == 'vfork_exec':
        return f"vfork-exec ok n={params['n']}\n".encode()
    if workload == 'spin':
        return f"spin ok n={params['iters']} sum={spin_sum(params['iters'])}\n".encode()
    raise KeyError(workload)


def pick_reference(available):
    """Outside oracle in preference order, or None (never the interpreter)."""
    for engine in ORACLE_ENGINES:
        if engine in available:
            return engine
    return None


def is_self_comparison(reference):
    return reference is None


def exact_values(cells, field):
    """Every observed value of one count across the exact tiers, lists flattened.

    An exact engine is deterministic, so a list here means the count varied
    between repeats. Flattening keeps every sample in the comparison instead of
    dropping the engine when its value is not a single int."""
    values = set()
    for cell in cells:
        raw = cell[field]
        if raw is None:
            continue
        values.update(raw if isinstance(raw, list) else [raw])
    return values


def parse_runelf_stderr(data):
    """(engine, instructions token, syscalls) from stderr, or None if not exactly one line."""
    matches = RUNELF_LINE.findall(data)
    if len(matches) != 1:
        return None
    engine, instructions, syscalls = matches[0]
    return engine.decode(), instructions.decode(), int(syscalls)


def native_unsupported(engine, workload, probe_succeeded):
    """--cpu=native cannot fork/exec (docs/LIMITS.md); a failed probe is recorded, not failed."""
    return engine == 'native' and workload in FORK_EXEC_WORKLOADS and not probe_succeeded


def default_binary():
    env = os.environ.get('OUNCE_CORE')
    if env:
        return Path(env)
    target = os.environ.get('CARGO_TARGET_DIR')
    return Path(target) / 'release' / 'ounce-core' if target else ROOT / 'target' / 'release' / 'ounce-core'


def find_elf_cc(flag_value):
    if flag_value:
        import shlex
        return shlex.split(flag_value)
    zig = shutil.os.environ.get('ZIG')
    if zig:
        import shlex
        return shlex.split(zig) + ['cc']
    if subprocess.run([sys.executable, '-m', 'ziglang', 'version'],
                      capture_output=True).returncode == 0:
        return [sys.executable, '-m', 'ziglang', 'cc']
    if shutil.which('zig'):
        return ['zig', 'cc']
    die('no zig compiler for the guest ELFs: set ZIG, pass --elf-cc, or pip install ziglang==0.17.1')


def build_guests(elf_cc, workloads, guest_out, root_out):
    """Build guest ELFs with zig cc -target aarch64-linux-musl, as verify_linux_elf.py does.
    -static -pie first (house style is -static -no-pie, but --cpu=native on macOS
    refuses low-address ET_EXEC; docs/LIMITS.md), falling back to -no-pie."""
    guest_out.mkdir(parents=True)
    root_out.mkdir(parents=True)
    built, pie_mode = {}, None
    # All guests are built even when unselected: spin is the probe workload and
    # exec_chain.elf doubles as the exec helper for vfork_exec.
    for name in WORKLOADS:
        src, elf = GUEST_DIR / f'{name}.c', guest_out / f'{name}.elf'
        for pie_flag, mode in (('-pie', 'static-pie'), ('-no-pie', 'static-no-pie')):
            cmd = [*elf_cc, '-target', 'aarch64-linux-musl', '-static', pie_flag, '-O2', '-s',
                   '-Wall', '-Wextra', '-o', str(elf), str(src)]
            proc = subprocess.run(cmd, capture_output=True, text=True)
            if proc.returncode == 0:
                pie_mode = pie_mode or mode
                if pie_mode != mode:
                    die(f'inconsistent PIE mode building {name}')
                built[name] = elf
                break
        else:
            die(f'guest build failed for {name}: {proc.stderr.strip()[:2000]}')
    helper = guest_out / 'helper.elf'
    shutil.copyfile(built['exec_chain'], helper)
    shutil.copyfile(built['exec_chain'], root_out / 'helper.elf')
    return built, helper, pie_mode


def guest_args(workload, params, helper_arg):
    if workload == 'fork_wait':
        return [str(params['n'])]
    if workload == 'spin':
        return [str(params['iters'])]
    if workload == 'exec_chain':
        return ['run', str(params['steps']), str(params['steps']), helper_arg]
    if workload == 'vfork_exec':
        return [str(params['n']), helper_arg]
    raise KeyError(workload)


def run_one(engine, workload, elf, args, raw_stem, binary, root_dir, qemu, max_insns, timeout):
    """One measured run. Returns a sample dict; stdout/stderr/report kept under raw_stem.

    The guest is invoked by bare filename from its own directory, so argv[0] is
    the same short string on every host: musl startup copies argv strings, and
    an absolute host path would make exact counts depend on the path length
    (found by the halved-baseline negative control: a uniform -15 insns)."""
    report_path = raw_stem.with_suffix('.report.json')
    elf = Path(elf)
    if engine in OUNCE_ENGINES:
        cmd = [str(binary), 'run-elf', elf.name, f'--cpu={engine}']
        if engine != 'native':  # native refuses --deterministic/--root/--max-insns (exit 2)
            cmd += ['--deterministic', f'--max-insns={max_insns}', f'--root={root_dir}']
        cmd += [f'--report-json={report_path}', '--', *args]
    elif engine == 'native-host':
        cmd = [f'./{elf.name}', *args]
    elif engine == 'qemu':
        cmd = [qemu, elf.name, *args]
    else:
        raise KeyError(engine)
    cpu0 = resource.getrusage(resource.RUSAGE_CHILDREN)
    start = time.perf_counter()
    try:
        proc = subprocess.run(cmd, capture_output=True, timeout=timeout, cwd=elf.parent)
        error = None
    except subprocess.TimeoutExpired:
        proc, error = None, f'timed out after {timeout} s: {" ".join(cmd)}'
    wall = time.perf_counter() - start
    cpu1 = resource.getrusage(resource.RUSAGE_CHILDREN)
    sample = {'workload': workload, 'engine': engine, 'argv': cmd, 'wall_seconds': wall,
              'cpu_seconds': (cpu1.ru_utime + cpu1.ru_stime) - (cpu0.ru_utime + cpu0.ru_stime),
              'exit_code': proc.returncode if proc else None, 'error': error,
              'stdout_sha256': None, 'insns': None, 'insns_counted': None, 'syscalls': None,
              'guest_exit_status': None, 'stop_kind': None, 'silent_fallback': None}
    if proc is None:
        return sample
    raw_stem.with_suffix('.stdout').write_bytes(proc.stdout)
    raw_stem.with_suffix('.stderr').write_bytes(proc.stderr)
    sample['stdout_sha256'] = hashlib.sha256(proc.stdout).hexdigest()
    sample['stdout'] = proc.stdout.decode('utf-8', 'replace')
    if engine in OUNCE_ENGINES:
        if not report_path.exists():
            sample['error'] = f'no report (exit {proc.returncode}): ' + \
                proc.stderr.decode('utf-8', 'replace').strip().splitlines()[-1][:500]
            return sample
        report = json.loads(report_path.read_text())
        sample.update(insns_counted=report['insns_counted'],
                      guest_exit_status=report['guest_exit_status'],
                      stop_kind=report['stop_kind'], silent_fallback=report['silent_fallback'],
                      insns_native=report.get('insns_native'), insns_fallback=report.get('insns_fallback'))
        parsed = parse_runelf_stderr(proc.stderr)
        if parsed is None or parsed[0] != STDERR_ENGINE_NAME[engine]:
            sample['error'] = f'bad [run-elf] stderr line: {parsed}'
        else:
            sample['syscalls'] = parsed[2]
            if report['insns_counted']:
                sample['insns'] = report['insns_executed']
                if parsed[1] != str(report['insns_executed']):
                    sample['error'] = f"stderr instructions {parsed[1]} != report {report['insns_executed']}"
            elif parsed[1] != 'n/a':
                sample['error'] = f"uncounted engine reported instructions={parsed[1]}"
    return sample


def probe_ok(sample, workload, params):
    return (sample['error'] is None and sample['exit_code'] == 0
            and sample.get('guest_exit_status') in (None, 0)
            and sample.get('stdout') == expected_stdout(workload, params).decode())


def git_sha():
    try:
        return subprocess.check_output(['git', '-C', str(ROOT), 'rev-parse', 'HEAD'],
                                       text=True).strip()
    except (OSError, subprocess.CalledProcessError):
        return 'unknown'


def main(argv=None):
    p = argparse.ArgumentParser(description=__doc__.split('\n\n', 1)[0])
    p.add_argument('--binary', type=Path, default=default_binary(), help='ounce-core build to measure')
    p.add_argument('--out', type=Path, required=True, help='new evidence directory')
    p.add_argument('--engines', help='comma list (default: interpreter,tier3, probed tier4/native, oracles present)')
    p.add_argument('--workloads', default=','.join(WORKLOADS), help='comma list')
    p.add_argument('--fork-wait', type=int, default=DEFAULT_PARAMS['fork_wait']['n'])
    p.add_argument('--exec-chain', type=int, default=DEFAULT_PARAMS['exec_chain']['steps'])
    p.add_argument('--vfork-exec', type=int, default=DEFAULT_PARAMS['vfork_exec']['n'])
    p.add_argument('--spin', type=int, default=DEFAULT_PARAMS['spin']['iters'])
    p.add_argument('--repeats', type=int, default=5)
    p.add_argument('--warmups', type=int, default=1)
    p.add_argument('--timeout', type=int, default=TIMEOUT, help='per-run seconds (R4)')
    p.add_argument('--max-insns', type=int, default=4_000_000_000)
    p.add_argument('--budget', type=float, default=2.0, metavar='PERCENT',
                   help='R1 headroom over the baseline, percent (default: %(default)s)')
    p.add_argument('--baseline', type=Path, help='recorded baseline JSON to check against (R1)')
    p.add_argument('--record-baseline', type=Path, help='write measured exact counts as a new baseline')
    p.add_argument('--elf-cc', help='guest compiler command (default: zig cc -target aarch64-linux-musl)')
    p.add_argument('--allow-self-comparison', action='store_true',
                   help='labelled fallback when no native/qemu oracle exists on this host (R2)')
    a = p.parse_args(argv)
    if a.repeats < 1 or a.warmups < 0 or a.timeout < 1 or a.max_insns < 1 or a.budget <= -100:
        p.error('--repeats/--timeout/--max-insns must be positive, --warmups nonnegative, --budget > -100')
    if a.fork_wait < 1 or a.exec_chain < 1 or a.vfork_exec < 1 or a.spin < 1:
        p.error('--fork-wait/--exec-chain/--vfork-exec/--spin must be positive')
    if a.baseline and a.record_baseline:
        p.error('--baseline and --record-baseline are mutually exclusive')
    if platform.system() not in ('Linux', 'Darwin'):
        die(f'unsupported host OS {platform.system()} (needs Linux or macOS for rusage timing)')
    if not a.binary.exists():
        p.error(f'{a.binary} does not exist; build it or pass --binary')
    workloads = [w.strip() for w in a.workloads.split(',') if w.strip()]
    if not workloads or any(w not in WORKLOADS for w in workloads):
        p.error(f'unknown workload in --workloads {a.workloads!r}; choices: {", ".join(WORKLOADS)}')
    params = {'fork_wait': {'n': a.fork_wait}, 'exec_chain': {'steps': a.exec_chain},
              'vfork_exec': {'n': a.vfork_exec}, 'spin': {'iters': a.spin}}

    host_oracle = ({'native-host'} if platform.system() == 'Linux'
                   and platform.machine() in ('aarch64', 'arm64') else set())
    qemu = shutil.which('qemu-aarch64')
    if qemu:
        host_oracle.add('qemu')
    reference = pick_reference(host_oracle)
    self_comparison = is_self_comparison(reference)
    if self_comparison and not a.allow_self_comparison:
        die('no independent parity reference on this host: neither native AArch64 '
            'nor qemu-aarch64 is available. Comparing engines against the '
            'interpreter would be a self-comparison (they share one decoder), '
            'not independent evidence (R2). Install qemu-aarch64, run on '
            'AArch64 Linux, or pass --allow-self-comparison to label this run.')

    requested = [e.strip() for e in a.engines.split(',') if e.strip()] if a.engines else None
    known = set(OUNCE_ENGINES) | set(ORACLE_ENGINES)
    if requested and (not requested or any(e not in known for e in requested)):
        p.error(f'unknown engine in --engines; choices: {", ".join(sorted(known))}')

    a.out.mkdir(parents=True, exist_ok=False)
    raw = a.out / 'raw'
    raw.mkdir()
    failures, notes, probes = [], [], {}
    report = {'complete': False, 'schema': 'ounce-core/exec-chain-bench-v1',
              'host': platform.platform(), 'git_sha': git_sha(), 'binary': str(a.binary),
              'reference': reference, 'self_comparison': self_comparison,
              'budget_percent': a.budget, 'params': params, 'workloads': {}, 'probes': probes,
              'unsupported': {}, 'failures': failures}
    try:
        elf_cc = find_elf_cc(a.elf_cc)
        built, helper, pie_mode = build_guests(elf_cc, workloads, a.out / 'guest', a.out / 'root')
        report['guest_sha256'] = {n: sha256(p) for n, p in built.items()}
        report['guest_pie_mode'] = pie_mode
        guest_hash = report['guest_sha256']
        print(f'built guests ({pie_mode}): ' +
              ', '.join(f'{n} {guest_hash[n][:12]}' for n in workloads), flush=True)

        def helper_arg(engine):
            return '/helper.elf' if engine in OUNCE_ENGINES else str(helper.resolve())

        def probe(engine, workload, args_params):
            stem = raw / f'probe-{workload}-{engine}'
            s = run_one(engine, workload, built[workload],
                        guest_args(workload, args_params, helper_arg(engine)),
                        stem, a.binary, a.out / 'root', qemu, a.max_insns, a.timeout)
            probes[f'{workload}/{engine}'] = {k: s.get(k) for k in
                                               ('exit_code', 'error', 'stop_kind', 'guest_exit_status')}
            return probe_ok(s, workload, args_params)

        engines = []
        for engine in (requested or ['interpreter', 'tier3', 'tier4', 'native']):
            if engine in ORACLE_ENGINES:
                if engine in host_oracle:
                    engines.append(engine)
                else:
                    notes.append(f'{engine}: oracle not available on this host, skipped')
                continue
            if engine in ('tier4', 'native'):
                ok = probe(engine, 'spin', {'iters': 1000})
                probes[f'spin/{engine}']['available'] = ok
                if not ok:
                    notes.append(f'{engine}: probe failed on this host/build, excluded '
                                 f'(exit {probes[f"spin/{engine}"]["exit_code"]}, '
                                 f'stop {probes[f"spin/{engine}"]["stop_kind"]})')
                    continue
            engines.append(engine)
        for engine in ORACLE_ENGINES:
            if engine in host_oracle and engine not in engines and not requested:
                engines.append(engine)
        # R2 compares against the reference, so the reference itself must run:
        # --engines may name only the engines under test (e.g. interpreter,tier3
        # on AArch64 Linux), and comparing against a reference that never ran
        # would fail every engine's stdout against None.
        if reference and reference not in engines:
            engines.append(reference)
            notes.append(f'{reference}: added as the R2 reference (not in --engines)')
        if not engines:
            die('no engines left to measure after probing')

        unsupported = set()
        if 'native' in engines:
            for workload in workloads:
                if workload in FORK_EXEC_WORKLOADS and not probe('native', workload, params[workload]):
                    unsupported.add(('native', workload))
                    entry = probes[f'{workload}/native']
                    report['unsupported'][f'native/{workload}'] = entry
                    notes.append(f'native/{workload}: unsupported by design (cannot fork/exec, '
                                 f'docs/LIMITS.md); probe exit {entry["exit_code"]}, '
                                 f'stop {entry["stop_kind"]}')

        samples = {}
        for rep in range(a.warmups + a.repeats):
            rotated = engines[rep % len(engines):] + engines[:rep % len(engines)]
            for workload in workloads:
                for engine in rotated:
                    if (engine, workload) in unsupported:
                        continue
                    stem = raw / f'{workload}.{engine}.{rep}'
                    s = run_one(engine, workload, built[workload],
                                guest_args(workload, params[workload], helper_arg(engine)),
                                stem, a.binary, a.out / 'root', qemu, a.max_insns, a.timeout)
                    s['warmup'] = rep < a.warmups
                    samples.setdefault((workload, engine), []).append(s)
                    if s['error']:
                        failures.append(f'{workload}/{engine}: {s["error"]}')
                    if not s['warmup']:
                        print(f'{workload} {engine} rep{rep}: wall {s["wall_seconds"]:.3f}s '
                              f'insns {s["insns"]} syscalls {s["syscalls"]}', flush=True)

        for workload in workloads:
            expected = expected_stdout(workload, params[workload]).decode()
            ref_stdout = None
            if reference:
                ref_rows = samples.get((workload, reference), [])
                ref_stdout = ref_rows[0].get('stdout') if ref_rows else None
            cells = {}
            for engine in engines:
                rows = samples.get((workload, engine), [])
                measured = [r for r in rows if not r['warmup']]
                if not measured:
                    continue
                for r in rows:
                    if r.get('stdout') != (ref_stdout if reference else expected) or r['exit_code'] != 0 \
                            or r.get('guest_exit_status') not in (None, 0):
                        failures.append(f'{workload}/{engine}: stdout/exit mismatch vs '
                                        f'{"oracle "+reference if reference else "expected (self-comparison)"}: '
                                        f'exit {r["exit_code"]}, guest {r.get("guest_exit_status")}, '
                                        f'stdout {r.get("stdout")!r}')
                insns_vals = sorted({r['insns'] for r in measured if r['insns'] is not None})
                syscalls_vals = sorted({r['syscalls'] for r in measured if r['syscalls'] is not None})
                cells[engine] = {
                    'insns': insns_vals[0] if len(insns_vals) == 1 else insns_vals,
                    'syscalls': syscalls_vals[0] if len(syscalls_vals) == 1 else syscalls_vals,
                    'insns_counted': measured[0]['insns_counted'],
                    'median_wall_seconds': statistics.median(r['wall_seconds'] for r in measured),
                    'median_cpu_seconds': statistics.median(r['cpu_seconds'] for r in measured),
                    'silent_fallbacks': sum(1 for r in measured if r['silent_fallback']),
                    'samples': [{k: r.get(k) for k in ('wall_seconds', 'cpu_seconds', 'insns',
                                                       'syscalls', 'exit_code', 'stop_kind')} for r in measured]}
            exact = [cells[e] for e in EXACT_ENGINES if e in cells]
            exact_insns = exact_values(exact, 'insns')
            exact_syscalls = exact_values(exact, 'syscalls')
            for engine in EXACT_ENGINES:
                cell = cells.get(engine)
                if cell is None:
                    continue
                for field in ('insns', 'syscalls'):
                    if isinstance(cell[field], list):
                        failures.append(f'{workload}/{engine}: {field} vary between repeats: '
                                        f'{cell[field]}; an exact tier must be deterministic (R1), '
                                        'so these samples cannot be dropped from the comparison')
            if len(exact_insns) > 1 or len(exact_syscalls) > 1:
                failures.append(f'{workload}: exact tiers disagree: ' +
                                ', '.join(f'{e} insns={cells[e]["insns"]} syscalls={cells[e]["syscalls"]}'
                                          for e in EXACT_ENGINES if e in cells))
            ops = next(iter(params[workload].values()))
            entry = {'params': params[workload], 'ops': ops, 'guest_sha256': guest_hash[workload],
                     'engines': cells}
            if len(exact_insns) == 1:
                entry['exact_insns'] = next(iter(exact_insns))
                entry['exact_syscalls'] = next(iter(exact_syscalls)) if len(exact_syscalls) == 1 else None
                entry['insns_per_op'] = entry['exact_insns'] / ops
            report['workloads'][workload] = entry

        if a.baseline:
            base = json.loads(a.baseline.read_text())
            if base.get('schema') != SCHEMA:
                die(f'{a.baseline}: expected schema {SCHEMA}')
            for workload in workloads:
                want, entry = base['workloads'].get(workload), report['workloads'][workload]
                if want is None:
                    failures.append(f'{workload}: not in baseline')
                    continue
                if want['guest_sha256'] != entry['guest_sha256']:
                    failures.append(f'{workload}: guest ELF sha256 {entry["guest_sha256"]} != baseline '
                                    f'{want["guest_sha256"]}; counts are not comparable (re-record)')
                    continue
                if want['params'] != entry['params']:
                    failures.append(f'{workload}: params {entry["params"]} != baseline {want["params"]}')
                    continue
                if entry.get('exact_insns') is None:
                    failures.append(f'{workload}: no exact-tier count to budget-check')
                    continue
                limit = budget_limit(want['insns'], a.budget)
                if entry['exact_insns'] > limit:
                    failures.append(f'{workload}: {entry["exact_insns"]:,} guest instructions is over its '
                                    f'R1 budget of {limit:,} ({a.budget:g}% over the baseline of '
                                    f'{want["insns"]:,}, {percent_delta(entry["exact_insns"], want["insns"]):+.2f}%). '
                                    'If intended, re-record the baseline and say why in the PR.')
                if entry['exact_syscalls'] != want['syscalls']:
                    failures.append(f'{workload}: syscalls {entry["exact_syscalls"]} != baseline '
                                    f'{want["syscalls"]} (R1 exact)')

        if a.record_baseline:
            if failures:
                die('not recording a baseline from a failed run: ' + '; '.join(failures[:3]))
            new = {'schema': SCHEMA,
                   'about': 'Baselines for scripts/bench/exec_chain_bench.py (R1). Exact counts are '
                            'host-independent for interpreter/Tier-3 with these guest bytes; wall '
                            'times are not recorded and never budgeted. Re-record only from a '
                            'parent build with a reason in the PR.',
                   'recorded_from': {'git': report['git_sha'], 'host': report['host'],
                                     'guest_pie_mode': pie_mode},
                   'budget_percent_default': 2.0, 'workloads': {}}
            for workload in workloads:
                entry = report['workloads'][workload]
                if entry.get('exact_insns') is None:
                    die(f'cannot record {workload}: no exact-tier count (run interpreter or tier3)')
                new['workloads'][workload] = {
                    'guest_sha256': entry['guest_sha256'], 'params': entry['params'], 'ops': entry['ops'],
                    'insns': entry['exact_insns'], 'syscalls': entry['exact_syscalls'],
                    'insns_per_op': entry['insns_per_op']}
            a.record_baseline.write_text(json.dumps(new, indent=2) + '\n')
            print(f'recorded baseline for {len(new["workloads"])} workloads in {a.record_baseline}')

        report['notes'] = notes
        report['complete'] = True
    finally:
        report['complete'] = report.get('complete', False) and not failures
        (a.out / 'results.json').write_text(json.dumps(report, indent=2) + '\n')
        (a.out / 'RESULTS.md').write_text(render_markdown(report))

    print()
    print(render_markdown(report, table_only=True))
    if notes:
        print('\nNotes:')
        for note in notes:
            print(f'- {note}')
    if self_comparison:
        print('\nSELF-COMPARISON: no native AArch64 or qemu-aarch64 was available; '
              'expected strings are the reference. That is not independent parity (R2).')
    if failures:
        print('\nFAIL:')
        for line in failures:
            print(f'- {line}')
        return 1
    print(f'\nAll workloads within R1/R2 on {len(report["workloads"])} workload(s); '
          f'reference: {reference or "expected strings (self-comparison)"}.')
    return 0


def render_markdown(report, table_only=False):
    ref = report['reference']
    lines = [] if table_only else [
        '# exec/fork/vfork benchmark (scripts/bench/exec_chain_bench.py)', '',
        f"- Host: {report['host']}; git `{report['git_sha']}`; binary `{report['binary']}`",
        f"- Reference: {ref or 'none (self-comparison, expected strings)'}; "
        f"guest PIE mode: {report.get('guest_pie_mode')}; budget: {report['budget_percent']:g}% over baseline (R1)",
        '- Exact counts: interpreter and Tier-3 must agree exactly. Tier-4 counts vary '
        'between runs (docs/LIMITS.md) and are shown as ranges, never budgeted. '
        '`native` (--cpu=native) counts no instructions. Wall is median over repeats, warmups excluded.',
        '']
    for workload, entry in report['workloads'].items():
        ref_wall = entry['engines'].get(ref, {}).get('median_wall_seconds') if ref else None
        lines += [f'## {workload} (ops={entry["ops"]}, guest `{entry["guest_sha256"][:12]}`)', '',
                  '| Engine | Guest insns | Syscalls | Median wall s | vs reference | '
                  'Tier-4 fallbacks |', '|---|---:|---:|---:|---:|---:|']
        for engine, cell in entry['engines'].items():
            insns = cell['insns']
            if isinstance(insns, list):
                insns = f'{insns[0]:,}..{insns[-1]:,}' if len(insns) > 1 else 'n/a'
            elif insns is None:
                insns = 'n/a'
            else:
                insns = f'{insns:,}'
            wall = cell['median_wall_seconds']
            ratio = f'{wall / ref_wall:.2f}x' if ref_wall else '-'
            fb = cell['silent_fallbacks'] if engine == 'tier4' else '-'
            syscalls = cell['syscalls']
            if isinstance(syscalls, list):
                syscalls = f'{syscalls[0]}..{syscalls[-1]}' if len(syscalls) > 1 else 'n/a'
            lines.append(f'| {engine} | {insns} | {syscalls} | {wall:.3f} | {ratio} | {fb} |')
        if entry.get('insns_per_op') is not None:
            lines.append('')
            lines.append(f'Exact insns/op: {entry["insns_per_op"]:.1f} '
                         f'({entry["exact_insns"]:,} insns, {entry["exact_syscalls"]} syscalls, '
                         f'{entry["ops"]} ops).')
        lines.append('')
    if not table_only:
        for key, label in (('unsupported', 'Unsupported by design'),):
            if report.get(key):
                lines.append(f'## {label}')
                for name, probe in report[key].items():
                    lines.append(f'- `{name}`: probe exit {probe["exit_code"]}, stop {probe["stop_kind"]}')
                lines.append('')
        if report.get('notes'):
            lines.append('## Notes')
            lines += [f'- {n}' for n in report['notes']] + ['']
        if report['self_comparison']:
            lines.append('_SELF-COMPARISON: expected strings are the reference, not an '
                         'independent oracle._\n')
        if report['failures']:
            lines.append('## Failures')
            lines += [f'- {f}' for f in report['failures']] + ['']
    return '\n'.join(lines)


if __name__ == '__main__':
    sys.exit(main())
