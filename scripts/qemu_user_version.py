#!/usr/bin/env python3
"""Record and check the qemu-user version the AArch64 reference runs use.

Every CI job that installs qemu-user runs `check` right after `apt-get install`: it reads
`qemu-aarch64 --version`, compares the upstream version with the line recorded for this host in
docs/verify/qemu-user-versions.txt, writes the full version line to $GITHUB_STEP_SUMMARY (and to
stdout), and fails when the running version differs or this host has no recorded line. That keeps
the reference version named in every log and in the evidence page instead of in a prose note.

The record is keyed by `<ID>-<VERSION_ID>` from /etc/os-release (for example `ubuntu-24.04`), because
ubuntu-latest, ubuntu-24.04 and ubuntu-24.04-arm are different Ubuntu releases with different qemu
packages. `--record` updates this host's line on purpose (a reviewed change), never silently in CI.

An exact apt pin (`qemu-user=1:8.2.2+ds-0ubuntu1.18`) is not used: the archive index only carries the
newest package revision, so the pin breaks on every Ubuntu update. The enforced upstream-version
record is the durable pin.

Usage: python3 scripts/qemu_user_version.py check [--command 'qemu-aarch64 --version']
       python3 scripts/qemu_user_version.py --record
"""
import argparse
import os
import re
import shlex
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
RECORD = ROOT / 'docs' / 'verify' / 'qemu-user-versions.txt'
VERSION = re.compile(r'\bversion\s+(\d+\.\d+\.\d+)\b')


def parse_version(text):
    """The upstream qemu version from `qemu-aarch64 --version` output (first line), or None."""
    first = text.strip().splitlines()[0] if text.strip() else ''
    match = VERSION.search(first)
    return (match.group(1), first) if match else (None, first)


def host_key(os_release):
    """`<ID>-<VERSION_ID>` for this host, or None when /etc/os-release does not name both."""
    fields = {}
    for line in os_release.splitlines():
        if '=' in line and not line.lstrip().startswith('#'):
            key, value = line.split('=', 1)
            fields[key.strip()] = value.strip().strip('"\'')
    if fields.get('ID') and fields.get('VERSION_ID'):
        return f"{fields['ID']}-{fields['VERSION_ID']}"
    return None


def read_records(path=RECORD):
    """{host key: recorded upstream version} from the record file, ignoring comments and blanks."""
    records = {}
    if path.exists():
        for line in path.read_text(encoding='utf-8').splitlines():
            line = line.split('#', 1)[0].strip()
            if line:
                key, _, version = line.partition(' ')
                records[key] = version.strip()
    return records


def problems(records, key, running):
    """Why this run is not the recorded one: no host key, no entry, or a different version."""
    if key is None:
        return ['/etc/os-release does not name ID and VERSION_ID, so this host cannot be recorded']
    if running is None:
        return ['could not read a version from qemu-aarch64 --version; install qemu-user first']
    if key not in records:
        return [f'{key} is not recorded in docs/verify/qemu-user-versions.txt: '
                f'run `python3 scripts/qemu_user_version.py --record` on it and commit the line']
    if records[key] != running:
        return [f'{key}: recorded qemu {records[key]}, running {running} '
                f'(update docs/verify/qemu-user-versions.txt on purpose if the change is intended)']
    return []


def summary_line(key, running, full):
    return f'qemu-aarch64: {full} [host {key}; recorded {running}]'


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument('action', nargs='?', default='check', choices=('check', 'record'),
                        help='check (default) or record this host\'s version')
    parser.add_argument('--record', action='store_true', help="update this host's line in the record file")
    parser.add_argument('--command', default='qemu-aarch64 --version', help='how to run qemu (default: %(default)s)')
    parser.add_argument('--record-file', default=str(RECORD), help=argparse.SUPPRESS)
    parser.add_argument('--os-release', default='/etc/os-release', help=argparse.SUPPRESS)
    args = parser.parse_args(argv)
    record = args.record or args.action == 'record'

    try:
        text = subprocess.run(shlex.split(args.command), capture_output=True, text=True).stdout
    except FileNotFoundError:
        text = ''
    running, full = parse_version(text)
    os_release = Path(args.os_release).read_text(encoding='utf-8') if Path(args.os_release).exists() else ''
    key = host_key(os_release)
    record_path = Path(args.record_file)
    records = read_records(record_path)

    if record:
        if key is None or running is None:
            print('cannot record: no host key or no qemu version', file=sys.stderr)
            return 2
        lines = record_path.read_text(encoding='utf-8').splitlines() if record_path.exists() else []
        replaced = False
        for index, line in enumerate(lines):
            if line.split('#', 1)[0].strip().startswith(key + ' '):
                lines[index] = f'{key} {running}'
                replaced = True
        if not replaced:
            lines.append(f'{key} {running}')
        record_path.write_text('\n'.join(lines) + '\n', encoding='utf-8')
        print(f'recorded {key} {running}')
        return 0

    found = problems(records, key, running)
    for line in found:
        print(line, file=sys.stderr)
    if running is not None and key is not None:
        line = summary_line(key, records.get(key, 'unrecorded'), full)
        print(line)
        if os.environ.get('GITHUB_STEP_SUMMARY'):
            with open(os.environ['GITHUB_STEP_SUMMARY'], 'a', encoding='utf-8') as out:
                out.write(line + '\n')
    return 1 if found else 0


if __name__ == '__main__':
    sys.exit(main())
