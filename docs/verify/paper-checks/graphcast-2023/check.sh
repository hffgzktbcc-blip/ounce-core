#!/usr/bin/env bash
# Paper check: build graphcast.c as a static aarch64 ELF and run it on ounce-core (`run-elf`, Tier-3);
# require PASS and stdout equal to expected.txt byte for byte. If a host C compiler is present, also
# build the same source natively (-ffp-contract=off) and require identical output.
# Usage: docs/verify/paper-checks/graphcast-2023/check.sh <new out dir> [path to ounce-core]
set -euo pipefail
out="${1:?usage: check.sh <new out dir> [ounce-core binary]}"
bin="${2:-target/release/ounce-core}"
here="$(cd "$(dirname "$0")" && pwd)"
[ ! -e "$out" ] || { echo "$out already exists" >&2; exit 1; }
mkdir -p "$out"

if command -v ld.lld >/dev/null 2>&1; then LD=(ld.lld); else
  sysroot="$(rustc --print sysroot)"; host="$(rustc -vV | sed -n 's/^host: //p')"
  LD=("$sysroot/lib/rustlib/$host/bin/rust-lld" -flavor gnu)
  export DYLD_FALLBACK_LIBRARY_PATH="$sysroot/lib" LD_LIBRARY_PATH="$sysroot/lib"
fi
clang --target=aarch64-linux-gnu -O1 -ffreestanding -fno-builtin -fno-stack-protector -fno-pic -mno-outline-atomics \
  -ffp-contract=off -c "$here/graphcast.c" -o "$out/graphcast.o"
"${LD[@]}" -static -nostdlib -e _start "$out/graphcast.o" -o "$out/graphcast.elf"

status=0
"$bin" run-elf "$out/graphcast.elf" --cpu=tier3 --report-json="$out/report.json" > "$out/stdout.txt" 2> "$out/stderr.txt" || status=$?
if [ "$status" -ne 0 ]; then echo "DOES NOT MATCH OWN C: program exited $status" >&2; cat "$out/stdout.txt" >&2; exit 1; fi
if ! diff -u "$here/expected.txt" "$out/stdout.txt" > "$out/diff.txt"; then
  echo "DOES NOT MATCH OWN C: output differs from expected.txt" >&2; cat "$out/diff.txt" >&2; exit 1; fi

native="not compared (no host compiler)"
if clang -O1 -ffp-contract=off -DHOST "$here/graphcast.c" -o "$out/graphcast_host" 2>/dev/null; then
  "$out/graphcast_host" > "$out/host_stdout.txt"
  cmp -s "$out/host_stdout.txt" "$out/stdout.txt" || { echo "DOES NOT MATCH OWN C: native output differs from ounce-core's" >&2; diff "$out/host_stdout.txt" "$out/stdout.txt" >&2; exit 1; }
  native="identical to a native $(uname -m) build"
fi
echo "MATCHES OWN C (not paper reproduction): GraphCast-style icosahedral mesh + GNN C program (graphcast.c), Tier-3, output $native (report: $out/report.json)"
