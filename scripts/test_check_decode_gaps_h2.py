#!/usr/bin/env python3
"""H2 tests: an unimplemented word must fail, not pass, on every check_decode_gaps.py path.

Unit-level report dicts only (the pattern of test_check_decode_gaps.py); no emulator or oracle
run is claimed. The CLS word 0xdac01400 is the encoding named in
~/hive/reports/swarm-20261215/04-audit-h2-unimplemented.md.
"""

import unittest

from check_decode_gaps import check

KNOWN = {'seed': 1, 'count': 100, 'mnemonics': {'ldtp': 3, 'sttp': 2}}
KNOWN_WORDS = {**KNOWN, 'words': {'ldtp': ['0x00000001', '0x00000002', '0x00000003'], 'sttp': ['0x00000004', '0x00000005']}}


def report(mnemonics, seed=1, count=100, tier_a=None, words=None):
    """A decode-oracle report holding the given unimplemented mnemonic counts (and optional gap words)."""
    ranked = [{'mnemonic': m, 'count': c} for m, c in mnemonics.items()]
    a = {'ORACLE_OK_OUNCE_UNDEF': sum(mnemonics.values()), **(tier_a or {})}
    random = {'tier_a': a, 'tier_b': {}, 'oracle_ok_ounce_undef_mnemonics': ranked}
    if words is not None:
        random['oracle_ok_ounce_undef_words'] = [{'mnemonic': m, 'word': w} for m, w in words]
    return {'seed': seed, 'count': count, 'random': random}


def errors(baseline, rolling=None, known=KNOWN):
    return check(baseline, rolling or report({}, seed=2), known)[0]


class UnimplementedCountsAsFailure(unittest.TestCase):
    def test_baseline_random_sampling_new_mnemonic_fails_even_if_total_falls(self):
        # Total gaps fall (4 < 5 recorded) but a new mnemonic, cls, appears in the random sweep.
        found = errors(report({'ldtp': 3, 'cls': 1}))
        self.assertEqual(len(found), 1)
        self.assertIn('baseline:', found[0])
        self.assertIn('cls: 1', found[0])

    def test_same_mnemonic_offset_new_gap_word_fails_at_flat_count(self):
        # Count unchanged (ldtp 3) but one recorded word was fixed and a new one broke.
        words = [('ldtp', '0x00000001'), ('ldtp', '0x00000002'), ('ldtp', '0xdac01400'),
                 ('sttp', '0x00000004'), ('sttp', '0x00000005')]
        found = errors(report({'ldtp': 3, 'sttp': 2}, words=words), known=KNOWN_WORDS)
        self.assertEqual(len(found), 1)
        self.assertIn('ldtp', found[0])
        self.assertIn('0xdac01400', found[0])

    def test_same_mnemonic_same_gap_words_pass(self):
        words = [('ldtp', w) for w in KNOWN_WORDS['words']['ldtp']] + [('sttp', w) for w in KNOWN_WORDS['words']['sttp']]
        self.assertEqual(errors(report({'ldtp': 3, 'sttp': 2}, words=words), known=KNOWN_WORDS), [])

    def test_rolling_new_mnemonic_beyond_tolerance_fails(self):
        found = errors(report({'ldtp': 3, 'sttp': 2}), report({'add': 50}, seed=2))
        self.assertEqual(len(found), 1)
        self.assertIn('rolling:', found[0])
        self.assertIn('add', found[0])

    def test_rolling_growth_beyond_tolerance_fails(self):
        found = errors(report({'ldtp': 3, 'sttp': 2}), report({'ldtp': 100}, seed=2))
        self.assertEqual(len(found), 1)
        self.assertIn('rolling:', found[0])
        self.assertIn('ldtp', found[0])

    def test_rolling_within_sampling_tolerance_passes(self):
        # A different seed draws different words: small count wobble is noise, not a regression.
        self.assertEqual(errors(report({'ldtp': 3, 'sttp': 2}), report({'ldtp': 5, 'add': 3}, seed=2)), [])

    def test_rolling_counts_not_adding_up_fails(self):
        rolling = report({'add': 5}, seed=2)
        rolling['random']['tier_a']['ORACLE_OK_OUNCE_UNDEF'] = 9
        found = errors(report({'ldtp': 3, 'sttp': 2}), rolling)
        self.assertEqual(len(found), 1)
        self.assertIn('rolling:', found[0])
        self.assertIn('add up', found[0])


if __name__ == '__main__':
    unittest.main()
