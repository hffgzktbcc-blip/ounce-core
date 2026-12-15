"""scripts/bench/exec_chain_bench.py: pure verdict logic (R1 budget, R2 oracle, controls).

The measurement loop itself needs a built ounce-core, zig and the guest ELFs, so
it is exercised by running the benchmark (see the PR log); these tests pin the
parts that decide PASS/FAIL without any run: budget arithmetic (including the
negative control that a halved baseline must fail), expected-stdout prediction,
stderr-line parsing, and the rule that the interpreter is never a reference.
"""
import contextlib
import hashlib
import importlib.util
import io
import json
import tempfile
import unittest
from pathlib import Path
from unittest import mock

SCRIPT = Path(__file__).resolve().parent / 'bench' / 'exec_chain_bench.py'
spec = importlib.util.spec_from_file_location('exec_chain_bench', SCRIPT)
bench = importlib.util.module_from_spec(spec)
spec.loader.exec_module(bench)


class BudgetTests(unittest.TestCase):
    def test_house_headroom(self):
        self.assertEqual(bench.budget_limit(1_000_000, 2.0), 1_020_000)
        self.assertEqual(bench.budget_limit(866, 2.0), 884)  # tests/insn-budgets.json elf/clock

    def test_zero_budget_is_exact(self):
        self.assertEqual(bench.budget_limit(12345, 0.0), 12345)

    def test_negative_control_halved_baseline_fails(self):
        # A candidate measured against half the true baseline must fail R1.
        self.assertGreater(1_000_000, bench.budget_limit(500_000, 2.0))
        self.assertEqual(bench.percent_delta(1_020_000, 1_000_000), 2.0)


class ExpectedStdoutTests(unittest.TestCase):
    def test_fixed_lines(self):
        self.assertEqual(bench.expected_stdout('fork_wait', {'n': 3}), b'fork-wait ok n=3\n')
        self.assertEqual(bench.expected_stdout('exec_chain', {'steps': 64}),
                         b'exec-chain ok total=64\n')
        self.assertEqual(bench.expected_stdout('vfork_exec', {'n': 7}), b'vfork-exec ok n=7\n')

    def test_spin_sum_replicates_guest(self):
        # spin.c: x ^= x>>12; x ^= x<<25; x ^= x>>27; x += i, seed 0x9e3779b97f4a7c15.
        mask = (1 << 64) - 1
        x = 0x9E3779B97F4A7C15
        self.assertEqual(bench.spin_sum(0), x)
        for i in range(5):
            x ^= x >> 12
            x = (x ^ ((x << 25) & mask)) & mask
            x ^= x >> 27
            x = (x + i) & mask
            self.assertEqual(bench.spin_sum(i + 1), x)
        self.assertEqual(bench.expected_stdout('spin', {'iters': 0}),
                         f'spin ok n=0 sum={0x9E3779B97F4A7C15}\n'.encode())


class ReferenceTests(unittest.TestCase):
    def test_oracle_preference_and_no_interpreter(self):
        self.assertEqual(bench.pick_reference({'qemu', 'native-host'}), 'native-host')
        self.assertEqual(bench.pick_reference({'qemu'}), 'qemu')
        self.assertIsNone(bench.pick_reference(set()))
        self.assertIsNone(bench.pick_reference({'interpreter', 'tier3'}))
        self.assertTrue(bench.is_self_comparison(None))
        self.assertFalse(bench.is_self_comparison('qemu'))


class StderrParseTests(unittest.TestCase):
    def test_exact_tier_line(self):
        line = b'[run-elf] engine=Tier-3 instructions=123456 syscalls=789\n'
        self.assertEqual(bench.parse_runelf_stderr(line), ('Tier-3', '123456', 789))

    def test_native_line_has_no_count(self):
        line = b'[run-elf] engine=Native instructions=n/a syscalls=12\n'
        self.assertEqual(bench.parse_runelf_stderr(line), ('Native', 'n/a', 12))

    def test_missing_or_duplicate_line_is_none(self):
        self.assertIsNone(bench.parse_runelf_stderr(b'nothing here\n'))
        dup = b'[run-elf] engine=Tier-3 instructions=1 syscalls=1\n' * 2
        self.assertIsNone(bench.parse_runelf_stderr(dup))


class UnsupportedTests(unittest.TestCase):
    def test_native_fork_exec_probe_failure_is_unsupported_not_failed(self):
        for workload in ('fork_wait', 'exec_chain', 'vfork_exec'):
            self.assertTrue(bench.native_unsupported('native', workload, probe_succeeded=False))
        self.assertFalse(bench.native_unsupported('native', 'exec_chain', probe_succeeded=True))
        self.assertFalse(bench.native_unsupported('tier3', 'exec_chain', probe_succeeded=False))
        self.assertFalse(bench.native_unsupported('native', 'spin', probe_succeeded=False))


class MainVerdictTests(unittest.TestCase):
    """main() with stubbed engine runs: the two confirmed bugs in #1451.

    No ounce-core build, zig or guest ELF is involved: build_guests and run_one
    are replaced, so only the verdict logic runs.
    """

    @staticmethod
    def _fake_build(elf_cc, workloads, guest_out, root_out):
        guest_out.mkdir(parents=True, exist_ok=True)
        root_out.mkdir(parents=True, exist_ok=True)
        built = {}
        for name in workloads:
            path = guest_out / f'{name}.elf'
            path.write_bytes(b'\x7fELF' + name.encode())
            built[name] = path
        helper = guest_out / 'helper.elf'
        helper.write_bytes(b'helper')
        return built, helper, 'static-pie'

    @staticmethod
    def _sample(engine, workload, rep, insns=1000, syscalls=3):
        return {'workload': workload, 'engine': engine, 'argv': [],
                'wall_seconds': 0.01 + rep, 'cpu_seconds': 0.01,
                'exit_code': 0, 'error': None, 'stdout_sha256': None,
                'insns': insns, 'insns_counted': True, 'syscalls': syscalls,
                'guest_exit_status': 0, 'stop_kind': 'exit', 'silent_fallback': None,
                'stdout': bench.expected_stdout(workload, {'iters': 1}).decode()}

    def _run(self, args, run_one, baseline=None):
        with tempfile.TemporaryDirectory() as tmp:
            tmp = Path(tmp)
            binary = tmp / 'ounce-core'
            binary.write_bytes(b'')
            out = tmp / 'out'
            argv = ['--out', str(out), '--binary', str(binary), '--workloads', 'spin',
                    '--spin', '1', '--repeats', '2', '--warmups', '0', *args]
            if baseline is not None:
                baseline_path = tmp / 'baseline.json'
                baseline_path.write_text(json.dumps(baseline))
                argv += ['--baseline', str(baseline_path)]
            with mock.patch.object(bench, 'find_elf_cc', return_value=['cc']), \
                    mock.patch.object(bench, 'build_guests', self._fake_build), \
                    mock.patch.object(bench, 'run_one', side_effect=run_one), \
                    mock.patch.object(bench.shutil, 'which', return_value=None), \
                    contextlib.redirect_stdout(io.StringIO()) as stdout:
                rc = bench.main(argv)
            results = out / 'results.json'
            return rc, stdout.getvalue(), json.loads(results.read_text()) if results.exists() else None

    def _spin_baseline(self, insns=1000):
        return {'schema': bench.SCHEMA, 'workloads': {'spin': {
            'guest_sha256': hashlib.sha256(b'\x7fELFspin').hexdigest(),
            'params': {'iters': 1}, 'ops': 1, 'insns': insns, 'syscalls': 3,
            'insns_per_op': insns}}}

    def test_varying_exact_count_fails_instead_of_being_dropped(self):
        # Reviewer's repro: Tier-3 varies between repeats. The old code kept only
        # the stable interpreter count for the R1 budget, so a 10x Tier-3 sample
        # passed with "All workloads within R1/R2" and exit 0.
        calls = {}

        def run_one(engine, workload, *rest):
            rep = calls.get(engine, 0)
            calls[engine] = rep + 1
            insns = 10_000 if engine == 'tier3' and rep else 1000
            return self._sample(engine, workload, rep, insns=insns)

        rc, output, _ = self._run(
            ['--engines', 'interpreter,tier3', '--allow-self-comparison'],
            run_one, self._spin_baseline())
        self.assertEqual(rc, 1, output)
        self.assertIn('tier3', output)
        self.assertIn('vary', output)
        self.assertNotIn('All workloads within R1/R2', output)

    def test_arm64_linux_explicit_exact_engines_runs_the_reference(self):
        # On ARM64 Linux native-host is the reference. With --engines
        # interpreter,tier3 the old code selected it but never ran it, so every
        # engine's stdout was compared with None and a clean run failed.
        def run_one(engine, workload, *rest):
            return self._sample(engine, workload, 0)

        with mock.patch.object(bench.platform, 'system', return_value='Linux'), \
                mock.patch.object(bench.platform, 'machine', return_value='aarch64'):
            rc, output, report = self._run(['--engines', 'interpreter,tier3'], run_one)
        self.assertEqual(rc, 0, output)
        self.assertIn('All workloads within R1/R2', output)
        self.assertEqual(report['reference'], 'native-host')
        self.assertIn('native-host', report['workloads']['spin']['engines'])


if __name__ == '__main__':
    unittest.main()
