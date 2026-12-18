#!/usr/bin/env python3
"""Fail if a tracked Markdown file links to a file that does not exist.

Checks relative links only (external URLs and pure #anchors are skipped), ignores fenced code blocks and
inline code, and strips #fragments and ?queries. Inline links and images are found with a small scanner
rather than one regex, so a link whose text is an image (`[![alt](img)](target)`) checks both the image
and the target, and a destination may contain balanced parentheses (`docs/a(b).md`). Unbalanced
parentheses in a destination are not supported. Usage: python3 scripts/check_links.py [repo_root]
"""
import re
import subprocess
import sys
from pathlib import Path
from urllib.parse import unquote

FENCE = re.compile(r'^\s*(```|~~~)')
INLINE_CODE = re.compile(r'`[^`\n]*`')
SKIP = ('http://', 'https://', 'mailto:', 'tel:', 'data:', '#', '//')


def _destination(line, start):
    """Return (target, index after ')') for a destination starting after '(' at start, or (None, start)."""
    n = len(line)
    i = start
    while i < n and line[i] in ' \t':
        i += 1
    if i < n and line[i] == '<':
        end = line.find('>', i + 1)
        if end == -1:
            return None, start
        target = line[i + 1:end]
        closing = line.find(')', end + 1)
        if closing == -1:
            return None, start
        return target, closing + 1
    depth = 1
    begin = i
    j = i
    while j < n:
        c = line[j]
        if c == '\\':
            j += 2
            continue
        if c == '(':
            depth += 1
        elif c == ')':
            depth -= 1
            if depth == 0:
                break
        elif c in ' \t':
            break
        j += 1
    if j >= n:
        return None, start
    target = line[begin:j]
    if line[j] in ' \t':
        closing = line.find(')', j)
        if closing == -1:
            return None, start
        return target, closing + 1
    return target, j + 1


def links_in_line(line):
    """Yield the destination of every inline link and image in order."""
    i = 0
    n = len(line)
    while i < n:
        image = line[i] == '!' and i + 1 < n and line[i + 1] == '['
        if line[i] == '[' or image:
            begin = i + 2 if image else i + 1
            depth = 1
            j = begin
            while j < n and depth:
                if line[j] == '\\':
                    j += 2
                    continue
                if line[j] == '[':
                    depth += 1
                elif line[j] == ']':
                    depth -= 1
                j += 1
            if depth == 0 and j < n and line[j] == '(':
                target, end = _destination(line, j + 1)
                if target is not None:
                    yield from links_in_line(line[begin:j - 1])
                    yield target
                    i = end
                    continue
        i += 1


def tracked_markdown(root):
    out = subprocess.run(['git', '-C', str(root), 'ls-files', '*.md'], capture_output=True, text=True, check=True).stdout
    return [root / line for line in out.splitlines() if line]


def broken_links(root):
    root = Path(root).resolve()
    problems = []
    for md in tracked_markdown(root):
        if not md.exists():
            continue
        in_fence = False
        for number, line in enumerate(md.read_text(encoding='utf-8', errors='replace').splitlines(), 1):
            if FENCE.match(line):
                in_fence = not in_fence
                continue
            if in_fence:
                continue
            for target in links_in_line(INLINE_CODE.sub('', line)):
                if target.startswith(SKIP):
                    continue
                path = unquote(re.split(r'[#?]', target, maxsplit=1)[0])
                if not path:
                    continue
                base = root if path.startswith('/') else md.parent
                if not (base / path.lstrip('/')).exists():
                    problems.append(f'{md.relative_to(root)}:{number}: broken link -> {target}')
    return problems


def main(argv):
    root = Path(argv[1]) if len(argv) > 1 else Path(__file__).resolve().parent.parent
    problems = broken_links(root)
    for problem in problems:
        print(problem)
    print(f'{len(problems)} broken relative Markdown link(s)')
    return 1 if problems else 0


if __name__ == '__main__':
    sys.exit(main(sys.argv))
