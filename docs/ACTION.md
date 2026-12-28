# Ounce-Core ARM64 Check: a GitHub Action

`action.yml` at the root of this repository is a reusable GitHub Action. It installs a published Ounce-Core release, runs your bounded AArch64 Linux programs (static, PIE, or dynamically linked) on the Ounce-Core engines, and fails the job when they disagree or do not finish. It writes an [`ounce.run.v1` report](OUNCE_RUN_V1_SCHEMA.md) (or a `diverge` report) per program and a job summary. `--root` works in both modes (from v1.1.0); with it, `diverge` skips the native host comparison.

**Status (21 December 2026):** the action ships in v0.13.0 and later. Pin `uses: hffgzktbcc-blip/ounce-core@v1.2.0`, the newest release (published 21 December 2026). The owner listed it on the GitHub Marketplace as [**Ounce-Core ARM64 Check**](https://github.com/marketplace/actions/ounce-core-arm64-check) on 1 December 2026.

## What a pass means

A pass means the engines (interpreter, Tier-3 and, when available, Tier-4) produced the same exit status, output and stop reason for the inputs you gave them. On an `ubuntu-24.04-arm` runner, `diverge` also runs the program natively and compares that too. A pass is evidence for those inputs. It is not proof that your program is correct on real ARM64 hardware, and Ounce-Core runs bounded AArch64 Linux programs, not arbitrary Linux applications. Read [LIMITS.md](LIMITS.md) first, in particular [what the Linux ELF runner supports](LIMITS.md#known-gaps-in-what-the-linux-elf-runner-and-cpu-models-execute): static, PIE and dynamically linked programs (a dynamic program needs `--root` for its interpreter and libraries, so check it with `mode: run`); threads run one at a time; limited, unadvertised 128-bit SVE; no full SVE/SVE2; no SME or MTE. No outside developer has independently reproduced the project's published results yet.

## Use it

```yaml
name: ARM64
on: [pull_request]

permissions:
  contents: read

jobs:
  arm64:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4          # pin to a full commit SHA in your own workflows
      - name: Build a static AArch64 Linux program
        run: ./build-aarch64.sh            # produces build/myprog
      - name: Compare Ounce-Core's engines on it
        uses: hffgzktbcc-blip/ounce-core@v1.2.0
        with:
          programs: build/myprog
          version: v1.2.0                  # pin the Ounce-Core release for repeatable CI
```

The simplest input is a static AArch64 Linux ELF (`-static`; `-no-pie` is the well-tested layout). `run-elf` also loads a PIE, and a dynamically linked musl program when you pass `--root` (`mode: run` with `extra-args: --root rootfs`) so the interpreter and shared libraries are visible. It does not refuse a PIE with status 72. The [`cargo test` section of the Quick Start](QUICKSTART.md#cargo-test-for-aarch64-linux-musl-through-ounce-core) shows the link flags for Rust on `aarch64-unknown-linux-musl`; a small static program built with them on Linux x86-64 passed `diverge` and `run` with this action's logic (28 November 2026, a one-off local run, not a CI job).

Check an exit status and keep the reports:

```yaml
      - id: ounce
        uses: hffgzktbcc-blip/ounce-core@v1.2.0
        with:
          mode: run                        # run each program on each engine in `engines`
          programs: |
            build/tests/*
          engines: tier3
          expected-exit: '0'
          args: --quick "two words"        # passed to the guest, shell-style quoting
      - if: always()
        uses: actions/upload-artifact@v4   # pin to a full commit SHA in your own workflows
        with:
          name: ounce-reports
          path: ${{ steps.ounce.outputs.report-path }}
```

## Inputs

| Input | Default | Meaning |
| --- | --- | --- |
| `programs` | required | ELF files to check: one path or glob per line, relative to `working-directory`. A pattern that matches nothing is an error. |
| `mode` | `diverge` | `diverge` runs each program on every engine and fails if they disagree ([`ounce-core diverge`](DIVERGE.md)). `run` runs each program on each engine in `engines` and checks the stop reason and exit status (`ounce-core run-elf`). |
| `engines` | empty | Comma-separated `interpreter`, `tier3`, `tier4`. Empty means all three in `diverge` mode (Tier-4 is reported as not checked when the binary lacks it) and `tier3` in `run` mode. `diverge` needs two or more. |
| `args` | empty | Guest program arguments, split like a shell command line. |
| `extra-args` | empty | Extra options for `diverge` or `run-elf`, split like a shell command line, for example `--root rootfs`. With `--root`, `diverge` (from v1.1.0) skips the native host comparison. |
| `max-insns` | empty | Instruction budget per run (`--budget` for `diverge`, `--max-insns` for `run-elf`). Empty uses the Ounce-Core default. |
| `budgets` | empty | Path to an insn-budgets JSON file (schema `ounce.insn-budgets.v1`, e.g. `tests/insn-budgets.json`). Each program runs with its stored budget, overriding `max-insns`, and a run over budget fails. Empty disables per-program budgets. |
| `expected-exit` | empty | Exit status the guest must return. Empty means `0` in `run` mode and "not checked" in `diverge` mode, where the engines only have to agree. |
| `require-clean-exit` | `true` | Fail when a program does not finish by exiting (budget exhausted, fault, unsupported syscall or instruction), even if every engine agrees. |
| `require-tier4` | `false` | `diverge` mode: fail when Tier-4 could not be checked. |
| `fail-on-fallback` | `true` | `run` mode: fail when a requested engine fell back to a lower one (`silent_fallback` is `true` in the report). |
| `deterministic` | `true` | `run` mode: pass `--deterministic` (fixed guest clock). `diverge` always runs deterministically. |
| `version` | `latest` | `latest` (newest published release), a release tag such as `v0.12.0`, or `source` to build the checkout the action runs from with `--features native-jit` (needs a Rust toolchain; GitHub-hosted runners have one). |
| `report-dir` | `ounce-core-report` | Directory for the JSON reports, relative to `working-directory`. |
| `working-directory` | `.` | Directory the other paths are relative to. |

## Outputs

| Output | Meaning |
| --- | --- |
| `result` | `pass`, `fail` (a check failed) or `error` (Ounce-Core could not run a program, or could not be installed). If the install step fails, `result` is left empty. The action step fails unless this is `pass`; use `continue-on-error` if you want to read it afterwards. |
| `report-path` | Absolute path of the report directory. `diverge` writes `<program>.diverge.json`; `run` writes `<program>.<engine>.run.json`. |
| `checked`, `failed` | Number of checks run and how many failed or could not run. |
| `version` | The release tag installed, or `source`. |
| `binary-path` | Absolute path of the `ounce-core` binary. Its directory is also added to `PATH`, so later steps can call `ounce-core` directly. |

The job summary lists each check with its result and detail, and notes what was not checked.

## Where the binary comes from

| Runner | `version: latest` or a tag |
| --- | --- |
| `ubuntu-latest` (Linux x86-64) | Downloads `ounce-core-linux-x86_64.tar.gz` from the release. |
| `ubuntu-24.04-arm` (Linux arm64) | Downloads `ounce-core-linux-arm64.tar.gz`. `diverge` also compares against the native AArch64 host. |
| `macos-latest` (macOS arm64) | Downloads `ounce-core-macos-arm64.tar.gz`. macOS cannot execute Linux ELFs natively, so there is no host comparison. |
| `macos-15-intel` (macOS x86-64) | From the release after v1.3.0, downloads `ounce-core-macos-x86_64.tar.gz`; for an older tag it builds from source. |
| `windows-latest` (Windows x86-64) | Downloads `ounce-core-windows-x86_64.zip`. Windows cannot execute Linux ELFs natively, so there is no host comparison. |
| `windows-11-arm` (Windows arm64) | From the release after v1.3.0, downloads `ounce-core-windows-arm64.zip`; for an older tag it builds from source. |
| Other Linux or macOS runners | No prebuilt binary: the action builds the release tag with `cargo install --locked --git ... --tag` (slow; needs Rust). |

- The archive is checked against the SHA-256 that the same release publishes (`<archive>.sha256`, or `SHA256SUMS`). A missing or mismatching checksum fails the step; it never skips the check.
- **Tier-4 needs a build with `native-jit`.** Release downloads have it from v0.13.0 on; v0.12.0 downloads do not (see [the Quick Start](QUICKSTART.md)). With a release that lacks it, `diverge` reports Tier-4 as not checked and `run` with `engines: tier4` fails on the fallback. Use `version: source` to build with it today.
- `run-elf --report-json` and ELF `diverge` need v0.12.0 or later; earlier releases are not supported.
- Release archives are attested; to check that yourself, run `gh attestation verify <archive> --repo hffgzktbcc-blip/ounce-core` on a downloaded copy.

## Security

The action needs no token and no permissions beyond `contents: read` (for your own `actions/checkout`). It downloads only from this repository's releases. It runs your programs inside the Ounce-Core emulator on the runner, which is not a security sandbox: run only programs you would be willing to run on the runner anyway. Inputs reach the shell through environment variables, never by direct substitution into a command.

## Publishing (maintainers)

The repository's [`Action self-test`](../.github/workflows/action-selftest.yml) workflow runs the action on the small ELFs in `tests/linux-elf/bin` on Linux x86-64, Linux arm64, macOS arm64 and Windows x86-64, both with the newest release binary and with a build from the checkout.

The action is listed on the GitHub Marketplace (1 December 2026). These steps were used; repeat step 3 to list a new release:

1. The repository is public and has one `action.yml` at its root, with a `name`, `description`, `author` and `branding`. The `name` must not match an existing Marketplace action, a Marketplace category, or a GitHub user or organization other than the owner. `Ounce-Core ARM64 Check` had no Marketplace match when this was written; GitHub's Marketplace page does the final check when the release is drafted ("Everything looks good!").
2. The repository owner accepts the GitHub Marketplace Developer Agreement. The "Publish this Action to the GitHub Marketplace" checkbox stays disabled until then.
3. The owner publishes a release whose tag contains `action.yml` with that box ticked and a primary category chosen. Publishing needs two-factor authentication. `release.yml` publishes the `v*` release itself without ticking the box, so tick it by editing the release afterwards, or draft the Marketplace release by hand.
4. Do not create a bare `v1`-style moving tag: every `v*` tag starts `release.yml`, which refuses a tag that does not match `Cargo.toml`.
