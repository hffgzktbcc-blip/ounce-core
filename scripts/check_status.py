#!/usr/bin/env python3
"""Fail when docs/internal/STATUS.md lists as waiting something the repository already has.

Every item under "Next up", "In flight" and "Decisions waiting on the owner" carries one or more
HTML comments saying what would be true once it is built:

    <!-- done-if: has FILES REGEX -->     a file matching FILES matches REGEX
    <!-- done-if: lacks FILES REGEX -->   no file matching FILES matches REGEX any more
    <!-- done-if: exists FILES -->        FILES matches something
    <!-- done-if: none REASON -->         nothing in the repository can show it

An "In flight" row that names a pull request needs no comment: it fails once the history of HEAD
has that pull request. Probes read text, so they are only as good as the marker they name.
"""
import pathlib
import re
import subprocess
import sys

SECTIONS = ('Next up', 'In flight', 'Decisions waiting on the owner')
PROBE = re.compile(r'<!--\s*done-if:\s*(.*?)\s*-->')


def items(text):
    """Yield (section, line) for every list item and table row in the checked sections."""
    section, table_rows = None, 0
    for line in text.splitlines():
        if line.startswith('## '):
            section, table_rows = line[3:].strip(), 0
        elif section in SECTIONS:
            if line.startswith('|'):
                table_rows += 1
                if table_rows > 2:  # after the header and the separator
                    yield section, line
            elif re.match(r'\s*(\d+\.|[-*])\s', line):
                yield section, line


def is_built(probe, root):
    """True when the probe says the work exists; ValueError when the probe cannot tell."""
    kind, _, rest = probe.partition(' ')
    if kind == 'none' and rest:
        return False
    pattern, _, regex = rest.partition(' ')
    if kind == 'exists' and pattern and not regex:
        if not (root / pattern).parent.is_dir():
            raise ValueError('no such directory')
        return any(root.glob(pattern))
    if kind in ('has', 'lacks') and regex:
        files = [path for path in root.glob(pattern) if path.is_file()]
        if not files:
            raise ValueError('no such file')
        found = any(re.search(regex, path.read_text(errors='replace')) for path in files)
        return found == (kind == 'has')
    raise ValueError('unknown form')


def problems(text, root, subjects):
    out = [f'missing section "## {name}"' for name in SECTIONS if f'\n## {name}\n' not in text]
    for section, line in items(text):
        label = PROBE.sub('', line).strip()[:80]
        probes = PROBE.findall(line)
        pulls = re.findall(r'#(\d+)', line.split('|')[1]) if section == 'In flight' else []
        for number in pulls:
            merged = re.compile(rf'\(#{number}\)$|^Merge pull request #{number} ')
            if any(merged.search(subject) for subject in subjects):
                out.append(f'#{number} is merged but still listed in flight: {label}')
        if not probes and not pulls:
            out.append(f'no done-if comment: {label}')
        for probe in probes:
            try:
                if is_built(probe, root):
                    out.append(f'already built (done-if: {probe}): {label}')
            except (ValueError, re.error) as error:
                out.append(f'bad probe (done-if: {probe}): {error}: {label}')
    return out


def main():
    root = pathlib.Path(__file__).resolve().parent.parent

    def git(*args):
        return subprocess.check_output(['git', '-C', str(root), *args], text=True)

    # A shallow clone would hide merged pull requests and pass without checking.
    if git('rev-parse', '--is-shallow-repository').strip() == 'true':
        sys.exit('check_status: needs full history (actions/checkout with fetch-depth: 0)')
    text = (root / 'docs/internal/STATUS.md').read_text(encoding='utf-8')
    found = problems(text, root, git('log', '--format=%s', 'HEAD').splitlines())
    for problem in found:
        print(f'docs/internal/STATUS.md: {problem}')
    if found:
        sys.exit('docs/internal/STATUS.md is out of date: remove or rewrite the lines above.')
    print(f'docs/internal/STATUS.md: {sum(1 for _ in items(text))} items checked, none already built')


if __name__ == '__main__':
    main()
