import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_public_docs


class PublicCodeTest(unittest.TestCase):
    def test_rust_test_files_are_private(self):
        for path in (
            'src/linux/tests.rs',
            'src/cpu/sm3_tests.rs',
            'src/foo_test.rs',
            'tests/lib_api.rs',
            'crates/example/tests/api.rs',
        ):
            with self.subTest(path=path):
                self.assertFalse(check_public_docs.is_public_code(path, 'ounce-core'))

    def test_public_files_still_count(self):
        for path in (
            'src/linux/syscalls.rs',
            'src/cpu/interpreter.rs',
            'src/contests.rs',
            'Cargo.toml',
        ):
            with self.subTest(path=path):
                self.assertTrue(check_public_docs.is_public_code(path, 'ounce-core'))


class DocChangeTest(unittest.TestCase):
    def test_recognizes_docs_among_source_changes(self):
        for path in ('README.md', 'CHANGELOG.md', 'docs/QUICKSTART.md', 'site/index.html'):
            with self.subTest(path=path):
                self.assertTrue(check_public_docs.has_doc_change(['src/lib.rs', path]))

    def test_ignores_unrelated_files(self):
        self.assertFalse(
            check_public_docs.has_doc_change(
                ['src/linux/tests.rs', 'docs/image.png', 'site/style.css', 'notes.md']
            )
        )


class DocsNoneExemptionTest(unittest.TestCase):
    def test_accepts_documented_separators_with_concrete_reason(self):
        for body in (
            'Docs: none, test-only change.',
            'Summary line\n\nDocs: none — internal refactor; users see no changes',
            'docs:   none - helper cleanup without CLI impact',
            'DOCS: NONE: internal formatting change only',
            'Docs: none – covers existing paths with unit tests',
        ):
            with self.subTest(body=body):
                self.assertIsNotNone(check_public_docs.exemption_reason(body))

    def test_rejects_missing_separator_or_trivial_reason(self):
        for body in (
            '',
            'Docs: none',
            'Docs: none test-only change.',
            'Docs: none, ok',
            'Docs: none — 1234567',
        ):
            with self.subTest(body=body):
                self.assertIsNone(check_public_docs.exemption_reason(body))


if __name__ == '__main__':
    unittest.main()
