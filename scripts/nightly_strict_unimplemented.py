#!/usr/bin/env python3
"""Decide whether nightly-fuzz passes fuzz-replay --strict-unimplemented for one run.

Prints exactly "true" or "false" (the reason goes to stderr, for the run log).
True when the run was manually opted in (--requested-strict), or when the
per-family baseline expects zero emulator-unimplemented words
(docs/verify/insn-fuzzer/nightly-unimplemented-baseline.json). Unknown families
are an error (exit 2) so a new workflow family cannot silently skip the check.

Usage: nightly_strict_unimplemented.py --family KEY [--requested-strict true|false] [--baseline PATH]
Family keys are the nightly-fuzz ones: default, mem, int, atomic, excl, branch,
sve, plus edge (corpus) and mask (word_mask), resolved by the workflow.
"""

import argparse
import json
import sys
from pathlib import Path

DEFAULT_BASELINE = (
    Path(__file__).resolve().parent.parent
    / 'docs' / 'verify' / 'insn-fuzzer' / 'nightly-unimplemented-baseline.json'
)


def load_baseline(path):
    return json.loads(Path(path).read_text())


def decide(baseline, family, requested):
    """Return (strict, reason); raise ValueError for a family the baseline does not name."""
    families = baseline.get('families') or {}
    if family not in families:
        raise ValueError(f'no baseline entry for family {family!r} (known: {", ".join(sorted(families))})')
    if requested:
        return True, f'{family}: requested by the run input, baseline expect_zero={families[family].get("expect_zero_unimplemented")}'
    if families[family].get('expect_zero_unimplemented') is True:
        return True, f'{family}: baseline expects zero emulator-unimplemented words'
    return False, f'{family}: baseline does not expect zero ({families[family].get("note", "no note")})'


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--family', required=True)
    parser.add_argument('--requested-strict', default='false', choices=('true', 'false'))
    parser.add_argument('--baseline', default=str(DEFAULT_BASELINE))
    args = parser.parse_args(argv)
    try:
        strict, reason = decide(load_baseline(args.baseline), args.family, args.requested_strict == 'true')
    except (OSError, ValueError, json.JSONDecodeError) as e:
        print(f'nightly_strict_unimplemented: {e}', file=sys.stderr)
        return 2
    print(reason, file=sys.stderr)
    print('true' if strict else 'false')
    return 0


if __name__ == '__main__':
    sys.exit(main())
