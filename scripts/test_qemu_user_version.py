"""scripts/qemu_user_version.py: the qemu-user version record is read, matched, enforced and updated."""
import contextlib
import io
import os
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import qemu_user_version  # noqa: E402

OS_RELEASE = 'NAME="Ubuntu"\nID=ubuntu\nVERSION_ID="24.04"\n'
QEMU_8 = 'QEMU emulator version 8.2.2 (Debian 1:8.2.2+ds-0ubuntu1.18)\nCopyright (c) 2003-2023 Fabrice Bellard\n'
QEMU_10 = 'qemu-aarch64 version 10.2.1 (Debian 1:10.2.1+ds-1ubuntu3.3)\n'


class ParseVersion(unittest.TestCase):
    def test_old_style_first_line(self):
        self.assertEqual(qemu_user_version.parse_version(QEMU_8), ('8.2.2', QEMU_8.splitlines()[0]))

    def test_new_style_first_line(self):
        self.assertEqual(qemu_user_version.parse_version(QEMU_10), ('10.2.1', QEMU_10.splitlines()[0]))

    def test_empty_or_unparsable(self):
        self.assertEqual(qemu_user_version.parse_version(''), (None, ''))
        self.assertEqual(qemu_user_version.parse_version('command not found\n'), (None, 'command not found'))


class HostKey(unittest.TestCase):
    def test_distro_and_release(self):
        self.assertEqual(qemu_user_version.host_key(OS_RELEASE), 'ubuntu-24.04')

    def test_missing_fields(self):
        self.assertIsNone(qemu_user_version.host_key('ID=ubuntu\n'))
        self.assertIsNone(qemu_user_version.host_key(''))


class Records(unittest.TestCase):
    def test_comments_and_blanks_are_ignored(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / 'record.txt'
            path.write_text('# note\nubuntu-24.04 8.2.2\n\nubuntu-26.04 10.2.1  # trailing\n')
            self.assertEqual(qemu_user_version.read_records(path), {'ubuntu-24.04': '8.2.2', 'ubuntu-26.04': '10.2.1'})

    def test_a_missing_file_is_an_empty_record(self):
        self.assertEqual(qemu_user_version.read_records(Path('/nonexistent/record.txt')), {})

    def test_problems(self):
        records = {'ubuntu-24.04': '8.2.2'}
        self.assertEqual(qemu_user_version.problems(records, 'ubuntu-24.04', '8.2.2'), [])
        self.assertIn('running 10.2.1', qemu_user_version.problems(records, 'ubuntu-24.04', '10.2.1')[0])
        self.assertIn('is not recorded', qemu_user_version.problems(records, 'ubuntu-26.04', '10.2.1')[0])
        self.assertIn('cannot be recorded', qemu_user_version.problems(records, None, '8.2.2')[0])
        self.assertIn('could not read a version', qemu_user_version.problems(records, 'ubuntu-24.04', None)[0])


class Main(unittest.TestCase):
    def run_main(self, argv, record='ubuntu-24.04 8.2.2\n'):
        with tempfile.TemporaryDirectory() as tmp:
            record_file = Path(tmp) / 'record.txt'
            record_file.write_text(record)
            os_release = Path(tmp) / 'os-release'
            os_release.write_text(OS_RELEASE)
            summary = Path(tmp) / 'summary.md'
            out, err = io.StringIO(), io.StringIO()
            env = {'GITHUB_STEP_SUMMARY': str(summary)}
            with mock.patch.dict(os.environ, env), contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
                rc = qemu_user_version.main(argv + ['--record-file', str(record_file), '--os-release', str(os_release)])
            return rc, out.getvalue(), err.getvalue(), record_file.read_text(), summary.read_text() if summary.exists() else ''

    def test_a_matching_version_passes_and_is_summarised(self):
        rc, out, err, _, summary = self.run_main(['--command', f'printf %s {QEMU_8!r}'])
        self.assertEqual((rc, err), (0, ''))
        self.assertIn('QEMU emulator version 8.2.2', out)
        self.assertIn('recorded 8.2.2', summary)

    def test_a_different_version_fails(self):
        rc, _, err, _, _ = self.run_main(['--command', f'printf %s {QEMU_10!r}'])
        self.assertEqual(rc, 1)
        self.assertIn('recorded qemu 8.2.2, running 10.2.1', err)

    def test_a_missing_qemu_fails(self):
        rc, _, err, _, _ = self.run_main(['--command', 'qemu-aarch64-does-not-exist --version'])
        self.assertEqual(rc, 1)
        self.assertIn('could not read a version', err)

    def test_record_updates_the_hosts_line(self):
        rc, out, _, record, _ = self.run_main(['--record', '--command', f'printf %s {QEMU_10!r}'])
        self.assertEqual(rc, 0)
        self.assertEqual(record, 'ubuntu-24.04 10.2.1\n')


if __name__ == '__main__':
    unittest.main()
