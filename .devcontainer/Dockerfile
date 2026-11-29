# Shared build and test environment for ounce-core.
# Pinned so every agent (and a local checkout) uses the same toolchain.
#
# Base: Ubuntu 24.04 multi-arch manifest list (linux/arm64 and linux/amd64),
# pinned 29 Nov 2026 from registry-1.docker.io library/ubuntu:24.04.
# Rust: 1.100.1, the stable release CI's test / native-jit / nce jobs float to
# (channel date 25 Nov 2026). Clippy in CI is a separate pin (1.97.0); MSRV is
# 1.89.0 and is not preinstalled. Zig: 0.17.1, checksums from ziglang.org/download.
FROM ubuntu:24.04@sha256:562111b88caa79c71391c0c4d3c2114a7d5c35915c20561fd893cb1e07929e6b

ARG DEBIAN_FRONTEND=noninteractive
# docker build sets this to amd64 or arm64; fall back to uname for older clients.
ARG TARGETARCH

# Ubuntu's /bin/sh is dash, which rejects `set -o pipefail`.
SHELL ["/bin/bash", "-c"]

ENV LANG=C.UTF-8 \
    LC_ALL=C.UTF-8 \
    RUSTUP_HOME=/usr/local/rustup \
    CARGO_HOME=/usr/local/cargo \
    RUST_VERSION=1.100.1 \
    ZIG_VERSION=0.17.1 \
    PATH=/usr/local/cargo/bin:/usr/local/bin:$PATH \
    CARGO_TERM_COLOR=always

RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        ca-certificates \
        clang \
        curl \
        git \
        lld \
        python3 \
        qemu-user \
        sudo \
        xz-utils \
    && rm -rf /var/lib/apt/lists/*

# Ubuntu 24.04 already has a uid-1000 "ubuntu" user; reuse it as "vscode".
RUN set -euo pipefail; \
    if id -u ubuntu >/dev/null 2>&1; then \
        usermod -l vscode ubuntu; \
        groupmod -n vscode ubuntu; \
        usermod -d /home/vscode -m vscode; \
    else \
        groupadd --gid 1000 vscode; \
        useradd --uid 1000 --gid 1000 --create-home --shell /bin/bash vscode; \
    fi; \
    echo 'vscode ALL=(ALL) NOPASSWD:ALL' >/etc/sudoers.d/vscode; \
    chmod 0440 /etc/sudoers.d/vscode; \
    mkdir -p /workspaces/ounce-core

# Zig 0.17.1, sha256-verified official tarball (not the pip wheel).
RUN set -euo pipefail; \
    arch="${TARGETARCH:-}"; \
    if [ -z "$arch" ]; then \
        case "$(uname -m)" in \
            aarch64|arm64) arch=arm64 ;; \
            x86_64|amd64) arch=amd64 ;; \
            *) echo "unsupported uname -m: $(uname -m)" >&2; exit 1 ;; \
        esac; \
    fi; \
    case "$arch" in \
        arm64) zig_arch=aarch64; zig_sha=a1546d5646eb184437918d6635ca6b762a0e889eac09cef720ee7a1ed3fe7795 ;; \
        amd64) zig_arch=x86_64; zig_sha=3581863e3cbcfd0fce0efc682ce7e9e93da96668a977791d356a26d2a7e9b17a ;; \
        *) echo "unsupported TARGETARCH=$arch" >&2; exit 1 ;; \
    esac; \
    curl -fsSL "https://ziglang.org/download/${ZIG_VERSION}/zig-${zig_arch}-linux-${ZIG_VERSION}.tar.xz" -o /tmp/zig.tar.xz; \
    echo "${zig_sha}  /tmp/zig.tar.xz" | sha256sum -c -; \
    mkdir -p /usr/local/zig; \
    tar -xJf /tmp/zig.tar.xz -C /usr/local/zig --strip-components=1; \
    rm /tmp/zig.tar.xz; \
    ln -s /usr/local/zig/zig /usr/local/bin/zig; \
    zig version | grep -qx "${ZIG_VERSION}"

# rustup 1.29.3 (sha256-verified) installs the pinned Rust toolchain.
RUN set -euo pipefail; \
    arch="${TARGETARCH:-}"; \
    if [ -z "$arch" ]; then \
        case "$(uname -m)" in \
            aarch64|arm64) arch=arm64 ;; \
            x86_64|amd64) arch=amd64 ;; \
            *) echo "unsupported uname -m: $(uname -m)" >&2; exit 1 ;; \
        esac; \
    fi; \
    case "$arch" in \
        arm64) rust_host=aarch64-unknown-linux-gnu; rustup_sha=9f608c142e0e38a78957d0661ba1dfaf0b6fb37184cfaa4b9a0aa57af6184282 ;; \
        amd64) rust_host=x86_64-unknown-linux-gnu; rustup_sha=b1c8cb14e30889e7e2999e6b69e62d9e9b9ffc0f4df8180564d306d9680e6c55 ;; \
        *) echo "unsupported TARGETARCH=$arch" >&2; exit 1 ;; \
    esac; \
    curl -fsSL "https://static.rust-lang.org/rustup/archive/1.29.3/${rust_host}/rustup-init" -o /tmp/rustup-init; \
    echo "${rustup_sha}  /tmp/rustup-init" | sha256sum -c -; \
    chmod +x /tmp/rustup-init; \
    /tmp/rustup-init -y --profile minimal --no-modify-path --default-toolchain "${RUST_VERSION}" --component rustfmt,clippy; \
    rm /tmp/rustup-init; \
    rustup target add aarch64-unknown-linux-musl; \
    mkdir -p /usr/local/cargo/registry /usr/local/cargo/git; \
    chmod -R a+rX /usr/local/rustup /usr/local/cargo; \
    chown -R vscode:vscode /usr/local/rustup /usr/local/cargo /workspaces; \
    rustc --version | grep -F "${RUST_VERSION}"

WORKDIR /workspaces/ounce-core
USER vscode
