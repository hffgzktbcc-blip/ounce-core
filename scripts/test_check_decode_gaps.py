#!/usr/bin/env python3
"""Tests for scripts/check_decode_gaps.py."""

import unittest

from check_decode_gaps import BASELINE, check, load_baseline

KNOWN = {'seed': 1, 'count': 100, 'mnemonics': {'ldtp': 3, 'sttp': 2}}


def report(mnemonics, seed=1, count=100, tier_a=None, tier_b=None):
    """A decode-oracle report holding the given unimplemented mnemonic counts."""
    ranked = [{'mnemonic': m, 'count': c} for m, c in mnemonics.items()]
    a = {'ORACLE_OK_OUNCE_UNDEF': sum(mnemonics.values()), **(tier_a or {})}
    random = {'tier_a': a, 'tier_b': tier_b or {}, 'oracle_ok_ounce_undef_mnemonics': ranked}
    return {'seed': seed, 'count': count, 'random': random}


class CheckDecodeGaps(unittest.TestCase):
    def errors(self, baseline, rolling=None):
        return check(baseline, rolling or report({}, seed=2), KNOWN)[0]

    def test_the_known_gaps_pass(self):
        self.assertEqual(self.errors(report({'ldtp': 3, 'sttp': 2})), [])

    def test_a_mnemonic_that_increases_fails(self):
        errors = self.errors(report({'ldtp': 4, 'sttp': 2}))
        self.assertEqual(len(errors), 1)
        self.assertIn('ldtp: 4', errors[0])

    def test_rolling_noise_passes_where_a_fixed_doubling_would_have_failed(self):
        # ldtp: recorded 3, rolling 18. p = P(Binom(21, 1/2) <= 3) = 7.4e-4, above the family
        # alpha, so it is ordinary seed-to-seed noise, not evidence of a new gap.
        self.assertEqual(self.errors(report({'ldtp': 3, 'sttp': 2}), report({'ldtp': 18}, seed=2)), [])

    def test_a_rolling_count_far_outside_the_baseline_fails(self):
        errors = self.errors(report({'ldtp': 3, 'sttp': 2}), report({'ldtp': 40}, seed=2))
        self.assertEqual(len(errors), 1)
        self.assertIn('ldtp: 40', errors[0])

    def test_a_rolling_sweep_of_a_different_size_cannot_be_compared(self):
        self.assertIn('count', self.errors(report({'ldtp': 3}), report({}, seed=2, count=10))[0])

    def test_a_new_mnemonic_fails_even_when_the_total_does_not_grow(self):
        errors = self.errors(report({'ldtp': 3, 'add': 1}))
        self.assertEqual(len(errors), 1)
        self.assertIn('add: 1', errors[0])

    def test_closed_gaps_pass_and_ask_for_a_lower_baseline(self):
        errors, notes = check(report({'ldtp': 1}), report({}, seed=2), KNOWN)
        self.assertEqual(errors, [])
        self.assertEqual(len(notes), 2)

    def test_a_different_sweep_cannot_be_compared(self):
        self.assertIn('seed', self.errors(report({}, seed=9))[0])
        self.assertIn('count', self.errors(report({}, count=10))[0])

    def test_a_report_without_the_mnemonic_list_fails(self):
        broken = report({'ldtp': 3})
        broken['random']['oracle_ok_ounce_undef_mnemonics'] = []
        self.assertIn('add up', self.errors(broken)[0])

    def test_zero_tolerance_checks_cover_both_sweeps(self):
        for kwargs in ({'tier_a': {'OUNCE_OK_ORACLE_UNDEF': 1}}, {'tier_a': {'OUNCE_PANIC': 1}},
                       {'tier_b': {'MISMATCH': 1}}):
            self.assertEqual(len(self.errors(report({}, **kwargs))), 1, kwargs)
            self.assertEqual(len(self.errors(report({}), report({}, seed=2, **kwargs))), 1, kwargs)

    def test_the_committed_baseline_loads(self):
        known = load_baseline(BASELINE)
        self.assertGreater(known['count'], 0)
        self.assertTrue(known['mnemonics'])


if __name__ == '__main__':
    unittest.main()
