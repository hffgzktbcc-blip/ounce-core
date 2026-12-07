#!/usr/bin/env bash
# F1 telemetry verification under ounce-core, on the SYNTHETIC sample in
# docs/verify/f1-lap-harness/telemetry/.
#
# Part 1 (always): f1_telemetry.c, a FastF1-style pipeline in C, built static for aarch64-linux-musl
# (-O2, Zig 0.17.1). Pass: the reference run equals the committed expected.txt; its lap, distance and
# time-at-distance lines equal the ones in fastf1_expected.txt (written by real FastF1 3.6.1); and the
# interpreter, Tier-3 and Tier-4 output is byte-identical to the reference.
#
# Part 2 (when FASTF1_ROOT is set): real CPython running the real FastF1 Telemetry class under
# ounce-core. Pass: the native output equals fastf1_expected.txt and each engine's equals it too.
# Needs a build of ounce-core that can import NumPy (see the sample's README).
#
# Usage:
#   ZIG=/path/to/zig OUNCE_CORE=target/release/ounce-core bash scripts/verify/f1_telemetry.sh
#
# Environment:
#   ZIG             Zig 0.17.1 binary (default: zig on PATH)
#   OUNCE_CORE      ounce-core binary, built with --features native-jit for Tier-4
#   REF             command prefix that runs an AArch64 Linux ELF (e.g. "qemu-aarch64"); default: native
#   ENGINES         engines for part 1 (default "interpreter tier3 tier4")
#   FASTF1_ROOT     --root for part 2: "/" on an AArch64 Linux host, or an AArch64 root file system
#   FASTF1_PYTHON   host path of the python3 ELF, inside FASTF1_ROOT
#   FASTF1_SITE     with FASTF1_ROOT=/: the `pip install --target` directory
#   FASTF1_REF      command that runs python natively; the python path as the guest sees it and its
#                   arguments are appended (default with FASTF1_ROOT=/: none, run it directly)
#   FASTF1_ENGINES  engines for part 2 (default "tier3 tier4"; the interpreter takes much longer)
#   MAX_INSNS       instruction budget per ounce-core run (default 400000000000)
#
# Exit status: 0 all checks pass; 1 a check failed; 2 bad setup.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
H=$ROOT/docs/verify/f1-lap-harness/telemetry
OC=${OUNCE_CORE:-$ROOT/target/release/ounce-core}
ZIG=${ZIG:-$(command -v zig || true)}
MAX_INSNS=${MAX_INSNS:-400000000000}
read -r -a ENGINES <<< "${ENGINES:-interpreter tier3 tier4}"
read -r -a FASTF1_ENGINES <<< "${FASTF1_ENGINES:-tier3 tier4}"

die() { echo "error: $*" >&2; exit 2; }
if [ -z "$ZIG" ] || [ ! -x "$ZIG" ]; then die "set ZIG to a Zig 0.17.1 binary"; fi
"$ZIG" version | grep -qx '0.17.1' || die "ZIG must be Zig 0.17.1"
[ -x "$OC" ] || die "ounce-core not found at $OC"
OC=$(cd "$(dirname "$OC")" && pwd)/$(basename "$OC")
if [ -n "${REF:-}" ]; then
  read -r -a REF_CMD <<< "$REF"
else
  [ "$(uname -s)/$(uname -m)" = Linux/aarch64 ] || die "no reference: need an AArch64 Linux host or REF=qemu-aarch64"
  REF_CMD=(env)
fi

# Under $ROOT/target so that a VM that mounts the home directory can run the reference.
mkdir -p "$ROOT/target"
WORK=$(mktemp -d "$ROOT/target/f1-telemetry.XXXXXX")
trap 'rm -rf "$WORK"' EXIT
mkdir -p "$WORK/sample"
cp "$H/car.csv" "$H/pos.csv" "$H/laps.csv" "$WORK/sample/"

FAILS=0
check() { # NAME EXPECTED ACTUAL
  if cmp -s "$2" "$3"; then
    echo "PASS $1"
  else
    echo "FAIL $1"
    diff "$2" "$3" | head -n 10 || true
    FAILS=$((FAILS + 1))
  fi
}
shared() { grep -E '^(lap |  rel_|  t_at_)' "$1"; }

"$ZIG" cc -target aarch64-linux-musl -static -O2 -ffp-contract=off -fno-math-errno -Wall -Wextra -Werror \
  "$H/f1_telemetry.c" -o "$WORK/f1_telemetry"
"${REF_CMD[@]}" "$WORK/f1_telemetry" "$WORK/sample" < /dev/null > "$WORK/ref.txt"
check "c reference equals expected.txt" "$H/expected.txt" "$WORK/ref.txt"
shared "$H/fastf1_expected.txt" > "$WORK/fastf1.shared"
shared "$WORK/ref.txt" > "$WORK/ref.shared"
check "c lap and distance lines equal real FastF1's ($(wc -l < "$WORK/fastf1.shared" | tr -d ' ') lines)" \
  "$WORK/fastf1.shared" "$WORK/ref.shared"
for cpu in "${ENGINES[@]}"; do
  "$OC" run-elf "$WORK/f1_telemetry" "--cpu=$cpu" "--max-insns=$MAX_INSNS" --root="$WORK/sample" -- / \
    > "$WORK/$cpu.txt" 2> "$WORK/$cpu.err" || { echo "FAIL c $cpu exit $?"; tail -n 5 "$WORK/$cpu.err"; FAILS=$((FAILS + 1)); continue; }
  check "c $cpu equals reference" "$WORK/ref.txt" "$WORK/$cpu.txt"
done

if [ -n "${FASTF1_ROOT:-}" ]; then
  : "${FASTF1_PYTHON:?set FASTF1_PYTHON to the python3 ELF inside FASTF1_ROOT}"
  if [ "$FASTF1_ROOT" = / ]; then
    : "${FASTF1_SITE:?with FASTF1_ROOT=/ set FASTF1_SITE}"
    dir=$WORK/sample
    guest_python=$FASTF1_PYTHON
    args=(-W ignore "$dir/f1_fastf1.py" "$dir" "$FASTF1_SITE")
  else
    dir=$FASTF1_ROOT/f1-sample
    mkdir -p "$dir"
    cp "$WORK"/sample/*.csv "$dir/"
    guest_python=/${FASTF1_PYTHON#"$FASTF1_ROOT"/}
    args=(-W ignore /f1-sample/f1_fastf1.py /f1-sample)
  fi
  cp "$H/f1_fastf1.py" "$dir/"
  read -r -a PYREF <<< "${FASTF1_REF:-env}"
  "${PYREF[@]}" "$guest_python" "${args[@]}" < /dev/null > "$WORK/py-ref.txt"
  check "FastF1 native equals fastf1_expected.txt" "$H/fastf1_expected.txt" "$WORK/py-ref.txt"
  for cpu in "${FASTF1_ENGINES[@]}"; do
    "$OC" run-elf "$FASTF1_PYTHON" "--cpu=$cpu" "--max-insns=$MAX_INSNS" --root="$FASTF1_ROOT" -- "${args[@]}" \
      > "$WORK/py-$cpu.txt" 2> "$WORK/py-$cpu.err" || { echo "FAIL FastF1 $cpu exit $?"; tail -n 5 "$WORK/py-$cpu.err"; FAILS=$((FAILS + 1)); continue; }
    tail -n 1 "$WORK/py-$cpu.err"
    check "FastF1 $cpu equals fastf1_expected.txt" "$H/fastf1_expected.txt" "$WORK/py-$cpu.txt"
  done
fi

echo "failures: $FAILS"
[ "$FAILS" = 0 ] || exit 1
