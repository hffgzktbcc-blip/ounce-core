import hashlib
import shutil
import subprocess
import json
from pathlib import Path
import sys
import tempfile
import unittest

from run_conformance import COUNTS, ROOT, run, validate_trace, verdict


class ConformanceTests(unittest.TestCase):
    def summary(self, **overrides):
        return '\n'.join(f'{k}: {overrides.get(k, v)}' for k, v in COUNTS.items())

    def test_unsupported_zero_exit_is_not_a_pass(self):
        self.assertFalse(verdict(self.summary(**{'emulator unimplemented': 1}), 0)[0])

    def test_missing_duplicate_and_failed_adapter_are_nonpasses(self):
        valid = self.summary()
        self.assertTrue(verdict(valid, 0)[0])
        for stdout, code in [('', 0), (valid + '\nMISMATCH: 0', 0), (valid.replace('MISMATCH: 0', 'MISMATCH: 0\nMISMATCH: 0'), 0), (valid + '\nMISMATCH: -1', 0), (valid, 1)]:
            self.assertFalse(verdict(stdout, code)[0])

    def test_tampering_rejected_before_adapter_runs(self):
        with tempfile.TemporaryDirectory() as tmp:
            suite = Path(tmp)
            (suite / 'case.trace').write_text('changed')
            (suite / 'suite.json').write_text(json.dumps({
                'schema': 'ounce-core/conformance-v1', 'cases': [
                    {'id': 'test', 'path': 'case.trace', 'sha256': '0' * 64}]}))
            with self.assertRaisesRegex(ValueError, 'hash mismatch'):
                run(suite, ['nonexistent-adapter'])

    def test_real_suite_adapter_observations_retained(self):
        # Synthetic adapter tests plumbing only, not emulator correctness.
        result = run(ROOT / 'conformance/arm64-v0.1.0',
                     [sys.executable, '-c', 'print(' + repr(self.summary()) + ')'])
        self.assertTrue(result['passed'])
        self.assertEqual(result['cases'][0]['counts'], COUNTS)

    def test_v020_validates_all_twelve_real_inputs(self):
        result = run(ROOT / 'conformance/arm64-v0.2.0',
                     [sys.executable, '-c', 'print(' + repr(self.summary()) + ')'])
        self.assertTrue(result['passed'])
        self.assertEqual(len(result['cases']), 12)
        self.assertEqual(len({c['id'] for c in result['cases']}), 12)

    def cli(self, *args, adapter=None, root=ROOT):
        # Synthetic adapter tests plumbing only, not emulator correctness.
        adapter = adapter or 'print(' + repr(self.summary()) + ')'
        return subprocess.run(
            [sys.executable, str(root / 'scripts/run_conformance.py'), *args,
             '--', sys.executable, '-c', adapter],
            cwd=root, capture_output=True, text=True)

    def reports(self, directory):
        return {p.name: json.loads(p.read_text()) for p in directory.glob('*.json')}

    def test_cli_default_suite_is_v030(self):
        with tempfile.TemporaryDirectory() as tmp:
            report = Path(tmp) / 'report.json'
            result = self.cli('--report', str(report))
            self.assertEqual(result.returncode, 0, result.stderr)
            data = json.loads(report.read_text())
            self.assertEqual(data['suite_version'], '0.3.0')
            self.assertEqual(len(data['cases']), 12)

    def test_cli_older_suite_stays_selectable(self):
        with tempfile.TemporaryDirectory() as tmp:
            report = Path(tmp) / 'report.json'
            result = self.cli('--suite', 'conformance/arm64-v0.1.0', '--report', str(report))
            self.assertEqual(result.returncode, 0, result.stderr)
            data = json.loads(report.read_text())
            self.assertEqual(data['suite_version'], '0.1.0')
            self.assertEqual(len(data['cases']), 1)

    def test_all_writes_one_report_per_suite_into_a_directory(self):
        with tempfile.TemporaryDirectory() as tmp:
            existing = Path(tmp) / 'existing.json'
            existing.mkdir()
            for target, directory in ((str(existing), existing),
                                      (str(Path(tmp) / 'new'), Path(tmp) / 'new'),
                                      (str(Path(tmp) / 'slash.json') + '/', Path(tmp) / 'slash.json')):
                with self.subTest(target=target):
                    result = self.cli('--all', '--report', target)
                    self.assertEqual(result.returncode, 0, result.stderr)
                    reports = self.reports(directory)
                    self.assertEqual(
                        {n: (r['schema'], r['suite_version'], len(r['cases'])) for n, r in reports.items()},
                        {f'arm64-v{v}.json': ('ounce-core/conformance-result-v1', v, n)
                         for v, n in (('0.1.0', 1), ('0.2.0', 12), ('0.3.0', 12))})
                    self.assertEqual(result.stdout.count('PASS '), 3)

    def test_all_returns_one_when_any_suite_fails_and_still_runs_the_rest(self):
        # Fail only the first suite, so a last-suite-wins exit code would be caught.
        adapter = ('import sys\nif "arm64-v0.1.0" not in sys.argv[-1]: print('
                   + repr(self.summary()) + ')')
        with tempfile.TemporaryDirectory() as tmp:
            result = self.cli('--all', '--report', str(Path(tmp) / 'report.json'), adapter=adapter)
            self.assertEqual(result.returncode, 1, result.stderr)
            reports = self.reports(Path(tmp))
            self.assertEqual(
                {n: r['passed'] for n, r in reports.items()},
                {'report-arm64-v0.1.0.json': False, 'report-arm64-v0.2.0.json': True,
                 'report-arm64-v0.3.0.json': True})
            self.assertEqual([line.split()[0] for line in result.stdout.splitlines()],
                             ['NONPASS', 'PASS', 'PASS'])

    def test_all_preserves_prior_evidence_before_writing_anything(self):
        with tempfile.TemporaryDirectory() as tmp:
            prior = Path(tmp) / 'report-arm64-v0.3.0.json'
            prior.write_text('prior')
            result = self.cli('--all', '--report', str(Path(tmp) / 'report.json'))
            self.assertEqual(result.returncode, 2)
            self.assertIn('report already exists; preserve prior evidence', result.stderr)
            self.assertEqual([p.name for p in Path(tmp).iterdir()], [prior.name])
            self.assertEqual(prior.read_text(), 'prior')

    def test_all_rejects_explicit_suite(self):
        with tempfile.TemporaryDirectory() as tmp:
            # The former and current default paths must be rejected like any other.
            for version in ('0.1.0', '0.3.0'):
                result = self.cli('--all', '--suite', str(ROOT / f'conformance/arm64-v{version}'),
                                  '--report', str(Path(tmp) / 'out'))
                self.assertEqual(result.returncode, 2)
                self.assertIn('not allowed with', result.stderr)
            self.assertEqual(list(Path(tmp).iterdir()), [])

    def test_all_with_no_discovered_suite_is_not_a_pass(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / 'scripts').mkdir()
            shutil.copy(ROOT / 'scripts/run_conformance.py', root / 'scripts')
            (root / 'conformance/arm64-v9.9.9').mkdir(parents=True)  # no suite.json
            result = self.cli('--all', '--report', str(root / 'out'), root=root)
            self.assertEqual(result.returncode, 2)
            self.assertIn('no suites found', result.stderr)

    def test_trace_shape_and_register_bounds(self):
        trace = (ROOT / 'conformance/arm64-v0.2.0/cases/default-nan-mul2d.trace').read_bytes()
        for invalid in (trace + trace, b'U ' + trace[2:]):
            with self.assertRaises(ValueError):
                validate_trace(invalid, '6e62dc20')
        fields = trace.decode().split()
        for index, value in ((2, '10'), (3, '10000000000000000'), (34, '1' + '0' * 32), (68, '100000000')):
            changed = fields.copy()
            changed[index] = value
            with self.assertRaisesRegex(ValueError, 'invalid register'):
                validate_trace(' '.join(changed).encode(), '6e62dc20')

    def test_v020_cli_rejects_tampering_before_execution(self):
        for rehash in (False, True):
            with self.subTest(rehash=rehash), tempfile.TemporaryDirectory() as tmp:
                suite = Path(tmp) / 'suite'
                shutil.copytree(ROOT / 'conformance/arm64-v0.2.0', suite)
                manifest = json.loads((suite / 'suite.json').read_text())
                case = manifest['cases'][-1]
                trace = suite / case['path']
                trace.write_text(trace.read_text().replace(case['word'], 'd503201f', 1))
                if rehash:
                    case['sha256'] = hashlib.sha256(trace.read_bytes()).hexdigest()
                    (suite / 'suite.json').write_text(json.dumps(manifest))
                report = Path(tmp) / 'report.json'
                result = subprocess.run(
                    [sys.executable, str(ROOT / 'scripts/run_conformance.py'),
                     '--suite', str(suite), '--report', str(report), '--', 'nonexistent-adapter'],
                    capture_output=True, text=True)
                self.assertEqual(result.returncode, 2)
                self.assertIn('word differs' if rehash else 'hash mismatch', result.stderr)
                self.assertFalse(report.exists())

    def test_v030_validates_all_twelve_non_default_fpcr_inputs(self):
        result = run(ROOT / 'conformance/arm64-v0.3.0',
                     [sys.executable, '-c', 'print(' + repr(self.summary()) + ')'])
        self.assertTrue(result['passed'])
        self.assertEqual(result['suite_version'], '0.3.0')
        self.assertEqual(len(result['cases']), 12)
        fpcrs = {c['fpcr'] for c in result['cases']}
        # Covers RMode (RP/RM/RZ), FZ, DN, FZ+DN, FZ+DN+RZ, FZ16, and FZ+DN+FZ16+RZ
        for required in ('00400000', '00800000', '00c00000', '01000000', '02000000',
                         '03000000', '03c00000', '00080000', '03c80000'):
            self.assertIn(required, fpcrs)

    def test_tf_fpcr_validation_and_mismatch_rejection(self):
        manifest = json.loads((ROOT / 'conformance/arm64-v0.3.0/suite.json').read_text())
        case = manifest['cases'][0]
        trace = (ROOT / 'conformance/arm64-v0.3.0' / case['path']).read_bytes()
        self.assertEqual(validate_trace(trace, case['word'], case['fpcr']), case['fpcr'])
        # Missing manifest fpcr on a TF trace is rejected
        with self.assertRaisesRegex(ValueError, 'requires manifest fpcr'):
            validate_trace(trace, case['word'])
        # Mismatched manifest fpcr is rejected
        with self.assertRaisesRegex(ValueError, 'FPCR differs'):
            validate_trace(trace, case['word'], '00000001')
        # Zero FPCR in a TF trace is rejected
        fields = trace.decode().split()
        fields[1] = '0'
        with self.assertRaisesRegex(ValueError, 'non-zero FPCR'):
            validate_trace(' '.join(fields).encode(), case['word'], '00000000')
        # Out-of-range FPCR (>32-bit) is rejected
        fields[1] = '100000000'
        with self.assertRaisesRegex(ValueError, 'invalid FPCR'):
            validate_trace(' '.join(fields).encode(), case['word'], case['fpcr'])

    def test_v030_cli_rejects_fpcr_tampering_even_after_rehash(self):
        with tempfile.TemporaryDirectory() as tmp:
            suite = Path(tmp) / 'suite'
            shutil.copytree(ROOT / 'conformance/arm64-v0.3.0', suite)
            manifest = json.loads((suite / 'suite.json').read_text())
            case = manifest['cases'][0]
            trace = suite / case['path']
            fields = trace.read_text().split()
            fields[1] = '1'
            trace.write_text(' '.join(fields) + '\n')
            case['sha256'] = hashlib.sha256(trace.read_bytes()).hexdigest()
            (suite / 'suite.json').write_text(json.dumps(manifest))
            report = Path(tmp) / 'report.json'
            result = subprocess.run(
                [sys.executable, str(ROOT / 'scripts/run_conformance.py'),
                 '--suite', str(suite), '--report', str(report), '--', 'nonexistent-adapter'],
                capture_output=True, text=True)
            self.assertEqual(result.returncode, 2)
            self.assertIn('FPCR differs', result.stderr)
            self.assertFalse(report.exists())


if __name__ == '__main__':
    unittest.main()
