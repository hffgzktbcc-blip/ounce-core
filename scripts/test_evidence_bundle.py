#!/usr/bin/env python3
"""The 2202.03401 evidence bundle must rebuild identically and verify clean.

Runs: python3 -m unittest discover -s scripts -p 'test_evidence_bundle.py'
The verify.sh cases take about a minute each (check.py plus the sweep).
"""
import hashlib
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ZIP_PATH = ROOT / "evidence-bundles" / "2202.03401-evidence-bundle.zip"
BUILD_PY = ROOT / "evidence-bundles" / "build.py"
VERIFY_TIMEOUT = 600


def run(cmd, **kwargs):
    return subprocess.run(cmd, text=True, capture_output=True,
                          timeout=VERIFY_TIMEOUT, check=False, **kwargs)


def unzip_bundle(dest):
    with zipfile.ZipFile(ZIP_PATH) as zf:
        zf.extractall(dest)


def have_sector86_deps():
    probe = run([sys.executable, "-c", "import numpy, scipy.optimize"])
    return probe.returncode == 0


README_MD = ROOT / "evidence-bundles" / "README.md"
PUBLISHED_HASH = re.compile(r"\*\*SHA-256:\*\*\s*`([0-9a-f]{64})`")


def published_hash(text):
    """The zip hash an outsider is told to compare against, or None."""
    found = PUBLISHED_HASH.findall(text)
    return found[0] if len(found) == 1 else None


class PublishedHashTests(unittest.TestCase):
    """An outsider's first step is comparing the zip to the published hash."""

    def test_readme_hash_is_the_committed_zip_hash(self):
        actual = hashlib.sha256(ZIP_PATH.read_bytes()).hexdigest()
        published = published_hash(README_MD.read_text(encoding="utf-8"))
        self.assertIsNotNone(
            published, "README.md must state exactly one **SHA-256:** line")
        self.assertEqual(
            published, actual,
            "evidence-bundles/README.md publishes a stale zip hash")

    def test_stale_hash_is_detected(self):
        # Negative control: a README whose hash differs by one digit must
        # not equal the zip's real hash.
        actual = hashlib.sha256(ZIP_PATH.read_bytes()).hexdigest()
        wrong = ("0" if actual[0] != "0" else "1") + actual[1:]
        text = "**SHA-256:** `%s`\n" % wrong
        self.assertNotEqual(published_hash(text), actual)
        self.assertIsNone(published_hash("no hash here"))


class BuildDeterminismTests(unittest.TestCase):
    def test_build_twice_and_compare_equal(self):
        self.assertTrue(ZIP_PATH.is_file(), "committed zip is missing")
        with tempfile.TemporaryDirectory() as tmp:
            first, second = Path(tmp) / "one.zip", Path(tmp) / "two.zip"
            for out in (first, second):
                result = run([sys.executable, str(BUILD_PY),
                              "--output", str(out)])
                self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(first.read_bytes(), second.read_bytes())
            self.assertEqual(first.read_bytes(), ZIP_PATH.read_bytes())

    def test_check_mode_matches_committed_zip(self):
        result = run([sys.executable, str(BUILD_PY), "--check"])
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)


@unittest.skipIf(shutil.which("bash") is None, "verify.sh needs bash")
class VerifyScriptTests(unittest.TestCase):
    def run_verify(self, dest):
        return run(["bash", str(dest / "verify.sh")], cwd=str(dest))

    def test_verify_sh_exits_0_on_committed_zip(self):
        with tempfile.TemporaryDirectory() as tmp:
            dest = Path(tmp)
            unzip_bundle(dest)
            result = self.run_verify(dest)
            if result.returncode == 2 and not have_sector86_deps():
                # No FAIL happened; the numpy/scipy step could not run here.
                self.assertNotIn("FAIL:", result.stdout, result.stdout)
                self.skipTest(
                    "numpy/scipy not available, verify.sh exited 2: "
                    + result.stdout.strip().splitlines()[-1])
            self.assertEqual(result.returncode, 0,
                             result.stdout + result.stderr)
            self.assertIn("verify.sh: 10 PASS, 0 FAIL, 0 COULD NOT CHECK",
                          result.stdout)

    def test_verify_sh_exits_1_when_one_byte_of_claims_changes(self):
        with tempfile.TemporaryDirectory() as tmp:
            dest = Path(tmp)
            unzip_bundle(dest)
            claims = (dest / "docs" / "science" / "paper-receipts" / "2202.03401"
                      / "CLAIMS.md")
            data = bytearray(claims.read_bytes())
            data[0] = ord("X") if data[0] != ord("X") else ord("Y")
            claims.write_bytes(bytes(data))
            result = self.run_verify(dest)
            self.assertEqual(result.returncode, 1,
                             result.stdout + result.stderr)
            self.assertIn("FAIL:", result.stdout)


if __name__ == "__main__":
    unittest.main()
