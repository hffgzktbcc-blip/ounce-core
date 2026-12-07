#!/usr/bin/env python3
import io
import unittest
import urllib.error

import check_packaged_features as c


def opener(body=None, status=None):
    def open_url(url, timeout):
        if status:
            raise urllib.error.HTTPError(url, status, 'x', {}, None)
        return io.BytesIO(body)
    return open_url


class PublishedLookup(unittest.TestCase):
    INDEX = b'{"name":"ounce-nce","vers":"0.1.0"}\n'

    def test_published_version_is_found(self):
        self.assertTrue(c.is_published('ounce-nce', '0.1.0', opener(self.INDEX)))

    def test_unlisted_version_is_not_published(self):
        self.assertFalse(c.is_published('ounce-nce', '0.2.0', opener(self.INDEX)))

    def test_unknown_crate_is_not_published(self):
        self.assertFalse(c.is_published('ounce-new', '0.1.0', opener(status=404)))

    def test_registry_error_is_not_read_as_unpublished(self):
        with self.assertRaises(urllib.error.HTTPError):
            c.is_published('ounce-nce', '0.1.0', opener(status=503))

    def test_index_url_uses_the_sparse_layout(self):
        self.assertEqual(c.index_url('ounce-nce'), 'https://index.crates.io/ou/nc/ounce-nce')


class Patch(unittest.TestCase):
    def test_nothing_to_patch_when_every_version_is_published(self):
        self.assertEqual(c.patch_section({}), '')

    def test_unpublished_helpers_are_patched_to_their_packaged_copy(self):
        self.assertEqual(c.patch_section({'ounce-nce': '/tmp/ounce-nce-0.2.0'}),
                         '\n[patch.crates-io]\nounce-nce = { path = "/tmp/ounce-nce-0.2.0" }\n')


class Lockfile(unittest.TestCase):
    LOCK = ('version = 4\n\n'
            '[[package]]\nname = "libc"\nversion = "0.2.1"\nchecksum = "aa"\n\n'
            '[[package]]\nname = "ounce-nce"\nversion = "0.1.0"\nchecksum = "bb"\n\n'
            '[[package]]\nname = "sha2"\nversion = "0.11.3"\n')

    def test_helper_entries_are_dropped_and_other_pins_stay(self):
        # Packaging crates together records the local tarball's checksum, not the registry's.
        out = c.drop_lock_entries(self.LOCK, ['ounce-nce'])
        self.assertNotIn('ounce-nce', out)
        self.assertNotIn('"bb"', out)
        self.assertIn('name = "libc"\nversion = "0.2.1"\nchecksum = "aa"', out)
        self.assertIn('name = "sha2"', out)


if __name__ == '__main__':
    unittest.main()
