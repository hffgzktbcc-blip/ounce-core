#!/usr/bin/env python3
"""Build evidence-bundles/2202.03401-evidence-bundle.zip deterministically.

Standard library only (Python 3.9+). The zip contains every tracked file
under docs/science/paper-receipts/2202.03401/ (including
EVIDENCE_BUNDLE_MANIFEST.txt), keeping those paths, plus README.txt and
verify.sh at the zip root (sources: evidence-bundles/README.txt and
evidence-bundles/verify.sh).

Determinism: entries sorted by name, fixed timestamp 2026-12-15 00:00:00,
fixed modes (0644, verify.sh 0755), no extra fields, no archive comment.
Compression is ZIP_STORED: DEFLATED output can differ between zlib
versions, which would break a byte-for-byte rebuild on another machine.
The price is a larger zip (see the printed size); the contents are small.

Usage:
  python3 evidence-bundles/build.py            rebuild the committed zip
  python3 evidence-bundles/build.py --check    rebuild in memory, exit 1
                                               if it differs from the zip
  python3 evidence-bundles/build.py --output P write to P instead
"""
import argparse
import hashlib
import io
import subprocess
import sys
import zipfile
from pathlib import Path

ZIP_DATE = (2026, 12, 15, 0, 0, 0)
SRC_PREFIX = "docs/science/paper-receipts/2202.03401"
ZIP_NAME = "2202.03401-evidence-bundle.zip"


def _repo_root():
    return Path(__file__).resolve().parent.parent


def _tracked_files(root):
    """Tracked files under SRC_PREFIX, falling back to a sorted walk."""
    files = []
    try:
        out = subprocess.run(
            ["git", "ls-files", "--", SRC_PREFIX],
            cwd=str(root), capture_output=True, text=True, timeout=60,
        )
        if out.returncode == 0:
            files = [line for line in out.stdout.splitlines()
                     if line.startswith(SRC_PREFIX + "/")]
    except (OSError, subprocess.SubprocessError):
        files = []
    if files and all((root / f).is_file() for f in files):
        return sorted(files)
    base = root / SRC_PREFIX
    walked = []
    for path in sorted(base.rglob("*")):
        if path.is_file() and "__pycache__" not in path.parts \
                and path.suffix != ".pyc":
            walked.append(path.relative_to(root).as_posix())
    return sorted(walked)


def entries(root):
    """(arcname, source path, mode) for every zip entry, sorted by name."""
    bundle_dir = root / "evidence-bundles"
    result = [(name, root / name, 0o644) for name in _tracked_files(root)]
    result.append(("README.txt", bundle_dir / "README.txt", 0o644))
    result.append(("verify.sh", bundle_dir / "verify.sh", 0o755))
    result.sort(key=lambda item: item[0])
    return result


def build_bytes(root=None):
    root = _repo_root() if root is None else Path(root)
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", compression=zipfile.ZIP_STORED) as zf:
        zf.comment = b""
        for arcname, source, mode in entries(root):
            info = zipfile.ZipInfo(arcname, date_time=ZIP_DATE)
            info.compress_type = zipfile.ZIP_STORED
            info.create_system = 3  # Unix, so the mode bits below are used
            info.external_attr = (0o100000 | mode) << 16
            info.extra = b""
            info.comment = b""
            zf.writestr(info, Path(source).read_bytes())
    return buf.getvalue()


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true",
                        help="rebuild in memory and compare with the zip")
    parser.add_argument("--output", default=None,
                        help="write the zip to this path instead of the default")
    args = parser.parse_args(argv)
    root = _repo_root()
    built = build_bytes(root)
    digest = hashlib.sha256(built).hexdigest()
    if args.check:
        zip_path = root / "evidence-bundles" / ZIP_NAME
        if not zip_path.is_file():
            print("FAIL: committed zip is missing: %s" % zip_path)
            return 1
        committed = zip_path.read_bytes()
        committed_digest = hashlib.sha256(committed).hexdigest()
        if committed != built:
            print("FAIL: rebuilt zip differs from the committed zip")
            print("  rebuilt   %s bytes sha256 %s" % (len(built), digest))
            print("  committed %s bytes sha256 %s"
                  % (len(committed), committed_digest))
            return 1
        print("PASS: rebuilt zip matches the committed zip "
              "(%s bytes, sha256 %s)" % (len(built), digest))
        return 0
    out = Path(args.output) if args.output else \
        root / "evidence-bundles" / ZIP_NAME
    out.write_bytes(built)
    print("wrote %s (%s bytes, sha256 %s)" % (out, len(built), digest))
    return 0


if __name__ == "__main__":
    sys.exit(main())
