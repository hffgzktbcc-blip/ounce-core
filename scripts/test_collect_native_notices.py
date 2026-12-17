#!/usr/bin/env python3
"""Tests for the input checks of collect_native_notices.py.

Only the checks that run before any host tool (ldd, dpkg-query) is called are
exercised here, so the tests need neither a Debian/Ubuntu host nor an ELF
binary.
"""
import pathlib
import tempfile
import unittest

import collect_native_notices


class CollectNativeNoticesInputChecks(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = pathlib.Path(tmp.name)

    def assert_raised(self, binary, output, needle):
        with self.assertRaises(ValueError) as caught:
            collect_native_notices.collect(binary, output)
        self.assertIn(needle, str(caught.exception))

    def test_existing_output_directory_is_refused(self):
        output = self.root / 'notices'
        output.mkdir()
        binary = self.root / 'build.elf'
        binary.write_bytes(b'\x7fELF\x02\x01\x01\x00')
        self.assert_raised(binary, output, 'fresh native notice directory')

    def test_existing_output_file_is_refused(self):
        output = self.root / 'notices'
        output.write_text('already here\n')
        binary = self.root / 'build.elf'
        binary.write_bytes(b'\x7fELF\x02\x01\x01\x00')
        self.assert_raised(binary, output, 'fresh native notice directory')

    def test_dangling_output_symlink_is_refused(self):
        output = self.root / 'notices'
        output.symlink_to(self.root / 'missing-target')
        self.assertFalse(output.exists())
        self.assertTrue(output.is_symlink())
        binary = self.root / 'build.elf'
        binary.write_bytes(b'\x7fELF\x02\x01\x01\x00')
        self.assert_raised(binary, output, 'fresh native notice directory')

    def test_output_check_runs_before_reading_the_binary(self):
        output = self.root / 'notices'
        output.mkdir()
        binary = self.root / 'does-not-exist.elf'
        self.assert_raised(binary, output, 'fresh native notice directory')

    def test_non_elf_binary_is_refused(self):
        output = self.root / 'fresh-notices'
        binary = self.root / 'not-an-elf'
        binary.write_text('just text\n')
        self.assert_raised(binary, output, 'Linux ELF build')


if __name__ == '__main__':
    unittest.main()
