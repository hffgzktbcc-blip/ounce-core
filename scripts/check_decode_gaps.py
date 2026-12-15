#!/usr/bin/env python3
"""Fail CI when the decode oracle finds a decoder gap that was not there before.

Takes two decode-oracle reports: the sweep with the baseline's fixed seed, and a sweep with another
seed. In both, ounce-core accepting a word the oracle rejects, a panic or an operand mismatch fails.
In the baseline sweep, so does a mnemonic whose count of valid-but-unimplemented words is above
tools/decode-oracle/known_gaps.json, or that is not listed there. The rolling sweep samples other
words, so its per-mnemonic counts are checked against the same recorded counts with a sampling
tolerance (see _rolling_limit) instead of exactly. When a report carries the gap words themselves
(`oracle_ok_ounce_undef_words`) and the baseline records them (`words` in known_gaps.json), any new
gap word in the baseline sweep fails even when the mnemonic's count does not grow.

Usage: check_decode_gaps.py BASELINE_REPORT ROLLING_REPORT
       check_decode_gaps.py --write-baseline BASELINE_REPORT
"""

import json
import sys
from pathlib import Path

BASELINE = Path(__file__).resolve().parent.parent / 'tools' / 'decode-oracle' / 'known_gaps.json'


def load_baseline(path):
    return json.loads(Path(path).read_text())


def gap_counts(report):
    return {m['mnemonic']: m['count'] for m in report['random']['oracle_ok_ounce_undef_mnemonics']}


def gap_words(report):
    """Per-mnemonic unimplemented word sets from the optional report field, or None when absent."""
    words = (report.get('random') or {}).get('oracle_ok_ounce_undef_words')
    if words is None:
        return None
    out = {}
    for w in words:
        out.setdefault(w['mnemonic'], set()).add(w['word'])
    return out


def _rolling_limit(was):
    # The rolling seed draws different words, so counts vary by sampling alone. Allow up to double
    # the recorded count, at least +10: a decoder that newly rejects a common instruction exceeds
    # that by far, while ordinary seed-to-seed noise does not.
    return was + max(10, was)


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
    # Rolling sweep: unimplemented words count here too, against the recorded counts with the
    # sampling tolerance above (its words differ from the baseline seed's, so an exact cap would
    # fail on noise alone).
    rolling_counts = gap_counts(rolling)
    rolling_total = rolling['random']['tier_a'].get('ORACLE_OK_OUNCE_UNDEF', 0)
    if sum(rolling_counts.values()) != rolling_total:
        errors.append(f'rolling: the mnemonic counts add up to {sum(rolling_counts.values())}, not {rolling_total}')
    for m, n in sorted(rolling_counts.items()):
        was = recorded.get(m, 0)
        if n > _rolling_limit(was):
            errors.append(f'rolling: valid instructions ounce-core rejects grew for {m}: {n} > {_rolling_limit(was)} '
                          f'(recorded {was}, sampling tolerance included; decode one with `decode-oracle --word <hex>`)')
    # Baseline gap words, when both sides carry them: a new word fails even if a fix for the same
    # mnemonic kept the count flat (counts alone cannot see that swap).
    words, known_words = gap_words(baseline), known.get('words')
    if words is not None and known_words is not None:
        for m, ws in sorted(words.items()):
            new = ws - set(known_words.get(m, []))
            if new:
                joined = ', '.join(sorted(new))
                errors.append(f'baseline: new unimplemented words for {m}: {joined} '
                              '(decode one with `decode-oracle --word <hex>`)')
    return errors, notes


def main(argv):
    if len(argv) == 2 and argv[0] == '--write-baseline':
        report = load_baseline(argv[1])
        known = {'seed': report['seed'], 'count': report['count'], 'mnemonics': dict(sorted(gap_counts(report).items()))}
        words = gap_words(report)
        if words is not None:
            known['words'] = {m: sorted(ws) for m, ws in sorted(words.items())}
        BASELINE.write_text(json.dumps(known, indent=1) + '\n')
        return 0
    if len(argv) != 2:
        print(__doc__, file=sys.stderr)
        return 2
    baseline, rolling = (load_baseline(p) for p in argv)
    known = load_baseline(BASELINE)
    errors, notes = check(baseline, rolling, known)
    for name, report in (('baseline', baseline), ('rolling', rolling)):
        print(f'{name}: ' + ', '.join(f'{k}={v}' for k, v in sorted(report['random']['tier_a'].items())))
    for note in notes:
        print(f'::notice::{note}')
    for error in errors:
        print(f'::error::{error}')
    if errors:
        return 1
    print(f"Decode oracle check passed: {sum(gap_counts(baseline).values())} valid words still unimplemented, "
          f"no mnemonic above the recorded {sum(known['mnemonics'].values())}")
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
