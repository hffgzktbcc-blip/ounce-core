#!/usr/bin/env python3
"""Build the packaged ounce-core crate, with its optional features, the way a crates.io user gets it.

Workspace builds take the helper crates from crates/, so they cannot see that a published helper version
is older than that source. This packages the crates, unpacks them outside the workspace and builds there:

- a helper version already on crates.io is taken from crates.io, so changed helper source that ounce-core
  depends on needs a version bump;
- a helper version not yet on crates.io is taken from its own packaged copy, which is what will be published.

A helper change that ounce-core still compiles against is not detected. Needs network access to crates.io.
Usage: python3 scripts/check_packaged_features.py
"""
import json
import subprocess
import sys
import tarfile
import tempfile
import urllib.error
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CORE = 'ounce-core'
FEATURES = 'native-jit,nce'


def index_url(name):
    return f'https://index.crates.io/{name[:2]}/{name[2:4]}/{name}'


def is_published(name, version, open_url=urllib.request.urlopen):
    try:
        with open_url(index_url(name), timeout=30) as response:
            lines = response.read().decode('utf-8').splitlines()
    except urllib.error.HTTPError as error:
        if error.code == 404:
            return False
        raise
    return any(json.loads(line)['vers'] == version for line in lines if line)


def patch_section(paths):
    if not paths:
        return ''
    entries = ''.join(f'{name} = {{ path = {json.dumps(str(path))} }}\n' for name, path in sorted(paths.items()))
    return '\n[patch.crates-io]\n' + entries


def drop_lock_entries(lock, names):
    blocks = lock.split('\n\n')
    return '\n\n'.join(block for block in blocks
                       if not any(f'\nname = "{name}"\n' in f'\n{block}\n' for name in names))


def run(args, cwd):
    print('+ ' + ' '.join(str(arg) for arg in args), flush=True)
    subprocess.run(args, cwd=cwd, check=True)


def main():
    metadata = json.loads(subprocess.run(['cargo', 'metadata', '--format-version=1', '--no-deps', '--locked'],
                                         cwd=ROOT, check=True, capture_output=True, text=True).stdout)
    packages = {package['name']: package for package in metadata['packages']}
    helpers = sorted(dep['name'] for dep in packages[CORE]['dependencies'] if dep.get('path'))
    versions = {name: packages[name]['version'] for name in helpers + [CORE]}
    target = Path(metadata['target_directory'])

    unpublished = []
    for name in helpers:
        published = is_published(name, versions[name])
        print(f"{name} {versions[name]}: {'from crates.io' if published else 'not published yet, using the packaged copy'}")
        if not published:
            unpublished.append(name)

    # With every helper published this is the owner's real publish: ounce-core alone, resolved from crates.io.
    # Cargo can only package ounce-core against an unpublished helper when both are packaged together.
    names = (helpers if unpublished else []) + [CORE]
    run(['cargo', 'package', '--locked', '--allow-dirty', '--no-verify']
        + [arg for name in names for arg in ('-p', name)], ROOT)

    with tempfile.TemporaryDirectory(prefix='ounce-packaged-') as temp:
        unpacked = {}
        for name in names:
            stem = f'{name}-{versions[name]}'
            with tarfile.open(target / 'package' / f'{stem}.crate') as archive:
                archive.extractall(temp)
            unpacked[name] = Path(temp) / stem

        build = ['cargo', 'build', '--features', FEATURES, '--target-dir', str(target / 'packaged-check')]
        if unpublished:
            manifest = unpacked[CORE] / 'Cargo.toml'
            patch = patch_section({name: unpacked[name] for name in unpublished})
            manifest.write_text(manifest.read_text(encoding='utf-8') + patch, encoding='utf-8')
            lock = unpacked[CORE] / 'Cargo.lock'
            lock.write_text(drop_lock_entries(lock.read_text(encoding='utf-8'), helpers), encoding='utf-8')
        else:
            build.append('--locked')  # as in `cargo install --locked`
        run(build, unpacked[CORE])

    print(f'packaged {CORE} builds with --features {FEATURES}')


if __name__ == '__main__':
    try:
        main()
    except subprocess.CalledProcessError as error:
        sys.exit(f'packaged-crate check failed: {error}')
