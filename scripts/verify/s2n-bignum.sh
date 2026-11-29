#!/usr/bin/env bash
# Rerun the s2n-bignum row of docs/verify/bigtech-2026-11-23.md and check it.
#
# Fetches awslabs/s2n-bignum at the pinned commit, assembles its arm/*.S files and links the suite's
# own tests/test.c into -O2 and -O3 guest ELFs with docs/verify/bigtech/run_s2n.sh, then runs both on
# the interpreter, Tier-3 and Tier-4 with the argument `+5` (passed to the guest after `--`).
#
# The oracle is the suite's own checks (it computes each result a second way and compares). A run
# passes only if run-elf exits 0 and the guest prints "All N tests run, all passed" with N equal to
# EXPECTED_TESTS (397 at this pin): any failed test, any "Skipping ..." line, or a
# "Skipped X but all Y selected tests passed" summary is a failure, so a partial run cannot look
# like a pass. Exits 0 only if all six runs pass.
#
#   ZIG=/path/to/zig-0.17.1/zig OUNCE_CORE=target/release/ounce-core scripts/verify/s2n-bignum.sh
#
# OUNCE_CORE must be built with `cargo build --release --features native-jit` (Tier-4).
# WORK (optional) is the scratch directory; by default a new temporary one, removed on success.
set -euo pipefail

PIN=4685b5c1db94956b9264a3f8b23d308f1dc16d13
URL=https://github.com/awslabs/s2n-bignum
EXPECTED_TESTS=397
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
OC=${OUNCE_CORE:-$ROOT/target/release/ounce-core}
ZIG=${ZIG:?set ZIG to a Zig 0.17.1 binary}
KEEP=${WORK:+1}
WORK=${WORK:-$(mktemp -d "${TMPDIR:-/tmp}/s2n-bignum-verify.XXXXXX")}

[ -x "$OC" ] || { echo "ounce-core not found at $OC (set OUNCE_CORE)"; exit 2; }
"$ZIG" version | grep -qx '0.17.1' || { echo "ZIG must be Zig 0.17.1 (got $("$ZIG" version))"; exit 2; }
echo "host: $(uname -sm); zig: $("$ZIG" version); work: $WORK"

mkdir -p "$WORK"
if [ ! -d "$WORK/s2n-bignum/.git" ]; then
  git init -q "$WORK/s2n-bignum"
  git -C "$WORK/s2n-bignum" fetch -q --depth 1 "$URL" "$PIN"
  git -C "$WORK/s2n-bignum" checkout -q FETCH_HEAD
fi
got=$(git -C "$WORK/s2n-bignum" rev-parse HEAD)
[ "$got" = "$PIN" ] || { echo "s2n-bignum checkout is $got, expected $PIN"; exit 1; }
echo "s2n-bignum at $got; $(find "$WORK/s2n-bignum/arm" -name '*.S' -not -path '*/proofs/*' -not -path '*/tutorial/*' -not -path '*/unopt/*' | wc -l | tr -d ' ') arm/*.S files"

rm -rf "$WORK/h"; cp -R "$ROOT/docs/verify/bigtech" "$WORK/h"
BT="$WORK" ZIG="$ZIG" bash "$WORK/h/run_s2n.sh"
cd "$WORK/h"

fail=0
for elf in s2n_O2 s2n_O3; do
  for cpu in interpreter tier3 tier4; do
    out="out.$elf.$cpu"; s=$(date +%s); rc=0
    "$OC" run-elf "$elf" --cpu=$cpu --max-insns=400000000000 -- +5 > "$out" 2> "err.$elf.$cpu" || rc=$?
    e=$(date +%s)
    summary=$(grep -E '^All [0-9]+ tests run, all passed$|^Skipped [0-9]+ but all|^\*\*\*\*\* FAILED' "$out" | tail -n 1 || true)
    skips=$(grep -c '^Skipping ' "$out" || true)
    oks=$(grep -c '^OK' "$out" || true)
    if [ "$rc" -eq 0 ] && [ "$summary" = "All $EXPECTED_TESTS tests run, all passed" ] && [ "$skips" -eq 0 ]; then verdict=pass; else verdict=FAIL; fail=1; fi
    echo "$elf $cpu rc=$rc summary=\"${summary:-none}\" skipping-lines=$skips OK-lines=$oks time=$((e-s))s $verdict $(tail -n 1 "err.$elf.$cpu")"
  done
done

if [ "$fail" -eq 0 ]; then
  echo "RESULT: s2n-bignum $PIN: all 6 runs (2 builds x 3 engines): $EXPECTED_TESTS tests run, all passed, 0 skipped"
  [ -n "$KEEP" ] || rm -rf "$WORK"
else
  echo "RESULT: s2n-bignum $PIN: FAILED (work dir kept: $WORK)"
fi
exit "$fail"
