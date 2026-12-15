#!/usr/bin/env python3
"""Fail CI when the decode oracle finds a decoder gap that was not there before.

Takes two decode-oracle reports: the sweep with the baseline's fixed seed, and a sweep with another
seed. In both, ounce-core accepting a word the oracle rejects, a panic or an operand mismatch fails.
In the baseline sweep, so does a mnemonic whose count of valid-but-unimplemented words is above
tools/decode-oracle/known_gaps.json, or that is not listed there. Counts are per mnemonic, so a new
rejection that lands together with a fix for the same mnemonic still goes unseen.

Random words almost never hit any one encoding, so a decoder that rejects a whole instruction (every
64-bit `CLS`, say) survives the random sweep. With `--encodings REPORT` it also checks the
encoding-directed sweep (`decode-oracle --encodings`), which walks every word whose opcode sits in
bits 31..10 against tools/decode-oracle/known_encoding_gaps.json.

Usage: check_decode_gaps.py BASELINE_REPORT ROLLING_REPORT [--encodings REPORT]
       check_decode_gaps.py --write-baseline BASELINE_REPORT
       check_decode_gaps.py --write-encodings-baseline REPORT
"""

import json
import sys
from pathlib import Path

BASELINE = Path(__file__).resolve().parent.parent / 'tools' / 'decode-oracle' / 'known_gaps.json'
ENCODING_BASELINE = Path(__file__).resolve().parent.parent / 'tools' / 'decode-oracle' / 'known_encoding_gaps.json'


def load_baseline(path):
    return json.loads(Path(path).read_text())


def gap_counts(report):
    return {m['mnemonic']: m['count'] for m in report['random']['oracle_ok_ounce_undef_mnemonics']}


def check(baseline, rolling, known):
    """Return (errors, notes) for the two parsed reports against the parsed baseline."""
    errors, notes = [], []
    for name, report in (('baseline', baseline), ('rolling', rolling)):
        a, b = report['random']['tier_a'], report['random']['tier_b']
        bad = a.get('OUNCE_OK_ORACLE_UNDEF', 0) + a.get('OUNCE_PANIC', 0) + b.get('MISMATCH', 0)
        if bad:
            errors.append(f'{name}: {bad} words accepted by ounce-core but rejected by the oracle, '
                          'or panicking, or with mismatched operands')
    for key in ('seed', 'count'):
        if baseline[key] != known[key]:
            errors.append(f'baseline: sweep {key} is {baseline[key]}, the known gaps were recorded with {known[key]}')
            return errors, notes
    counts, recorded = gap_counts(baseline), known['mnemonics']
    total = baseline['random']['tier_a'].get('ORACLE_OK_OUNCE_UNDEF', 0)
    if sum(counts.values()) != total:
        errors.append(f'baseline: the mnemonic counts add up to {sum(counts.values())}, not {total}')
    for m, n in sorted(counts.items()):
        was = recorded.get(m, 0)
        if n > was:
            errors.append(f'baseline: valid instructions ounce-core rejects grew for {m}: {n} > {was} '
                          '(decode one with `decode-oracle --word <hex>`)')
    for m, was in sorted(recorded.items()):
        if counts.get(m, 0) < was:
            notes.append(f'{m}: {counts.get(m, 0)} < {was}, lower it in {BASELINE.name}')
    return errors, notes


def encoding_snapshot(report):
    """The encoding sweep's findings, in the shape stored in known_encoding_gaps.json."""
    enc = report['encodings']
    counts = {m['mnemonic']: m['count'] for m in enc['oracle_ok_ounce_undef_mnemonics']}
    return {
        'words': enc['total'],
        'mnemonics': dict(sorted(counts.items())),
        'mismatch_groups': dict(sorted(enc['mismatch_groups'].items())),
    }


def check_encodings(report, known):
    """Return (errors, notes) for an encoding-sweep report against the recorded baseline."""
    errors, notes = [], []
    enc = report['encodings']
    a = enc['tier_a']
    bad = a.get('OUNCE_OK_ORACLE_UNDEF', 0) + a.get('OUNCE_PANIC', 0)
    if bad:
        errors.append(f'encodings: {bad} words accepted by ounce-core but rejected by the oracle, or panicking')
    if enc['total'] != known['words']:
        errors.append(f'encodings: swept {enc["total"]} words, the baseline was recorded with {known["words"]}')
        return errors, notes
    counts = {m['mnemonic']: m['count'] for m in enc['oracle_ok_ounce_undef_mnemonics']}
    total = a.get('ORACLE_OK_OUNCE_UNDEF', 0)
    if sum(counts.values()) != total:
        errors.append(f'encodings: the mnemonic counts add up to {sum(counts.values())}, not {total}')
    for m, n in sorted(counts.items()):
        was = known['mnemonics'].get(m, 0)
        if n > was:
            errors.append(f'encodings: valid instructions ounce-core rejects grew for {m}: {n} > {was} '
                          '(decode one with `decode-oracle --word <hex>`)')
    for m, was in sorted(known['mnemonics'].items()):
        if counts.get(m, 0) < was:
            notes.append(f'{m}: {counts.get(m, 0)} < {was} in the encoding sweep, lower it in {ENCODING_BASELINE.name}')
    for group, n in sorted(enc['mismatch_groups'].items()):
        was = known['mismatch_groups'].get(group, 0)
        if n > was:
            errors.append(f'encodings: operand mismatches grew for {group}: {n} > {was}')
    for group, was in sorted(known['mismatch_groups'].items()):
        if enc['mismatch_groups'].get(group, 0) < was:
            notes.append(f'{group}: {enc["mismatch_groups"].get(group, 0)} < {was} in the encoding sweep, '
                         f'lower it in {ENCODING_BASELINE.name}')
    return errors, notes


def main(argv):
    if len(argv) == 2 and argv[0] == '--write-baseline':
        report = load_baseline(argv[1])
        known = {'seed': report['seed'], 'count': report['count'], 'mnemonics': dict(sorted(gap_counts(report).items()))}
        BASELINE.write_text(json.dumps(known, indent=1) + '\n')
        return 0
    if len(argv) == 2 and argv[0] == '--write-encodings-baseline':
        report = load_baseline(argv[1])
        ENCODING_BASELINE.write_text(json.dumps(encoding_snapshot(report), indent=1) + '\n')
        return 0
    encoding_report = None
    if '--encodings' in argv:
        at = argv.index('--encodings')
        if at + 1 >= len(argv):
            print(__doc__, file=sys.stderr)
            return 2
        encoding_report = argv[at + 1]
        argv = argv[:at] + argv[at + 2:]
    if len(argv) != 2:
        print(__doc__, file=sys.stderr)
        return 2
    baseline, rolling = (load_baseline(p) for p in argv)
    known = load_baseline(BASELINE)
    errors, notes = check(baseline, rolling, known)
    encoding_counts = 0
    if encoding_report is not None:
        enc_errors, enc_notes = check_encodings(load_baseline(encoding_report), load_baseline(ENCODING_BASELINE))
        errors += enc_errors
        notes += enc_notes
        encoding_counts = sum(load_baseline(ENCODING_BASELINE)['mnemonics'].values())
    for name, report in (('baseline', baseline), ('rolling', rolling)):
        print(f'{name}: ' + ', '.join(f'{k}={v}' for k, v in sorted(report['random']['tier_a'].items())))
    for note in notes:
        print(f'::notice::{note}')
    for error in errors:
        print(f'::error::{error}')
    if errors:
        return 1
    tail = f', and {encoding_counts} in the encoding sweep' if encoding_report is not None else ''
    print(f"Decode oracle check passed: {sum(gap_counts(baseline).values())} valid words still unimplemented{tail}, "
          f"no mnemonic above the recorded {sum(known['mnemonics'].values())}")
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
