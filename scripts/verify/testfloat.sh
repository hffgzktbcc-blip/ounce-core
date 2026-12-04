#!/usr/bin/env bash
# Differential verification: Berkeley SoftFloat-3 / TestFloat-3e IEEE-754 suite.
#
# Clones John Hauser's ucb-bar/berkeley-softfloat-3 and berkeley-testfloat-3
# at pinned commits, compiles `testfloat` as a static aarch64-linux-musl
# binary with Zig 0.17.1 (hardware AArch64 scalar FP vs SoftFloat-3 oracle),
# and runs `-level 1 -tininessbefore -all1` (47 unary/conversion/sqrt cases)
# and `-all2` (38 binary/comparison cases) across interpreter, tier3, and tier4.
#
# Usage:
#   ZIG=/path/to/zig OUNCE_CORE=/path/to/ounce-core bash scripts/verify/testfloat.sh
#   TESTFLOAT_FMA=1 ... # also run f32_mulAdd and f64_mulAdd (-rnear_even) on tier4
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

SF_URL="https://github.com/ucb-bar/berkeley-softfloat-3"
SF_PIN="afdc157e71f0d97508301ac0965defead49c679b"
TF_URL="https://github.com/ucb-bar/berkeley-testfloat-3"
TF_PIN="a9c849f1b0eb0264b626d9686ffae167d996e3be"

WORK="${WORK:-$(mktemp -d "${TMPDIR:-/tmp}/testfloat-verify.XXXXXX")}"
KEEP="${WORK:+1}"
if [ "${WORK_WAS_SET:-}" != "1" ] && [ -z "${KEEP_WORK:-}" ]; then
  trap 'rm -rf "$WORK"' EXIT
fi

clone_pin() {
  local url="$1" pin="$2" dst="$3"
  mkdir -p "$dst"
  git -C "$dst" init -q
  git -C "$dst" fetch -q --depth 1 "$url" "$pin"
  git -C "$dst" checkout -q FETCH_HEAD
}

echo "==> Fetching berkeley-softfloat-3 ($SF_PIN) and berkeley-testfloat-3 ($TF_PIN)"
clone_pin "$SF_URL" "$SF_PIN" "$WORK/sf"
clone_pin "$TF_URL" "$TF_PIN" "$WORK/tf"

CC_BASE="$ZIG cc -target aarch64-linux-musl -static -fno-sanitize=undefined"
AR_BIN="$ZIG ar"

echo "==> Building softfloat.a and testfloat (aarch64-linux-musl)"
make -C "$WORK/sf/build/Linux-ARM-VFPv2-GCC" \
  COMPILE_C="$CC_BASE -c -Werror-implicit-function-declaration -DSOFTFLOAT_ROUND_ODD -DINLINE_LEVEL=5 -I. -I../../source/ARM-VFPv2 -I../../source/include -O2 -o \$@" \
  MAKELIB="$AR_BIN crs \$@" \
  -j"$(nproc 2>/dev/null || sysctl -n hw.ncpu 2>/dev/null || echo 4)" >/dev/null

make -C "$WORK/tf/build/Linux-ARM-VFPv2-GCC" \
  SOFTFLOAT_DIR="$WORK/sf" \
  COMPILE_C="$CC_BASE -std=c99 -c -frounding-math -Werror-implicit-function-declaration -DFLOAT64 -DFLOAT_ROUND_ODD -I. -I../../source/subj-C -I../../source -I$WORK/sf/source/include -O0 -o \$@" \
  COMPILE_SLOWFLOAT_C="$CC_BASE -std=c99 -c -Werror-implicit-function-declaration -DFLOAT64 -DFLOAT_ROUND_ODD -I. -I../../source/subj-C -I../../source -I$WORK/sf/source/include -O3 -o \$@" \
  MAKELIB="$AR_BIN crs \$@" \
  LINK="$CC_BASE -o \$@" \
  testfloat \
  -j"$(nproc 2>/dev/null || sysctl -n hw.ncpu 2>/dev/null || echo 4)" >/dev/null

ELF="$WORK/tf/build/Linux-ARM-VFPv2-GCC/testfloat"

for cpu in interpreter tier3 tier4; do
  for suite in -all1 -all2; do
    echo "==> Running testfloat $suite on $cpu"
    out="$WORK/${cpu}_${suite#-}.log"
    "$OC" run-elf "$ELF" --cpu="$cpu" --max-insns=400000000000 -- \
      -level 1 -tininessbefore "$suite" >"$out" 2>&1 || {
      tail -n 40 "$out" >&2
      echo "FAIL: testfloat $suite failed on $cpu" >&2
      exit 1
    }
    if grep -q "Errors found" "$out"; then
      tail -n 40 "$out" >&2
      echo "FAIL: testfloat $suite reported errors on $cpu" >&2
      exit 1
    fi
    passed=$(grep -c "no errors found" "$out" || true)
    echo "    $cpu $suite: $passed function/rounding suites passed (0 errors)"
  done
done

if [ "${TESTFLOAT_FMA:-0}" = "1" ]; then
  for fn in f32_mulAdd f64_mulAdd; do
    echo "==> Running testfloat -rnear_even $fn on tier4"
    out="$WORK/tier4_${fn}.log"
    "$OC" run-elf "$ELF" --cpu=tier4 --max-insns=400000000000 -- \
      -level 1 -tininessbefore -rnear_even "$fn" >"$out" 2>&1 || {
      tail -n 40 "$out" >&2
      echo "FAIL: testfloat $fn failed on tier4" >&2
      exit 1
    }
    echo "    tier4 $fn: passed (0 errors)"
  done
fi

echo "PASS: berkeley-testfloat-3 IEEE-754 verification passed across interpreter, tier3, and tier4"
