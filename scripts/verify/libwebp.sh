#!/usr/bin/env bash
# Rerun the libwebp row of docs/verify/bigtech-2026-11-23.md and check it.
#
# Fetches webmproject/libwebp at the pinned commit, builds the native oracle and the -O2 / -O3 guest
# ELFs with docs/verify/bigtech/run_webp.sh, checks the oracle output against the committed
# docs/verify/libwebp-bigtech/expected.txt, then runs both ELFs on Tier-4, the interpreter and
# Tier-3 (that engine order, both builds, matching the 29 Nov 2026 M3 measurement) and requires each
# output to equal expected.txt byte for byte. Exits 0 only if everything matches.
#
# The driver (docs/verify/bigtech/webp_drv.c) is deterministic: sizes and the LCG seed live in the
# source. It prints 56 case lines (7 sizes x 8 encode modes) plus a "cases=56" summary, 57 lines in
# total. There are no extra inputs or arguments.
#
#   ZIG=/path/to/zig-0.17.1/zig OUNCE_CORE=target/release/ounce-core scripts/verify/libwebp.sh
#
# OUNCE_CORE must be built with `cargo build --release --features native-jit` (Tier-4).
# WORK (optional) is the scratch directory; by default a new temporary one, removed on success.
# COOL_SHORT and COOL (seconds, default 0) pause between runs the way the 29 Nov measurement did
# (30 s between the two Tier-4 runs, 120 s before and between the interpreter and Tier-3 runs).
# Timing is not part of the pass/fail check.
set -euo pipefail

PIN=5eddebf239648449cbf97dc73ede61e4eddf58ae
URL=https://github.com/webmproject/libwebp
EXPECTED_LINES=57
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
EXPECTED="$ROOT/docs/verify/libwebp-bigtech/expected.txt"
OC=${OUNCE_CORE:-$ROOT/target/release/ounce-core}
ZIG=${ZIG:?set ZIG to a Zig 0.17.1 binary}
KEEP=${WORK:+1}
WORK=${WORK:-$(mktemp -d "${TMPDIR:-/tmp}/libwebp-verify.XXXXXX")}
COOL_SHORT=${COOL_SHORT:-0}
COOL=${COOL:-0}

filesize() { if stat -c '%s' "$1" >/dev/null 2>&1; then stat -c '%s' "$1"; else stat -f '%z' "$1"; fi; }
[ -x "$OC" ] || { echo "ounce-core not found at $OC (set OUNCE_CORE)"; exit 2; }
"$ZIG" version | grep -qx '0.17.1' || { echo "ZIG must be Zig 0.17.1 (got $("$ZIG" version))"; exit 2; }
echo "host: $(uname -sm); ounce-core: $("$OC" --version 2>/dev/null | grep -o 'v[0-9.]*' | head -1); zig: $("$ZIG" version); work: $WORK"

mkdir -p "$WORK"
if [ ! -d "$WORK/libwebp/.git" ]; then
  git init -q "$WORK/libwebp"
  git -C "$WORK/libwebp" fetch -q --depth 1 "$URL" "$PIN"
  git -C "$WORK/libwebp" checkout -q FETCH_HEAD
fi
got=$(git -C "$WORK/libwebp" rev-parse HEAD)
[ "$got" = "$PIN" ] || { echo "libwebp checkout is $got, expected $PIN"; exit 1; }
echo "libwebp at $got"

rm -rf "$WORK/h"; cp -R "$ROOT/docs/verify/bigtech" "$WORK/h"
# Capture the build script: run_webp.sh ends with `ls -la`, which prints the local account name.
if ! BT="$WORK" ZIG="$ZIG" bash "$WORK/h/run_webp.sh" > "$WORK/h/build.log" 2>&1; then
  echo "run_webp.sh failed:"; cat "$WORK/h/build.log"
  exit 1
fi
cd "$WORK/h"
[ -f webp.ref ] && [ -x webp_O2 ] && [ -x webp_O3 ] && [ -x webp_native ] || { echo "run_webp.sh did not produce webp.ref / webp_native / webp_O2 / webp_O3"; exit 1; }
echo "built: webp_native=$(filesize webp_native) webp_O2=$(filesize webp_O2) webp_O3=$(filesize webp_O3) bytes"

fail=0
if cmp -s webp.ref "$EXPECTED"; then
  echo "native oracle: $(wc -l < webp.ref | tr -d ' ') lines, identical to expected.txt"
else
  echo "native oracle differs from expected.txt"; fail=1
fi
total=$(wc -l < "$EXPECTED" | tr -d ' ')
[ "$total" -eq "$EXPECTED_LINES" ] || { echo "expected.txt has $total lines, not $EXPECTED_LINES"; fail=1; }

cool() { local s=${1:-0}; [ "$s" -gt 0 ] || return 0; echo "cool-down ${s}s"; sleep "$s"; }

# Engine order matches the 29 Nov 2026 M3 measurement (Tier-4 first, then interpreter, then Tier-3).
n=0
for cpu in tier4 interpreter tier3; do
  [ "$n" -eq 0 ] || { if [ "$cpu" = interpreter ] || [ "$cpu" = tier3 ]; then cool "$COOL"; fi; }
  first=1
  for elf in webp_O2 webp_O3; do
    [ "$first" -eq 1 ] || { if [ "$cpu" = tier4 ]; then cool "$COOL_SHORT"; else cool "$COOL"; fi; }
    first=0
    n=$((n+1))
    s=$(date +%s); rc=0
    "$OC" run-elf "$elf" --cpu=$cpu --max-insns=400000000000 > "out.$elf.$cpu" 2> "err.$elf.$cpu" || rc=$?
    e=$(date +%s)
    same=$(comm -12 <(sort "$EXPECTED") <(sort "out.$elf.$cpu") | wc -l | tr -d ' ')
    if [ "$rc" -eq 0 ] && cmp -s "out.$elf.$cpu" "$EXPECTED"; then verdict=match; else verdict=MISMATCH; fail=1; fi
    echo "$elf $cpu rc=$rc lines=$same/$total time=$((e-s))s $verdict $(tail -n 1 "err.$elf.$cpu")"
    [ "$verdict" = match ] || head -c 300 "err.$elf.$cpu"
  done
done

if [ "$fail" -eq 0 ]; then
  echo "RESULT: libwebp $PIN: all 6 runs (2 builds x 3 engines) match the native oracle"
  [ -n "$KEEP" ] || rm -rf "$WORK"
else
  echo "RESULT: libwebp $PIN: FAILED (work dir kept: $WORK)"
fi
exit "$fail"
