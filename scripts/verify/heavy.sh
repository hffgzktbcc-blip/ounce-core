#!/usr/bin/env bash
# Heavyweight workloads under ounce-core, compared byte for byte with a native AArch64 run.
#
# Four memory-heavy programs, each one static aarch64-linux-musl ELF built from a first-party driver in
# docs/verify/heavy/ (input is generated in the program, so nothing large is committed or downloaded):
#   zstd    round trip of 256 MiB of generated text (facebook/zstd, pinned commit)
#   sqlite  in-memory database: 500k rows, two indexes, aggregate/join/order queries (SQLite 3.50.4)
#   linalg  1024x1024 double matmul and LU factorisation, exact bit digests
#   sort    32 Mi 64-bit keys (256 MiB): qsort and a radix sort, which must agree
# Each workload runs at full size natively and on Tier-4, and at 1/16 size natively and on the
# interpreter and Tier-3 (those engines are too slow for the full size in one CI job). Every engine's
# stdout must equal the native run of the same size byte for byte.
#
#   ZIG=/path/to/zig-0.17.1/zig OUNCE_CORE=target/release/ounce-core scripts/verify/heavy.sh [workload ...]
#
# OUNCE_CORE must be built with `cargo build --release --features native-jit` (Tier-4).
# WORK (optional) is the scratch directory; by default a new temporary one, removed on success.
# The reference needs an AArch64 Linux host; elsewhere set QEMU=qemu-aarch64 (said so in the output).
set -euo pipefail

ZSTD_PIN=9d728bb08622963fa95fbb0c788ac13162829916
SQLITE_ZIP=https://www.sqlite.org/2025/sqlite-amalgamation-3500400.zip
SQLITE_SHA=1d3049dd0f830a025a53105fc79fd2ab9431aea99e137809d064d8ee8356b032
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
H="$ROOT/docs/verify/heavy"
OC=${OUNCE_CORE:-$ROOT/target/release/ounce-core}
ZIG=${ZIG:?set ZIG to a Zig 0.17.1 binary}
KEEP=${WORK:+1}
WORK=${WORK:-$(mktemp -d "${TMPDIR:-/tmp}/heavy-verify.XXXXXX")}
WORKLOADS=("$@"); [ ${#WORKLOADS[@]} -gt 0 ] || WORKLOADS=(zstd sqlite linalg sort)
declare -A FULL=([zstd]=256 [sqlite]=500 [linalg]=1024 [sort]=32)
declare -A SMALL=([zstd]=16 [sqlite]=32 [linalg]=256 [sort]=2)

[ -x "$OC" ] || { echo "ounce-core not found at $OC (set OUNCE_CORE)"; exit 2; }
"$ZIG" version | grep -qx '0.17.1' || { echo "ZIG must be Zig 0.17.1 (got $("$ZIG" version))"; exit 2; }
if [ "$(uname -s)/$(uname -m)" = Linux/aarch64 ] && [ -z "${QEMU:-}" ]; then
  REF=(); REFNAME="native AArch64 Linux"
elif [ -n "${QEMU:-}" ]; then
  read -r -a REF <<< "$QEMU"; REFNAME="QEMU user mode ($QEMU)"
else
  echo "the reference needs an AArch64 Linux host; elsewhere set QEMU=qemu-aarch64"; exit 2
fi
echo "host: $(uname -sm); ounce-core: $("$OC" --version 2>/dev/null | grep -o 'v[0-9.]*' | head -1); zig: $("$ZIG" version); reference: $REFNAME; work: $WORK"
mkdir -p "$WORK/src" "$WORK/bin"
cd "$WORK"

if [ ! -d src/zstd/.git ]; then
  git init -q src/zstd
  git -C src/zstd fetch -q --depth 1 https://github.com/facebook/zstd "$ZSTD_PIN"
  git -C src/zstd checkout -q FETCH_HEAD
fi
[ "$(git -C src/zstd rev-parse HEAD)" = "$ZSTD_PIN" ] || { echo "zstd checkout is not $ZSTD_PIN"; exit 1; }
if [ ! -f src/sqlite.zip ]; then curl -fsSL --retry 3 -o src/sqlite.zip "$SQLITE_ZIP"; fi
echo "$SQLITE_SHA  src/sqlite.zip" | sha256sum -c --quiet - || { echo "sqlite zip sha256 mismatch"; exit 1; }
[ -d src/sqlite ] || { (cd src && unzip -q sqlite.zip && mv sqlite-amalgamation-3500400 sqlite); }

G=("$ZIG" cc -target aarch64-linux-musl -O2 -static -no-pie -I"$H")
"${G[@]}" -Isrc/zstd/lib -DZSTD_DISABLE_ASM -DZSTD_LEGACY_SUPPORT=0 "$H/heavy_zstd.c" src/zstd/lib/common/*.c \
  src/zstd/lib/compress/*.c src/zstd/lib/decompress/*.c -o bin/zstd 2> build.err
"${G[@]}" -Isrc/sqlite -DSQLITE_THREADSAFE=0 -DSQLITE_OMIT_LOAD_EXTENSION -DSQLITE_TEMP_STORE=3 -DSQLITE_OMIT_WAL \
  -DSQLITE_DQS=0 "$H/heavy_sqlite.c" src/sqlite/sqlite3.c -o bin/sqlite 2>> build.err
"${G[@]}" "$H/heavy_linalg.c" -o bin/linalg 2>> build.err
"${G[@]}" "$H/heavy_sort.c" -o bin/sort 2>> build.err
for w in "${WORKLOADS[@]}"; do echo "bin/$w sha256 $(sha256sum "bin/$w" | cut -d' ' -f1)"; done

fail=0
check() { # workload size engine
  local w=$1 size=$2 cpu=$3 rc=0 start
  start=$(date +%s)
  "$OC" run-elf --deterministic --cpu="$cpu" --max-insns=2000000000000 "bin/$w" -- "$size" > "out.$w.$size.$cpu" 2> "err.$w.$size.$cpu" || rc=$?
  local summary verdict
  summary=$(grep -o '\[run-elf\] engine=.*' "err.$w.$size.$cpu" | tail -1 || true)
  if [ "$rc" = 0 ] && cmp -s "out.$w.$size.ref" "out.$w.$size.$cpu"; then verdict=identical; else verdict=DIFFERENT; fail=1; fi
  echo "  $cpu rc=$rc time=$(( $(date +%s) - start ))s $verdict $summary"
  if [ "$verdict" != identical ]; then
    echo "    first difference: $(cmp "out.$w.$size.ref" "out.$w.$size.$cpu" 2>&1 | head -1)"; tail -3 "err.$w.$size.$cpu"
  fi
}
for w in "${WORKLOADS[@]}"; do
  [ -n "${FULL[$w]:-}" ] || { echo "unknown workload $w"; exit 2; }
  for size in "${FULL[$w]}" "${SMALL[$w]}"; do
    rc=0; start=$(date +%s)
    ${REF[@]+"${REF[@]}"} "bin/$w" "$size" > "out.$w.$size.ref" 2> "err.$w.$size.ref" || rc=$?
    echo "$w size=$size reference rc=$rc time=$(( $(date +%s) - start ))s stdout sha256 $(sha256sum "out.$w.$size.ref" | cut -d' ' -f1)"
    sed 's/^/    | /' "out.$w.$size.ref" | head -12
    [ "$rc" = 0 ] || { echo "  reference run failed"; fail=1; continue; }
    if [ "$size" = "${FULL[$w]}" ]; then check "$w" "$size" tier4; else check "$w" "$size" interpreter; check "$w" "$size" tier3; fi
  done
done

if [ "$fail" = 0 ]; then
  echo "RESULT: heavy workloads (${WORKLOADS[*]}) identical to $REFNAME: full size on Tier-4, 1/16 size on interpreter and Tier-3"
  [ -n "$KEEP" ] || rm -rf "$WORK"
else
  echo "RESULT: heavy workloads: FAILED (work dir kept: $WORK)"
fi
exit "$fail"
