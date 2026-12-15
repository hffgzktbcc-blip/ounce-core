#!/usr/bin/env python3
"""Black-box tests for the public evidence-bundle manifest verifier."""
import hashlib
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
VERIFIER = HERE / "verify_bundle.py"


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def make_bundle(root):
    (root / "alpha.txt").write_text("alpha\n", encoding="utf-8")
    (root / "sub").mkdir()
    (root / "sub" / "beta.txt").write_text("beta\n", encoding="utf-8")
    lines = [
        f"{digest(root / 'alpha.txt')}  alpha.txt\n",
        f"{digest(root / 'sub' / 'beta.txt')}  sub/beta.txt\n",
    ]
    (root / "MANIFEST.sha256").write_text("".join(lines), encoding="utf-8")


def run_verifier(root, *args):
    return subprocess.run(
        [sys.executable, str(VERIFIER), str(root), *args],
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        check=False,
    )


class VerifyBundleTests(unittest.TestCase):
    def test_accepts_complete_manifest(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_bundle(root)
            result = run_verifier(root)
            self.assertEqual(result.returncode, 0, result.stdout)
            self.assertIn("verified 2 files", result.stdout)

    def test_rejects_changed_file(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_bundle(root)
            (root / "alpha.txt").write_text("changed\n", encoding="utf-8")
            result = run_verifier(root)
            self.assertNotEqual(result.returncode, 0, result.stdout)
            self.assertIn("HASH MISMATCH: alpha.txt", result.stdout)

    def test_rejects_unlisted_file(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_bundle(root)
            (root / "extra.txt").write_text("extra\n", encoding="utf-8")
            result = run_verifier(root)
            self.assertNotEqual(result.returncode, 0, result.stdout)
            self.assertIn("NOT IN MANIFEST: extra.txt", result.stdout)

    def test_ignores_generated_output_and_python_cache(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_bundle(root)
            (root / "out.txt").write_text("generated\n", encoding="utf-8")
            (root / "__pycache__").mkdir()
            (root / "__pycache__" / "check.pyc").write_bytes(b"cache")
            result = run_verifier(root)
            self.assertEqual(result.returncode, 0, result.stdout)
            self.assertIn("verified 2 files", result.stdout)

    def test_rejects_manifest_path_outside_bundle(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_bundle(root)
            (root / "MANIFEST.sha256").write_text(
                "0" * 64 + "  ../outside.txt\n", encoding="utf-8"
            )
            result = run_verifier(root)
            self.assertNotEqual(result.returncode, 0, result.stdout)
            self.assertIn("INVALID MANIFEST PATH: ../outside.txt", result.stdout)

    def test_rejects_malformed_manifest_line(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_bundle(root)
            (root / "MANIFEST.sha256").write_text("not-a-manifest-line\n", encoding="utf-8")
            result = run_verifier(root)
            self.assertNotEqual(result.returncode, 0, result.stdout)
            self.assertIn("MALFORMED MANIFEST", result.stdout)

    def test_control_proves_changed_and_unlisted_files_are_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_bundle(root)
            result = run_verifier(root, "--control")
            self.assertEqual(result.returncode, 0, result.stdout)
            self.assertIn("control 1/2: changed file -> rejected", result.stdout)
            self.assertIn("control 2/2: unlisted file -> rejected", result.stdout)


if __name__ == "__main__":
    unittest.main()
