#!/usr/bin/env bash
# Arm's SVE maths library (the arm_math_sve_* routines of ARM-software/optimized-routines: exp, log, sin, pow and the
# rest) and Arm's own `ulp` test tool, run natively on an AArch64 Linux machine with SVE and then under ounce-core at
# 128 and at 256 bits. Each routine runs over each of Arm's test intervals, in all four rounding modes and with each of
# Arm's control values, with `ulp -e 0`, which prints every result that is not exact. A run passes when ounce-core
# exits as the native run did and prints the same bytes. The tool reports some floating-point exception mismatches of
# the routines themselves, so a native run may exit 1: ounce-core must then report the same ones. Nothing here is
# generated or stored: the sources are one pinned upstream commit, and every expectation is the native run in the same
# invocation.
#
# Needs AArch64 Ubuntu 24.04 with gcc, make and git.
#
# Usage:
#   OUNCE_CORE=target/release/ounce-core bash scripts/verify/sve_math_routines.sh [options]
#
# Options:
#   --out-dir DIR   write RESULTS.md and the outputs of differing runs here (default /tmp/ounce-sve-math)
#   --work DIR      build and run directory (default: a temporary one under $HOME, removed on exit)
#   -h, --help      this text
#
# Environment:
#   OUNCE_CORE      ounce-core binary (default target/release/ounce-core)
#   CROSS_COMPILE   compiler prefix (default empty: the machine's own gcc)
#   REF             command put before each reference run, e.g. "qemu-aarch64 -cpu max,sve128=on"
#   WIDTHS          vector lengths to run under ounce-core (default "128 256")
#   FUNCS           routines to run (default: every SVE routine that Arm gives a test interval)
#   POINTS          test points per interval (default 200; Arm's own counts take far too long under emulation)
#   SHARD           I/N: run only the I-th of N equal parts of the runs (default 1/1)
#   SOURCE          an existing checkout of the pinned commit, used instead of fetching it
#
# Exit status: 0 every run matches; 1 a run differed; 2 bad usage or a missing tool or input.
set -euo pipefail

UPSTREAM=https://github.com/ARM-software/optimized-routines
COMMIT=6af9c3ffa027a5095cea10cc920a969bffd93ba2

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
OUT_DIR=/tmp/ounce-sve-math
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
WIDTHS=${WIDTHS:-128 256}
POINTS=${POINTS:-200}
SHARD=${SHARD:-1/1}
[[ $SHARD =~ ^([0-9]+)/([0-9]+)$ ]] || die "SHARD must be I/N, not $SHARD"
part=${BASH_REMATCH[1]} parts=${BASH_REMATCH[2]}
{ [ "$part" -ge 1 ] && [ "$part" -le "$parts" ]; } || die "SHARD $SHARD: I must be from 1 to N"
REF=${REF:-}
if [ -z "$REF" ]; then
  [ "$(uname -s)/$(uname -m)" = Linux/aarch64 ] || die "no reference: need an AArch64 Linux host or REF"
  grep -qw sve /proc/cpuinfo || die "no reference: this CPU has no SVE"
  REFNAME="this AArch64 machine, natively"
else
  REFNAME="REF=$REF"
fi

if [ -n "$WORK_ARG" ]; then
  mkdir -p "$WORK_ARG"
  WORK=$(cd "$WORK_ARG" && pwd)
else
  WORK=$(mktemp -d "$HOME/sve-math.XXXXXX")
  trap 'rm -rf "$WORK"' EXIT
fi
mkdir -p "$OUT_DIR" "$WORK/out"
OUT_DIR=$(cd "$OUT_DIR" && pwd)

# --- Arm's sources, test tool and test intervals ------------------------------------------------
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
mkdir -p "$BUILD"
{
  cat "$SRC/config.mk.dist"
  printf '%s\n' "srcdir = $SRC" 'ARCH = aarch64' 'SUBS = math' "CC = ${CROSS}gcc" "AR = ${CROSS}ar" \
    "RANLIB = ${CROSS}ranlib" 'LDFLAGS += -static' 'CFLAGS += -march=armv8.2-a+sve'
} > "$BUILD/config.mk"
make -s -C "$BUILD" -f "$SRC/Makefile" -j "$(nproc)" build/bin/ulp build/math/test/inputs/aarch64/itvs \
  build/math/test/inputs/cvals > "$WORK/make.log" 2>&1 || { tail -20 "$WORK/make.log" >&2; die "the build failed"; }
ULP=$BUILD/build/bin/ulp
ITVS=$BUILD/build/math/test/inputs/aarch64/itvs
CVALS=$BUILD/build/math/test/inputs/cvals

# --- the list of runs ---------------------------------------------------------------------------
# An interval is "routine lo hi n", with "a,b c,d" for two arguments, which `ulp` takes as "a c x b d". Arm's
# math/test/runulp.sh gives `powi` its intervals itself and turns its exception checks off.
{
  awk '$1 ~ /^arm_math_sve_/ {
    n = split($2, lo, ","); split($3, hi, ",")
    range = lo[1] " " hi[1]
    for (i = 2; i <= n; i++) range = range " x " lo[i] " " hi[i]
    print $1, range
  }' "$ITVS"
  for bits in 32 64; do
    for range in '0 inf x 0 1000' '-0 -inf x 0 1000' '0 inf x -0 -1000' '-0 -inf x -0 -1000'; do
      echo "arm_math_sve_pa_powi_f$bits $range"
    done
  done
} > "$WORK/intervals"
if [ -n "${FUNCS:-}" ]; then
  for f in $FUNCS; do
    awk -v f="$f" '$1 == f' "$WORK/intervals" | grep . || die "no test interval for $f"
  done > "$WORK/intervals.picked"
  mv "$WORK/intervals.picked" "$WORK/intervals"
fi
[ -s "$WORK/intervals" ] || die "no test intervals in $ITVS"

id=0
while read -r routine range; do
  flags="-q -e 0"
  [[ $routine != *_powi_* ]] || flags="$flags -f"
  mapfile -t controls < <(awk -v f="$routine" '$1 == f { print "-c " $2 }' "$CVALS")
  [ "${#controls[@]}" -gt 0 ] || controls=("")
  for mode in n u d z; do
    for control in "${controls[@]}"; do
      id=$((id + 1))
      [ $(((id - 1) % parts)) -eq $((part - 1)) ] || continue
      # shellcheck disable=SC2086 # the words of $flags, $control and $range are separate arguments
      echo $id $routine $flags -r $mode $control $routine $range "$POINTS"
    done
  done
done < "$WORK/intervals" > "$WORK/runs"
runs=$(wc -l < "$WORK/runs")
echo "$runs runs of $(awk '{print $2}' "$WORK/runs" | sort -u | wc -l) routines, each natively and at: $WIDTHS bits"

# --- native, then ounce-core --------------------------------------------------------------------
# One run: its number, its routine, then the arguments of `ulp`. Writes "routine width lines result" per width and
# keeps the outputs only of a run that differs.
run_one() {
  local id=$1 routine=$2 out=$WORK/out/$1 want=0 got lines width result
  shift 2
  # shellcheck disable=SC2086 # REF is a command with its own arguments
  timeout 900 $REF "$ULP" "$@" > "$out.native" 2> "$out.native.err" || want=$?
  lines=$(wc -l < "$out.native")
  for width in $WIDTHS; do
    got=0
    timeout 900 "$OC" run-elf "$ULP" --sve-vl="$width" --max-insns=1000000000000 -- "$@" \
      > "$out.$width" 2> "$out.$width.err" || got=$?
    # Every finished run of the tool ends in its summary line.
    if ! tail -n 1 "$out.native" | grep -qE '^(PASS|FAIL) '; then
      result="NO-REFERENCE(exit:$want)"
    elif [ "$got" -eq "$want" ] && cmp -s "$out.native" "$out.$width"; then
      result=same
      rm "$out.$width" "$out.$width.err"
    else
      result="DIFFERS(exit:$got,native:$want)"
    fi
    echo "$routine $width $lines $result $*" >> "$out.res"
  done
  if ! grep -qv ' same ' "$out.res"; then rm "$out.native" "$out.native.err"; fi
}
export -f run_one
export OC ULP REF WIDTHS WORK
start=$(date +%s)
xargs -P "$(nproc)" -L 1 bash -c 'run_one "$@"' _ < "$WORK/runs"
seconds=$(($(date +%s) - start))

find "$WORK/out" -name '*.res' -exec cat {} + | sort > "$WORK/results"
total=$(wc -l < "$WORK/results")
# shellcheck disable=SC2086 # one word per width
[ "$total" -eq $((runs * $(echo $WIDTHS | wc -w))) ] || die "$total results for $runs runs"
failed=$(awk '$4 != "same"' "$WORK/results" | wc -l)
find "$WORK/out" -type f ! -name '*.res' | sort -V | head -n 60 | while read -r f; do cp "$f" "$OUT_DIR"/; done

{
  echo "# Arm's SVE maths library under ounce-core"
  echo
  echo "Reference: $REFNAME. ounce-core commit: $(git -C "$ROOT" rev-parse HEAD 2> /dev/null || echo unknown)."
  echo "Sources: $UPSTREAM at $COMMIT."
  echo "CPU part: $(grep -m1 'CPU part' /proc/cpuinfo | awk '{print $NF}' || true)."
  echo "Part $SHARD: $runs runs of the ulp tool, $POINTS points an interval, $seconds seconds."
  echo
  echo "| Vector bits under ounce-core | Routines | Runs | Output lines compared | Runs that differ |"
  echo "|---|---|---|---|---|"
  for width in $WIDTHS; do
    awk -v w="$width" '$2 == w { runs++; lines += $3; bad += $4 != "same"; seen[$1] = 1 }
      END { n = 0; for (f in seen) n++; printf "| %s | %d | %d | %d | %d |\n", w, n, runs, lines, bad }' "$WORK/results"
  done
  echo
  echo "$failed of $total comparisons failed or differed."
  if [ "$failed" -gt 0 ]; then
    echo
    echo "The first of them (routine, width, lines, result, arguments of ulp):"
    echo
    awk '$4 != "same"' "$WORK/results" | head -n 40 | sed 's/^/    /'
  fi
} > "$OUT_DIR/RESULTS.md"
cat "$OUT_DIR/RESULTS.md"

[ "$failed" -eq 0 ]
