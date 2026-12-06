#!/usr/bin/env python3
"""PreToolUse hook for Bash: refuse a `git commit` or a PR/comment-creating `gh api` call that carries AI attribution lines.

The owner forbids Co-authored-by, Claude-Session and "Generated with" lines (AGENTS.md, CLAUDE.md), but the harness
reminds agents to add them. Exit 2 blocks the call and shows the message to the agent. Any other input passes.
"""
import json
import re
import sys

BAD = re.compile(r'co-authored-by|claude-session|generated with \[?claude|claude\.ai/code/session', re.I)

try:
    command = json.load(sys.stdin).get('tool_input', {}).get('command', '') or ''
except Exception:
    sys.exit(0)

is_commit = re.search(r'\bgit\b[^|;&]*\bcommit\b', command)
is_post = re.search(r'\bgh\s+api\b', command) and re.search(r'(pulls|issues)', command) and re.search(r'-[fF]\s+body', command)
if (is_commit or is_post) and BAD.search(command):
    print('Blocked: remove the Co-Authored-By / Claude-Session / "Generated with" lines. The owner forbids them on commits '
          'and PR text (CLAUDE.md: commit as SomeAssemblyRequired, no attribution lines, no model names).', file=sys.stderr)
    sys.exit(2)
sys.exit(0)
