#!/usr/bin/env python3
"""Advisory merge policy for pull requests (see .github/workflows/merge-policy.yml).

This check is advisory and non-required: it must not be added to branch
protection. When it fails, a maintainer can still merge, but the failure
names why the pull request should be sorted out first. Three violation
classes, each reported separately:

- ``hold-label``: the PR carries a ``hold`` label.
- ``junk-file``: a changed path is local tool state or an OS artefact
  (a ``.wrangler`` or ``node_modules`` directory component, a ``.sqlite``
  database file or its ``-shm``/``-wal`` companions, or a ``.DS_Store``
  file). ``site/whatruns/cloudflare/wrangler.jsonc`` is a real config
  file, not state, and is not flagged.
- ``key-shaped-body``: the PR body contains text shaped like a credential
  (a private-key block, a GitHub/OpenAI/AWS/Slack token prefix, or a
  ``key = value`` / ``token: value`` assignment). This matches shapes
  only; it never sees or stores a real key.

Usage:
    python3 scripts/merge_policy.py --files-file FILES --labels-file LABELS --body-file BODY

Exit 0 when clean, 1 when any violation is found.
"""
import argparse
import re
import sys
from collections import namedtuple

Violation = namedtuple('Violation', ['kind', 'detail'])

HOLD_LABEL = 'hold'

JUNK_DIR_COMPONENTS = ('.wrangler', 'node_modules')
SQLITE_SUFFIXES = ('.sqlite', '.sqlite-shm', '.sqlite-wal')

KEY_PATTERNS = [
    ('private-key block', re.compile(r'-----BEGIN [A-Z ]*PRIVATE KEY-----')),
    ('GitHub token', re.compile(r'\b(?:ghp|gho|ghu|ghs|ghr)_[A-Za-z0-9]{20,}')),
    ('GitHub fine-grained token', re.compile(r'\bgithub_pat_[A-Za-z0-9_]{20,}')),
    ('OpenAI-style key', re.compile(r'\bsk-[A-Za-z0-9_-]{20,}')),
    ('AWS access key id', re.compile(r'\bAKIA[0-9A-Z]{16}\b')),
    ('Slack token', re.compile(r'\bxox[bpas]-[0-9A-Za-z-]{10,}')),
    ('credential assignment',
     re.compile(r'(?i)\b(?:api[_-]?key|secret(?:[_-]?key)?|access[_-]?token|auth[_-]?token|password|passwd|token)\s*[:=]\s*\S{8,}')),
]


def junk_reason(path):
    """Return why a changed path is junk tool state, or None for a normal path."""
    parts = [part for part in path.replace('\\', '/').split('/') if part not in ('', '.')]
    if not parts:
        return None
    for part in parts[:-1]:
        if part in JUNK_DIR_COMPONENTS:
            return f'directory component {part!r} is local tool state'
    name = parts[-1]
    if name in JUNK_DIR_COMPONENTS:
        return f'file {name!r} is local tool state'
    if name == '.DS_Store':
        return '.DS_Store is an OS artefact'
    for suffix in SQLITE_SUFFIXES:
        if name.endswith(suffix):
            return f'{suffix} files are local database state'
    return None


def check_files(files):
    violations = []
    for path in files:
        path = path.strip()
        if not path:
            continue
        reason = junk_reason(path)
        if reason:
            violations.append(Violation('junk-file', f'{path}: {reason}'))
    return violations


def check_labels(labels):
    normalized = [label.strip().lower() for label in labels if label and label.strip()]
    if HOLD_LABEL in normalized:
        return [Violation('hold-label', f'pull request carries the {HOLD_LABEL!r} label')]
    return []


def check_body(body):
    violations = []
    for name, pattern in KEY_PATTERNS:
        if pattern.search(body or ''):
            violations.append(Violation('key-shaped-body', f'pull request body contains a {name}'))
    return violations


def evaluate(files, labels, body):
    return check_files(files) + check_labels(labels) + check_body(body)


def _read_lines(path):
    if path is None:
        return []
    with open(path, encoding='utf-8') as handle:
        lines = [line.strip() for line in handle]
    # The labels file arrives comma-joined from the workflow event.
    expanded = []
    for line in lines:
        expanded.extend(part.strip() for part in line.split(','))
    return [item for item in expanded if item]


def main(argv=None):
    parser = argparse.ArgumentParser(description='Advisory PR merge policy check')
    parser.add_argument('--files-file', help='file with one changed path per line')
    parser.add_argument('--labels-file', help='file with PR labels, comma- or line-separated')
    parser.add_argument('--body-file', help='file with the pull request body')
    args = parser.parse_args(argv)

    files = _read_lines(args.files_file)
    labels = _read_lines(args.labels_file)
    body = ''
    if args.body_file:
        with open(args.body_file, encoding='utf-8') as handle:
            body = handle.read()

    violations = evaluate(files, labels, body)
    for violation in violations:
        print(f'VIOLATION {violation.kind}: {violation.detail}')
    if violations:
        print(f'merge-policy: advisory check failed with {len(violations)} violation(s); '
              'this check is non-required and not branch protection')
        return 1
    print(f'merge-policy: ok ({len(files)} changed file(s), {len(labels)} label(s), no key-shaped body text)')
    return 0


if __name__ == '__main__':
    sys.exit(main())
