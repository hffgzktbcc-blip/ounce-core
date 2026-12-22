#!/usr/bin/env python3
"""Check commit author identity and reject forbidden AI/co-author trailers.

Scans only commits in ``base..head`` (never full history; falls back to ``head``
only when ``base`` is an all-zeros SHA or empty). On same-repo pull requests,
commit authors must be ``hffgzktbcc-blip`` or ``SomeAssemblyRequired`` (or
``dependabot[bot]`` for Dependabot PRs). Across all commits in range (same-repo,
forks, and pushes), rejects ``Co-authored-by:``, ``Generated with`` markers, and
AI bot emails/authors/trailers while allowing ``Signed-off-by:`` for humans.
"""

from __future__ import annotations

import argparse
import os
import re
import subprocess
import sys
from pathlib import Path

ZERO_SHA = '0' * 40
OWNER_AUTHORS = frozenset({'hffgzktbcc-blip', 'SomeAssemblyRequired'})
ALLOWED_COMMITTER_BOTS = frozenset({'GitHub'})
DEPENDABOT_LOGIN = 'dependabot[bot]'

CO_AUTHORED_RE = re.compile(r'(?i)^\s*Co-authored-by\s*:')
DEPENDABOT_COAUTHOR_RE = re.compile(
    r'^dependabot\[bot\](?:\s+<[^<>@]+@users\.noreply\.github\.com>)?$',
    re.I,
)
GENERATED_WITH_LINE_RE = re.compile(r'(?i)^\s*(?:[^A-Za-z0-9\s]+\s*)?Generated\s+with\b')
GENERATED_WITH_RE = re.compile(r'(?i)\bGenerated\s+with\b')
AI_EMAIL_RE = re.compile(r'(?i)@anthropic\.com\b')
AI_NAME_RE = re.compile(
    r'(?i)(?:\b(?:cursoragent|copilot|codex|claude|gpt)\b|gpt-\d)'
)
FOREIGN_AI_IDENTITY_RE = re.compile(
    r'(?i)(?:\b(?:cursoragent|copilot|codex|claude\s+(?:code|sonnet|opus|haiku|ai)|claude-ai)\b|gpt-\d)'
)
TRAILER_LINE_RE = re.compile(r'^([A-Za-z0-9]+(?:-[A-Za-z0-9]+)+):\s*(.+)$')
BOT_TAG_RE = re.compile(r'(?i)([A-Za-z0-9_.-]+)\[bot\]')


def run_git(repo: Path, *args: str) -> str:
    proc = subprocess.run(
        ['git', *args],
        cwd=repo,
        capture_output=True,
        text=True,
        check=True,
    )
    return proc.stdout


def resolve_commits(repo: Path, base: str | None, head: str) -> list[str]:
    head = head.strip()
    if not head:
        raise ValueError('missing head commit SHA')
    base_clean = (base or '').strip()
    if not base_clean or base_clean == ZERO_SHA:
        out = run_git(repo, 'rev-list', '-n', '1', head)
        return [c for c in out.splitlines() if c.strip()]
    if base_clean == head:
        return []
    out = run_git(repo, 'rev-list', f'{base_clean}..{head}')
    return [c for c in out.splitlines() if c.strip()]


def read_commit(repo: Path, sha: str) -> dict[str, str]:
    raw = run_git(
        repo,
        'show',
        '-s',
        '--format=%H%x00%an%x00%ae%x00%cn%x00%ce%x00%B',
        sha,
    )
    parts = raw.split('\x00', 5)
    if len(parts) != 6:
        raise ValueError(f'unexpected git show output for {sha}')
    return {
        'sha': parts[0].strip(),
        'author_name': parts[1].strip(),
        'author_email': parts[2].strip(),
        'committer_name': parts[3].strip(),
        'committer_email': parts[4].strip(),
        'message': parts[5],
    }


def _has_disallowed_bot_tag(text: str, allow_dependabot: bool) -> str | None:
    for match in BOT_TAG_RE.finditer(text):
        bot_name = f'{match.group(1)}[bot]'.lower()
        if allow_dependabot and bot_name == DEPENDABOT_LOGIN:
            continue
        return match.group(0)
    return None


def split_footer_lines(msg: str) -> list[str]:
    """Return lines in the final paragraph after the last blank line (excluding line 0)."""
    lines = msg.splitlines()
    while lines and not lines[-1].strip():
        lines.pop()
    if len(lines) <= 1:
        return []
    for idx in range(len(lines) - 1, 0, -1):
        if not lines[idx].strip():
            return lines[idx + 1:]
    return []


def check_commit(
    commit: dict[str, str],
    *,
    allow_foreign_authors: bool,
    pr_author: str | None,
    is_push: bool = False,
) -> list[str]:
    errors: list[str] = []
    sha_short = commit['sha'][:12]
    an = commit['author_name']
    ae = commit['author_email']
    cn = commit['committer_name']
    ce = commit['committer_email']
    msg = commit['message']

    is_dependabot_pr = (pr_author or '').strip().lower() == DEPENDABOT_LOGIN
    allow_dependabot_actor = is_dependabot_pr or (
        allow_foreign_authors and an.lower() == DEPENDABOT_LOGIN
    )
    allow_dependabot_coauthor = is_dependabot_pr or is_push
    identity_re = FOREIGN_AI_IDENTITY_RE if allow_foreign_authors else AI_NAME_RE

    for role, name, email in (
        ('author', an, ae),
        ('committer', cn, ce),
    ):
        if AI_EMAIL_RE.search(email):
            errors.append(f'{sha_short}: forbidden AI {role} email {email!r}')
        if identity_re.search(name) or identity_re.search(email):
            errors.append(f'{sha_short}: forbidden AI {role} identity {name!r} <{email}>')
        bot_tag = _has_disallowed_bot_tag(f'{name} {email}', allow_dependabot_actor)
        if bot_tag:
            errors.append(f'{sha_short}: forbidden bot {role} identity {bot_tag!r}')

    for line in split_footer_lines(msg):
        trailer = TRAILER_LINE_RE.match(line)
        if trailer:
            key, value = trailer.group(1), trailer.group(2)
            if key.lower() == 'co-authored-by':
                if allow_dependabot_coauthor and DEPENDABOT_COAUTHOR_RE.match(value.strip()):
                    continue
                errors.append(f'{sha_short}: forbidden Co-authored-by trailer in commit message')
                continue
            if (
                AI_EMAIL_RE.search(value)
                or AI_NAME_RE.search(key)
                or identity_re.search(value)
                or GENERATED_WITH_RE.search(value)
            ):
                errors.append(f'{sha_short}: forbidden AI marker in trailer {line!r}')
            bot_tag = _has_disallowed_bot_tag(key, allow_dependabot_actor) or _has_disallowed_bot_tag(
                value, allow_dependabot_actor
            )
            if bot_tag:
                errors.append(f'{sha_short}: forbidden bot trailer {line!r}')
        elif CO_AUTHORED_RE.match(line):
            errors.append(f'{sha_short}: forbidden Co-authored-by trailer in commit message')
        elif GENERATED_WITH_LINE_RE.match(line):
            errors.append(f'{sha_short}: forbidden "Generated with" marker in commit message')

    if not allow_foreign_authors:
        allowed_authors = set(OWNER_AUTHORS)
        if is_dependabot_pr:
            allowed_authors.add(DEPENDABOT_LOGIN)
        if an not in allowed_authors:
            errors.append(
                f'{sha_short}: same-repo commit author {an!r} is not in allowed owner list '
                f'{sorted(OWNER_AUTHORS)}'
            )
        allowed_committers = set(OWNER_AUTHORS) | set(ALLOWED_COMMITTER_BOTS)
        if cn not in allowed_committers:
            errors.append(
                f'{sha_short}: same-repo committer {cn!r} is not in allowed committer list '
                f'{sorted(allowed_committers)}'
            )

    return errors


def determine_allow_foreign(args: argparse.Namespace) -> bool:
    if args.is_fork or args.allow_foreign_authors:
        return True
    if args.github_event == 'push':
        return True
    if os.environ.get('PR_IS_FORK', '').strip().lower() == 'true':
        return True
    if args.github_event == 'pull_request':
        head_repo = os.environ.get('PR_HEAD_REPO', '').strip()
        repo_full = os.environ.get('REPO_FULL_NAME', '').strip()
        # Empty head_repo happens on deleted forks; non-matching means fork PR.
        if not head_repo or (repo_full and head_repo != repo_full):
            return True
    return False


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--repo', default='.', help='Path to git repository (default: .)')
    parser.add_argument('--base', default=os.environ.get('COMMIT_BASE_SHA'), help='Base commit SHA')
    parser.add_argument('--head', default=os.environ.get('COMMIT_HEAD_SHA', 'HEAD'), help='Head commit SHA')
    parser.add_argument('--is-fork', action='store_true', help='Treat PR as coming from a fork')
    parser.add_argument('--allow-foreign-authors', action='store_true', help='Allow non-owner human authors')
    parser.add_argument('--pr-author', default=os.environ.get('PR_AUTHOR'), help='GitHub PR author login')
    parser.add_argument(
        '--github-event',
        choices=('pull_request', 'push'),
        default=None,
        help='GitHub Actions event mode',
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    repo = Path(args.repo).resolve()
    allow_foreign = determine_allow_foreign(args)
    is_push = args.github_event == 'push'
    commits = resolve_commits(repo, args.base, args.head)
    if not commits:
        print('No commits in range; commit identity guard passed.')
        return 0

    all_errors: list[str] = []
    for sha in commits:
        commit = read_commit(repo, sha)
        all_errors.extend(
            check_commit(
                commit,
                allow_foreign_authors=allow_foreign,
                pr_author=args.pr_author,
                is_push=is_push,
            )
        )

    if all_errors:
        print('Commit identity / forbidden-trailer check failed:', file=sys.stderr)
        for err in all_errors:
            print(f'  - {err}', file=sys.stderr)
        return 1

    print(f'Commit identity guard passed for {len(commits)} commit(s).')
    return 0


if __name__ == '__main__':
    sys.exit(main())
