#!/usr/bin/env python3
"""Fail if a tracked Markdown file links to a file that does not exist.

Checks relative links only (external URLs are skipped), ignores fenced code blocks and inline code, and
strips ?queries. A #fragment on a link to a Markdown file, or a pure #anchor in the same file, must match a
heading's GitHub-style slug (duplicate headings get -1, -2, ...) or an explicit <a id="..."> / <a name="...">
anchor; line fragments such as #L12 are not checked. Setext (underlined) headings and anchors made by raw
HTML other than <a id>/<a name> are not recognised. Inline links and images are found with a small scanner
rather than one regex, so a link whose text is an image (`[![alt](img)](target)`) checks both the image
and the target, and a destination may contain balanced parentheses (`docs/a(b).md`). Unbalanced
parentheses in a destination are not supported. Usage: python3 scripts/check_links.py [repo_root]
"""
import re
import subprocess
import sys
import unicodedata
from pathlib import Path
from urllib.parse import unquote

FENCE = re.compile(r'^\s*(```|~~~)')
INLINE_CODE = re.compile(r'`[^`\n]*`')
SKIP = ('http://', 'https://', 'mailto:', 'tel:', 'data:', '//')
HEADING = re.compile(r'^ {0,3}(#{1,6})[ \t]+(.*?)[ \t]*#*[ \t]*$')
HTML_ANCHOR = re.compile(r'<a\s[^>]*?\b(?:id|name)\s*=\s*["\']([^"\']+)["\']', re.IGNORECASE)
LINE_FRAGMENT = re.compile(r'^L\d+(-L\d+)?$')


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


def slug(text):
    """Return GitHub's anchor for a heading's text."""
    # drop HTML tags, but keep the <...> that a code span shows literally
    text = re.sub(r'(`[^`]*`)|<[^>]+>', lambda m: m.group(1) or '', text)
    text = re.sub(r'`([^`]*)`', r'\1', text)
    text = re.sub(r'!?\[([^\]]*)\]\([^)]*\)', r'\1', text)
    text = text.strip().lower()
    text = ''.join(c for c in text if c in '-_ ' or unicodedata.category(c)[0] in 'LM' or unicodedata.category(c) == 'Nd')
    return text.replace(' ', '-')


def anchors(md, cache):
    """Return the set of anchors a Markdown file defines (heading slugs and explicit <a id/name>)."""
    if md in cache:
        return cache[md]
    found = set()
    seen = {}
    in_fence = False
    for line in md.read_text(encoding='utf-8', errors='replace').splitlines():
        if FENCE.match(line):
            in_fence = not in_fence
            continue
        if in_fence:
            continue
        found.update(HTML_ANCHOR.findall(line))
        match = HEADING.match(line)
        if match:
            base = slug(match.group(2))
            count = seen.get(base, 0)
            seen[base] = count + 1
            found.add(base if count == 0 else f'{base}-{count}')
    cache[md] = found
    return found


def fragment_ok(md, fragment, cache):
    fragment = unquote(fragment)
    if not fragment or LINE_FRAGMENT.match(fragment):
        return True
    defined = anchors(md, cache)
    return fragment in defined or fragment.lower() in defined


def tracked_markdown(root):
    out = subprocess.run(['git', '-C', str(root), 'ls-files', '*.md'], capture_output=True, text=True, check=True).stdout
    return [root / line for line in out.splitlines() if line]


def broken_links(root):
    root = Path(root).resolve()
    problems = []
    cache = {}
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
                without_query = target.split('?', 1)[0] if '#' not in target.split('?', 1)[0] else target
                path_part, _, fragment = without_query.partition('#')
                path = unquote(path_part.split('?', 1)[0])
                if not path:
                    if fragment and not fragment_ok(md, fragment, cache):
                        problems.append(f'{md.relative_to(root)}:{number}: broken anchor -> {target}')
                    continue
                base = root if path.startswith('/') else md.parent
                dest = base / path.lstrip('/')
                if not dest.exists():
                    problems.append(f'{md.relative_to(root)}:{number}: broken link -> {target}')
                elif fragment and dest.is_file() and dest.suffix.lower() == '.md' and not fragment_ok(dest, fragment, cache):
                    problems.append(f'{md.relative_to(root)}:{number}: broken anchor -> {target}')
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
