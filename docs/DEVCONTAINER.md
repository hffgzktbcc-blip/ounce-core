# Shared dev container

This is the common Linux build and test environment for ounce-core. Claude Code, Codex, Antigravity, Oakley and anyone else working in the repo should use it so Rust, Zig and the helper tools stay the same.

The image is Ubuntu 24.04, pinned by its multi-arch digest (`linux/arm64` and `linux/amd64`). It includes:

- Rust **1.100.1** (minimal rustup profile, plus `rustfmt` and `clippy`) and the `aarch64-unknown-linux-musl` target. Inside a checkout, `rust-toolchain.toml` overrides it with **1.99.0**, the compiler CI and releases use, and rustup installs that on first use (add the musl target to it with `rustup target add aarch64-unknown-linux-musl`). It does not preinstall the lint pin (**1.97.0**) or the MSRV (**1.89.0**); run `rustup install 1.97.0` or `rustup install 1.89.0` inside the container if you need those.
- Zig **0.17.1**, installed from the official tarball after a SHA-256 check (the same version CI installs with `pip install ziglang==0.17.1`).
- `git`, `python3`, `clang`, `lld` and `qemu-user`, which the tests and verification scripts use.

There are no secrets in the image, and it does not mount the host home directory. Cargo's registry and git caches go on a named Docker volume.

The proof that the image works is the `Dev container` workflow: it builds the image on `ubuntu-24.04-arm` and on `ubuntu-latest` (amd64), then on the ARM64 runner it runs `cargo build --release --locked` and `cargo test --release --locked` inside the container.

## Open in VS Code or Cursor

1. Install the Dev Containers extension (VS Code) or use Cursor's built-in Dev Containers support, and have Docker, OrbStack, Colima or Podman running.
2. Open the repository folder and run **Dev Containers: Reopen in Container**. The workspace is bind-mounted at `/workspaces/ounce-core`; `~` on the host is not mounted.

## Plain `docker build` / `docker run`

From the repository root, on a Linux `arm64` or `amd64` host (Apple Silicon can use a Linux ARM64 VM or an engine that can run `linux/arm64`):

```sh
docker build -t ounce-core-dev -f .devcontainer/Dockerfile .devcontainer

docker run --rm -it \
  -v "$PWD":/workspaces/ounce-core \
  -v ounce-core-cargo-registry:/usr/local/cargo/registry \
  -v ounce-core-cargo-git:/usr/local/cargo/git \
  -w /workspaces/ounce-core \
  ounce-core-dev \
  bash
```

Then, inside the container:

```sh
cargo build --release --locked
cargo test --locked          # or the CI subset: cargo test --release --locked
```

The default user is `vscode` (uid 1000). If a cache volume is owned by root and cargo cannot write to it, run `sudo chown -R vscode /usr/local/cargo/registry /usr/local/cargo/git`.

## How agents should use it

- Build and test in this container rather than on a random host toolchain, so results match between agents.
- Do not mount the host home directory, and do not copy secrets, credentials or host-only paths into the container.
- Use the cargo cache volumes above so repeated `cargo` runs stay quick.
- Keep the image lean: bump the Ubuntu digest, Rust version or Zig version in `.devcontainer/Dockerfile` on purpose, and wait for the `Dev container` workflow to pass.
- On a machine that is also running a heavy local job (a long benchmark, for example), wait your turn; only one heavy job should run at a time.
