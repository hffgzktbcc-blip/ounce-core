"""Checks that scripts/bench/vs_qemu.sh never uses the interpreter as a silent parity reference.

No benchmark, build, compiler or network is needed: --check-reference and the no-reference gate run
before the time/Zig/build steps. The fake `uname` and QEMU_AARCH64 only decide which reference the
script thinks the host has.
"""
import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parent / 'bench' / 'vs_qemu.sh'
BASH = shutil.which('bash')


def _fake_bin(tmp, machine):
    tmp = Path(tmp)
    uname = tmp / 'uname'
    uname.write_text(
        '#!/usr/bin/env bash\n'
        'if [ "$1" = -s ]; then echo Linux\n'
        'elif [ "$1" = -m ]; then echo ' + machine + '\n'
        'elif [ "$1" = -srm ]; then echo "Linux ' + machine + '"\n'
        'else echo unknown; fi\n',
        encoding='utf-8')
    uname.chmod(0o755)
    oc = tmp / 'oc'
    oc.write_text('#!/usr/bin/env bash\nexit 0\n', encoding='utf-8')
    oc.chmod(0o755)
    return tmp, oc


def _run(tmp, oc, args, qemu, zig=None):
    env = dict(os.environ)
    env['PATH'] = str(tmp) + os.pathsep + env.get('PATH', '')
    env['OUNCE_CORE'] = str(oc)
    env['QEMU_AARCH64'] = qemu
    env.pop('ZIG', None)
    if zig is not None:
        env['ZIG'] = zig
    return subprocess.run([BASH, str(SCRIPT), *args], capture_output=True, text=True, env=env, timeout=120)


@unittest.skipUnless(BASH, 'bash is required')
class ReferenceDecisionTests(unittest.TestCase):
    def setUp(self):
        self._dir = tempfile.TemporaryDirectory()
        self.addCleanup(self._dir.cleanup)

    def test_no_reference_prints_self(self):
        tmp, oc = _fake_bin(self._dir.name, 'x86_64')
        r = _run(tmp, oc, ['--check-reference'], qemu='')
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(r.stdout.strip(), 'self')

    def test_aarch64_linux_is_the_native_reference(self):
        tmp, oc = _fake_bin(self._dir.name, 'aarch64')
        r = _run(tmp, oc, ['--check-reference'], qemu='')
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(r.stdout.strip(), 'native')

    def test_qemu_is_the_reference_when_present(self):
        tmp, oc = _fake_bin(self._dir.name, 'x86_64')
        r = _run(tmp, oc, ['--check-reference'], qemu='/fake/qemu-aarch64')
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(r.stdout.strip(), 'qemu')

    def test_no_reference_fails_without_the_flag(self):
        tmp, oc = _fake_bin(self._dir.name, 'x86_64')
        r = _run(tmp, oc, [], qemu='')
        self.assertEqual(r.returncode, 2)
        self.assertIn('self-comparison', r.stderr)
        self.assertIn('--self-comparison', r.stderr)
        self.assertNotIn('running as SELF-COMPARISON', r.stderr)

    def test_flag_allows_the_run_and_labels_it(self):
        tmp, oc = _fake_bin(self._dir.name, 'x86_64')
        r = _run(tmp, oc, ['--self-comparison', '--workloads', 'xxhash'], qemu='',
                 zig='/nonexistent/zig-for-test')
        self.assertIn('running as SELF-COMPARISON', r.stderr)
        self.assertNotIn('Re-run with', r.stderr)


if __name__ == '__main__':
    unittest.main()
