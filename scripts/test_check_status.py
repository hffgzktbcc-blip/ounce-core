#!/usr/bin/env python3
"""Tests for check_status.py: a STATUS item whose work already exists must fail."""
import pathlib
import tempfile
import unittest

import check_status


def page(next_up='', flight='', decisions=''):
    return (f'# Status\n\n## Next up\n\nIntro.\n\n{next_up}\n\n## In flight\n\n'
            f'| Work | Owner | State |\n|---|---|---|\n{flight}\n\n'
            f'## Decisions waiting on the owner\n\n{decisions}\n')


class CheckStatus(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = pathlib.Path(tmp.name)
        (self.root / 'src').mkdir()
        (self.root / 'src/elf.rs').write_text('pub const HWCAP_FP: u64 = 1;\n')

    def problems(self, text, subjects=()):
        return check_status.problems(text, self.root, list(subjects))

    def assert_one(self, problems, needle):
        self.assertEqual(len(problems), 1, problems)
        self.assertIn(needle, problems[0])

    def test_waiting_work_passes(self):
        text = page('1. Add SVE. <!-- done-if: has src/elf.rs HWCAP_SVE -->')
        self.assertEqual(self.problems(text), [])

    def test_has_fails_once_the_code_has_it(self):
        text = page('1. Add FP. <!-- done-if: has src/*.rs HWCAP_FP -->')
        self.assert_one(self.problems(text), 'already built')

    def test_lacks_fails_once_the_marker_is_gone(self):
        self.assertEqual(self.problems(page('1. A <!-- done-if: lacks src/elf.rs HWCAP_FP -->')), [])
        text = page('1. A <!-- done-if: lacks src/elf.rs not-committed -->')
        self.assert_one(self.problems(text), 'already built')

    def test_exists_fails_once_the_path_appears(self):
        self.assertEqual(self.problems(page('1. A <!-- done-if: exists src/sail* -->')), [])
        self.assert_one(self.problems(page('1. A <!-- done-if: exists src/elf* -->')), 'already built')

    def test_any_one_of_several_probes_fails(self):
        text = page('1. A <!-- done-if: has src/elf.rs NOPE --> <!-- done-if: has src/elf.rs HWCAP_FP -->')
        self.assert_one(self.problems(text), 'already built')

    def test_item_without_a_probe_fails_in_every_section(self):
        for text in (page(next_up='1. A'), page(decisions='- A'), page(flight='| A | agent | open |')):
            self.assert_one(self.problems(text), 'no done-if')

    def test_none_needs_a_reason(self):
        self.assertEqual(self.problems(page('1. A <!-- done-if: none owner action on GitHub -->')), [])
        self.assert_one(self.problems(page('1. A <!-- done-if: none -->')), 'bad probe')

    def test_probe_pointing_nowhere_fails(self):
        for probe in ('has src/gone.rs X', 'lacks src/gone.rs X', 'exists gone/x', 'grep src/elf.rs X'):
            self.assert_one(self.problems(page(f'1. A <!-- done-if: {probe} -->')), 'bad probe')

    def test_merged_pr_listed_in_flight_fails(self):
        row = '| [#862](https://example.invalid/pull/862) permutes | agent | held |'
        for subject in ('feat(sve): permutes (#648) (#862)', 'Merge pull request #862 from a/b'):
            self.assert_one(self.problems(page(flight=row), [subject]), '#862 is merged')
        self.assertEqual(self.problems(page(flight=row), ['feat: x (#8620)', 'docs: see #862']), [])

    def test_renamed_section_fails(self):
        text = page().replace('## Next up', '## Soon')
        self.assert_one(self.problems(text), 'missing section')


if __name__ == '__main__':
    unittest.main()
