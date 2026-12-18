#!/usr/bin/env bash
# Prepare a Linux checkout for ounce-core builds. Idempotent; safe to re-run.
set -euo pipefail
cd "$(dirname "$0")/.."
command -v cargo >/dev/null || { echo "Install Rust (rustup) first"; exit 1; }
python3 --version
cargo build --locked
