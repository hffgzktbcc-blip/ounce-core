import hashlib
import shutil
import subprocess
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
VERIFIER = ROOT / "scripts" / "verify_evidence_bundle.py"
BUNDLE = ROOT / "evidence-bundles" / "2202.03401-evidence-bundle.zip"
SOURCE = ROOT / "docs" / "paper-receipts" / "2202.03401"
EXPECTED_SHA256 = "497249e8def3ef0166156af0014c6f2fe08f237f7a1c262c115a85c90fbcc7c3"


class EvidenceBundleVerifierTest(unittest.TestCase):
    def run_verifier(self, bundle=BUNDLE, source=SOURCE, expected_sha256=None):
        command = [
            sys.executable,
            str(VERIFIER),
            "--bundle",
            str(bundle),
            "--source-root",
            str(source),
        ]
        if expected_sha256 is not None:
            command.extend(["--expected-sha256", expected_sha256])
        return subprocess.run(command, text=True, capture_output=True, check=False)

    def test_committed_bundle_matches_its_pin_and_source_tree(self):
        result = self.run_verifier()

        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn(EXPECTED_SHA256, result.stdout)
        self.assertIn("41 files match", result.stdout)

    def test_changed_archive_is_rejected(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            changed = Path(temporary_directory) / BUNDLE.name
            data = bytearray(BUNDLE.read_bytes())
            data[-1] ^= 1
            changed.write_bytes(data)

            result = self.run_verifier(bundle=changed)

            self.assertNotEqual(result.returncode, 0)
            self.assertIn("SHA-256 MISMATCH", result.stdout + result.stderr)

    def test_changed_source_file_is_rejected(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            copied_source = Path(temporary_directory) / "2202.03401"
            shutil.copytree(SOURCE, copied_source)
            claims = copied_source / "CLAIMS.md"
            claims.write_text(claims.read_text(encoding="utf-8") + "\nchanged\n", encoding="utf-8")

            result = self.run_verifier(
                source=copied_source,
                expected_sha256=hashlib.sha256(BUNDLE.read_bytes()).hexdigest(),
            )

            self.assertNotEqual(result.returncode, 0)
            self.assertIn("CONTENT MISMATCH", result.stdout + result.stderr)
            self.assertIn("CLAIMS.md", result.stdout + result.stderr)

    def test_missing_source_file_is_rejected(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            copied_source = Path(temporary_directory) / "2202.03401"
            shutil.copytree(SOURCE, copied_source)
            (copied_source / "CLAIMS.md").unlink()

            result = self.run_verifier(
                source=copied_source,
                expected_sha256=hashlib.sha256(BUNDLE.read_bytes()).hexdigest(),
            )

            self.assertNotEqual(result.returncode, 0)
            self.assertIn("MISSING SOURCE", result.stdout + result.stderr)
            self.assertIn("CLAIMS.md", result.stdout + result.stderr)


if __name__ == "__main__":
    unittest.main()
