"""An output match alone must never certify an ELF execution."""
import argparse
import json
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import verify_linux_elf
from verify_linux_elf import (
    checks_failed,
    diverge_verdict,
    execution_verdict,
    native_host_supported,
    native_refusal,
    normalize_elf_build_flags,
    normalize_host_build_flags,
    opt_flags,
    parse_opt_matrix,
    qemu_command,
    uses_qemu_reference,
)


class ExecutionVerdictTests(unittest.TestCase):
    def test_aarch64_reference_requires_qemu_only_on_other_architectures(self):
        h = {'elf_reference': 'aarch64'}
        for machine in ('arm64', 'aarch64', 'ARM64'):
            self.assertFalse(uses_qemu_reference(h, machine))
        for machine in ('x86_64', 'AMD64', 'riscv64'):
            self.assertTrue(uses_qemu_reference(h, machine))
        self.assertTrue(uses_qemu_reference({'elf_reference': 'qemu'}, 'arm64'))
        self.assertFalse(uses_qemu_reference({}, 'x86_64'))

    def test_qemu_command_adds_the_harness_qemu_args(self):
        self.assertEqual(qemu_command('qemu-aarch64', {}, 'x.elf'), ['qemu-aarch64', 'x.elf'])
        h = {'qemu_args': '-cpu max,sve128=on'}
        self.assertEqual(qemu_command('qemu-aarch64', h, 'x.elf'), ['qemu-aarch64', '-cpu', 'max,sve128=on', 'x.elf'])

    def test_matching_output_with_guest_failure_is_not_a_pass(self):
        self.assertEqual(execution_verdict(b'fails=0\n', b'fails=0\n', 71,
                                          '[run-elf] engine=Tier-3 instructions=10 syscalls=1', 'tier3'),
                         'execution-failed')

    def test_tier4_fallback_is_not_native_jit_evidence(self):
        self.assertEqual(execution_verdict(b'ok', b'ok', 0,
                                          '[run-elf] engine=Tier-3 instructions=10 syscalls=1', 'tier4'),
                         'engine-not-confirmed')

    def test_missing_execution_summary_is_not_a_pass(self):
        self.assertEqual(execution_verdict(b'ok', b'ok', 0, '', 'tier3'), 'engine-not-confirmed')

    def test_different_output_is_reported(self):
        self.assertEqual(execution_verdict(b'correct', b'wrong', 0,
                                          '[run-elf] engine=Tier-3 instructions=10 syscalls=1', 'tier3'),
                         'different')

    def test_interpreter_identity_is_required(self):
        self.assertEqual(execution_verdict(b'ok', b'ok', 0,
                                          '[run-elf] engine=Interpreter instructions=10 syscalls=1', 'interpreter'),
                         'identical')
        self.assertEqual(execution_verdict(b'ok', b'ok', 0,
                                          '[run-elf] engine=Tier-3 instructions=10 syscalls=1', 'interpreter'),
                         'engine-not-confirmed')

    def test_matching_successful_requested_engine_passes(self):
        self.assertEqual(execution_verdict(b'ok', b'ok', 0,
                                          '[run-elf] engine=Tier-4 instructions=10 syscalls=1', 'tier4'),
                         'identical')


NATIVE_OK = '[run-elf] engine=Native instructions=n/a syscalls=7'


class NativeVerdictTests(unittest.TestCase):
    def test_na_summary_is_accepted_only_for_native(self):
        self.assertEqual(execution_verdict(b'ok', b'ok', 0, NATIVE_OK, 'native'), 'identical')
        for engine in ('interpreter', 'tier3', 'tier4'):
            self.assertEqual(execution_verdict(b'ok', b'ok', 0,
                                              '[run-elf] engine=Interpreter instructions=n/a syscalls=1', engine),
                             'engine-not-confirmed')

    def test_native_needs_the_native_summary(self):
        self.assertEqual(execution_verdict(b'ok', b'ok', 0, '', 'native'), 'engine-not-confirmed')
        for line in ('[run-elf] engine=Interpreter instructions=10 syscalls=1',
                     '[run-elf] engine=Interpreter instructions=n/a syscalls=1',
                     '[run-elf] engine=Native instructions=10 syscalls=1'):
            self.assertEqual(execution_verdict(b'ok', b'ok', 0, line, 'native'), 'engine-not-confirmed')

    def test_native_output_difference_still_fails(self):
        self.assertEqual(execution_verdict(b'right', b'wrong', 0, NATIVE_OK, 'native'), 'different')

    def test_known_refusals_are_skipped_unsupported(self):
        for msg in ('run-elf: DIAGNOSIS: unimplemented Linux syscall 220 (clone); args x0..x5 = 0x0 at pc=0x1000',
                    'run-elf: DIAGNOSIS: delivery of signal 6 to a guest handler (tgkill) at pc=0x4000',
                    'run-elf: DIAGNOSIS: dynamically linked: its program interpreter /lib/ld.so must come from --root=DIR'):
            self.assertEqual(execution_verdict(b'ok', b'', 70, f'[run-elf] engine=Native instructions=n/a syscalls=2\n{msg}\n', 'native'),
                             'skipped-unsupported', msg)
            self.assertIsNotNone(native_refusal(msg))

    def test_native_faults_stalls_and_bare_failures_still_fail(self):
        for rc, msg in ((71, 'run-elf: DIAGNOSIS: guest faulted with signal 11 at pc=0x1000, address 0x0'),
                        (73, 'run-elf: DIAGNOSIS: guest made no syscall for 5000 ms (pc=0x1000); stopped it as a spin loop'),
                        (72, 'run-elf: DIAGNOSIS: --cpu=native needs a build with --features nce'),
                        (1, '')):
            self.assertEqual(execution_verdict(b'ok', b'ok', rc, msg, 'native'), 'execution-failed', msg)

    def test_other_engines_never_skip(self):
        self.assertEqual(execution_verdict(b'ok', b'', 70, 'unimplemented Linux syscall 1', 'tier3'), 'execution-failed')

    def test_skips_are_neither_pass_nor_failure(self):
        self.assertFalse(checks_failed({'interpreter': 'identical', 'native': 'skipped-host'}))
        self.assertFalse(checks_failed({'interpreter': 'identical', 'native': 'skipped-unsupported'}))
        self.assertTrue(checks_failed({'interpreter': 'identical', 'native': 'different'}))
        self.assertTrue(checks_failed({'interpreter': 'different', 'native': 'skipped-host'}))
        self.assertTrue(checks_failed({'native': 'execution-failed'}))

    def test_native_host_is_aarch64_linux_only(self):
        self.assertTrue(native_host_supported('Linux', 'aarch64'))
        self.assertTrue(native_host_supported('Linux', 'arm64'))
        self.assertFalse(native_host_supported('Linux', 'x86_64'))
        self.assertFalse(native_host_supported('Darwin', 'arm64'))
        self.assertFalse(native_host_supported('Windows', 'ARM64'))


class ReferenceSelectionTests(unittest.TestCase):
    """Which program output the engines are compared with, with compilers and programs stubbed."""

    HOST = b'host build output\n'
    ELF = b'exact ELF output\n'

    def run_harness(self, policy, system, machine, engine_out, elf_rc=0, qemu_out=None):
        real_run = subprocess.run

        def fake_run(argv, *args, **kwargs):
            argv = [str(x) for x in argv]
            if argv[0] == 'git':
                return real_run(argv, *args, **kwargs)
            out, err, rc = b'', b'', 0
            if argv[0] in ('hostcc', 'elfcc'):
                if '-o' in argv:
                    (Path(kwargs['cwd']) / argv[argv.index('-o') + 1]).write_bytes(b'binary')
            elif argv[0].endswith('host-ref.exe'):
                out = self.HOST
            elif argv[0].endswith('kissfft.elf'):
                out, rc = self.ELF, elf_rc
            elif argv[0] == 'qemu':
                out = qemu_out
            else:
                out, err = engine_out, b'[run-elf] engine=Tier-3 instructions=1 syscalls=1\n'
            return subprocess.CompletedProcess(argv, rc, out, err)

        harness = {'dir': 'kissfft-harness', 'files': ['kfft_cases.c'], 'host_main': 'host/host_main.c'}
        if policy:
            harness['elf_reference'] = policy
        args = argparse.Namespace(harness='kissfft', engines=['tier3'], diverge=False, seconds=30, budget=100,
                                  qemu='qemu' if qemu_out is not None else None, upstream_dir=None)
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp) / 'work'
            work.mkdir()
            ounce = Path(tmp) / 'ounce-core'
            ounce.write_bytes(b'runtime')
            with mock.patch.object(verify_linux_elf.subprocess, 'run', fake_run), \
                    mock.patch.object(verify_linux_elf.platform, 'system', return_value=system), \
                    mock.patch.object(verify_linux_elf.platform, 'machine', return_value=machine):
                return verify_linux_elf.run_single_opt(args, harness, [['hostcc'], ['elfcc']], ounce, work, 'O1')

    def test_aarch64_policy_on_arm64_linux_compares_engines_with_the_exact_elf(self):
        report = self.run_harness('aarch64', 'Linux', 'aarch64', engine_out=self.ELF)
        self.assertIsNone(report.get('error'))
        self.assertEqual(report['reference'], 'elf-direct')
        self.assertEqual(report['checks'], {'tier3': 'identical'})
        self.assertFalse(report['failed'])
        names = [s['name'] for s in report['steps']]
        self.assertIn('elf-direct-run', names)
        self.assertNotIn('host-run', names)

    def test_engine_matching_only_the_host_build_fails_on_arm64_linux(self):
        report = self.run_harness('aarch64', 'Linux', 'aarch64', engine_out=self.HOST)
        self.assertEqual(report['checks'], {'tier3': 'different'})
        self.assertTrue(report['failed'])

    def test_qemu_is_compared_with_the_exact_elf_output(self):
        report = self.run_harness('aarch64', 'Linux', 'aarch64', engine_out=self.ELF, qemu_out=self.ELF)
        self.assertEqual(report['checks'], {'qemu-vs-elf-direct': 'identical', 'tier3': 'identical'})
        report = self.run_harness('aarch64', 'Linux', 'aarch64', engine_out=self.ELF, qemu_out=self.HOST)
        self.assertEqual(report['checks']['qemu-vs-elf-direct'], 'different')
        self.assertTrue(report['failed'])

    def test_elf_that_fails_on_hardware_is_an_error_not_a_pass(self):
        report = self.run_harness('aarch64', 'Linux', 'aarch64', engine_out=self.ELF, elf_rc=-4)
        self.assertIn('elf-direct-run', report['error'])
        self.assertTrue(report['failed'])
        self.assertEqual(report['checks'], {})

    def test_other_policies_and_hosts_keep_the_host_build_reference(self):
        for policy, system, machine in ((None, 'Linux', 'aarch64'), ('aarch64', 'Darwin', 'arm64')):
            report = self.run_harness(policy, system, machine, engine_out=self.HOST, qemu_out=self.HOST)
            self.assertEqual(report['checks'], {'qemu-vs-host': 'identical', 'tier3': 'identical'})
            self.assertNotIn('reference', report)
            names = [s['name'] for s in report['steps']]
            self.assertIn('host-run', names)
            self.assertNotIn('elf-direct-run', names)


class OptMatrixTests(unittest.TestCase):
    def test_opt_flags_mapping_and_apple_m1_isolation(self):
        self.assertEqual(opt_flags('O1'), (['-O1'], ['-O1']))
        self.assertEqual(opt_flags('O2'), (['-O2'], ['-O2']))
        self.assertEqual(opt_flags('O3'), (['-O3'], ['-O3']))
        host_fl, elf_fl = opt_flags('O3_M1')
        self.assertEqual(host_fl, ['-O3'])
        self.assertEqual(elf_fl, ['-O3', '-mcpu=apple_m1'])
        self.assertNotIn('-mcpu=apple_m1', host_fl)
        with self.assertRaises(ValueError):
            opt_flags('Os')

    def test_parse_opt_matrix_single_multi_and_invalid(self):
        self.assertEqual(parse_opt_matrix('O1', None), ['O1'])
        self.assertEqual(parse_opt_matrix('O2', None), ['O2'])
        self.assertEqual(parse_opt_matrix('O1', 'O1, O2, O3_M1, O2'), ['O1', 'O2', 'O3_M1'])
        with self.assertRaises(ValueError):
            parse_opt_matrix('O1', '')
        with self.assertRaises(ValueError):
            parse_opt_matrix('O1', 'O1,O9')
        with self.assertRaises(ValueError):
            parse_opt_matrix('O9', None)

    def test_normalize_elf_build_flags_adapts_crypto_march(self):
        self.assertEqual(
            normalize_elf_build_flags(['-march=armv8-a+crypto', '-DPMULL_LIB'], ['-O2']),
            ['-mcpu=generic+crypto', '-DPMULL_LIB'],
        )
        self.assertEqual(
            normalize_elf_build_flags(['-march=armv8-a+crypto', '-DPMULL_LIB'], ['-O3', '-mcpu=apple_m1']),
            ['-DPMULL_LIB'],
        )

    def test_normalize_host_build_flags_only_rewrites_zig_on_aarch64(self):
        flags = ['-march=armv8-a+crypto', '-DPMULL_LIB']
        zig = ['python3', '-m', 'ziglang', 'cc']
        for machine in ('aarch64', 'arm64'):
            self.assertEqual(normalize_host_build_flags(flags, ['-O1'], zig, machine),
                             ['-mcpu=generic+crypto', '-DPMULL_LIB'])
        self.assertEqual(normalize_host_build_flags(flags, ['-O1'], ['/opt/zig/zig', 'cc'], 'aarch64'),
                         ['-mcpu=generic+crypto', '-DPMULL_LIB'])
        # gcc/clang accept -march=armv8-a+crypto; x86-64 hosts keep the manifest flags too
        self.assertEqual(normalize_host_build_flags(flags, ['-O1'], ['cc'], 'aarch64'), flags)
        self.assertEqual(normalize_host_build_flags(flags, ['-O1'], zig, 'x86_64'), flags)


class DivergeVerdictTests(unittest.TestCase):
    def _ok_report(self):
        return {
            'mode': 'elf',
            'checked': 2,
            'mismatched': 0,
            'mismatches': [],
            'engines': [
                {'engine': 'interpreter', 'exit_code': 0, 'stop': 'exited'},
                {'engine': 'Tier-3', 'exit_code': 0, 'stop': 'exited'},
                {'engine': 'Tier-4', 'exit_code': 0, 'stop': 'exited'},
            ],
            'not_checked': [],
        }

    def test_all_engines_identical_passes(self):
        self.assertEqual(diverge_verdict(0, self._ok_report()), 'identical')
        self.assertEqual(diverge_verdict(0, json.dumps(self._ok_report())), 'identical')

    def test_mismatch_returns_different(self):
        rep = self._ok_report()
        rep['mismatched'] = 1
        rep['mismatches'] = [{'kind': 'stdout'}]
        self.assertEqual(diverge_verdict(1, rep), 'different')
        self.assertEqual(diverge_verdict(0, rep), 'different')
        self.assertEqual(diverge_verdict(1, self._ok_report()), 'different')

    def test_missing_tier4_is_not_confirmed(self):
        rep = self._ok_report()
        rep['checked'] = 1
        rep['engines'] = [e for e in rep['engines'] if e['engine'] != 'Tier-4']
        rep['not_checked'] = [{'engine': 'Tier-4', 'reason': 'skipped'}]
        self.assertEqual(diverge_verdict(0, rep), 'engine-not-confirmed')

    def test_agreeing_on_guest_fault_or_budget_is_execution_failed(self):
        rep = self._ok_report()
        for e in rep['engines']:
            e['exit_code'] = 73
            e['stop'] = 'budget'
        self.assertEqual(diverge_verdict(0, rep), 'execution-failed')

    def test_missing_report_or_error_exit(self):
        self.assertEqual(diverge_verdict(2, None), 'execution-failed')
        self.assertEqual(diverge_verdict(2, 'not json'), 'execution-failed')
        self.assertEqual(diverge_verdict(0, None), 'engine-not-confirmed')


if __name__ == '__main__':
    unittest.main()
