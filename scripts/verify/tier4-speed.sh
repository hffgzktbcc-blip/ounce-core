#!/usr/bin/env bash
# Tier-4 run time of this build against a baseline commit on XSBench and RSBench (#1089 step 9).
#
# Builds the baseline with `native-jit`, lets xsbench.sh and rsbench.sh build the two programs and check
# this build against the reference, then runs the old and the new build alternately on the same host,
# RUNS times each, on each script's reduced problem. Every timed run must print the reference output
# byte for byte, minus the timing lines. Needs what those two scripts need.
#
#   ZIG=/path/to/zig OUNCE_CORE=target/release/ounce-core scripts/verify/tier4-speed.sh
#
# BASE is the commit to compare with (default: main before the #1089 coverage work), RUNS defaults to 3.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
BASE=${BASE:-7517e8dec6b53e3ca56c9c37648982aa5d296d86}
RUNS=${RUNS:-3}
NEW=${OUNCE_CORE:-$ROOT/target/release/ounce-core}
WORK=${WORK:-$(mktemp -d "${TMPDIR:-/tmp}/tier4-speed.XXXXXX")}
[ -x "$NEW" ] || { echo "ounce-core not found at $NEW (set OUNCE_CORE)"; exit 2; }

mkdir -p "$WORK/base"
git -C "$ROOT" cat-file -e "$BASE^{commit}" 2>/dev/null || git -C "$ROOT" fetch -q --depth 1 origin "$BASE"
git -C "$ROOT" archive "$BASE" | tar -x -C "$WORK/base"
(cd "$WORK/base" && CARGO_TARGET_DIR="$WORK/base-target" cargo build -q --release --locked --features native-jit)
OLD=$WORK/base-target/release/ounce-core
echo "old: $BASE; new: $(git -C "$ROOT" rev-parse HEAD); $(uname -sm), $RUNS runs each"

strip_t() { grep -v -E 'Runtime|Lookups/s|Initialization Complete' "$1"; }
fail=0
summary=
for app in xsbench rsbench; do
  case $app in
    xsbench) elf=XSBench; args=(-s small -m history -t 1 -p 20000) ;;
    rsbench) elf=RSBench; args=(-s small -m history -t 1 -p 2000) ;;
  esac
  OUNCE_CORE=$NEW WORK="$WORK/$app" bash "$ROOT/scripts/verify/$app.sh"
  cd "$WORK/$app"
  : > old.ms
  : > new.ms
  for run in $(seq "$RUNS"); do
    for side in old new; do
      oc=$OLD
      [ "$side" = old ] || oc=$NEW
      s=$(date +%s%N); rc=0
      "$oc" run-elf "./$elf" --cpu=tier4 --max-insns=400000000000 -- "${args[@]}" > "out.$side" 2> "err.$side" || rc=$?
      ms=$((($(date +%s%N) - s) / 1000000))
      strip_t "out.$side" > "cmp.$side"
      # The reduced problem has no reference checksum, so both programs exit 1, as they do natively.
      if cmp -s "cmp.$side" cmp.native.small; then same=yes; else same=NO; fail=1; fi
      echo "$app $side run $run: ${ms} ms rc=$rc output-identical=$same"
      echo "$ms" >> "$side.ms"
    done
  done
  old=$(sort -n old.ms | awk '{a[NR]=$1} END {print a[int((NR+1)/2)]}')
  new=$(sort -n new.ms | awk '{a[NR]=$1} END {print a[int((NR+1)/2)]}')
  line=$(awk -v app="$app" -v o="$old" -v n="$new" 'BEGIN {printf "%s median old %d ms, new %d ms, %.1f%% less time", app, o, n, (o - n) * 100 / o}')
  echo "$line"
  summary="$summary$line; "
  # Counting slows the run, so the native and fallback counts come from one more run that is not timed.
  for side in old new; do
    oc=$OLD
    [ "$side" = old ] || oc=$NEW
    OUNCE_TIER4_FALLBACK_HIST=1 "$oc" run-elf "./$elf" --cpu=tier4 --max-insns=400000000000 -- "${args[@]}" > /dev/null 2> "err.hist.$side" || true
    echo "$app $side $(grep -m1 'tier4-fallback-histogram' "err.hist.$side" || echo 'no fallback counts')"
  done
  cd "$ROOT"
done
echo "RESULT: ${summary}output identical: $([ "$fail" -eq 0 ] && echo yes || echo NO)"
exit "$fail"
