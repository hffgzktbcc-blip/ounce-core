#!/usr/bin/env python3
"""Tests for bench/vs_qemu_report.py: a run with no native/qemu reference is a self-comparison, never green parity."""
import json
import os
import pathlib
import subprocess
import sys
import tempfile
import unittest

BENCH = pathlib.Path(__file__).resolve().parent / 'bench'
sys.path.insert(0, str(BENCH))
import vs_qemu_report  # noqa: E402

MODULE = BENCH / 'vs_qemu_report.py'


def row(workload, engine, sha='aa', rc=0):
    return dict(workload=workload, engine=engine, run=1, wall_ms=10.0, peak_rss_kb=1024,
                stdout_sha256=sha, tier4_fallback=None, exit_code=rc)


class Reference(unittest.TestCase):
    def test_native_wins(self):
        self.assertEqual(vs_qemu_report.reference_engine(['native', 'qemu', 'interpreter']), 'native')

    def test_qemu_when_no_native(self):
        self.assertEqual(vs_qemu_report.reference_engine(['qemu', 'interpreter', 'tier3']), 'qemu')

    def test_interpreter_alone_is_a_self_comparison(self):
        self.assertTrue(vs_qemu_report.is_self_comparison(['interpreter', 'tier3']))
        self.assertFalse(vs_qemu_report.is_self_comparison(['qemu', 'interpreter']))


class Aggregate(unittest.TestCase):
    def test_self_comparison_is_labelled_and_flagged(self):
        rows = [row('w', 'interpreter'), row('w', 'tier3')]
        errors, summary, self_cmp = vs_qemu_report.aggregate(rows, ['interpreter', 'tier3'], ['w'])
        self.assertEqual(errors, [])
        self.assertEqual(self_cmp, ['w'])
        self.assertTrue(summary['w']['_self_comparison'])
        self.assertEqual(summary['w']['tier3']['parity'], 'self-comparison')

    def test_independent_reference_is_identical(self):
        rows = [row('w', 'native'), row('w', 'interpreter')]
        errors, summary, self_cmp = vs_qemu_report.aggregate(rows, ['native', 'interpreter'], ['w'])
        self.assertEqual(errors, [])
        self.assertEqual(self_cmp, [])
        self.assertNotIn('_self_comparison', summary['w'])
        self.assertEqual(summary['w']['interpreter']['parity'], 'identical')

    def test_mismatch_is_a_failure(self):
        rows = [row('w', 'qemu', 'aa'), row('w', 'tier3', 'bb')]
        errors, summary, self_cmp = vs_qemu_report.aggregate(rows, ['qemu', 'tier3'], ['w'])
        self.assertEqual(self_cmp, [])
        self.assertEqual(summary['w']['tier3']['parity'], 'FAILED')
        self.assertIn('stdout sha256 differs', errors[0])

    def test_self_comparison_never_reports_parity_ok(self):
        rows = [row('w', 'interpreter'), row('w', 'tier3')]
        errors, summary, self_cmp = vs_qemu_report.aggregate(rows, ['interpreter', 'tier3'], ['w'])
        doc = dict(workloads=['w'], engines=['interpreter', 'tier3'], summary=summary, errors=errors,
                   self_comparison=bool(self_cmp), self_comparisons=self_cmp, runs=1,
                   metadata=dict(cpu='c', os='o', sha='s', dirty=False, ounce_core='v',
                                 qemu_aarch64='none', zig='z', cc='cc'))
        self.assertIn('SELF-COMPARISON', vs_qemu_report.render_markdown(doc))


class MainExit(unittest.TestCase):
    def run_main(self, rows, engines):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        out = pathlib.Path(tmp.name)
        (out / 'raw').mkdir()
        (out / 'raw/records.tsv').write_text(''.join(
            f'{r["workload"]}\t{r["engine"]}\t{r["run"]}\t1000\t1024\t{r["stdout_sha256"]}\t-\t{r["exit_code"]}\n'
            for r in rows))
        env = dict(os.environ, B_OUT=str(out), B_WORKLOADS=' '.join({r['workload'] for r in rows}),
                   B_ENGINES=' '.join(engines), B_RUNS='1', B_CPU='c', B_OS='o', B_SHA='s', B_DIRTY='false',
                   B_OCV='v', B_QEMUV='none', B_ZIGV='z', B_CCV='cc')
        proc = subprocess.run([sys.executable, str(MODULE)], env=env, capture_output=True, text=True)
        return proc, json.loads((out / 'results.json').read_text())

    def test_self_comparison_exits_non_zero(self):
        proc, doc = self.run_main([row('w', 'interpreter'), row('w', 'tier3')], ['interpreter', 'tier3'])
        self.assertEqual(proc.returncode, 1, proc.stderr)
        self.assertIn('SELF-COMPARISON', proc.stderr)
        self.assertTrue(doc['self_comparison'])
        self.assertEqual(doc['reference_kind'], 'interpreter')
        self.assertFalse(doc['parity_ok'])

    def test_qemu_reference_exits_zero(self):
        proc, doc = self.run_main([row('w', 'qemu'), row('w', 'tier3')], ['qemu', 'tier3'])
        self.assertEqual(proc.returncode, 0, proc.stderr)
        self.assertFalse(doc['self_comparison'])
        self.assertEqual(doc['reference_kind'], 'qemu')
        self.assertTrue(doc['parity_ok'])


if __name__ == '__main__':
    unittest.main()
