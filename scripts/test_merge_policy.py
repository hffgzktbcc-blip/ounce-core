import unittest
import subprocess
import sys
import tempfile
from pathlib import Path

from merge_policy import check_body, check_files, check_labels, evaluate

# Real paths committed in 94f70c32 ("site: add the What runs on ounce-core board
# at /whatruns/") and removed in cab2c8bf ("site(whatruns): remove the committed
# local Wrangler state and ignore it"), from `git log --all --name-only`.
REAL_WRANGLER_SQLITE = (
    'site/whatruns/.wrangler/state/v3/cache/miniflare-CacheObject/metadata.sqlite',
    'site/whatruns/.wrangler/state/v3/d1/miniflare-D1DatabaseObject/'
    '9ba2b04bf514d9facfd57ed57d849e77241a7adc99d1c1545d06688b43d84248.sqlite',
    'site/whatruns/.wrangler/state/v3/d1/miniflare-D1DatabaseObject/metadata.sqlite-shm',
    'site/whatruns/.wrangler/state/v3/d1/miniflare-D1DatabaseObject/metadata.sqlite-wal',
    'site/whatruns/.wrangler/state/v3/observability/miniflare-wobs-trace-store/'
    'a590acd76969f996ec6e4b599c3c09f58c283a76f2d61392b5d3046caf557602.sqlite',
)

CLEAN_FILES = [
    'src/lib.rs',
    'docs/verify/sqlite-harness/main_nx.c',
    'site/whatruns/cloudflare/wrangler.jsonc',
    '.github/workflows/merge-policy.yml',
    'scripts/merge_policy.py',
]
CLEAN_BODY = (
    'Fix the decoder table for the SVE2 predicate case.\n\n'
    'Tests: cargo test --release --locked (see base 4f62b830).\n'
    'Docs: none, behaviour unchanged.\n'
)


def kinds(violations):
    return [violation.kind for violation in violations]


class HoldLabelTest(unittest.TestCase):
    def test_hold_label_fails(self):
        self.assertEqual(kinds(check_labels(['hold'])), ['hold-label'])

    def test_hold_label_matching_ignores_case_and_whitespace(self):
        self.assertEqual(kinds(check_labels(['ready', ' Hold '])), ['hold-label'])


class JunkFileTest(unittest.TestCase):
    def test_real_wrangler_sqlite_paths_from_history_fail(self):
        for path in REAL_WRANGLER_SQLITE:
            with self.subTest(path=path):
                self.assertEqual(kinds(check_files([path])), ['junk-file'])

    def test_each_junk_class_fails(self):
        cases = {
            '.wrangler directory': 'site/whatruns/.wrangler/state/v3/kv/metadata.sqlite-wal',
            'node_modules directory': 'site/whatruns/node_modules/wrangler/bin/wrangler.js',
            'sqlite database': 'notes/local.sqlite',
            'sqlite sidecar': 'notes/local.sqlite-shm',
            'DS_Store at root': '.DS_Store',
            'DS_Store nested': 'docs/.DS_Store',
        }
        for name, path in cases.items():
            with self.subTest(name=name, path=path):
                self.assertEqual(kinds(check_files([path])), ['junk-file'])

    def test_similar_but_legitimate_names_pass(self):
        # Substrings are not components: wrangler.jsonc is real config and
        # heavy_sqlite.c / notes.sqlite.txt are not database state.
        legitimate = [
            'site/whatruns/cloudflare/wrangler.jsonc',
            'docs/verify/heavy/heavy_sqlite.c',
            'docs/node_modules.md',
            'notes/.DS_Store.txt',
            'notes/local.sqlite.txt',
        ]
        self.assertEqual(check_files(legitimate), [])


class KeyShapedBodyTest(unittest.TestCase):
    # Fabricated shapes only (repeated characters); no real credential is used.
    def test_each_key_shape_fails(self):
        cases = {
            'private-key block': '-----BEGIN OPENSSH PRIVATE KEY-----\nabc\n-----END OPENSSH PRIVATE KEY-----',
            'GitHub token': 'deployed with ghp_' + 'A' * 36,
            'GitHub fine-grained token': 'github_pat_' + 'B' * 40,
            'OpenAI-style key': 'sk-' + 'c' * 32,
            'AWS access key id': 'AKIA' + 'D' * 16,
            'Slack token': 'xoxb-' + '1' * 12,
            'credential assignment': 'api_key = ' + 'e' * 20,
        }
        for name, body in cases.items():
            with self.subTest(name=name):
                self.assertEqual(kinds(check_body(body)), ['key-shaped-body'])

    def test_ordinary_body_text_passes(self):
        self.assertEqual(check_body(CLEAN_BODY), [])
        self.assertEqual(check_body('Token rotation is documented; see the runbook. Short sk-123 example.'), [])


class CleanTest(unittest.TestCase):
    def test_clean_pull_request_passes(self):
        self.assertEqual(evaluate(CLEAN_FILES, ['ready'], CLEAN_BODY), [])

    def test_empty_pull_request_passes(self):
        self.assertEqual(evaluate([], [], ''), [])


class CliTest(unittest.TestCase):
    def run_cli(self, files, labels, body):
        script = Path(__file__).resolve().with_name('merge_policy.py')
        with tempfile.TemporaryDirectory() as tmp:
            tmp = Path(tmp)
            (tmp / 'files.txt').write_text('\n'.join(files) + '\n', encoding='utf-8')
            (tmp / 'labels.txt').write_text(','.join(labels) + '\n', encoding='utf-8')
            (tmp / 'body.txt').write_text(body, encoding='utf-8')
            return subprocess.run(
                [sys.executable, str(script),
                 '--files-file', str(tmp / 'files.txt'),
                 '--labels-file', str(tmp / 'labels.txt'),
                 '--body-file', str(tmp / 'body.txt')],
                capture_output=True, text=True)

    def test_cli_clean_exits_zero(self):
        result = self.run_cli(CLEAN_FILES, ['ready'], CLEAN_BODY)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn('merge-policy: ok', result.stdout)

    def test_cli_violations_exit_one_and_name_each_class(self):
        result = self.run_cli([REAL_WRANGLER_SQLITE[0]], ['hold'], 'ghp_' + 'A' * 36)
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        for kind in ('hold-label', 'junk-file', 'key-shaped-body'):
            self.assertIn(kind, result.stdout)


class WorkflowTest(unittest.TestCase):
    def test_workflow_runs_this_check_on_pull_requests(self):
        workflow = (Path(__file__).resolve().parents[1] / '.github/workflows/merge-policy.yml').read_text()
        self.assertIn('pull_request:', workflow)
        self.assertIn('scripts/merge_policy.py', workflow)
        # The script runs from the base commit, never from PR-controlled head code.
        self.assertIn('github.event.pull_request.base.sha', workflow)
        # Advisory: read-only token, and nothing here configures branch protection.
        self.assertIn('pull-requests: read', workflow)
        self.assertNotIn('continue-on-error', workflow)


if __name__ == '__main__':
    unittest.main()
