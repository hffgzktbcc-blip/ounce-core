"""Tests for tools/sail-oracle/compare.py (Arm's Sail model against a chip, word by word)."""
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[1] / "tools" / "sail-oracle" / "compare.py"


def t_line(word="04200000", nzcv="0", fpsr="0", x0="0", v0="0", p0="0000", in_x0="1"):
    inputs = ["0", in_x0] + ["0"] * 30 + ["0"] * 32 + ["P"] + ["0000"] * 16
    outputs = [nzcv, fpsr, x0] + ["0"] * 30 + [v0] + ["0"] * 31 + ["P", p0] + ["0000"] * 15
    return " ".join(["T", word] + inputs + ["=>"] + outputs)


def run(chip, model):
    with tempfile.TemporaryDirectory() as d:
        paths = []
        for name, lines in (("chip", chip), ("model", model)):
            p = Path(d) / name
            p.write_text("\n".join(["H sve_vl=16"] + lines) + "\n")
            paths.append(str(p))
        r = subprocess.run([sys.executable, str(SCRIPT), *paths], capture_output=True, text=True)
    return r.returncode, r.stdout + r.stderr


class Compare(unittest.TestCase):
    def test_identical_and_both_undefined_pass(self):
        lines = [t_line(), "U 04ffffff"]
        code, out = run(lines, lines)
        self.assertEqual(code, 0, out)
        self.assertIn("both ran it, identical: 1", out)
        self.assertIn("both UNDEFINED: 1", out)
        self.assertIn("MISMATCH: 0", out)

    def test_each_output_field_is_reported(self):
        for kw, field in (({"nzcv": "4"}, "NZCV"), ({"fpsr": "8000000"}, "FPSR"), ({"x0": "7"}, "X0"),
                          ({"v0": "f"}, "V0"), ({"p0": "0001"}, "P0")):
            code, out = run([t_line()], [t_line(**kw)])
            self.assertEqual(code, 1, out)
            self.assertIn("MISMATCH: 1", out)
            self.assertIn(f"MISMATCH 04200000: {field} chip=", out)

    def test_undefined_disagreement_fails_both_ways(self):
        for chip, model, text in (([t_line()], ["U 04200000"], "chip ran it, model says UNDEFINED: 1"),
                                  (["U 04200000"], [t_line()], "model ran it, chip says UNDEFINED: 1")):
            code, out = run(chip, model)
            self.assertEqual(code, 1, out)
            self.assertIn(text, out)

    def test_model_without_a_result_is_counted_not_green_on_its_own(self):
        code, out = run([t_line(), "U 04ffffff"], ["K model-assert 04200000", "K model-trap 04ffffff"])
        self.assertEqual(code, 2, out)  # nothing was compared
        self.assertIn("model gave no result: 2 (chip ran 1, chip UNDEFINED 1)", out)

    def test_skipped_by_both_is_counted(self):
        code, out = run([t_line(), "K sve-sp 046251bf"], [t_line(), "K sve-sp 046251bf"])
        self.assertEqual(code, 0, out)
        self.assertIn("not run on either: 1", out)

    def test_different_inputs_or_words_or_lengths_cannot_be_compared(self):
        for chip, model in (([t_line()], [t_line(in_x0="2")]), ([t_line()], [t_line(word="04200001")]),
                            ([t_line(), t_line()], [t_line()]), ([], [])):
            code, out = run(chip, model)
            self.assertEqual(code, 2, out)

    def test_chip_without_sve_cannot_be_compared(self):
        with tempfile.TemporaryDirectory() as d:
            p = Path(d) / "t"
            p.write_text("H sve_vl=32 skip=sve-vl-not-128\n")
            r = subprocess.run([sys.executable, str(SCRIPT), str(p), str(p)], capture_output=True, text=True)
        self.assertEqual(r.returncode, 2, r.stdout + r.stderr)


if __name__ == "__main__":
    unittest.main()
