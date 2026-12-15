#!/usr/bin/env python3
"""Verify the public 2202.03401 evidence bundle against its SHA-256 manifest.

The verifier is read-only: it never refreshes a pin. A changed, missing, or
unlisted file is an error.
"""
import argparse
import hashlib
import re
import sys
from pathlib import Path, PurePosixPath


MANIFEST_NAME = "EVIDENCE_BUNDLE_MANIFEST.txt"
GENERATED_FILES = {"out.txt"}
MANIFEST_LINE = re.compile(r"^([0-9a-f]{64})  (.+)$")


def sha256(path):
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def read_manifest(path):
    entries = []
    seen = set()
    for number, raw_line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        if not raw_line:
            continue
        match = MANIFEST_LINE.fullmatch(raw_line)
        if not match:
            raise ValueError(f"invalid manifest line {number}: {raw_line!r}")
        expected, relative = match.groups()
        relative_path = PurePosixPath(relative)
        if relative_path.is_absolute() or ".." in relative_path.parts:
            raise ValueError(f"unsafe manifest path on line {number}: {relative}")
        if relative == MANIFEST_NAME:
            raise ValueError("the manifest cannot list itself")
        if relative in seen:
            raise ValueError(f"duplicate manifest path: {relative}")
        seen.add(relative)
        entries.append((relative, expected))
    return entries


def bundled_files(root):
    files = set()
    for path in root.rglob("*"):
        if not path.is_file():
            continue
        relative = path.relative_to(root).as_posix()
        if relative == MANIFEST_NAME or relative in GENERATED_FILES:
            continue
        if "__pycache__" in path.parts or path.suffix == ".pyc":
            continue
        files.add(relative)
    return files


def verify(root):
    manifest_path = root / MANIFEST_NAME
    if not manifest_path.is_file():
        print(f"MISSING {MANIFEST_NAME}", file=sys.stderr)
        return 1

    try:
        entries = read_manifest(manifest_path)
    except ValueError as error:
        print(f"INVALID MANIFEST: {error}", file=sys.stderr)
        return 1

    failures = 0
    listed = set()
    for relative, expected in entries:
        listed.add(relative)
        path = root / Path(*PurePosixPath(relative).parts)
        if not path.is_file():
            print(f"MISSING {relative}")
            failures += 1
            continue
        actual = sha256(path)
        if actual != expected:
            print(f"MISMATCH {relative} expected={expected} actual={actual}")
            failures += 1

    for relative in sorted(bundled_files(root) - listed):
        print(f"UNLISTED {relative}")
        failures += 1

    if failures:
        print(f"FAILED: {failures} bundle error(s)", file=sys.stderr)
        return 1

    print(f"OK: {len(entries)} files match {MANIFEST_NAME}")
    return 0


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--root",
        type=Path,
        default=Path(__file__).resolve().parent,
        help="bundle directory (default: the directory containing this script)",
    )
    args = parser.parse_args()
    return verify(args.root.resolve())


if __name__ == "__main__":
    sys.exit(main())
