#!/usr/bin/env python3
"""The paper-check runner must not call a documented difference a reproduction."""
import os
from pathlib import Path
import shutil
import stat
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parent.parent
PAPER_CHECKS = ROOT / "docs" / "verify" / "paper-checks"

FAKE_BUILD_TOOL = r"""#!/bin/sh
while [ "$#" -gt 0 ]; do
  if [ "$1" = "-o" ]; then
    shift
    : > "$1"
    exit 0
  fi
  shift
done
exit 1
"""


def executable(path, text):
    path.write_text(text, encoding="utf-8")
    path.chmod(path.stat().st_mode | stat.S_IXUSR)


@unittest.skipIf(os.name == "nt" or shutil.which("bash") is None, "the paper-check runner needs bash")
class PaperCheckReportingTests(unittest.TestCase):
    def test_expected_output_with_a_difference_is_only_a_pass(self):
        with tempfile.TemporaryDirectory() as tmpdir:
            tmp = Path(tmpdir)
            tools = tmp / "tools"
            tools.mkdir()
            executable(tools / "clang", FAKE_BUILD_TOOL)
            executable(tools / "ld.lld", FAKE_BUILD_TOOL)
            output = "6  computed  DIFFERS, published: printed\nPASS\n"
            executable(tools / "ounce-core", "#!/bin/sh\nprintf '" + output + "'\n")

            check = tmp / "example"
            check.mkdir()
            (check / "prog.c").write_text("", encoding="utf-8")
            (check / "expected.txt").write_text(output, encoding="utf-8")
            env = dict(os.environ, PATH=str(tools) + os.pathsep + os.environ["PATH"])
            result = subprocess.run(
                [
                    "bash",
                    "-c",
                    'source "$1"; paper_check "$2" "$3" "$4" prog.c no',
                    "bash",
                    str(PAPER_CHECKS / "common" / "lib.sh"),
                    str(check),
                    str(tmp / "out"),
                    str(tools / "ounce-core"),
                ],
                env=env,
                text=True,
                capture_output=True,
                timeout=10,
                check=False,
            )

            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertTrue(result.stdout.startswith("PASS: example, expected output matched"), result.stdout)
            self.assertNotIn("REPRODUCED", result.stdout)

    def test_run_all_counts_passes_without_calling_them_reproductions(self):
        with tempfile.TemporaryDirectory() as tmpdir:
            tmp = Path(tmpdir)
            shutil.copy(PAPER_CHECKS / "run_all.sh", tmp / "run_all.sh")
            check = tmp / "example"
            check.mkdir()
            executable(check / "check.sh", "#!/bin/sh\nprintf 'PASS: example\\n'\n")

            result = subprocess.run(
                ["bash", str(tmp / "run_all.sh"), str(tmp / "results"), "unused"],
                text=True,
                capture_output=True,
                timeout=10,
                check=False,
            )

            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertIn("ok    example", result.stdout)
            self.assertIn("1 passed, 0 failed", result.stdout)
            self.assertNotIn("reproduced", result.stdout.lower())


class KnownAnswerNamingTests(unittest.TestCase):
    def test_live_headlines_do_not_turn_110_checks_into_paper_reproductions(self):
        live_documents = [
            ROOT / "README.md",
            ROOT / "docs" / "science" / "README.md",
            ROOT / "docs" / "DETAILS.md",
            ROOT / "docs" / "FORK_IT.md",
            ROOT / "docs" / "LIMITS.md",
            ROOT / "docs" / "verify" / "README.md",
            ROOT / "CONTRIBUTING.md",
        ]
        for path in live_documents:
            with self.subTest(path=path.relative_to(ROOT)):
                text = path.read_text(encoding="utf-8")
                self.assertNotIn("108 paper checks", text)
                self.assertNotIn("108 known-answer paper checks", text)
                self.assertNotIn("109 paper checks", text)
                self.assertNotIn("110 paper checks", text)
                self.assertNotIn("109 known-answer paper checks", text)
                self.assertNotIn("110 known-answer paper checks", text)

        readme = (ROOT / "README.md").read_text(encoding="utf-8")
        self.assertIn("110 published known-answer checks", readme)
        self.assertIn("Not 110 paper reproductions", readme)

    def test_suite_explains_evidence_type_and_the_old_79_count(self):
        text = (PAPER_CHECKS / "README.md").read_text(encoding="utf-8")
        self.assertIn("Specification/reference checks", text)
        self.assertIn("Paper-result checks", text)
        self.assertIn("79 is not a count of RFC checks", text)
        self.assertIn("29 is not a count of paper reproductions", text)


class ReceiptFormatTests(unittest.TestCase):
    def test_receipt_format_makes_the_emulator_run_optional(self):
        text = (ROOT / "docs" / "science" / "README.md").read_text(encoding="utf-8")
        self.assertIn("Running the program under ounce-core's engines is optional in a receipt", text)
        self.assertIn("regression evidence only", text)
        self.assertNotIn("on every engine and a real chip", text)


if __name__ == "__main__":
    unittest.main()
