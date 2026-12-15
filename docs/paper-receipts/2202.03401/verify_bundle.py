#!/usr/bin/env python3
"""Verify the public evidence-bundle manifest."""
import hashlib
import sys
from pathlib import Path


def main(argv):
    if len(argv) != 2:
        print("usage: verify_bundle.py BUNDLE_DIR", file=sys.stderr)
        return 2
    root = Path(argv[1]).resolve()
    manifest = root / "MANIFEST.sha256"
    count = 0
    listed = set()
    for line in manifest.read_text(encoding="utf-8").splitlines():
        if not line:
            continue
        expected, relative = line.split("  ", 1)
        listed.add(relative)
        path = root / relative
        if not path.is_file():
            print("MISSING: %s" % relative, file=sys.stderr)
            return 1
        actual = hashlib.sha256(path.read_bytes()).hexdigest()
        if actual != expected:
            print("HASH MISMATCH: %s" % relative, file=sys.stderr)
            return 1
        count += 1
    for path in sorted(root.rglob("*")):
        if not path.is_file():
            continue
        relative = path.relative_to(root).as_posix()
        if relative == "MANIFEST.sha256":
            continue
        if relative not in listed:
            print("NOT IN MANIFEST: %s" % relative, file=sys.stderr)
            return 1
    print("verified %d files" % count)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
