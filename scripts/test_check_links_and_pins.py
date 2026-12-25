import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_links
import check_pins

ROOT = Path(__file__).resolve().parent.parent


def make_repo(files):
    tmp = tempfile.TemporaryDirectory()
    root = Path(tmp.name)
    subprocess.run(['git', 'init', '-q'], cwd=root, check=True)
    for name, text in files.items():
        path = root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding='utf-8')
    subprocess.run(['git', 'add', '-A'], cwd=root, check=True)
    return tmp, root


class LinkCheckTest(unittest.TestCase):
    def test_finds_missing_and_ignores_the_rest(self):
        tmp, root = make_repo({
            'README.md': '[ok](docs/a.md) [bad](docs/missing.md) [web](https://x.invalid/y) [anchor](#top)\n'
                         '`[code](nope.md)`\n```\n[fenced](nope2.md)\n```\n[frag](docs/a.md#section)\n# Top\n',
            'docs/a.md': '[up](../README.md) ![img](gone.png)\n## Section\n',
        })
        with tmp:
            found = check_links.broken_links(root)
        self.assertEqual(sorted(found), ['README.md:1: broken link -> docs/missing.md',
                                         'docs/a.md:1: broken link -> gone.png'])

    def test_checks_target_of_image_link(self):
        tmp, root = make_repo({
            'README.md': '[![CI](https://x.invalid/badge.svg)](docs/DOES_NOT_EXIST.md)\n'
                         '[![ok](badge.png)](docs/a.md)\n',
            'badge.png': 'png\n',
            'docs/a.md': 'ok\n',
        })
        with tmp:
            found = check_links.broken_links(root)
        self.assertEqual(found, ['README.md:1: broken link -> docs/DOES_NOT_EXIST.md'])

    def test_parenthesized_path_is_checked(self):
        tmp, root = make_repo({
            'README.md': '[text](docs/a(b).md) [bad](docs/a(b).md#x)\n',
            'docs/a(b).md': '# X\n',
        })
        with tmp:
            found = check_links.broken_links(root)
        self.assertEqual(found, [])
        tmp, root = make_repo({
            'README.md': '[bad](docs/a(b).md)\n',
        })
        with tmp:
            found = check_links.broken_links(root)
        self.assertEqual(found, ['README.md:1: broken link -> docs/a(b).md'])

    def test_checks_heading_and_html_anchors(self):
        tmp, root = make_repo({
            'README.md': '# Intro\n[good](docs/a.md#where-it-comes-from) [bad](docs/a.md#renamed)\n'
                         '[id](docs/a.md#w1) [line](docs/a.md#L12) [self](#intro) [missing](#nope)\n'
                         '[code](docs/a.md#the-run-elf-flag) [dup](docs/a.md#notes-1)\n',
            'docs/a.md': '## Where it comes from?\n<a id="w1"></a>\n### The `run-elf` flag\n'
                         '## Notes\n## Notes\n```\n# not a heading\n```\n',
        })
        with tmp:
            found = check_links.broken_links(root)
        self.assertEqual(sorted(found), ['README.md:2: broken anchor -> docs/a.md#renamed',
                                         'README.md:3: broken anchor -> #nope'])

    def test_angle_brackets_in_a_code_span_are_part_of_the_anchor(self):
        tmp, root = make_repo({
            'README.md': '[code](docs/a.md#the-vect-type) [tag](docs/a.md#a-tag)\n',
            'docs/a.md': '## The `Vec<T>` type\n## A <sub>tag</sub>\n',
        })
        with tmp:
            found = check_links.broken_links(root)
        self.assertEqual(found, [])

    def test_fenced_heading_is_not_an_anchor(self):
        tmp, root = make_repo({
            'README.md': '[x](docs/a.md#not-a-heading)\n',
            'docs/a.md': '```\n# not a heading\n```\n',
        })
        with tmp:
            found = check_links.broken_links(root)
        self.assertEqual(found, ['README.md:1: broken anchor -> docs/a.md#not-a-heading'])

    def test_repository_has_no_broken_links(self):
        self.assertEqual(check_links.broken_links(ROOT), [])


class PinCheckTest(unittest.TestCase):
    FILES = {
        'Cargo.toml': '[package]\nname = "x"\nversion = "1.2.3"\n[dependencies]\ny = { version = "9" }\n',
        'CITATION.cff': 'cff-version: 1.2.0\nversion: 1.2.3\n',
        'CHANGELOG.md': '# Changelog\n\n## Unreleased\n\n## 1.2.3 — released 2026-01-01\n',
        'docs/releases/v1.2.3.md': 'notes\n',
    }

    def check(self, **changes):
        files = {**self.FILES, **changes}
        files = {name: text for name, text in files.items() if text is not None}
        tmp, root = make_repo(files)
        with tmp:
            return check_pins.problems(root)

    def test_consistent(self):
        self.assertEqual(self.check(), [])

    def test_detects_mismatch(self):
        found = self.check(**{'CITATION.cff': 'version: 1.2.2\n'})
        self.assertTrue(found and found[0].startswith('version mismatch'), found)

    def test_detects_missing_release_notes(self):
        self.assertEqual(self.check(**{'docs/releases/v1.2.3.md': None}), ['docs/releases/v1.2.3.md is missing'])

    def test_repository_pins_agree(self):
        self.assertEqual(check_pins.problems(ROOT), [])


if __name__ == '__main__':
    unittest.main()
