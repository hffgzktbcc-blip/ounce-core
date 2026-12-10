#!/usr/bin/env bash
# Rerun the SGP4 row of docs/verify/bigtech-2026-11-23.md and check it.
#
# Fetches dnwrnr/sgp4 at the pinned commit (and checks the sha256 of its SGP4-VER.TLE input), builds
# the native oracle and the -O2 / -O3 guest ELFs with docs/verify/bigtech/run_sgp4.sh, checks the
# oracle output against the committed docs/verify/sgp4-bigtech/expected.txt, then runs both ELFs on
# the interpreter, Tier-3 and Tier-4 with SGP4-VER.TLE on stdin.
#
# Pass/fail: the oracle must equal expected.txt, every run must exit 0, and all six outputs must be
# byte-identical to each other. Lines identical to the oracle are counted and reported but do not
# decide the result: the oracle uses the host (macOS) libm and the guest uses musl's libm, and the
# 23 Nov page already records that gap (962/1,222 lines). Set SGP4_MIN_ORACLE_LINES to also fail
# when fewer lines than that match the oracle.
#
# On a Linux AArch64 host (GitHub's ubuntu-24.04-arm) the static guest ELFs also run natively, so each
# engine's output must be byte-identical to the same ELF's native output (out.<elf>.native): the same
# musl libm, on real hardware. There the native oracle is built against glibc's libm, so it differs from
# the macOS-libm expected.txt; that is reported but does not fail the run (#675).
#
#   ZIG=/path/to/zig-0.17.1/zig OUNCE_CORE=target/release/ounce-core scripts/verify/sgp4.sh
#
# OUNCE_CORE must be built with `cargo build --release --features native-jit` (Tier-4).
#
# Optional: run the same checks on a downloaded TLE file instead of SGP4-VER.TLE.
#   SGP4_TLE_URL     https:// URL of the TLE file (file:// is accepted for local tests only)
#   SGP4_TLE_SHA256  sha256 the downloaded file must have (required with SGP4_TLE_URL; fails closed)
# With a custom TLE the expected.txt / macOS-oracle comparison is skipped (it covers SGP4-VER.TLE
# only). The pass/fail rule is otherwise the same: every run exits 0, all six outputs are
# byte-identical, and on Linux AArch64 each engine's output is byte-identical to the same ELF run
# natively. Off AArch64 that last check cannot run, and the RESULT line says so.
# WORK (optional) is the scratch directory; by default a new temporary one, removed on success.
set -euo pipefail

PIN=b915de601a4af0a9c1c61c54efaafb168ba3defb
URL=https://github.com/dnwrnr/sgp4
TLE_SHA256=42566494ca3b11313570dbf2c493a2dd13a93f86aa8f03d57a54e46d9db72c01
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
EXPECTED="$ROOT/docs/verify/sgp4-bigtech/expected.txt"
OC=${OUNCE_CORE:-$ROOT/target/release/ounce-core}
ZIG=${ZIG:?set ZIG to a Zig 0.17.1 binary}
MIN=${SGP4_MIN_ORACLE_LINES:-0}
KEEP=${WORK:+1}
WORK=${WORK:-$(mktemp -d "${TMPDIR:-/tmp}/sgp4-verify.XXXXXX")}

sha256() { if command -v sha256sum >/dev/null; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi; }
[ -x "$OC" ] || { echo "ounce-core not found at $OC (set OUNCE_CORE)"; exit 2; }
"$ZIG" version | grep -qx '0.17.1' || { echo "ZIG must be Zig 0.17.1 (got $("$ZIG" version))"; exit 2; }
echo "host: $(uname -sm); zig: $("$ZIG" version); work: $WORK"

mkdir -p "$WORK"
CUSTOM=""
if [ -n "${SGP4_TLE_URL:-}" ]; then
  [ -n "${SGP4_TLE_SHA256:-}" ] || { echo "SGP4_TLE_URL needs SGP4_TLE_SHA256"; exit 2; }
  case "$SGP4_TLE_URL" in https://*|file://*) ;; *) echo "SGP4_TLE_URL must start with https:// (file:// is for local tests)"; exit 2;; esac
  TLE="$WORK/input.tle"; CUSTOM=1
  curl -fsSL --retry 3 --max-time 120 -o "$TLE" "$SGP4_TLE_URL" || { echo "download of $SGP4_TLE_URL failed"; exit 1; }
  [ "$(sha256 "$TLE")" = "$SGP4_TLE_SHA256" ] || { echo "TLE sha256 differs from SGP4_TLE_SHA256"; exit 1; }
  echo "custom TLE: $SGP4_TLE_URL sha256 $SGP4_TLE_SHA256 ($(wc -l < "$TLE" | tr -d ' ') lines)"
fi
if [ ! -d "$WORK/sgp4/.git" ]; then
  git init -q "$WORK/sgp4"
  git -C "$WORK/sgp4" fetch -q --depth 1 "$URL" "$PIN"
  git -C "$WORK/sgp4" checkout -q FETCH_HEAD
fi
got=$(git -C "$WORK/sgp4" rev-parse HEAD)
[ "$got" = "$PIN" ] || { echo "sgp4 checkout is $got, expected $PIN"; exit 1; }
if [ -z "$CUSTOM" ]; then
  TLE="$WORK/sgp4/SGP4-VER.TLE"
  [ "$(sha256 "$TLE")" = "$TLE_SHA256" ] || { echo "SGP4-VER.TLE sha256 differs from the pin"; exit 1; }
  echo "sgp4 at $got; SGP4-VER.TLE sha256 $TLE_SHA256 ($(wc -l < "$TLE" | tr -d ' ') lines)"
else
  echo "sgp4 at $got"
fi

rm -rf "$WORK/h"; cp -R "$ROOT/docs/verify/bigtech" "$WORK/h"
BT="$WORK" ZIG="$ZIG" bash "$WORK/h/run_sgp4.sh"
cd "$WORK/h"

fail=0
hw=""
case "$(uname -sm)" in "Linux aarch64"|"Linux arm64") hw=1;; esac
if [ -n "$hw" ]; then
  echo "real-chip comparison: will run (an emulated arm64 container would be QEMU, not a real chip)"
else
  echo "real-chip comparison: SKIPPED, this host ($(uname -sm)) is not AArch64 Linux"
fi
if [ -n "$CUSTOM" ]; then
  echo "native oracle comparison skipped: expected.txt covers SGP4-VER.TLE only"
elif cmp -s sgp4.ref "$EXPECTED"; then
  echo "native oracle: $(wc -l < sgp4.ref | tr -d ' ') lines, identical to expected.txt"
elif [ -n "$hw" ]; then
  same_ref=$(comm -12 <(sort "$EXPECTED") <(sort sgp4.ref) | wc -l | tr -d ' ')
  echo "native oracle (this host's libm) differs from the macOS-libm expected.txt ($same_ref/$(wc -l < "$EXPECTED" | tr -d ' ') lines identical); not decisive on Linux, the native ELF runs below are"
else
  echo "native oracle differs from expected.txt"; fail=1
fi
if [ -n "$hw" ]; then
  for elf in sgp4_O2 sgp4_O3; do
    rc=0; ./"$elf" < "$TLE" > "out.$elf.native" 2> "err.$elf.native" || rc=$?
    [ "$rc" -eq 0 ] || { echo "$elf native rc=$rc"; fail=1; }
    echo "$elf native rc=$rc $(wc -l < "out.$elf.native" | tr -d ' ') lines"
  done
fi
total=$(wc -l < "$EXPECTED" | tr -d ' ')
first=""
for elf in sgp4_O2 sgp4_O3; do
  for cpu in interpreter tier3 tier4; do
    out="out.$elf.$cpu"; s=$(date +%s); rc=0
    "$OC" run-elf "$elf" --cpu=$cpu --max-insns=400000000000 --stdin="$TLE" > "$out" 2> "err.$elf.$cpu" || rc=$?
    e=$(date +%s)
    if [ -n "$CUSTOM" ]; then
      oracle="oracle-identical=n/a"
    else
      same=$(comm -12 <(sort "$EXPECTED") <(sort "$out") | wc -l | tr -d ' ')
      oracle="oracle-identical=$same/$total"
    fi
    [ -n "$first" ] || first="$out"
    if cmp -s "$out" "$first"; then agree=yes; else agree=NO; fail=1; fi
    native=""
    if [ -n "$hw" ]; then
      if cmp -s "$out" "out.$elf.native"; then native=" native-elf-identical=yes"; else native=" native-elf-identical=NO"; fail=1; fi
    fi
    [ "$rc" -eq 0 ] || fail=1
    [ -n "$CUSTOM" ] || [ "$same" -ge "$MIN" ] || fail=1
    echo "$elf $cpu rc=$rc $oracle same-as-$first=$agree$native time=$((e-s))s $(tail -n 1 "err.$elf.$cpu")"
  done
done

if [ "$fail" -eq 0 ]; then
  hwnote=""
  if [ -n "$hw" ]; then hwnote=" and to each ELF run natively on this host"; else hwnote="; real-chip comparison SKIPPED on this host"; fi
  if [ -n "$CUSTOM" ]; then
    echo "output sha256: $(sha256 "$first")"
    if [ -n "$hw" ]; then hwnote=" and to each ELF run natively on this host ($(uname -sm))"; else hwnote="; NO native AArch64 run on this host, so this is an engine-agreement check only"; fi
    echo "RESULT: sgp4 $PIN on custom TLE sha256 $SGP4_TLE_SHA256: all 6 runs (2 builds x 3 engines) exit 0 and are byte-identical to each other$hwnote; no comparison with the macOS-libm oracle (expected.txt covers SGP4-VER.TLE only)"
  else
    echo "RESULT: sgp4 $PIN: all 6 runs (2 builds x 3 engines) exit 0 and are byte-identical to each other$hwnote; $same/$total lines identical to the macOS-libm oracle"
  fi
  [ -n "$KEEP" ] || rm -rf "$WORK"
else
  echo "RESULT: sgp4 $PIN: FAILED (work dir kept: $WORK)"
fi
exit "$fail"
