#!/usr/bin/env bash
# Differential verification: Arm Ltd. optimized-routines (AArch64 string & networking).
#
# Clones ARM-software/optimized-routines at a pinned commit, builds Arm's
# hand-written AArch64 assembly string/memory/checksum libraries and test
# harnesses as static aarch64-linux-musl ELFs with Zig 0.17.1. By default it
# checks the mtag tag regions and strlen on interpreter, tier3 and tier4, and
# memset and chksum on tier3 and tier4.
#
# Usage:
#   ZIG=/path/to/zig OUNCE_CORE=/path/to/ounce-core bash scripts/verify/arm-routines.sh
#   ARM_ROUTINES_FULL=1 ... # run all 17 string test suites (39 variants) + chksum on tier4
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

REPO_URL="https://github.com/ARM-software/optimized-routines"
PIN="414526d7a12976a70f882082ed25d8c8752fea35"

WORK="${WORK:-$(mktemp -d "${TMPDIR:-/tmp}/arm-routines-verify.XXXXXX")}"
if [ -z "${KEEP_WORK:-}" ]; then
  trap 'rm -rf "$WORK"' EXIT
fi

echo "==> Fetching ARM-software/optimized-routines ($PIN)"
mkdir -p "$WORK/src"
git -C "$WORK/src" init -q
git -C "$WORK/src" fetch -q --depth 1 "$REPO_URL" "$PIN"
git -C "$WORK/src" checkout -q FETCH_HEAD

cat >"$WORK/src/config.mk" <<EOF
SUBS = string networking
ARCH = aarch64
CC = $ZIG cc -target aarch64-linux-musl
AR = $ZIG ar
RANLIB = $ZIG ranlib
CFLAGS = -std=c99 -O3 -fno-sanitize=undefined
HOST_CC = cc
USE_GLIBC_ABI = 0
WANT_SVE_TESTS = 0
WANT_MTE_TEST = 0
EMULATOR = $OC run-elf --cpu=tier4 --max-insns=400000000000 --
EOF

JOBS="$(nproc 2>/dev/null || sysctl -n hw.ncpu 2>/dev/null || echo 4)"

if [ "${ARM_ROUTINES_FULL:-0}" = "1" ]; then
  echo "==> Running full check-string and check-networking on tier4"
  make -C "$WORK/src" -j"$JOBS" check-string check-networking
  echo "PASS: full ARM-software/optimized-routines string & networking suites passed on tier4"
  exit 0
fi

FAST_BINS=(
  build/bin/test/__mtag_tag_region
  build/bin/test/__mtag_tag_zero_region
  build/bin/test/strlen
  build/bin/test/memset
  build/bin/test/chksum
)

echo "==> Building static AArch64 optimized-routines test binaries"
make -C "$WORK/src" -j"$JOBS" "${FAST_BINS[@]}" >/dev/null

run_check() {
  local cpu="$1" bin="$2"
  shift 2
  local out="$WORK/$(basename "$bin")_${cpu}.log"
  "$OC" run-elf "$WORK/src/$bin" --cpu="$cpu" --max-insns=400000000000 -- "$@" >"$out" 2>&1 || {
    tail -n 30 "$out" >&2
    echo "FAIL: $bin ($*) failed on $cpu" >&2
    exit 1
  }
  if grep -q "FAIL" "$out"; then
    cat "$out" >&2
    echo "FAIL: $bin ($*) reported FAIL on $cpu" >&2
    exit 1
  fi
}

for cpu in interpreter tier3 tier4; do
  echo "==> Verifying fast string/MTE suite on $cpu"
  for bin in build/bin/test/__mtag_tag_region build/bin/test/__mtag_tag_zero_region build/bin/test/strlen; do
    run_check "$cpu" "$bin"
  done
done

for cpu in tier3 tier4; do
  echo "==> Verifying memset and chksum (simple/scalar/simd) on $cpu"
  run_check "$cpu" build/bin/test/memset
  for impl in simple scalar simd; do
    run_check "$cpu" build/bin/test/chksum -i "$impl"
  done
done

echo "PASS: optimized-routines: mtag tag regions and strlen on interpreter, tier3 and tier4; memset and chksum on tier3 and tier4"
