#!/usr/bin/env bash
# Differential verification: Yann Collet's xxHash (XXH32, XXH64, XXH3_64bits, XXH3_128bits).
#
# Clones Cyan4973/xxHash at a pinned commit, builds the official sanity_test
# harness (with 4.5 MB of reference test vectors) as a static aarch64-linux-musl
# ELF with Zig 0.17.1, and runs it across interpreter, tier3, and tier4.
#
# Usage:
#   ZIG=/path/to/zig OUNCE_CORE=/path/to/ounce-core bash scripts/verify/xxhash.sh
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
ZIG="${ZIG:?set ZIG to a Zig 0.17.1 binary}"
"$ZIG" version | grep -qx '0.17.1' || {
  echo "expected Zig 0.17.1, got: $("$ZIG" version)" >&2
  exit 1
}

OC="${OUNCE_CORE:-$ROOT/target/release/ounce-core}"
test -x "$OC" || {
  echo "ounce-core binary not found at $OC; build with cargo build --release first" >&2
  exit 1
}

REPO_URL="https://github.com/Cyan4973/xxHash"
PIN="2ec67caeb18ec15ae60c0853174331089acddfc0"

WORK="${WORK:-$(mktemp -d "${TMPDIR:-/tmp}/xxhash-verify.XXXXXX")}"
if [ -z "${KEEP_WORK:-}" ]; then
  trap 'rm -rf "$WORK"' EXIT
fi

echo "==> Fetching Cyan4973/xxHash ($PIN)"
mkdir -p "$WORK/src"
git -C "$WORK/src" init -q
git -C "$WORK/src" fetch -q --depth 1 "$REPO_URL" "$PIN"
git -C "$WORK/src" checkout -q FETCH_HEAD

ELF="$WORK/sanity_test"
echo "==> Building xxHash sanity_test (aarch64-linux-musl, -O3)"
"$ZIG" cc -target aarch64-linux-musl -static -O3 -fno-sanitize=undefined \
  -I"$WORK/src" -I"$WORK/src/tests" \
  "$WORK/src/tests/sanity_test.c" -o "$ELF"

for cpu in interpreter tier3 tier4; do
  echo "==> Running xxHash sanity_test on $cpu"
  out="$WORK/sanity_${cpu}.log"
  "$OC" run-elf "$ELF" --cpu="$cpu" --max-insns=400000000000 >"$out" 2>&1 || {
    tail -n 40 "$out" >&2
    echo "FAIL: xxHash sanity_test failed on $cpu" >&2
    exit 1
  }
  tail -n 3 "$out"
done

echo "PASS: Cyan4973/xxHash sanity_test passed across interpreter, tier3, and tier4"
