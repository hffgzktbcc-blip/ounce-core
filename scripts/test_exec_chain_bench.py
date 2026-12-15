"""scripts/bench/exec_chain_bench.py: pure verdict logic (R1 budget, R2 oracle, controls).

The measurement loop itself needs a built ounce-core, zig and the guest ELFs, so
it is exercised by running the benchmark (see the PR log); these tests pin the
parts that decide PASS/FAIL without any run: budget arithmetic (including the
negative control that a halved baseline must fail), expected-stdout prediction,
stderr-line parsing, and the rule that the interpreter is never a reference.
"""
import importlib.util
import unittest
from pathlib import Path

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


if __name__ == '__main__':
    unittest.main()
