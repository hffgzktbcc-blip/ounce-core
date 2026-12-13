"""vs_qemu.sh must not silently use the interpreter as its parity reference.

When no native AArch64 or qemu-aarch64 oracle is available the interpreter is the only
reference, so a matching stdout is self-comparison (regression evidence only). The report
must label that run as self-comparison rather than present it as an independent benchmark.
This runs the report generator embedded in the shipped script against synthetic records.
"""
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parent / 'bench' / 'vs_qemu.sh'


def _report_source():
    lines = SCRIPT.read_text().splitlines()
    for start, line in enumerate(lines):
        if "<<'PY'" in line:
            body = []
            for nxt in lines[start + 1:]:
                if nxt.strip() == 'PY':
                    return '\n'.join(body)
                body.append(nxt)
    raise AssertionError('could not find the embedded report generator in vs_qemu.sh')


def _row(workload, engine, run, sha, rc=0):
    # columns: workload engine run microseconds peak_rss_kb stdout_sha256 tier4_fallback exit_code
    return [workload, engine, str(run), '3000', '100', sha, '-', str(rc)]


def _run_report(rows, engines, workloads, runs='2'):
    src = _report_source()
    out = tempfile.mkdtemp(prefix='vs-qemu-test-')
    raw = Path(out) / 'raw'
    raw.mkdir()
    (raw / 'records.tsv').write_text(''.join('\t'.join(r) + '\n' for r in rows))
    env = dict(os.environ)
    env.update(
        B_OUT=out, B_RUNS=runs, B_CPU='testcpu', B_OS='testos', B_SHA='deadbeef',
        B_DIRTY='false', B_OCV='test', B_QEMUV='none', B_ZIGV='test', B_CCV='test',
        B_WORKLOADS=' '.join(workloads), B_ENGINES=' '.join(engines),
    )
    script = Path(out) / 'report.py'
    script.write_text(src)
    proc = subprocess.run([sys.executable, '-I', str(script)], env=env, capture_output=True, text=True)
    results = json.loads((Path(out) / 'results.json').read_text())
    md = (Path(out) / 'RESULTS.md').read_text()
    return proc.returncode, results, md, proc.stderr


class VsQemuParityTests(unittest.TestCase):
    def _rows(self, workload, engines, shas):
        return [_row(workload, e, n, shas[e]) for e in engines for n in (1, 2)]

    def test_independent_reference_is_labelled_independent(self):
        engines = ['native', 'qemu', 'interpreter', 'tier3']
        rows = self._rows('lz4', engines, {e: 'aaaa' for e in engines})
        rc, results, md, err = _run_report(rows, engines, ['lz4'])
        self.assertEqual(rc, 0, err)
        self.assertTrue(results['independent_reference'])
        self.assertEqual(results['reference_kind'], 'independent')
        self.assertTrue(results['parity_ok'])
        self.assertNotIn('Self-comparison', md)
        self.assertIn('Reference per workload: native, else qemu-aarch64.', md)

    def test_no_oracle_is_labelled_self_comparison(self):
        engines = ['interpreter', 'tier3']
        rows = self._rows('lz4', engines, {'interpreter': 'aaaa', 'tier3': 'bbbb'})
        rc, results, md, err = _run_report(rows, engines, ['lz4'])
        self.assertEqual(rc, 1)
        self.assertFalse(results['independent_reference'])
        self.assertEqual(results['reference_kind'], 'self-comparison')
        self.assertFalse(results['parity_ok'])
        self.assertIn('Self-comparison run', md)
        self.assertIn('SELF-COMPARISON', md)
        self.assertIn('not an independent benchmark', md)
        self.assertNotIn('Reference per workload: native, else qemu-aarch64.', md)
        self.assertIn('PARITY FAILURE', err)

    def test_matching_engines_without_oracle_are_still_self_comparison(self):
        engines = ['interpreter', 'tier3']
        rows = self._rows('lz4', engines, {e: 'aaaa' for e in engines})
        rc, results, md, err = _run_report(rows, engines, ['lz4'])
        self.assertEqual(rc, 0, err)
        self.assertTrue(results['parity_ok'])
        self.assertFalse(results['independent_reference'])
        self.assertEqual(results['reference_kind'], 'self-comparison')
        self.assertIn('Self-comparison run', md)


if __name__ == '__main__':
    unittest.main()
