import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
BUNDLE = ROOT / "docs" / "paper-receipts" / "2202.03401"
VERIFIER = BUNDLE / "verify_bundle.py"


class EvidenceBundleTest(unittest.TestCase):
    def run_verifier(self, root):
        return subprocess.run(
            [sys.executable, str(VERIFIER), "--root", str(root)],
            text=True,
            capture_output=True,
            check=False,
        )

    def copy_bundle(self, temporary_directory):
        copied = Path(temporary_directory) / "bundle"
        shutil.copytree(BUNDLE, copied)
        return copied

    def test_committed_bundle_matches_its_manifest(self):
        result = self.run_verifier(BUNDLE)

        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("files match", result.stdout)

    def test_changed_evidence_is_rejected(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            copied = self.copy_bundle(temporary_directory)
            claims = copied / "CLAIMS.md"
            claims.write_text(claims.read_text(encoding="utf-8") + "\nchanged\n")

            result = self.run_verifier(copied)

            self.assertNotEqual(result.returncode, 0)
            self.assertIn("MISMATCH", result.stdout + result.stderr)

    def test_missing_evidence_is_rejected(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            copied = self.copy_bundle(temporary_directory)
            (copied / "CLAIMS.md").unlink()

            result = self.run_verifier(copied)

            self.assertNotEqual(result.returncode, 0)
            self.assertIn("MISSING", result.stdout + result.stderr)

    def test_unlisted_evidence_is_rejected(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            copied = self.copy_bundle(temporary_directory)
            (copied / "unlisted.txt").write_text("not in the manifest\n")

            result = self.run_verifier(copied)

            self.assertNotEqual(result.returncode, 0)
            self.assertIn("UNLISTED", result.stdout + result.stderr)


if __name__ == "__main__":
    unittest.main()
