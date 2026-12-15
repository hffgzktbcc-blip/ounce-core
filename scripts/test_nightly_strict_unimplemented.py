#!/usr/bin/env python3
"""Nightly --strict-unimplemented wiring: the baseline must match the recorded traces it cites.

Decision inputs are the baseline file and the real recorded logs in the repo
(docs/verify/insn-fuzzer/m3-20261211-int.*.log, tools/sail-oracle/run-20261213.txt);
no emulator run is claimed. Run from scripts/ (the existing unittest pattern).
"""

import json
import re
import unittest
from pathlib import Path

from nightly_strict_unimplemented import decide, load_baseline

ROOT = Path(__file__).resolve().parent.parent
BASELINE = ROOT / 'docs' / 'verify' / 'insn-fuzzer' / 'nightly-unimplemented-baseline.json'


def unimplemented_counts(path):
    text = Path(path).read_text()
    return [int(c) for c in re.findall(r'emulator unimplemented:\s+(\d+)', text)]


class BaselineMatchesRecordedTraces(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.baseline = load_baseline(BASELINE)

    def test_int_zero_matches_m3_logs(self):
        for tier in ('tier3', 'tier4'):
            path = ROOT / 'docs' / 'verify' / 'insn-fuzzer' / f'm3-20261211-int.{tier}.log'
            self.assertEqual(unimplemented_counts(path), [0], path)
        entry = self.baseline['families']['int']
        self.assertEqual(entry['recorded']['emulator_unimplemented'], {'tier3': 0, 'tier4': 0})
        self.assertEqual(entry['recorded']['host_executed'], 69535)
        self.assertEqual(entry['recorded']['seed'], 20261211)

    def test_sve_nonzero_matches_sail_run(self):
        path = ROOT / 'tools' / 'sail-oracle' / 'run-20261213.txt'
        counts = unimplemented_counts(path)
        self.assertEqual(counts[:2], [984, 984])  # seed 20261213, tier3 then interpreter
        recorded = self.baseline['families']['sve']['recorded']['emulator_unimplemented']
        self.assertEqual(sorted(recorded.values()), [984, 987])


class Decisions(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.baseline = load_baseline(BASELINE)

    def test_auto_strict_only_for_zero_baseline_families(self):
        self.assertTrue(decide(self.baseline, 'int', False)[0])
        for family in ('sve', 'default', 'mem', 'atomic', 'excl', 'branch', 'edge', 'mask'):
            strict, _ = decide(self.baseline, family, False)
            self.assertFalse(strict, family)

    def test_requested_strict_overrides(self):
        self.assertTrue(decide(self.baseline, 'sve', True)[0])
        self.assertTrue(decide(self.baseline, 'mask', True)[0])

    def test_every_workflow_family_key_is_baselined(self):
        for family in ('default', 'mem', 'int', 'atomic', 'excl', 'branch', 'sve', 'edge', 'mask'):
            self.assertIn(family, self.baseline['families'])

    def test_unknown_family_is_an_error(self):
        with self.assertRaises(ValueError):
            decide(self.baseline, 'bogus', False)


if __name__ == '__main__':
    unittest.main()
