# Is this safe to run? Check it yourself

You should not have to take our word for it. This section says what Ounce-Core touches on your machine, what is scanned automatically, and how you can run the same checks, or run the tool with no network at all.

## What it touches

| When you run | What it does on your machine |
|---|---|
| `ounce-core run-elf prog` | Runs the ARM64 program inside the emulator. The guest reaches no network: its sockets are kept in memory, connect only to other programs of the same run, and no host socket is opened for them. Its `/tmp`, `/var/tmp` and `/dev/shm` are in memory and vanish when it exits. Without `--root`, nothing the guest does reaches your file system. |
| `ounce-core run-elf --root=DIR prog` | Same, and the guest can read (never write) files under `DIR`. Paths cannot climb out of `DIR`. |
| `ounce-core diverge` on a Linux ARM64 host | Also runs the program **natively, outside the sandbox**, to compare results. Only point it at programs you would run anyway. On other hosts nothing runs natively. |
| `ounce-core run-elf --gdb=PORT prog` | Opens a port on `127.0.0.1` with **no access token**: whichever local user or program connects first can read and change the guest's registers and memory. Runs on the interpreter. |
| `ounce-core ui` | Starts a local web page on `127.0.0.1` only, protected by a random token, and opens your browser. Saved checks go to `~/.ounce-core/checks` (Linux), `~/Library/Application Support/Ounce Core/Checks` (macOS), `%LOCALAPPDATA%\Ounce Core\Checks` (Windows), or `OUNCE_LAB_DIR`. |
| `--cpu=native` | Off unless built with the optional `nce` feature. Runs guest code on a real ARM CPU. Not in the release archives. |
| `cargo test` | Writes to a temp directory, binds `127.0.0.1` for the workbench tests, and may call `node`, and `cc` on ARM64 hosts. |

The main crate is built with `#![forbid(unsafe_code)]`. The only `unsafe` code is in two optional crates, `crates/ounce-nce` and `crates/ounce-recompiler`. The release archives do include `ounce-recompiler`, because release builds turn on the `native-jit` feature: its `unsafe` code is confined to the `exec` module (executable memory and calls into generated code), and it runs only when you ask for the Tier-4 engine (`--cpu=tier4`; the default is Tier-3). `crates/ounce-nce` (`--cpu=native`) is not in the release archives.

The Linux x86-64 release binary (v1.1.1, checked 17 Dec 2026) imports `socket`, `bind`, `recvmsg` and `sendmsg`, but not `connect` or `sendto`, and the only IPv4 address in it is `127.0.0.1`. Rerun that on any release archive with:

```bash
tar -xzf ounce-core-linux-x86_64.tar.gz
nm --undefined-only ounce-core | grep -E ' (connect|sendto)$'          # prints nothing
strings -a ounce-core | grep -oE '([0-9]{1,3}\.){3}[0-9]{1,3}' | sort -u  # prints 127.0.0.1
```

## What is checked automatically

| Check | Looks for | When | Workflow |
|---|---|---|---|
| gitleaks, full history | Passwords, keys and tokens committed by mistake | Every push to main, every pull request and weekly | [`trust-scan.yml`](../.github/workflows/trust-scan.yml) |
| ClamAV | Known malware signatures in every file | Every push to main, every pull request and weekly | [`trust-scan.yml`](../.github/workflows/trust-scan.yml) |
| cargo-deny | Known security advisories, yanked or untrusted crates, licences | Rust or Cargo changes, and weekly | [`rust-security.yml`](../.github/workflows/rust-security.yml) |
| CodeQL | Unsafe patterns in the Rust code | Rust or Cargo changes, and weekly | [`rust-security.yml`](../.github/workflows/rust-security.yml) |
| Dependency review | New dependencies with known problems, on pull requests | Dependency or workflow changes | [`dependency-review.yml`](../.github/workflows/dependency-review.yml) |
| OpenSSF Scorecard | Repository practices: pinned actions, branch protection, signed releases | Every push to main and weekly | [`scorecard.yml`](../.github/workflows/scorecard.yml) |

A green badge means these tools found nothing on the last commit they checked. It does not mean the code has no bugs, and no scan can promise that. It means anyone can rerun the same checks and get the same answer.

## Run the same checks yourself

```bash
git clone https://github.com/hffgzktbcc-blip/ounce-core && cd ounce-core

# Secrets in the whole history (a few published test vectors are listed in .gitleaks.toml)
gitleaks git -v .

# Known malware signatures
freshclam && clamscan -r --infected .

# Security advisories, yanked crates, licences and sources
cargo install cargo-deny --locked && cargo deny --all-features --locked check
cargo install cargo-audit --locked && cargo audit
```

The test programs under `tests/` are small ARM64 binaries. Every one has its source next to it except `text-store-segv.elf`, a deliberately broken copy of a test program used to check crash handling.

## Run it with no network

```bash
# Build and test inside Docker with networking switched off.
# Step 1 downloads the pinned crates (the only step that needs the network).
docker run --rm -v "$PWD":/src -w /src -e CARGO_HOME=/src/.docker-cargo rust:1.99 cargo fetch --locked
# Step 2 builds and tests with no network at all.
docker run --rm --network none -v "$PWD":/src -w /src -e CARGO_HOME=/src/.docker-cargo \
  rust:1.99 cargo test --release --locked --offline

# Or run a release binary with no network and only the current folder visible, read-only.
docker run --rm --network none --read-only -v "$PWD":/work:ro -w /work debian:trixie-slim \
  ./ounce-core run-elf ./your-program
```

A virtual machine with networking turned off works just as well.

## Check a download is the one we published

Every release ships `SHA256SUMS`, a `.sha256` per archive, an SPDX software bill of materials, and a GitHub build attestation that ties the archive to the workflow run that built it.

```bash
sha256sum --ignore-missing -c SHA256SUMS
gh attestation verify ounce-core-*.tar.gz --repo hffgzktbcc-blip/ounce-core
```

More detail is in [Verify your download](QUICKSTART.md#verify-your-download). To report a security problem privately, see [SECURITY.md](../SECURITY.md).
