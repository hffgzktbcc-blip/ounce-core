#!/usr/bin/env python3
"""Verify the public evidence-bundle manifest."""
import hashlib
import sys
from pathlib import Path, PurePosixPath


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
        if "  " not in line:
            print("MALFORMED MANIFEST: %s" % line, file=sys.stderr)
            return 1
        expected, relative = line.split("  ", 1)
        pure = PurePosixPath(relative)
        path = (root / pure).resolve()
        if (not pure.parts or pure.is_absolute() or ".." in pure.parts
                or "\\" in relative or root not in path.parents):
            print("INVALID MANIFEST PATH: %s" % relative, file=sys.stderr)
            return 1
        listed.add(relative)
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
        if relative == "out.txt" or "__pycache__" in Path(relative).parts or relative.endswith(".pyc"):
            continue
        if relative not in listed:
            print("NOT IN MANIFEST: %s" % relative, file=sys.stderr)
            return 1
    print("verified %d files" % count)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
