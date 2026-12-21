#!/usr/bin/env python3
"""One-command rerun of the s42496 receipt: run the check, compare the output hash.

  python3 docs/science/paper-receipts/s42496/rerun.py             # run (about 13 min on 8 cores), then compare
  python3 docs/science/paper-receipts/s42496/rerun.py --compare FILE   # compare a saved output only
  python3 docs/science/paper-receipts/s42496/rerun.py --control   # prove the comparison detects a changed output

Pins (RECEIPT.md; check.py re-pinned 2026-12-13 after the folder rename changed only its docstring):
- check.py      92b2cf8d1943584c110d63b173d64f9cfa565b2f2dccf847ff7bee7fe2d9d459
- output        8ee5f2322f82e85fecfafdfc4573ff79180a28e18341bda3be5b5fd8bca7c22e
  (recorded with Python 3.9.6 on macOS arm64; another platform's maths library may change last digits)

Exit status: 0 MATCH, 1 MISMATCH, 2 the pin is wrong (check.py changed since the receipt).
"""
import hashlib
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
CHECK = HERE / 'check.py'
EXPECTED_OUT = HERE / 'expected-out.txt'
CHECK_SHA = '92b2cf8d1943584c110d63b173d64f9cfa565b2f2dccf847ff7bee7fe2d9d459'
OUT_SHA = '8ee5f2322f82e85fecfafdfc4573ff79180a28e18341bda3be5b5fd8bca7c22e'


def sha(data):
    return hashlib.sha256(data).hexdigest()


def first_diff(expected, got):
    e, g = expected.splitlines(), got.splitlines()
    for i, (x, y) in enumerate(zip(e, g), 1):
        if x != y:
            return 'line %d:\n  expected: %s\n  got:      %s' % (i, x[:120], y[:120])
    if len(e) != len(g):
        return 'line count differs: expected %d, got %d' % (len(e), len(g))
    return 'text identical but bytes differ (line endings or encoding)'


def compare(out_path):
    data = Path(out_path).read_bytes()
    got_sha = sha(data)
    if got_sha == OUT_SHA:
        print('MATCH: output sha256 %s equals the recorded one' % OUT_SHA)
        return 0
    print('MISMATCH: expected %s, got %s' % (OUT_SHA, got_sha))
    if EXPECTED_OUT.is_file():
        print(first_diff(EXPECTED_OUT.read_text(errors='replace'), data.decode(errors='replace')))
    else:
        print('(no expected-out.txt saved here, so no line-level diff is shown)')
    return 1


def control():
    if not EXPECTED_OUT.is_file():
        print('control needs expected-out.txt, which is not saved here yet')
        return 1
    text = EXPECTED_OUT.read_text()
    lines = text.splitlines(keepends=True)
    lines[len(lines) // 2] = lines[len(lines) // 2].replace('PASS', 'FAIL', 1) if 'PASS' in lines[len(lines) // 2] else 'control ' + lines[len(lines) // 2]
    bad = ''.join(lines)
    assert sha(bad.encode()) != OUT_SHA, 'control did not change the hash'
    print('control: one line of the recorded output was altered')
    return compare_text(bad)


def compare_text(text, out_path=None):
    if sha(text.encode()) == OUT_SHA:
        print('MATCH (unexpected for the control)')
        return 0
    print('MISMATCH detected (this is what the control must show)')
    if EXPECTED_OUT.is_file():
        print(first_diff(EXPECTED_OUT.read_text(errors='replace'), text))
    return 1


def run():
    check_bytes = CHECK.read_bytes()
    if sha(check_bytes) != CHECK_SHA:
        print('NOT RUN: check.py sha256 is %s, the receipt pins %s - the receipt is stale'
              % (sha(check_bytes), CHECK_SHA))
        return 2
    import subprocess
    out = HERE / 'out.txt'
    print('running check.py (about 13 minutes on 8 cores) ...')
    with out.open('w') as fh:
        rc = subprocess.call([sys.executable, '-I', str(CHECK)], stdout=fh, stderr=subprocess.STDOUT)
    print('check.py exit %d, output saved to %s' % (rc, out))
    return compare(out)


if __name__ == '__main__':
    if '--control' in sys.argv:
        sys.exit(control())
    if '--compare' in sys.argv:
        sys.exit(compare(sys.argv[sys.argv.index('--compare') + 1]))
    sys.exit(run())
