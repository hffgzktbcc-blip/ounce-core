#!/usr/bin/env bash
# Rerun the secp256k1 row of docs/verify/bigtech-2026-11-23.md and check it.
#
# Fetches bitcoin-core/secp256k1 at the pinned commit, builds the native binary and the -O2 / -O3
# guest ELFs with docs/verify/bigtech/run_secp.sh, then runs them with the pinned arguments:
#   -log=1 -iterations=1 -seed=0123456789abcdef0123456789abcdef
# (passed to the guest after `--`). The suite is self-checking: each selected test prints
# "Test <name> PASSED ..." or FAILED, and a complete run ends with "Total execution time:".
#
# A run passes only if run-elf (or the native binary) exits 0, stdout contains
# "iterations = 1" and "random seed = 0123456789abcdef0123456789abcdef", there are exactly
# EXPECTED_TESTS (119) lines matching ^Test .+ PASSED, no ^Test .+ FAILED line, and a
# "Total execution time:" line is present. Times in the PASSED lines differ across engines and
# are stripped when the test-name list is compared to the native run. At -iterations=1 the suite
# may print "Skipping ... (iteration count too low)" for a few heavy sub-cases (3 of them on a
# complete run of this pin); those tests still print PASSED and are not failures.
#
# Default work, matching the 23 Nov page and the cost guidance: only secp_O2 on Tier-4.
# Interpreter and Tier-3 are opt-in (they did not finish on 23 Nov; plan 1-3 h each). Optionally
# add secp_O3 and/or more engines:
#
#   ZIG=/path/to/zig-0.17.1/zig OUNCE_CORE=target/release/ounce-core scripts/verify/secp256k1.sh
#   SECP_BUILDS="secp_O2 secp_O3" SECP_ENGINES="tier4"          # both builds, Tier-4 only
#   SECP_ALL=1                                                 # both builds, all three engines
#
# OUNCE_CORE must be built with `cargo build --release --features native-jit` (Tier-4).
# WORK (optional) is the scratch directory; by default a new temporary one, removed on success.
#
# TODO-from-M3-run: timings, instruction counts, the ounce-core SHA and the run log have not
# been filled. Do not invent them. The 119 figure is the suite's test count at this pin with
# run_secp.sh's module flags, as recorded on the 23 Nov page (and as a source count, not an
# M3 measurement).
set -euo pipefail

PIN=7a4bb01c9ca138decbb029aff4324cf063856217
URL=https://github.com/bitcoin-core/secp256k1
EXPECTED_TESTS=119
SEED=0123456789abcdef0123456789abcdef
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
OC=${OUNCE_CORE:-$ROOT/target/release/ounce-core}
ZIG=${ZIG:?set ZIG to a Zig 0.17.1 binary}
KEEP=${WORK:+1}
WORK=${WORK:-$(mktemp -d "${TMPDIR:-/tmp}/secp256k1-verify.XXXXXX")}
if [ "${SECP_ALL:-0}" = 1 ]; then
  BUILDS=${SECP_BUILDS:-"secp_O2 secp_O3"}
  ENGINES=${SECP_ENGINES:-"tier4 interpreter tier3"}
else
  BUILDS=${SECP_BUILDS:-secp_O2}
  ENGINES=${SECP_ENGINES:-tier4}
fi
# shellcheck disable=SC2206
BUILDS=($BUILDS)
# shellcheck disable=SC2206
ENGINES=($ENGINES)
ARGS=(-log=1 -iterations=1 -seed="$SEED")

filesize() { if stat -c '%s' "$1" >/dev/null 2>&1; then stat -c '%s' "$1"; else stat -f '%z' "$1"; fi; }
test_names() { sed -nE 's/^Test (.+) (PASSED|FAILED) \([0-9.]+ sec\)$/\2 \1/p' "$1"; }
[ -x "$OC" ] || { echo "ounce-core not found at $OC (set OUNCE_CORE)"; exit 2; }
"$ZIG" version | grep -qx '0.17.1' || { echo "ZIG must be Zig 0.17.1 (got $("$ZIG" version))"; exit 2; }
echo "host: $(uname -sm); ounce-core: $("$OC" --version 2>/dev/null | grep -o 'v[0-9.]*' | head -1); zig: $("$ZIG" version); work: $WORK"
echo "builds: ${BUILDS[*]}; engines: ${ENGINES[*]}"

mkdir -p "$WORK"
if [ ! -d "$WORK/secp256k1/.git" ]; then
  git init -q "$WORK/secp256k1"
  git -C "$WORK/secp256k1" fetch -q --depth 1 "$URL" "$PIN"
  git -C "$WORK/secp256k1" checkout -q FETCH_HEAD
fi
got=$(git -C "$WORK/secp256k1" rev-parse HEAD)
[ "$got" = "$PIN" ] || { echo "secp256k1 checkout is $got, expected $PIN"; exit 1; }
echo "secp256k1 at $got"

rm -rf "$WORK/h"; cp -R "$ROOT/docs/verify/bigtech" "$WORK/h"
if ! BT="$WORK" ZIG="$ZIG" bash "$WORK/h/run_secp.sh" > "$WORK/h/build.log" 2>&1; then
  echo "run_secp.sh failed:"; cat "$WORK/h/build.log"
  exit 1
fi
cd "$WORK/h"
[ -x secp_native ] || { echo "run_secp.sh did not produce secp_native"; exit 1; }
echo "built: secp_native=$(filesize secp_native) bytes"
for elf in "${BUILDS[@]}"; do
  [ -x "$elf" ] || { echo "run_secp.sh did not produce $elf"; exit 1; }
  echo "built: $elf=$(filesize "$elf") bytes"
done

judge() {
  # Sets verdict, passed, failed, summary via namerefs would be noisy; print and return 0/1.
  local rc=$1 out=$2
  local passed failed summary
  passed=$(grep -cE '^Test .+ PASSED \([0-9.]+ sec\)$' "$out" || true)
  failed=$(grep -cE '^Test .+ FAILED' "$out" || true)
  summary=$(grep -E '^Total execution time:' "$out" | tail -n 1 || true)
  if [ "$rc" -eq 0 ] \
    && grep -qx "iterations = 1" "$out" \
    && grep -qx "random seed = $SEED" "$out" \
    && [ "$passed" -eq "$EXPECTED_TESTS" ] \
    && [ "$failed" -eq 0 ] \
    && [ -n "$summary" ]; then
    echo "pass passed=$passed/$EXPECTED_TESTS failed=$failed ${summary}"
    return 0
  fi
  echo "FAIL passed=$passed/$EXPECTED_TESTS failed=$failed ${summary:-no-total}"
  return 1
}

fail=0
rc=0
./secp_native "${ARGS[@]}" > out.native 2> err.native || rc=$?
if verdict=$(judge "$rc" out.native); then
  echo "native oracle rc=$rc $verdict"
else
  echo "native oracle rc=$rc $verdict"; fail=1
fi

for elf in "${BUILDS[@]}"; do
  for cpu in "${ENGINES[@]}"; do
    out="out.$elf.$cpu"; s=$(date +%s); rc=0
    "$OC" run-elf "$elf" --cpu=$cpu --max-insns=400000000000 -- "${ARGS[@]}" > "$out" 2> "err.$elf.$cpu" || rc=$?
    e=$(date +%s)
    if verdict=$(judge "$rc" "$out"); then
      if [ -s out.native ] && cmp -s <(test_names out.native) <(test_names "$out"); then
        names=names-match
      else
        names=NAMES-DIFFER; fail=1; verdict="FAIL $verdict"
      fi
    else
      names=skipped-names; fail=1
    fi
    echo "$elf $cpu rc=$rc time=$((e-s))s $verdict $names $(tail -n 1 "err.$elf.$cpu")"
  done
done

n=$((${#BUILDS[@]} * ${#ENGINES[@]}))
if [ "$fail" -eq 0 ]; then
  echo "RESULT: secp256k1 $PIN: all $n runs (${#BUILDS[@]} builds x ${#ENGINES[@]} engines): $EXPECTED_TESTS tests PASSED, 0 FAILED"
  [ -n "$KEEP" ] || rm -rf "$WORK"
else
  echo "RESULT: secp256k1 $PIN: FAILED (work dir kept: $WORK)"
fi
exit "$fail"
