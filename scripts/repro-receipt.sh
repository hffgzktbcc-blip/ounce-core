#!/usr/bin/env bash
# Reproducibility receipt: runs a small bundle of bundled AArch64 ELF fixtures
# across the engines this binary supports, checks they agree on exit code and
# stdout SHA-256, and prints a copy-pasteable Markdown receipt.
#
# Usage: scripts/repro-receipt.sh [--bin <path>] [--build [--jit]]
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
FIXTURES=(hello basic_math exitcode memory)
BIN=""
BUILD=0
JIT=0

usage() {
  echo "usage: $0 [--bin <path>] [--build [--jit]]" >&2
  exit 2
}

while [ $# -gt 0 ]; do
  case "$1" in
    --bin) [ $# -ge 2 ] || usage; BIN="$2"; shift 2 ;;
    --build) BUILD=1; shift ;;
    --jit) JIT=1; shift ;;
    -h|--help) usage ;;
    *) echo "unknown argument: $1" >&2; usage ;;
  esac
done

if [ "$BUILD" -eq 1 ]; then
  if [ "$JIT" -eq 1 ]; then
    (cd "$ROOT" && cargo build --release --locked --features native-jit)
  else
    (cd "$ROOT" && cargo build --release --locked)
  fi
fi

if [ -z "$BIN" ]; then
  if [ -x "$ROOT/target/release/ounce-core" ]; then
    BIN="$ROOT/target/release/ounce-core"
  elif command -v ounce-core >/dev/null 2>&1; then
    BIN="$(command -v ounce-core)"
  else
    echo "error: no ounce-core binary found; pass --bin or --build" >&2
    exit 2
  fi
fi
[ -x "$BIN" ] || { echo "error: not executable: $BIN" >&2; exit 2; }

if command -v sha256sum >/dev/null 2>&1; then
  sha256() { sha256sum | cut -d' ' -f1; }
else
  sha256() { shasum -a 256 | cut -d' ' -f1; }
fi

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

banner="$("$BIN" --version 2>&1 || true)"
version="$(printf '%s\n' "$banner" | grep -o 'OUNCE-CORE v[0-9][^ ]*' | head -1 | sed 's/OUNCE-CORE //' || true)"
version="${version:-unknown}"
tier4=0
if printf '%s\n' "$banner" | grep -q 'native-jit (Tier-4): *enabled'; then
  tier4=1
fi

commit="$(git -C "$ROOT" rev-parse HEAD 2>/dev/null || echo unknown)"
if [ "$commit" = unknown ]; then
  state="unknown"
elif [ -n "$(git -C "$ROOT" status --porcelain 2>/dev/null)" ]; then
  state="dirty"
else
  state="clean"
fi

host="$(uname -srm)"
cpu=""
if [ "$(uname -s)" = Darwin ]; then
  cpu="$(sysctl -n machdep.cpu.brand_string 2>/dev/null || true)"
elif [ -r /proc/cpuinfo ]; then
  cpu="$(grep -m1 -E '^(model name|Model|Hardware|Processor)[[:space:]]*:' /proc/cpuinfo | cut -d: -f2- | sed 's/^ *//' || true)"
fi
cpu="${cpu:-unknown}"
rustc_v="$(rustc --version 2>/dev/null || echo 'not installed')"

engines=(interpreter tier3)
[ "$tier4" -eq 1 ] && engines+=(tier4)
engines+=(native)

rows=()
norm=""
fail=0
skipped_native=0

for fx in "${FIXTURES[@]}"; do
  elf="$ROOT/tests/linux-elf/bin/$fx.elf"
  [ -f "$elf" ] || { echo "error: missing fixture $elf" >&2; exit 2; }
  ref_rc=""
  ref_sha=""
  for eng in "${engines[@]}"; do
    flags=(--cpu="$eng")
    [ "$eng" = native ] || flags+=(--deterministic)
    rc=0
    "$BIN" run-elf "$elf" "${flags[@]}" >"$TMP/out" 2>"$TMP/err" || rc=$?
    if [ "$eng" = native ] && [ "$rc" -eq 72 ]; then
      rows+=("| $fx | $eng | - | - | skipped (needs --features nce) |")
      skipped_native=1
      continue
    fi
    sum="$(sha256 <"$TMP/out")"
    if [ -z "$ref_rc" ]; then
      ref_rc="$rc"
      ref_sha="$sum"
    fi
    if [ "$rc" = "$ref_rc" ] && [ "$sum" = "$ref_sha" ]; then
      status=PASS
    else
      status=FAIL
      fail=1
    fi
    rows+=("| $fx | $eng | $rc | \`$sum\` | $status |")
    norm+="$fx $eng $rc $sum $status"$'\n'
  done
done

receipt_sha="$(printf '%s' "$norm" | sha256)"

echo '```markdown'
echo '### ounce-core reproducibility receipt'
echo
echo "- ounce-core: $version"
echo "- git commit: $commit ($state)"
echo "- host: $host"
echo "- cpu: $cpu"
echo "- rustc: $rustc_v"
if [ "$tier4" -eq 0 ]; then
  echo "- tier4: skipped (binary built without native-jit)"
fi
echo
echo '| fixture | engine | exit | stdout sha256 | result |'
echo '|---|---|---|---|---|'
printf '%s\n' "${rows[@]}"
echo
echo "Receipt SHA-256 (normalized results table): \`$receipt_sha\`"
if [ "$fail" -eq 0 ]; then
  echo "Overall: PASS"
else
  echo "Overall: FAIL"
fi
echo '```'

if [ "$fail" -ne 0 ]; then
  echo "error: engine disagreement detected" >&2
  exit 1
fi
