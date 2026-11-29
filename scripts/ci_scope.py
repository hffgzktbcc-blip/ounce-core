#!/usr/bin/env python3
"""Classify changed paths for local checks and hosted CI, without network calls."""
import argparse
import json
import subprocess


def classify(paths):
    runtime = False
    for path in paths:
        rust = (path.startswith(('src/', 'crates/', 'tools/macos-launcher/', 'tests/macos/', '.cargo/', 'assets/fonts/'))
                or path in {'Cargo.toml', 'Cargo.lock', 'build.rs', 'rust-toolchain.toml', 'clippy.toml',
                            '.github/workflows/ci.yml', 'scripts/ci_scope.py', 'scripts/build_macos_app.sh'}
                or path.endswith('.rs'))
        # The runtime job measures instruction budgets (#479) and runs the Linux ELF fixtures.
        budgets = path in {'tests/insn-budgets.json', 'scripts/insn_budgets.py'} or path.startswith('tests/linux-elf/')
        runtime |= rust or budgets
    return {'runtime': runtime}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--base', required=True)
    parser.add_argument('--github-output')
    args = parser.parse_args()
    # Fail rather than quietly under-test if the supplied base is unavailable.
    paths = subprocess.check_output(['git', 'diff', '--name-only', '-z', args.base, 'HEAD']).decode().split('\0')[:-1]
    scope = classify(paths)
    print(json.dumps(scope, sort_keys=True))
    if args.github_output:
        with open(args.github_output, 'a') as output:
            output.writelines(f'{key}={str(value).lower()}\n' for key, value in scope.items())


if __name__ == '__main__':
    main()
