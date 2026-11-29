#!/usr/bin/env bash
# Rerun the simdjson row of docs/verify/bigtech-2026-11-23.md, with documented inputs, and check it.
#
# The 23 Nov run's six input files were never committed, so this is a rerun with chosen inputs, not a
# replay: four upstream examples from the pinned simdjson commit (listed with sha256 in
# docs/verify/simdjson-bigtech/inputs/upstream.txt) and two first-party synthetic files committed in
# docs/verify/simdjson-bigtech/inputs/.
#
# Builds the -O2 / -O3 guest ELFs with docs/verify/bigtech/run_sj.sh and a native oracle of the same
# driver (clang++ -O2 -std=c++20; run_sj.sh has no oracle line). For each input the oracle output must
# equal docs/verify/simdjson-bigtech/expected/<input>.txt, and each guest run (2 builds x 3 engines)
# must exit 0 and print exactly that text. Exits 0 only if all of it matches.
#
#   ZIG=/path/to/zig-0.17.1/zig OUNCE_CORE=target/release/ounce-core scripts/verify/simdjson.sh
#
# OUNCE_CORE must be built with `cargo build --release --features native-jit` (Tier-4). CXX (default
# clang++) builds the oracle; on a non-AArch64 host the oracle's `impl=` line will name another
# simdjson kernel and differ from expected/. WORK (optional) is the scratch directory; by default a new
# temporary one, removed on success.
set -euo pipefail

PIN=14de4425703ba4cb5617da76b357b352cc87bf27
URL=https://github.com/simdjson/simdjson
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
DIR="$ROOT/docs/verify/simdjson-bigtech"
OC=${OUNCE_CORE:-$ROOT/target/release/ounce-core}
ZIG=${ZIG:?set ZIG to a Zig 0.17.1 binary}
CXX=${CXX:-clang++}
KEEP=${WORK:+1}
WORK=${WORK:-$(mktemp -d "${TMPDIR:-/tmp}/simdjson-verify.XXXXXX")}

sha256() { if command -v sha256sum >/dev/null; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi; }
[ -x "$OC" ] || { echo "ounce-core not found at $OC (set OUNCE_CORE)"; exit 2; }
"$ZIG" version | grep -qx '0.17.1' || { echo "ZIG must be Zig 0.17.1 (got $("$ZIG" version))"; exit 2; }
echo "host: $(uname -sm); zig: $("$ZIG" version); oracle: $("$CXX" --version | head -n 1); work: $WORK"

mkdir -p "$WORK"
if [ ! -d "$WORK/simdjson/.git" ]; then
  git init -q "$WORK/simdjson"
  git -C "$WORK/simdjson" fetch -q --depth 1 "$URL" "$PIN"
  git -C "$WORK/simdjson" checkout -q FETCH_HEAD
fi
got=$(git -C "$WORK/simdjson" rev-parse HEAD)
[ "$got" = "$PIN" ] || { echo "simdjson checkout is $got, expected $PIN"; exit 1; }
echo "simdjson at $got"

rm -rf "$WORK/in"; mkdir -p "$WORK/in"
while read -r sum path; do
  case "$sum" in ''|'#'*) continue;; esac
  f="$WORK/simdjson/$path"
  [ "$(sha256 "$f")" = "$sum" ] || { echo "$path sha256 differs from inputs/upstream.txt"; exit 1; }
  cp "$f" "$WORK/in/"
done < "$DIR/inputs/upstream.txt"
cp "$DIR"/inputs/*.json "$WORK/in/"
echo "inputs: $(cd "$WORK/in" && ls | tr '\n' ' ')"

rm -rf "$WORK/h"; cp -R "$ROOT/docs/verify/bigtech" "$WORK/h"
BT="$WORK" ZIG="$ZIG" bash "$WORK/h/run_sj.sh"
cd "$WORK/h"
S="$WORK/simdjson/singleheader"
"$CXX" -O2 -std=c++20 -I"$S" sj_drv.cpp "$S/simdjson.cpp" -o sj_native

fail=0; n=0
for input in "$WORK"/in/*; do
  name=$(basename "$input"); exp="$DIR/expected/$name.txt"
  ./sj_native < "$input" > "ref.$name.txt" || { echo "$name: native oracle exited non-zero"; fail=1; }
  if [ -f "$exp" ] && cmp -s "ref.$name.txt" "$exp"; then echo "$name: native oracle identical to expected/$name.txt"; else echo "$name: native oracle DIFFERS from expected/$name.txt"; fail=1; fi
  for elf in sj_O2 sj_O3; do
    for cpu in interpreter tier3 tier4; do
      out="out.$name.$elf.$cpu"; s=$(date +%s); rc=0
      "$OC" run-elf "$elf" --cpu=$cpu --max-insns=400000000000 --stdin="$input" > "$out" 2> "err.$name.$elf.$cpu" || rc=$?
      e=$(date +%s); n=$((n+1))
      if [ "$rc" -eq 0 ] && [ -f "$exp" ] && cmp -s "$out" "$exp"; then verdict=match; else verdict=MISMATCH; fail=1; fi
      echo "  $name $elf $cpu rc=$rc time=$((e-s))s $verdict $(tail -n 1 "err.$name.$elf.$cpu")"
    done
  done
done

if [ "$fail" -eq 0 ]; then
  echo "RESULT: simdjson $PIN: all $n runs (6 inputs x 2 builds x 3 engines) byte-identical to the native oracle"
  [ -n "$KEEP" ] || rm -rf "$WORK"
else
  echo "RESULT: simdjson $PIN: FAILED (work dir kept: $WORK)"
fi
exit "$fail"
