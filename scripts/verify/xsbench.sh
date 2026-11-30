#!/usr/bin/env bash
# XSBench (ANL's Monte Carlo cross-section lookup proxy app) under ounce-core, compared with a native run.
#
# Fetches ANL-CESAR/XSBench at the pinned commit, builds the openmp-threading version single-threaded
# (a tiny first-party omp.h stub, written below, replaces OpenMP) as a static aarch64-linux-musl ELF at
# -O3, then runs `-s small -m history` natively and on the interpreter, Tier-3 and Tier-4.
#
# Pass/fail: every run exits 0, prints "Verification checksum: ... (Valid)" (XSBench's own reference
# for the small problem), and its output, minus the timing lines (Runtime, Lookups/s), is byte-identical
# to the native run's.
#
#   ZIG=/path/to/zig-0.17.1/zig OUNCE_CORE=target/release/ounce-core scripts/verify/xsbench.sh
#
# OUNCE_CORE must be built with `cargo build --release --features native-jit` (Tier-4).
# WORK (optional) is the scratch directory; by default a new temporary one, removed on success.
# The reference is the same ELF run directly, so it needs an AArch64 Linux host; elsewhere set
# QEMU=qemu-aarch64 to use QEMU user mode as the reference instead (said so in the output).
set -euo pipefail

PIN=ba08e5221af6106252b866e50ea123c69d31a4e2
URL=https://github.com/ANL-CESAR/XSBench
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
OC=${OUNCE_CORE:-$ROOT/target/release/ounce-core}
ZIG=${ZIG:?set ZIG to a Zig 0.17.1 binary}
KEEP=${WORK:+1}
WORK=${WORK:-$(mktemp -d "${TMPDIR:-/tmp}/xsbench-verify.XXXXXX")}
ARGS=(-s small -m history -t 1)
SMALL_ARGS=(-s small -m history -t 1 -p 20000)

[ -x "$OC" ] || { echo "ounce-core not found at $OC (set OUNCE_CORE)"; exit 2; }
"$ZIG" version | grep -qx '0.17.1' || { echo "ZIG must be Zig 0.17.1 (got $("$ZIG" version))"; exit 2; }
if [ "$(uname -s)/$(uname -m)" = Linux/aarch64 ] && [ -z "${QEMU:-}" ]; then
  REF=(); REFNAME="native AArch64 Linux"
elif [ -n "${QEMU:-}" ]; then
  read -r -a REF <<< "$QEMU"; REFNAME="QEMU user mode ($QEMU)"
else
  echo "the reference needs an AArch64 Linux host; elsewhere set QEMU=qemu-aarch64"; exit 2
fi
echo "host: $(uname -sm); zig: $("$ZIG" version); reference: $REFNAME; work: $WORK"

mkdir -p "$WORK"
if [ ! -d "$WORK/xsbench/.git" ]; then
  git init -q "$WORK/xsbench"
  git -C "$WORK/xsbench" fetch -q --depth 1 "$URL" "$PIN"
  git -C "$WORK/xsbench" checkout -q FETCH_HEAD
fi
got=$(git -C "$WORK/xsbench" rev-parse HEAD)
[ "$got" = "$PIN" ] || { echo "xsbench checkout is $got, expected $PIN"; exit 1; }

SRC="$WORK/xsbench/openmp-threading"
mkdir -p "$WORK/stub"
cat > "$WORK/stub/omp.h" <<'STUB'
/* Single-threaded stand-in for the few OpenMP calls XSBench makes (first-party, not OpenMP). */
#pragma once
#include <time.h>
static inline double omp_get_wtime(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return t.tv_sec + t.tv_nsec * 1e-9; }
static inline int omp_get_num_procs(void) { return 1; }
static inline void omp_set_num_threads(int n) { (void)n; }
static inline int omp_get_thread_num(void) { return 0; }
static inline int omp_get_num_threads(void) { return 1; }
STUB
ELF="$WORK/XSBench"
"$ZIG" cc -target aarch64-linux-musl -static -O3 -std=gnu99 -Wno-unknown-pragmas -I"$WORK/stub" \
  "$SRC"/Main.c "$SRC"/io.c "$SRC"/Simulation.c "$SRC"/GridInit.c "$SRC"/XSutils.c "$SRC"/Materials.c \
  -lm -o "$ELF"
echo "xsbench at $got; built $ELF (-O3, static musl)"

cd "$WORK"
strip_t() { grep -v -E 'Runtime|Lookups/s|Initialization Complete' "$1"; }
fail=0
rc=0; "${REF[@]}" "$ELF" "${ARGS[@]}" > out.native 2> err.native || rc=$?
grep -q 'Verification checksum: .*(Valid)' out.native || { echo "native run has no Valid checksum"; fail=1; }
echo "native rc=$rc $(grep 'Verification checksum' out.native || true)"
[ "$rc" -eq 0 ] || fail=1
strip_t out.native > cmp.native
for cpu in tier3 tier4; do
  s=$(date +%s); rc=0
  "$OC" run-elf "$ELF" --cpu=$cpu --max-insns=400000000000 -- "${ARGS[@]}" > "out.$cpu" 2> "err.$cpu" || rc=$?
  e=$(date +%s)
  strip_t "out.$cpu" > "cmp.$cpu"
  if cmp -s "cmp.$cpu" cmp.native; then same=yes; else same=NO; fail=1; fi
  grep -q 'Verification checksum: .*(Valid)' "out.$cpu" || fail=1
  [ "$rc" -eq 0 ] || fail=1
  echo "$cpu full rc=$rc native-identical=$same time=$((e-s))s $(grep 'Verification checksum' "out.$cpu" || tail -n 1 "err.$cpu")"
done
# The interpreter is too slow for the full problem inside the job limit, so it runs a smaller one
# (SMALL_ARGS); the program's built-in checksum is only defined for the default size, so here the
# check is byte-identical output to a native run of the same smaller problem.
nrc=0; "${REF[@]}" "$ELF" "${SMALL_ARGS[@]}" > out.native.small 2> err.native.small || nrc=$?
# Off the default size the program exits 1 (no reference checksum), so the exit code must match native's.
strip_t out.native.small > cmp.native.small
s=$(date +%s); rc=0
"$OC" run-elf "$ELF" --cpu=interpreter --max-insns=400000000000 -- "${SMALL_ARGS[@]}" > out.interpreter 2> err.interpreter || rc=$?
e=$(date +%s)
strip_t out.interpreter > cmp.interpreter
if cmp -s cmp.interpreter cmp.native.small; then same=yes; else same=NO; fail=1; fi
[ "$rc" -eq "$nrc" ] || fail=1
echo "interpreter reduced (${SMALL_ARGS[*]}) rc=$rc native-identical=$same time=$((e-s))s $(grep 'Verification checksum' out.interpreter || tail -n 1 err.interpreter)"

if [ "$fail" -eq 0 ]; then
  echo "RESULT: xsbench $PIN: native, Tier-3 and Tier-4 exit 0 with a Valid checksum and identical output; the interpreter matches native on the reduced problem (timing lines excluded)"
  [ -n "$KEEP" ] || rm -rf "$WORK"
else
  echo "RESULT: xsbench $PIN: FAILED (work dir kept: $WORK)"
fi
exit "$fail"
