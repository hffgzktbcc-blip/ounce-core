#!/usr/bin/env bash
# Arm's SVE string functions (strlen, strcmp, memchr and the rest of ARM-software/optimized-routines) and Arm's own
# test programs for them, run natively on an AArch64 Linux machine with SVE2 and then under ounce-core at 128 and at
# 256 bits. Every run must exit 0, report no failure and print the same bytes. Several of the functions read past the
# end of a string with first-fault loads. Nothing here is generated or stored: the sources are one pinned upstream
# commit, and every expectation is the native run in the same invocation.
#
# Needs AArch64 Ubuntu 24.04 with gcc, make and git.
#
# Usage:
#   OUNCE_CORE=target/release/ounce-core bash scripts/verify/sve_string_routines.sh [options]
#
# Options:
#   --out-dir DIR   write RESULTS.md and the outputs of any differing test here (default /tmp/ounce-sve-strings)
#   --work DIR      build and run directory, outside /tmp (default: a temporary one under $HOME, removed on exit)
#   -h, --help      this text
#
# Environment:
#   OUNCE_CORE      ounce-core binary (default target/release/ounce-core)
#   CROSS_COMPILE   compiler prefix (default empty: the machine's own gcc)
#   REF             command put before each reference run, e.g. "qemu-aarch64 -cpu max,sve-default-vector-length=16"
#   WIDTHS          vector lengths to run under ounce-core (default "128 256")
#   TESTS           the test programs to run (default: all eleven)
#   SOURCE          an existing checkout of the pinned commit, used instead of fetching it
#
# Exit status: 0 every test matches; 1 a test failed or differed; 2 bad usage or a missing tool or input.
set -euo pipefail

UPSTREAM=https://github.com/ARM-software/optimized-routines
COMMIT=6af9c3ffa027a5095cea10cc920a969bffd93ba2

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
OUT_DIR=/tmp/ounce-sve-strings
WORK_ARG=""
while [ $# -gt 0 ]; do
  case $1 in
    --out-dir) OUT_DIR=${2:?--out-dir needs a directory}; shift 2 ;;
    --work) WORK_ARG=${2:?--work needs a directory}; shift 2 ;;
    -h | --help) sed -n '2,/^set -euo/p' "$0" | sed '$d' | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "unknown option: $1 (see --help)" >&2; exit 2 ;;
  esac
done

die() { echo "error: $*" >&2; exit 2; }

OC=${OUNCE_CORE:-$ROOT/target/release/ounce-core}
[ -x "$OC" ] || die "ounce-core not found at $OC (cargo build --release)"
OC=$(cd "$(dirname "$OC")" && pwd)/$(basename "$OC")
CROSS=${CROSS_COMPILE:-}
read -r -a WIDTHS <<< "${WIDTHS:-128 256}"
read -r -a TESTS <<< "${TESTS:-strlen strnlen strchr strchrnul strrchr strcmp strncmp strcpy stpcpy memchr memcmp}"
read -r -a REF <<< "${REF:-}"
if [ "${#REF[@]}" -eq 0 ]; then
  [ "$(uname -s)/$(uname -m)" = Linux/aarch64 ] || die "no reference: need an AArch64 Linux host or REF"
  grep -qw sve2 /proc/cpuinfo || die "no reference: this CPU has no SVE2"
  REFNAME="this AArch64 machine, natively"
else
  REFNAME="REF=${REF[*]}"
fi

if [ -n "$WORK_ARG" ]; then
  mkdir -p "$WORK_ARG"
  WORK=$(cd "$WORK_ARG" && pwd)
else
  WORK=$(mktemp -d "$HOME/sve-strings.XXXXXX")
  trap 'rm -rf "$WORK"' EXIT
fi
mkdir -p "$OUT_DIR" "$WORK/out"
OUT_DIR=$(cd "$OUT_DIR" && pwd)

# --- Arm's sources and test programs ------------------------------------------------------------
if [ -n "${SOURCE:-}" ]; then
  SRC=$(cd "$SOURCE" && pwd)
else
  SRC=$WORK/src
  git init -q "$SRC"
  git -C "$SRC" fetch -q --depth 1 "$UPSTREAM" "$COMMIT"
  git -C "$SRC" checkout -q FETCH_HEAD
fi
[ "$(git -C "$SRC" rev-parse HEAD)" = "$COMMIT" ] || die "$SRC is not at $COMMIT"

BUILD=$WORK/build
{
  cat "$SRC/config.mk.dist"
  printf '%s\n' "srcdir = $SRC" 'ARCH = aarch64' 'SUBS = string' "CC = ${CROSS}gcc" "AR = ${CROSS}ar" \
    "RANLIB = ${CROSS}ranlib" 'LDFLAGS += -static' 'CFLAGS += -march=armv8.2-a+sve2'
} > "$WORK/config.mk"
mkdir -p "$BUILD"
cp "$WORK/config.mk" "$BUILD/config.mk"
targets=()
for t in "${TESTS[@]}"; do targets+=("build/bin/test/$t"); done
make -s -C "$BUILD" -f "$SRC/Makefile" -j "$(nproc)" "${targets[@]}" > "$WORK/make.log" 2>&1 \
  || { tail -20 "$WORK/make.log" >&2; die "the build failed"; }

# --- native, then ounce-core --------------------------------------------------------------------
failed=0
rows=""
for t in "${TESTS[@]}"; do
  bin=$BUILD/build/bin/test/$t
  native=$WORK/out/$t.native
  "${REF[@]}" "$bin" > "$native" 2>&1 || die "$t fails on the reference itself: $(tail -3 "$native")"
  # A build without SVE would pass while testing nothing new.
  sve=$(grep -c '^PASS .*sve' "$native") || die "$t has no SVE function in it"
  ! grep -q '^FAIL' "$native" || die "$t reports a failure on the reference itself"
  for width in "${WIDTHS[@]}"; do
    got=$WORK/out/$t.$width
    start=$(date +%s)
    status=0
    "$OC" run-elf "$bin" --sve-vl="$width" --max-insns=1000000000000 > "$got" 2> "$got.err" || status=$?
    seconds=$(($(date +%s) - start))
    if [ "$status" -eq 0 ] && cmp -s "$native" "$got"; then
      result=same
    else
      result="DIFFERS (exit $status)"
      failed=$((failed + 1))
      cp "$native" "$got" "$got.err" "$OUT_DIR"/
    fi
    rows+="| $t | $sve | $width | $seconds | $result |"$'\n'
    echo "$t at $width bits: $result (${seconds}s)"
  done
done

{
  echo "# Arm's SVE string functions under ounce-core"
  echo
  echo "Reference: $REFNAME. ounce-core commit: $(git -C "$ROOT" rev-parse HEAD 2> /dev/null || echo unknown)."
  echo "Sources: $UPSTREAM at $COMMIT."
  echo "CPU part: $(grep -m1 'CPU part' /proc/cpuinfo | awk '{print $NF}' || true)."
  echo
  echo "| Test program | SVE functions in it | Vector bits under ounce-core | Seconds | Output |"
  echo "|---|---|---|---|---|"
  printf '%s' "$rows"
  echo
  echo "$failed of $((${#TESTS[@]} * ${#WIDTHS[@]})) runs failed or differed."
} > "$OUT_DIR/RESULTS.md"

[ "$failed" -eq 0 ]
