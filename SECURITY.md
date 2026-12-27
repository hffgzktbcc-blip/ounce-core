# Security policy

Please report a vulnerability privately through GitHub's "Report a vulnerability" option on the repository's Security tab, not in a public issue. Include the affected version or commit, how to reproduce, and the impact. You should get an acknowledgement within a week.

Ounce-Core runs untrusted guest code. Anything that lets a guest program read or write the host outside its sandbox (the in-memory scratch area, and the read-only `--root` directory when one is given), crash the host, or consume unbounded host resources is in scope. A guest program computing a wrong result is a normal bug: use the issue tracker.

## Supported versions

Security fixes are best effort and land on `main`. Only the newest patch of the newest
minor release is supported. When a fix warrants a release, it ships as the next patch
of that minor (or in the next minor); there are no long-term or parallel
security-backport branches. See [versioning and releases](CONTRIBUTING.md#versioning-and-releases).

| Version | Security status |
| --- | --- |
| `main` | Best-effort fixes |
| [Latest release](https://github.com/hffgzktbcc-blip/ounce-core/releases/latest) (newest patch of the newest minor) | Best-effort until superseded |
| Earlier releases | Not supported |

The current static-analysis alert review is recorded in
[docs/security/CODEQL_ALERT_REVIEW_2026-11-21.md](docs/security/CODEQL_ALERT_REVIEW_2026-11-21.md).

## If you are asked to test Ounce-Core

You do not need to trust this repository to try it. The guide
[Is this safe to run? Check it yourself](docs/SAFETY.md) lists what
the tool touches on your machine, and gives the commands to:

- rerun the secret, malware and dependency scans that run on GitHub,
- build and test inside Docker with the network switched off,
- check that a release archive matches `SHA256SUMS` and its GitHub build attestation.

Know these before you run anything:

- `ounce-core diverge` on a Linux ARM64 host also runs the program natively, outside the
  sandbox, to compare results. Use it only on programs you would run directly.
- `ounce-core ui` serves a page on `127.0.0.1` only and saves your checks in a local folder
  (see [docs/SAFETY.md](docs/SAFETY.md) for the path on each system).
- `ounce-core run-elf --gdb=PORT` opens a port on `127.0.0.1` with no access token: whichever local user
  or program connects first controls the guest.
- `--cpu=native` (only in builds with the optional `nce` feature) runs the guest's code on the host CPU,
  outside the emulator.

## What the automated scans cover, and what they do not

On every push to main and every pull request, gitleaks scans the whole git history for committed
secrets and ClamAV scans every file for known malware signatures. CodeQL and cargo-deny check the Rust code and
its dependencies whenever either changes, and weekly. OpenSSF Scorecard rates the repository's
security practices.

These scans find known problems. They cannot show that code has no bugs or no new kind of
malicious behaviour, so [docs/SAFETY.md](docs/SAFETY.md) also explains how to run the tool with no network and with
nothing of yours mounted. If anything looks wrong to you, please report it privately as described
above, even if you are not sure it is a real problem.
