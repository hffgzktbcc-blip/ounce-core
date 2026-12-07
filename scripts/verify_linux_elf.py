#!/usr/bin/env python3
"""Run an existing pinned library harness (default LZ4) as a static Linux ARM64 ELF, without a console SDK.

Requires a host C compiler, a static AArch64 Linux C toolchain (for example
--elf-cc 'zig cc -target aarch64-linux-musl'), and ounce-core (native-jit is required only when selecting Tier-4).
Writes source/binary identities, commands, stdout/stderr and report.json to a NEW
work directory. A byte match with a failing exit or engine fallback is not a pass.
"""
import argparse
import hashlib
import json
import platform
from pathlib import Path
import re
import shlex
import shutil
import subprocess
import sys

from verify_differential import REPO, VERIFY, fetch_upstream, upstream_complete

OPT_CHOICES = ('O1', 'O2', 'O3', 'O3_M1')


def opt_flags(opt):
    """Map an optimization tier to (host_flags, elf_flags).

    O3_M1 passes -mcpu=apple_m1 ONLY to the AArch64 ELF compiler; host compilers
    on x86-64 Linux/Windows CI reject Apple M1 target CPUs.
    """
    if opt == 'O1':
        return (['-O1'], ['-O1'])
    if opt == 'O2':
        return (['-O2'], ['-O2'])
    if opt == 'O3':
        return (['-O3'], ['-O3'])
    if opt == 'O3_M1':
        return (['-O3'], ['-O3', '-mcpu=apple_m1'])
    raise ValueError(f'unknown opt level {opt!r}')


def normalize_elf_build_flags(build_flags, elf_opt):
    """Adapt manifest cflags (e.g. -march=armv8-a+crypto) for zig cc ELF builds."""
    has_mcpu = any(f.startswith('-mcpu=') for f in elf_opt)
    out = []
    for flag in build_flags:
        if flag == '-march=armv8-a+crypto':
            if not has_mcpu:
                out.append('-mcpu=generic+crypto')
        else:
            out.append(flag)
    return out


def normalize_host_build_flags(build_flags, host_opt, host_cc, machine):
    """Adapt manifest cflags for the host build. `zig cc` on an AArch64 host reads `-march=armv8-a+crypto`
    as a CPU name and rejects it (#674), so it gets the ELF build's `-mcpu=generic+crypto` spelling. Other
    host compilers, and non-AArch64 hosts, keep the manifest flags unchanged."""
    is_zig = any(part == 'zig' or part.endswith('/zig') or part == 'ziglang' for part in host_cc)
    if is_zig and machine.lower() in ('aarch64', 'arm64'):
        return normalize_elf_build_flags(build_flags, host_opt)
    return list(build_flags)


def parse_opt_matrix(opt, opt_matrix):
    """Parse --opt / --opt-matrix into an ordered, deduplicated list of optimization levels."""
    if opt_matrix is None:
        if opt not in OPT_CHOICES:
            raise ValueError(f'unknown opt level {opt!r}')
        return [opt]
    levels = []
    for raw in opt_matrix.split(','):
        item = raw.strip()
        if not item:
            continue
        if item not in OPT_CHOICES:
            raise ValueError(f'unknown opt level {item!r} (expected one of {", ".join(OPT_CHOICES)})')
        if item not in levels:
            levels.append(item)
    if not levels:
        raise ValueError('--opt-matrix must specify at least one optimization level')
    return levels


NATIVE_NOTE = 'exit+stdout only; no insn budget, no syscall trace'
# Messages of `run-elf --cpu=native` for programs it cannot run yet (lower-cased before matching).
NATIVE_REFUSALS = ('unimplemented', 'guest handler', 'dynamically linked', 'pt_interp')


def checks_failed(checks):
    """Only `identical` passes. `skipped-*` is neither a pass nor a failure; every other verdict fails."""
    return any(v != 'identical' and not v.startswith('skipped') for v in checks.values())


def native_host_supported(system=None, machine=None):
    """`run-elf --cpu=native` runs only on an AArch64 Linux host."""
    return (system or platform.system()) == 'Linux' and (machine or platform.machine()).lower() in ('aarch64', 'arm64')


def native_refusal(stderr):
    """The first stderr line naming a known native-engine refusal, or None."""
    for line in stderr.splitlines():
        if any(k in line.lower() for k in NATIVE_REFUSALS):
            return line.strip()
    return None


def execution_verdict(expected, actual, returncode, stderr, engine):
    """`skipped-unsupported` (native only) is neither a pass nor a failure: the program is outside what the
    native engine supports yet. Faults, stalls and output differences are still failures."""
    if returncode != 0:
        if engine == 'native' and native_refusal(stderr):
            return 'skipped-unsupported'
        return 'execution-failed'
    selected = {'interpreter': 'Interpreter', 'tier3': 'Tier-3', 'tier4': 'Tier-4', 'native': 'Native'}[engine]
    # only the native engine reports no instruction count; for the others `n/a` is not a confirmation
    count = 'n/a' if engine == 'native' else r'\d+'
    summaries = re.findall(rf'^\[run-elf\] engine=(\S+) instructions={count} syscalls=\d+$', stderr, re.M)
    if summaries != [selected]:
        return 'engine-not-confirmed'
    return 'identical' if expected == actual else 'different'


def _normalize_diverge_engine(name):
    if not isinstance(name, str):
        return None
    low = name.strip().lower().replace('-', '')
    if low in ('interpreter', 'interp', 'tier1'):
        return 'interpreter'
    if low in ('tier3', '3'):
        return 'tier3'
    if low in ('tier4', '4'):
        return 'tier4'
    return low


def diverge_verdict(returncode, diverge_report, expected_engines=('interpreter', 'tier3', 'tier4')):
    """Evaluate `ounce-core diverge <elf> --json ...` into a verification verdict."""
    if isinstance(diverge_report, (str, bytes)):
        try:
            diverge_report = json.loads(diverge_report)
        except (ValueError, TypeError):
            diverge_report = None
    if isinstance(diverge_report, dict):
        mismatched = diverge_report.get('mismatched') or 0
        mismatches = diverge_report.get('mismatches') or []
        if returncode == 1 or mismatched > 0 or len(mismatches) > 0:
            return 'different'
        if returncode != 0:
            return 'execution-failed'
        if diverge_report.get('mode') != 'elf':
            return 'execution-failed'
        engines = {}
        for entry in diverge_report.get('engines') or []:
            key = _normalize_diverge_engine(entry.get('engine'))
            if key:
                engines[key] = entry
        for exp in expected_engines:
            if exp not in engines:
                return 'engine-not-confirmed'
        for exp in expected_engines:
            entry = engines[exp]
            if entry.get('exit_code') != 0 or entry.get('stop') != 'exited':
                return 'execution-failed'
        if (diverge_report.get('checked') or 0) < max(1, len(expected_engines) - 1):
            return 'engine-not-confirmed'
        return 'identical'
    return 'execution-failed' if returncode != 0 else 'engine-not-confirmed'


def uses_qemu_reference(harness, machine):
    policy = harness.get('elf_reference')
    return policy == 'qemu' or (policy == 'aarch64' and machine.lower() not in ('arm64', 'aarch64'))


def runs_elf_directly(harness, system=None, machine=None):
    """An `aarch64` harness on an AArch64 Linux host takes its expected output from the exact ELF the engines
    run, executed by the hardware. A second host build can differ in its last float bits."""
    return harness.get('elf_reference') == 'aarch64' and native_host_supported(system, machine)


def qemu_command(qemu, harness, elf):
    """The qemu-user command line for a harness: --qemu, then the harness's own `qemu_args` (for example
    `-cpu max,sve128=on`, because qemu's default SVE vector length is 512 bits), then the ELF."""
    return shlex.split(qemu) + shlex.split(harness.get('qemu_args', '')) + [str(elf)]


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def resolve_upstream(h, work, upstream_dir):
    up = h.get('upstream')
    if not up:
        return None
    if upstream_dir:
        root = upstream_dir.resolve()
        if not upstream_complete(up, root):
            raise RuntimeError('upstream checkout is missing files or is not at the manifest commit')
        dirty = subprocess.check_output(['git', '-C', str(root), 'status', '--porcelain', '--untracked-files=no'])
        if dirty:
            raise RuntimeError('upstream checkout has tracked modifications; use the clean pinned source')
        return root
    cache = work / 'upstream'
    cache.mkdir(parents=True, exist_ok=True)
    return fetch_upstream(up, cache)


def make_root(spec, work):
    """Builds a --root sandbox for a harness with "root": <work>/outside/marker sits outside <work>/outside/root.
    Symlink targets may name the marker's host path as {marker}. Returns the root directory."""
    outside = work / 'outside'
    root = outside / 'root'
    root.mkdir(parents=True)
    marker = outside / 'marker'
    marker.write_text(spec['marker'])
    for d in spec.get('dirs', []):
        (root / d).mkdir(parents=True)
    for name, text in spec.get('files', {}).items():
        (root / name).write_text(text)
    for name, target in spec.get('symlinks', {}).items():
        (root / name).symlink_to(target.replace('{marker}', str(marker.resolve())))
    return root


def run_single_opt(a, h, compilers, ounce, work, opt, upstream_root=None):
    host_opt, elf_opt = opt_flags(opt)
    report = {
        'schema': 'ounce-core/linux-library-v1',
        'harness': a.harness,
        'opt': opt,
        'failed': True,
        'steps': [],
        'checks': {},
    }

    def step(name, argv):
        entry = {'name': name, 'argv': [str(x) for x in argv], 'timeout_seconds': a.seconds}
        report['steps'].append(entry)
        try:
            r = subprocess.run(entry['argv'], cwd=work, capture_output=True, timeout=a.seconds)
            entry['returncode'] = r.returncode
            out, err = r.stdout, r.stderr
        except subprocess.TimeoutExpired as e:
            out, err = e.stdout or b'', e.stderr or b''
            entry['timeout'] = True
            r = None
        for kind, data in [('stdout', out), ('stderr', err)]:
            path = work / f'{name}.{kind}'
            path.write_bytes(data)
            entry[kind] = {'path': path.name, 'sha256': digest(path)}
        if r is None:
            raise RuntimeError(f'{name} timed out; inspect {name}.stderr')
        return r

    try:
        up = h.get('upstream')
        report['upstream'] = up
        root = upstream_root if upstream_root is not None else resolve_upstream(h, work, a.upstream_dir)
        sources = work / 'sources'
        sources.mkdir()
        pairs = [(VERIFY / h['dir'] / f, Path(f).name) for f in h['files'] + [h['host_main']]]
        if up and root is not None:
            pairs += [(root / src, dest) for src, dest in up['copy'].items()]
        for src, name in pairs:
            dest = sources / name
            dest.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(src, dest)
        report['sources_sha256'] = {
            str(p.relative_to(sources)): digest(p)
            for p in sorted(sources.rglob('*'))
            if p.is_file()
        }
        report['runtime_sha256'] = digest(ounce)
        report['revision'] = subprocess.check_output(['git', '-C', str(REPO), 'rev-parse', 'HEAD'], text=True).strip()
        report['working_tree_dirty'] = bool(subprocess.check_output(['git', '-C', str(REPO), 'status', '--porcelain']))
        for label, compiler in zip(('host-compiler', 'elf-compiler'), compilers):
            r = step(label, compiler + ['--version'])
            if r.returncode:
                raise RuntimeError(f'{label} --version failed')
        elf = f'{a.harness}.elf'
        libs = shlex.split(h.get('libs', ''))
        build_flags = [f'-D{d}' for d in h.get('defines', [])] + shlex.split(h.get('cflags', ''))
        host_build_flags = normalize_host_build_flags(build_flags, host_opt, compilers[0], platform.machine())
        elf_build_flags = normalize_elf_build_flags(build_flags, elf_opt)
        cfiles = sorted(str(p.relative_to(work)) for p in sources.glob('*.c') if p.name != 'main_nx.c')
        for name, compiler, opt_fl, flags, extra in [
            ('host', compilers[0], host_opt, host_build_flags, []),
            ('elf', compilers[1], elf_opt, elf_build_flags, ['-static', '-no-pie']),
        ]:
            output = 'host-ref.exe' if name == 'host' else elf
            r = step(name + '-build', compiler + [*opt_fl, '-Isources', *flags, *extra, *cfiles, '-o', output, *libs])
            if r.returncode:
                raise RuntimeError(f'{name} build failed; inspect {name}-build.stderr')
            report[name + '_sha256'] = digest(work / output)
        run_args = []
        if h.get('root'):
            # Sandbox harness: a native run has no --root, so the expected output is the committed file.
            run_args = [f'--root={make_root(h["root"], work)}']
            expected = (VERIFY / h['dir'] / 'expected-host.txt').read_bytes()
            report['reference'] = 'expected-host.txt'
            qemu_reference = False
        else:
            direct = runs_elf_directly(h)
            ref_step, program = ('elf-direct-run', elf) if direct else ('host-run', 'host-ref.exe')
            reference = step(ref_step, [str(work / program)])
            if reference.returncode:
                raise RuntimeError(f'reference returned {reference.returncode}; inspect {ref_step}.stderr')
            expected = reference.stdout
            if direct:
                report['reference'] = 'elf-direct'
            qemu_reference = uses_qemu_reference(h, platform.machine())
        if a.qemu and not h.get('root'):
            q = step('qemu', qemu_command(a.qemu, h, work / elf))
            qemu_check = 'qemu-vs-elf-direct' if report.get('reference') == 'elf-direct' else 'qemu-vs-host'
            report['checks'][qemu_check] = 'identical' if q.returncode == 0 and q.stdout == reference.stdout else 'different'
            if qemu_reference:
                if q.returncode:
                    raise RuntimeError('qemu reference returned failure; inspect qemu.stderr')
                expected = q.stdout
                report['reference'] = 'qemu'
                report['checks'].pop(qemu_check)
                report['host_vs_qemu_note'] = 'host and qemu outputs ' + ('match' if q.stdout == reference.stdout else 'differ (architecture-dependent results; engines compared with qemu)')
        elif qemu_reference:
            raise RuntimeError('this harness is compared with qemu-user output; pass --qemu')
        skipped = {}
        for engine in a.engines:
            if engine == 'native':
                report.setdefault('notes', {})['native'] = NATIVE_NOTE
                why = None
                if not native_host_supported():
                    report['checks'][engine] = 'skipped-host'
                    why = f'--cpu=native needs an AArch64 Linux host (this host: {platform.system()} {platform.machine()})'
                elif h.get('root'):
                    report['checks'][engine] = 'skipped-unsupported'
                    why = 'this harness needs --root, which --cpu=native refuses'
                if why:
                    skipped[engine] = why
                    continue
                # native refuses --max-insns and --trace-syscalls
                r = step(engine, [str(ounce), 'run-elf', str(work / elf), '--cpu=native'])
            else:
                r = step(engine, [str(ounce), 'run-elf', str(work / elf), f'--cpu={engine}', f'--max-insns={a.budget}', '--trace-syscalls', *run_args])
            err = r.stderr.decode('utf-8', 'replace')
            report['checks'][engine] = execution_verdict(expected, r.stdout, r.returncode, err, engine)
            if report['checks'][engine].startswith('skipped'):
                skipped[engine] = native_refusal(err)
        if skipped:
            report['skipped'] = skipped
        if a.diverge:
            div_json_path = work / 'diverge.json'
            r = step('diverge', [str(ounce), 'diverge', str(work / elf), '--budget', str(a.budget), '--json', str(div_json_path)])
            div_data = div_json_path.read_text() if div_json_path.is_file() else None
            report['checks']['diverge'] = diverge_verdict(r.returncode, div_data)
        report['failed'] = checks_failed(report['checks'])
    except (OSError, RuntimeError, subprocess.SubprocessError, SystemExit) as e:
        report['error'] = str(e)
    finally:
        (work / 'report.json').write_text(json.dumps(report, indent=2) + '\n')
    return report


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument('--work', required=True, type=Path, help='new evidence directory; never overwrites a run')
    ap.add_argument('--elf-cc', required=True, help='compiler command, split as arguments; never run through a shell')
    ap.add_argument('--host-cc', default='cc')
    ap.add_argument('--ounce', type=Path, default=REPO / 'target/release' / ('ounce-core.exe' if sys.platform == 'win32' else 'ounce-core'))
    ap.add_argument('--harness', default='lz4', help='harness name in docs/verify/differential.json')
    ap.add_argument('--upstream-dir', type=Path, help='optional clean checkout at the manifest commit')
    ap.add_argument('--engines', nargs='+', choices=['interpreter', 'tier3', 'tier4', 'native'], default=['tier3', 'tier4'],
                    help='native = run-elf --cpu=native: AArch64 Linux host and a --features nce build only; compared on exit code and stdout')
    ap.add_argument('--opt', choices=OPT_CHOICES, default='O1', help='optimization level for host and ELF builds (default: O1)')
    ap.add_argument('--opt-matrix', help='comma-separated optimization levels (e.g. O1,O2,O3_M1); runs each in <work>/<opt>/ and aggregates <work>/report.json')
    ap.add_argument('--diverge', action='store_true', help='also run ounce-core diverge on the built ELF across interpreter, tier3, and tier4')
    ap.add_argument('--seconds', type=int, default=300, help='deadline per build/execution step')
    ap.add_argument('--budget', type=int, default=100_000_000)
    ap.add_argument('--qemu', help='optional qemu-user command (for example qemu-aarch64): run the same ELF as an independent AArch64 reference. '
                    'A harness with "elf_reference": "qemu" (or "aarch64" on a non-ARM64 host) is compared against qemu output instead of the host build '
                    '(for results that legitimately differ between x86-64 and AArch64, such as the sign of a default NaN). '
                    'An "aarch64" harness on an AArch64 Linux host is compared with its own ELF run directly instead of the host build')
    a = ap.parse_args()
    if a.seconds <= 0 or a.budget <= 0:
        ap.error('--seconds and --budget must be positive')
    try:
        levels = parse_opt_matrix(a.opt, a.opt_matrix)
    except ValueError as e:
        ap.error(str(e))
    compilers = [shlex.split(a.host_cc), shlex.split(a.elf_cc)]
    if not all(compilers):
        ap.error('compiler commands must not be empty')
    work = a.work.resolve()
    try:
        work.mkdir(parents=True, exist_ok=False)
    except FileExistsError:
        ap.error('--work already exists; choose a new directory to preserve prior evidence')

    h = next((h for h in json.loads((VERIFY / 'differential.json').read_text())['harnesses']
              if h['name'] == a.harness), None)
    if h is None:
        report = {'schema': 'ounce-core/linux-library-v1', 'harness': a.harness, 'failed': True, 'steps': [], 'checks': {},
                  'error': f'unknown harness {a.harness!r} in differential.json'}
        (work / 'report.json').write_text(json.dumps(report, indent=2) + '\n')
        print(json.dumps({'failed': True, 'checks': {}, 'error': report['error'], 'report': str(work / 'report.json')}))
        return 1

    ounce = a.ounce.resolve()
    if a.opt_matrix is None:
        report = run_single_opt(a, h, compilers, ounce, work, levels[0])
        print(json.dumps({'failed': report['failed'], 'checks': report['checks'], 'skipped': report.get('skipped', {}),
                          'error': report.get('error'), 'report': str(work / 'report.json')}))
        return 1 if report['failed'] else 0

    report = {
        'schema': 'ounce-core/linux-library-matrix-v1',
        'harness': a.harness,
        'opt_matrix': levels,
        'failed': True,
        'runs': {},
        'checks': {},
    }
    try:
        upstream_root = resolve_upstream(h, work, a.upstream_dir)
        for opt in levels:
            sub_work = work / opt
            sub_work.mkdir()
            sub = run_single_opt(a, h, compilers, ounce, sub_work, opt, upstream_root=upstream_root)
            report['runs'][opt] = {
                'failed': sub['failed'],
                'checks': sub['checks'],
                'host_sha256': sub.get('host_sha256'),
                'elf_sha256': sub.get('elf_sha256'),
                'skipped': sub.get('skipped', {}),
                'error': sub.get('error'),
                'report': str(sub_work / 'report.json'),
            }
            for k, v in sub['checks'].items():
                report['checks'][f'{opt}:{k}'] = v
            for k, v in sub.get('skipped', {}).items():
                report.setdefault('skipped', {})[f'{opt}:{k}'] = v
        report['failed'] = any(sub['failed'] for sub in report['runs'].values())
    except (OSError, RuntimeError, subprocess.SubprocessError, SystemExit) as e:
        report['error'] = str(e)
    finally:
        (work / 'report.json').write_text(json.dumps(report, indent=2) + '\n')
    print(json.dumps({'failed': report['failed'], 'checks': report['checks'], 'skipped': report.get('skipped', {}),
                      'error': report.get('error'), 'report': str(work / 'report.json')}))
    return 1 if report['failed'] else 0


if __name__ == '__main__':
    sys.exit(main())
