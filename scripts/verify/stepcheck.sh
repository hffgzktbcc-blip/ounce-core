#!/usr/bin/env bash
# stepcheck: compare ounce-core with the CPU this runs on, one instruction at a time (docs/verify/stepcheck/README.md).
# Builds tools/stepcheck, then scripts/verify/stepcheck.py runs basic_math, crypto_kat and lse_kat natively under
# ptrace single-step and in `run-elf --cpu=interpreter`, diffs the traces with `trace-diff`, and checks that a
# corrupted copy is caught. AArch64 Linux only. Exit status 0 only if every compared step matched.
#
# Usage: OUNCE_CORE=/path/to/ounce-core WORK=/path/to/dir bash scripts/verify/stepcheck.sh
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
OC="${OUNCE_CORE:-$ROOT/target/release/ounce-core}"
WORK="${WORK:-$(mktemp -d "${TMPDIR:-/tmp}/stepcheck.XXXXXX")}"

if [ "$(uname -s)-$(uname -m)" != "Linux-aarch64" ]; then
  echo "stepcheck needs an AArch64 Linux host (this is $(uname -s)-$(uname -m))" >&2
  exit 2
fi
test -x "$OC" || { echo "ounce-core not found at $OC; build with cargo build --release first" >&2; exit 1; }

mkdir -p "$WORK"
${CC:-cc} -O2 -Wall -Wextra -o "$WORK/stepcheck" "$ROOT/tools/stepcheck/stepcheck.c"
exec python3 "$ROOT/scripts/verify/stepcheck.py" --ounce-core "$OC" --stepcheck "$WORK/stepcheck" --work "$WORK" \
  "$ROOT"/tests/linux-elf/bin/{basic_math,crypto_kat,lse_kat}.elf
