from __future__ import annotations

import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPTS_DIR = Path(__file__).resolve().parent
SCRIPT = SCRIPTS_DIR / 'check_commit_identity.py'
WORKFLOW = SCRIPTS_DIR.parent / '.github' / 'workflows' / 'ci.yml'
ZERO_SHA = '0' * 40


def run_git(repo: Path, *args: str, env: dict | None = None) -> str:
    merged_env = os.environ.copy()
    if env:
        merged_env.update(env)
    proc = subprocess.run(
        ['git', *args],
        cwd=repo,
        env=merged_env,
        capture_output=True,
        text=True,
        check=True,
    )
    return proc.stdout.strip()


def commit_file(
    repo: Path,
    filename: str,
    content: str,
    message: str,
    author_name: str,
    author_email: str,
    committer_name: str | None = None,
    committer_email: str | None = None,
) -> str:
    (repo / filename).write_text(content, encoding='utf-8')
    run_git(repo, 'add', filename)
    c_name = committer_name or author_name
    c_email = committer_email or author_email
    run_git(
        repo,
        'commit',
        '-m',
        message,
        env={
            'GIT_AUTHOR_NAME': author_name,
            'GIT_AUTHOR_EMAIL': author_email,
            'GIT_COMMITTER_NAME': c_name,
            'GIT_COMMITTER_EMAIL': c_email,
        },
    )
    return run_git(repo, 'rev-parse', 'HEAD')


def run_guard(repo: Path, *args: str, env: dict | None = None) -> subprocess.CompletedProcess:
    merged_env = {
        k: v
        for k, v in os.environ.items()
        if k not in {
            'COMMIT_BASE_SHA',
            'COMMIT_HEAD_SHA',
            'PR_IS_FORK',
            'PR_HEAD_REPO',
            'REPO_FULL_NAME',
            'PR_AUTHOR',
        }
    }
    if env:
        merged_env.update(env)
    return subprocess.run(
        [sys.executable, str(SCRIPT), '--repo', str(repo), *args],
        env=merged_env,
        capture_output=True,
        text=True,
    )


class CommitIdentityGuardTest(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.repo = Path(self._tmp.name)
        run_git(self.repo, 'init', '-b', 'main')
        # Plant a historical main commit carrying Co-authored-by and a non-owner author.
        # Range-only scanning must ignore this ancestor commit when checking base..head.
        self.base = commit_file(
            self.repo,
            'history.txt',
            'old\n',
            'docs: historical squash commit\n\n'
            'Generated with Claude\n'
            'Co-authored-by: hffgzktbcc-blip <hffgzktbcc-blip@users.noreply.github.com>',
            author_name='SomeAssemblyRequired',
            author_email='hffgzktbcc@privaterelay.appleid.com',
        )

    def tearDown(self):
        self._tmp.cleanup()

    def test_clean_owner_commit_with_signed_off_by_passes_and_ignores_ancestor(self):
        for author, email in (
            ('hffgzktbcc-blip', 'hffgzktbcc-blip@users.noreply.github.com'),
            ('SomeAssemblyRequired', 'hffgzktbcc@privaterelay.appleid.com'),
        ):
            with self.subTest(author=author):
                head = commit_file(
                    self.repo,
                    'clean.txt',
                    f'ok {author}\n',
                    f'fix: clean change\n\nSigned-off-by: {author} <{email}>',
                    author_name=author,
                    author_email=email,
                )
                res = run_guard(self.repo, '--base', self.base, '--head', head)
                self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
                run_git(self.repo, 'reset', '--hard', self.base)

    def test_planted_co_authored_by_fails(self):
        for trailer in (
            'Co-authored-by: Someone <someone@example.com>',
            'co-authored-by: Alice <alice@example.com>',
            'Co-Authored-By: hffgzktbcc-blip <hffgzktbcc-blip@users.noreply.github.com>',
        ):
            with self.subTest(trailer=trailer):
                head = commit_file(
                    self.repo,
                    'coauthor.txt',
                    trailer + '\n',
                    f'test: planted co-author\n\n{trailer}',
                    author_name='hffgzktbcc-blip',
                    author_email='hffgzktbcc-blip@users.noreply.github.com',
                )
                res = run_guard(self.repo, '--base', self.base, '--head', head)
                self.assertNotEqual(res.returncode, 0)
                self.assertIn('Co-authored-by', res.stdout + res.stderr)
                run_git(self.repo, 'reset', '--hard', self.base)

    def test_planted_generated_with_fails(self):
        for marker in (
            'Generated with Claude',
            'generated with [Claude Code](https://claude.ai/code)',
            '🤖 Generated with Cursor',
        ):
            with self.subTest(marker=marker):
                head = commit_file(
                    self.repo,
                    'gen.txt',
                    marker + '\n',
                    f'test: planted generator line\n\n{marker}',
                    author_name='hffgzktbcc-blip',
                    author_email='hffgzktbcc-blip@users.noreply.github.com',
                )
                res = run_guard(self.repo, '--base', self.base, '--head', head)
                self.assertNotEqual(res.returncode, 0)
                run_git(self.repo, 'reset', '--hard', self.base)

    def test_ai_bot_emails_authors_and_trailers_fail(self):
        bad_cases = [
            (
                'author email @anthropic.com',
                'hffgzktbcc-blip',
                'noreply@anthropic.com',
                'hffgzktbcc-blip',
                'hffgzktbcc-blip@users.noreply.github.com',
                'fix: bad author email',
            ),
            (
                'committer email @anthropic.com',
                'hffgzktbcc-blip',
                'hffgzktbcc-blip@users.noreply.github.com',
                'Bot',
                'dev@anthropic.com',
                'fix: bad committer email',
            ),
            (
                'author cursoragent',
                'cursoragent',
                'cursoragent@cursor.com',
                'cursoragent',
                'cursoragent@cursor.com',
                'fix: cursoragent commit',
            ),
            (
                'author copilot',
                'Copilot',
                'copilot@github.com',
                'Copilot',
                'copilot@github.com',
                'fix: copilot commit',
            ),
            (
                'author codex',
                'codex',
                'codex@example.com',
                'codex',
                'codex@example.com',
                'fix: codex commit',
            ),
            (
                'author claude',
                'Claude',
                'claude@example.com',
                'Claude',
                'claude@example.com',
                'fix: claude commit',
            ),
            (
                'author gpt',
                'gpt-4',
                'gpt@example.com',
                'gpt-4',
                'gpt@example.com',
                'fix: gpt commit',
            ),
            (
                'AI bot trailer',
                'hffgzktbcc-blip',
                'hffgzktbcc-blip@users.noreply.github.com',
                'hffgzktbcc-blip',
                'hffgzktbcc-blip@users.noreply.github.com',
                'fix: trailer\n\nSigned-off-by: claude[bot] <noreply@anthropic.com>',
            ),
            (
                'generic unknown AI [bot] trailer',
                'hffgzktbcc-blip',
                'hffgzktbcc-blip@users.noreply.github.com',
                'hffgzktbcc-blip',
                'hffgzktbcc-blip@users.noreply.github.com',
                'fix: trailer\n\nAssisted-by: sweep-ai[bot] <bot@example.com>',
            ),
            (
                'AI-named trailer key Claude-Session',
                'hffgzktbcc-blip',
                'hffgzktbcc-blip@users.noreply.github.com',
                'hffgzktbcc-blip',
                'hffgzktbcc-blip@users.noreply.github.com',
                'fix: trailer key\n\nClaude-Session: 01ABC123',
            ),
            (
                'AI-named trailer key Copilot-Run',
                'hffgzktbcc-blip',
                'hffgzktbcc-blip@users.noreply.github.com',
                'hffgzktbcc-blip',
                'hffgzktbcc-blip@users.noreply.github.com',
                'fix: trailer key\n\nCopilot-Run: 42',
            ),
        ]
        for label, an, ae, cn, ce, msg in bad_cases:
            with self.subTest(label=label):
                head = commit_file(
                    self.repo,
                    'ai.txt',
                    label + '\n',
                    msg,
                    author_name=an,
                    author_email=ae,
                    committer_name=cn,
                    committer_email=ce,
                )
                res = run_guard(self.repo, '--base', self.base, '--head', head)
                self.assertNotEqual(res.returncode, 0, f'expected failure for {label}')
                run_git(self.repo, 'reset', '--hard', self.base)

    def test_historical_subject_lines_pass_without_false_positives(self):
        # Exact subject/body patterns from the 5 historical commits (1e041401, 3cb1adca,
        # 75151130, 8bfc8ee8, 57695aaa) without Co-authored-by or Claude-Session trailers.
        messages = [
            ('1e041401', 'workflow: Copilot instructions and cross-tool table for the agent hub'),
            ('3cb1adca', 'docs: add multi-agent setup (Claude, Codex, Antigravity) and Linux env script'),
            ('75151130', 'docs: record tooling rollout, caveats and Codex verification handoff'),
            ('8bfc8ee8', 'docs: leave next Codex agent an execution handoff'),
            (
                '57695aaa',
                'Merge pull request #217 from hffgzktbcc-blip/claude/laughing-davinci-mfh6m1\n\n'
                'docs: multi-agent setup (Claude, Codex, Antigravity) and Linux env script',
            ),
            ('subject-claude-md', 'docs: update .claude/CLAUDE.md pointer'),
            ('subject-dependabot', 'ci: exempt dependabot[bot] from docs check'),
            (
                'body-prose-multi-para',
                'docs: explain commit rules\n\n'
                'Body prose mentions Co-authored-by: someone, Claude-Session: 01ABC123, '
                'and Generated with Claude in paragraph 1.\n\n'
                'Paragraph 2 mentions dependabot[bot] and Copilot-Run: 42 in prose.\n\n'
                'Signed-off-by: hffgzktbcc-blip <hffgzktbcc-blip@users.noreply.github.com>',
            ),
        ]
        for sha_hint, msg in messages:
            with self.subTest(commit=sha_hint):
                head = commit_file(
                    self.repo,
                    'hist_subject.txt',
                    sha_hint + '\n',
                    msg,
                    author_name='hffgzktbcc-blip',
                    author_email='hffgzktbcc-blip@users.noreply.github.com',
                )
                res = run_guard(self.repo, '--base', self.base, '--head', head)
                self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
                run_git(self.repo, 'reset', '--hard', self.base)

    def test_wrong_author_same_repo_fails(self):
        for author in ('OtherAuthor', 'Claude'):
            with self.subTest(author=author):
                head = commit_file(
                    self.repo,
                    'wrong.txt',
                    author + '\n',
                    'fix: wrong author on same-repo branch',
                    author_name=author,
                    author_email='other@example.com',
                )
                res = run_guard(self.repo, '--base', self.base, '--head', head)
                self.assertNotEqual(res.returncode, 0)
                run_git(self.repo, 'reset', '--hard', self.base)

    def test_fork_allows_foreign_human_author_but_still_rejects_trailers(self):
        clean_head = commit_file(
            self.repo,
            'fork_ok.txt',
            'contrib\n',
            'docs: external fix\n\nSigned-off-by: External Dev <ext@example.com>',
            author_name='External Dev',
            author_email='ext@example.com',
        )
        for flag in ('--is-fork', '--allow-foreign-authors'):
            with self.subTest(flag=flag):
                res = run_guard(self.repo, '--base', self.base, '--head', clean_head, flag)
                self.assertEqual(res.returncode, 0, res.stdout + res.stderr)

        bad_head = commit_file(
            self.repo,
            'fork_bad.txt',
            'contrib\n',
            'docs: external fix\n\nCo-authored-by: Helper <h@example.com>',
            author_name='External Dev',
            author_email='ext@example.com',
        )
        res = run_guard(self.repo, '--base', self.base, '--head', bad_head, '--is-fork')
        self.assertNotEqual(res.returncode, 0)

    def test_fork_allows_human_named_claude_but_rejects_anthropic_and_bot(self):
        human_claude = commit_file(
            self.repo,
            'fork_claude_human.txt',
            'contrib\n',
            'docs: external fix\n\nSigned-off-by: Claude Dupont <c.dupont@example.com>',
            author_name='Claude Dupont',
            author_email='claude.dupont@example.com',
        )
        res_ok = run_guard(self.repo, '--base', self.base, '--head', human_claude, '--is-fork')
        self.assertEqual(res_ok.returncode, 0, res_ok.stdout + res_ok.stderr)
        run_git(self.repo, 'reset', '--hard', self.base)

        anthropic_claude = commit_file(
            self.repo,
            'fork_claude_ai.txt',
            'ai\n',
            'docs: external fix',
            author_name='Claude',
            author_email='noreply@anthropic.com',
        )
        res_bad = run_guard(self.repo, '--base', self.base, '--head', anthropic_claude, '--is-fork')
        self.assertNotEqual(res_bad.returncode, 0)
        run_git(self.repo, 'reset', '--hard', self.base)

        claude_code = commit_file(
            self.repo,
            'fork_claude_code.txt',
            'ai\n',
            'docs: external fix',
            author_name='Claude Code',
            author_email='dev@example.com',
        )
        res_code = run_guard(self.repo, '--base', self.base, '--head', claude_code, '--is-fork')
        self.assertNotEqual(res_code.returncode, 0)

    def test_dependabot_pr_is_allowed_with_signed_off_by(self):
        head = commit_file(
            self.repo,
            'deps.txt',
            'bump\n',
            'ci: bump action\n\nSigned-off-by: dependabot[bot] <support@github.com>',
            author_name='dependabot[bot]',
            author_email='49699333+dependabot[bot]@users.noreply.github.com',
            committer_name='GitHub',
            committer_email='noreply@github.com',
        )
        res = run_guard(
            self.repo,
            '--base',
            self.base,
            '--head',
            head,
            '--pr-author',
            'dependabot[bot]',
        )
        self.assertEqual(res.returncode, 0, res.stdout + res.stderr)

    def test_empty_range_and_zero_sha_fallback(self):
        empty_res = run_guard(self.repo, '--base', self.base, '--head', self.base)
        self.assertEqual(empty_res.returncode, 0, empty_res.stdout + empty_res.stderr)

        clean_head = commit_file(
            self.repo,
            'tip.txt',
            'tip\n',
            'chore: clean tip commit',
            author_name='hffgzktbcc-blip',
            author_email='hffgzktbcc-blip@users.noreply.github.com',
        )
        # Zero SHA fallback must inspect only the tip commit, not the historical ancestor.
        zero_res = run_guard(self.repo, '--base', ZERO_SHA, '--head', clean_head)
        self.assertEqual(zero_res.returncode, 0, zero_res.stdout + zero_res.stderr)

        bad_tip = commit_file(
            self.repo,
            'badtip.txt',
            'bad\n',
            'chore: bad tip\n\nGenerated with Claude',
            author_name='hffgzktbcc-blip',
            author_email='hffgzktbcc-blip@users.noreply.github.com',
        )
        zero_bad = run_guard(self.repo, '--base', ZERO_SHA, '--head', bad_tip)
        self.assertNotEqual(zero_bad.returncode, 0)

    def test_github_event_modes(self):
        # Push mode checks forbidden trailers on before..after while permitting merge/squash authors.
        merge_head = commit_file(
            self.repo,
            'squash.txt',
            'merged\n',
            'docs: external pr (#999)',
            author_name='External Dev',
            author_email='ext@example.com',
            committer_name='GitHub',
            committer_email='noreply@github.com',
        )
        push_ok = run_guard(
            self.repo,
            '--github-event',
            'push',
            env={'COMMIT_BASE_SHA': self.base, 'COMMIT_HEAD_SHA': merge_head},
        )
        self.assertEqual(push_ok.returncode, 0, push_ok.stdout + push_ok.stderr)

        dep_squash = commit_file(
            self.repo,
            'dep_squash.txt',
            'dep\n',
            'build(deps): bump actions/checkout (#1600)\n\n'
            'Co-authored-by: dependabot[bot] <49699333+dependabot[bot]@users.noreply.github.com>',
            author_name='dependabot[bot]',
            author_email='49699333+dependabot[bot]@users.noreply.github.com',
            committer_name='GitHub',
            committer_email='noreply@github.com',
        )
        dep_push_ok = run_guard(
            self.repo,
            '--github-event',
            'push',
            env={'COMMIT_BASE_SHA': merge_head, 'COMMIT_HEAD_SHA': dep_squash},
        )
        self.assertEqual(dep_push_ok.returncode, 0, dep_push_ok.stdout + dep_push_ok.stderr)

        bad_squash = commit_file(
            self.repo,
            'squash_bad.txt',
            'merged\n',
            'docs: squash\n\nCo-authored-by: hffgzktbcc-blip <hffgzktbcc-blip@users.noreply.github.com>',
            author_name='SomeAssemblyRequired',
            author_email='hffgzktbcc@privaterelay.appleid.com',
            committer_name='GitHub',
            committer_email='noreply@github.com',
        )
        push_bad = run_guard(
            self.repo,
            '--github-event',
            'push',
            env={'COMMIT_BASE_SHA': dep_squash, 'COMMIT_HEAD_SHA': bad_squash},
        )
        self.assertNotEqual(push_bad.returncode, 0)

        # pull_request mode enforces owner on same-repo PRs and allows foreign authors on fork/deleted-fork PRs.
        pr_same_fail = run_guard(
            self.repo,
            '--github-event',
            'pull_request',
            env={
                'COMMIT_BASE_SHA': self.base,
                'COMMIT_HEAD_SHA': merge_head,
                'PR_IS_FORK': 'false',
                'PR_HEAD_REPO': 'hffgzktbcc-blip/ounce-core',
                'REPO_FULL_NAME': 'hffgzktbcc-blip/ounce-core',
                'PR_AUTHOR': 'SomeAssemblyRequired',
            },
        )
        self.assertNotEqual(pr_same_fail.returncode, 0)

        pr_fork_ok = run_guard(
            self.repo,
            '--github-event',
            'pull_request',
            env={
                'COMMIT_BASE_SHA': self.base,
                'COMMIT_HEAD_SHA': merge_head,
                'PR_IS_FORK': 'true',
                'PR_HEAD_REPO': 'contributor/ounce-core',
                'REPO_FULL_NAME': 'hffgzktbcc-blip/ounce-core',
                'PR_AUTHOR': 'contributor',
            },
        )
        self.assertEqual(pr_fork_ok.returncode, 0, pr_fork_ok.stdout + pr_fork_ok.stderr)

    def test_ci_workflow_wires_commit_identity_guard_safely(self):
        ci_text = WORKFLOW.read_text(encoding='utf-8')
        self.assertIn('scripts/check_commit_identity.py', ci_text)
        self.assertIn('--github-event pull_request', ci_text)
        self.assertIn('--github-event push', ci_text)
        # Ensure GitHub expressions stay in env:, not interpolated directly into run: lines.
        for line in ci_text.splitlines():
            if 'check_commit_identity.py' in line:
                self.assertNotIn('${{', line)


if __name__ == '__main__':
    unittest.main()
