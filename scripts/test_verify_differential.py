#!/usr/bin/env python3
"""Hermetic tests for scripts/verify_differential.py."""
import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

REPO = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(REPO / "scripts"))
import verify_differential


class VerifyDifferentialTests(unittest.TestCase):
    def test_retired_nro_flags_fail_closed(self):
        for flag in ("--nro", "--build-only", "--nro-dir=/tmp/out"):
            with mock.patch("sys.argv", ["verify_differential.py", flag]):
                with self.assertRaises(SystemExit) as ctx:
                    verify_differential.main()
                self.assertEqual(ctx.exception.code, 2, flag)

    def test_format_summary_without_skips(self):
        report = [
            {
                "name": "qc-flag",
                "checks": {
                    "committed-vs-fresh-host": "identical",
                },
            }
        ]
        summary = verify_differential.format_summary(report, failed=False)
        self.assertEqual(summary, "all compared outputs identical")

    def test_format_summary_with_documented_differences(self):
        report = [
            {
                "name": "qc-flag",
                "checks": {
                    "committed-vs-fresh-host": "expected-different (documented)",
                },
                "documented": {
                    "committed-vs-fresh-host": {"reason": "test diff", "evidence": "doc"}
                },
            }
        ]
        summary = verify_differential.format_summary(report, failed=False)
        self.assertEqual(
            summary,
            "all compared outputs identical except 1 documented host difference(s)",
        )

    def test_format_summary_failed(self):
        report = [
            {
                "name": "qc-flag",
                "checks": {
                    "committed-vs-fresh-host": "DIFFERENT",
                },
            }
        ]
        summary = verify_differential.format_summary(report, failed=True)
        self.assertEqual(summary, "FAILED")

    @mock.patch("verify_differential.build_host")
    @mock.patch("verify_differential.stage")
    def test_main_host_comparison_stubbed(self, mock_stage, mock_build_host):
        with tempfile.TemporaryDirectory() as tmpdir:
            tmppath = Path(tmpdir)
            expected_file = REPO / "docs" / "verify" / "qc-flag" / "expected-host.txt"
            mock_stage.return_value = tmppath
            mock_build_host.return_value = (expected_file, None)
            json_out = tmppath / "result.json"

            with mock.patch("sys.argv", ["verify_differential.py", "--only", "qc-flag", "--json", str(json_out), "--work", str(tmppath)]):
                with mock.patch("sys.exit") as mock_exit:
                    verify_differential.main()
                    mock_exit.assert_called_with(0)

            data = json.loads(json_out.read_text())
            self.assertFalse(data["failed"])
            self.assertEqual(len(data["harnesses"]), 1)
            self.assertEqual(data["harnesses"][0]["name"], "qc-flag")
            self.assertNotIn("engines", data["harnesses"][0]["checks"])


if __name__ == "__main__":
    unittest.main()
