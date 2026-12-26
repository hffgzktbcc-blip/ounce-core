#!/usr/bin/env bash
# SVE programs: real upstream command-line programs, built with SVE auto-vectorisation and run on real files,
# natively on an AArch64 Linux machine with SVE and then under ounce-core at 128 and at 256 bits. Every run must exit
# 0 and print the same bytes. A correct program prints the same at any vector length, so one real chip is the reference for both
# widths. Nothing here is generated and no expected output is stored: every expectation is the native run in the
# same invocation.
#
# Programs: lz4, zstd, zlib's minigzip, xxhsum (which has hand-written SVE), the sqlite3 shell, and Lua running its
# own test files. Sources are the commits pinned in docs/verify/differential.json.
# Inputs: this machine's python3 executable, the GPL-3 text and the IANA time zone table.
#
# Needs AArch64 Ubuntu 24.04 with a C compiler (gcc or clang), git and python3.
#
# Usage:
#   OUNCE_CORE=target/release/ounce-core bash scripts/verify/sve_programs.sh [options]
#
# Options:
#   --out-dir DIR   write RESULTS.md and the outputs of any differing case here (default /tmp/ounce-sve-programs)
#   --work DIR      build and run directory, outside /tmp (default: a temporary one under $HOME, removed on exit)
#   -h, --help      this text
#
# Environment:
#   OUNCE_CORE      ounce-core binary (default target/release/ounce-core)
#   CC              AArch64 C compiler (default gcc)
#   MARCH           what to build for (default armv8.2-a+sve; armv9-a brings in SVE2)
#   REF             command put before each reference run, e.g. "qemu-aarch64 -cpu max,sve-default-vector-length=16"
#   WIDTHS          vector lengths to run under ounce-core (default "128 256")
#
# Exit status: 0 every case matches; 1 a case failed or differed; 2 bad usage or a missing tool or input.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
OUT_DIR=/tmp/ounce-sve-programs
WORK_ARG=""
while [ $# -gt 0 ]; do
  case $1 in
    --out-dir) OUT_DIR=${2:?--out-dir needs a directory}; shift 2 ;;
    --work) WORK_ARG=${2:?--work needs a directory}; shift 2 ;;
    -h | --help) sed -n '2,/^set -euo/p' "$0" | sed '$d' | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "unknown option: $1 (see --help)" >&2; exit 2 ;;
  esac
done

die() { echo "error: $*" >&2; exit 2; }

CC=${CC:-gcc}
OC=${OUNCE_CORE:-$ROOT/target/release/ounce-core}
[ -x "$OC" ] || die "ounce-core not found at $OC (cargo build --release)"
OC=$(cd "$(dirname "$OC")" && pwd)/$(basename "$OC")
read -r -a WIDTHS <<< "${WIDTHS:-128 256}"
read -r -a REF <<< "${REF:-}"
if [ "${#REF[@]}" -eq 0 ]; then
  [ "$(uname -s)/$(uname -m)" = Linux/aarch64 ] || die "no reference: need an AArch64 Linux host or REF"
  grep -qw sve /proc/cpuinfo || die "no reference: this CPU has no SVE"
  REFNAME="this AArch64 machine, natively"
else
  REFNAME="REF=${REF[*]}"
fi

if [ -n "$WORK_ARG" ]; then
  mkdir -p "$WORK_ARG"
  WORK=$(cd "$WORK_ARG" && pwd)
else
  WORK=$(mktemp -d "$HOME/sve-programs.XXXXXX")
  trap 'rm -rf "$WORK"' EXIT
fi
case $WORK in
  /tmp/* | /var/tmp/*) die "--work is under the guest's scratch /tmp, where ounce-core does not show host files" ;;
esac
mkdir -p "$OUT_DIR" "$WORK/bin" "$WORK/src" "$WORK/out"
OUT_DIR=$(cd "$OUT_DIR" && pwd)

# --- sources, then programs ----------------------------------------------------------------------
# prints "name<TAB>directory" for each pinned upstream, fetched and checked as verify_differential.py does
sources=$(python3 -B - "$ROOT" "$WORK/src" << 'PY_END'
import json
import pathlib
import sys

root, cache = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
sys.path.insert(0, str(root / "scripts"))
from verify_differential import fetch_upstream

manifest = json.loads((root / "docs/verify/differential.json").read_text())
upstream = {h["name"]: h.get("upstream") for h in manifest["harnesses"]}
for name in ("lz4", "zstd", "zlib", "xxhash", "sqlite", "lua"):
    print(f"{name}\t{fetch_upstream(upstream[name], cache)}")
PY_END
)
src() { awk -F'\t' -v n="$1" '$1 == n { print $2 }' <<< "$sources"; }

MARCH=${MARCH:-armv8.2-a+sve}
CFLAGS_SVE=(-O3 -march="$MARCH" -static -w)
build() { # name, compiler arguments
  local name=$1
  shift
  echo "building $name"
  "$CC" "${CFLAGS_SVE[@]}" "$@" -o "$WORK/bin/$name" || die "cannot build $name"
}
L=$(src lz4)
build lz4 -I"$L/lib" "$L"/lib/*.c "$L"/programs/*.c
Z=$(src zstd)
build zstd -DZSTD_DISABLE_ASM -I"$Z/lib" -I"$Z/lib/common" -I"$Z/programs" "$Z"/lib/common/*.c \
  "$Z"/lib/compress/*.c "$Z"/lib/decompress/*.c "$Z"/lib/dictBuilder/*.c "$Z"/programs/*.c
G=$(src zlib)
# clang rejects zlib's calls to read() and write() without the header its configure would name
build minigzip -DHAVE_UNISTD_H -I"$G" "$G"/*.c "$G/test/minigzip.c"
X=$(src xxhash)
build xxhsum -I"$X" "$X/xxhash.c" "$X"/cli/*.c
S=$(src sqlite)
build sqlite3 -DSQLITE_THREADSAFE=0 -DSQLITE_OMIT_LOAD_EXTENSION "$S/sqlite3.c" "$S/shell.c" -lm
U=$(src lua)
lua_sources=()
for f in "$U"/*.c; do
  case $(basename "$f") in
    onelua.c | ltests.c) ;;
    *) lua_sources+=("$f") ;;
  esac
done
build lua -DLUA_USE_POSIX "${lua_sources[@]}" -lm

# --- inputs --------------------------------------------------------------------------------------
cp "$(readlink -f /usr/bin/python3)" "$WORK/program.bin" || die "missing input /usr/bin/python3"
cp /usr/share/common-licenses/GPL-3 "$WORK/text.txt" || die "missing input GPL-3"
grep -v '^#' /usr/share/zoneinfo/zone1970.tab > "$WORK/zones.tab" || die "missing input zone1970.tab"
mkdir -p "$WORK/testes"
cp -r "$U/testes/." "$WORK/testes/"

# --- cases ---------------------------------------------------------------------------------------
RESULTS=$OUT_DIR/RESULTS.md
{
  echo "# SVE programs"
  echo
  echo "Reference: $REFNAME. ounce-core commit: $(git -C "$ROOT" rev-parse HEAD 2> /dev/null || echo unknown)."
  echo "Built with $("$CC" --version | head -n 1) for $MARCH."
  if [ "${#REF[@]}" -eq 0 ]; then
    echo "Reference CPU part $(awk -F': ' '/^CPU part/ { print $2; exit }' /proc/cpuinfo), vector length" \
      "$(($(cat /proc/sys/abi/sve_default_vector_length) * 8)) bits."
  fi
  echo
  echo "Inputs, sha256:"
  echo
  (cd "$WORK" && sha256sum program.bin text.txt zones.tab) | sed 's/^/    /'
  echo
  echo "| case | bits | result | status | bytes | sha256 |"
  echo "| --- | --- | --- | --- | --- | --- |"
} > "$RESULTS"
failed=0
ran=0

# Lua's tests print timings and the seeds and tallies of math.random, which differ between any two runs.
steady() { grep -v -E 'msec|random seeds|random range' "$1" || true; }

case_() { # name, filter, directory, input, program, arguments
  local name=$1 filter=$2 dir=$3 input=$4 program=$5 bits status ref_status
  shift 5
  local ref=$WORK/out/$name.ref
  ref_status=0
  (cd "$dir" && "${REF[@]}" "$WORK/bin/$program" "$@" < "$input" > "$ref" 2> "$ref.err") || ref_status=$?
  cat "$ref.err" >> "$ref" # the programs' own stderr is part of the output, after stdout on both sides
  $filter "$ref" > "$ref.kept"
  for bits in "${WIDTHS[@]}"; do
    local got=$WORK/out/$name.$bits verdict=PASS
    status=0
    (cd "$dir" && "$OC" run-elf --host-cwd --root=/ --sve-vl="$bits" --max-insns=100000000000 --stdin="$input" \
      "$WORK/bin/$program" -- "$@" > "$got" 2> "$got.err") || status=$?
    # as above; ounce-core's own report line is not the program's
    grep -v '^\[run-elf\] engine=' "$got.err" >> "$got" || true
    $filter "$got" > "$got.kept"
    ran=$((ran + 1))
    # two runs that fail alike are not a match
    if [ "$ref_status" != 0 ] || [ "$status" != 0 ] || ! cmp -s "$ref.kept" "$got.kept"; then
      verdict=FAIL
      failed=$((failed + 1))
      head -c 2000000 "$got" > "$OUT_DIR/$name.$bits.out"
      head -c 2000000 "$ref" > "$OUT_DIR/$name.ref.out"
    fi
    echo "$verdict $name at $bits bits"
    echo "| $name | $bits | $verdict | $status | $(stat -c %s "$got.kept") | \`$(sha256sum "$got.kept" | cut -c1-16)\` |" \
      >> "$RESULTS"
  done
}
same() { cat "$1"; }

case_ lz4-compress same "$WORK" "$WORK/program.bin" lz4 -9 -c
cp "$WORK/out/lz4-compress.ref" "$WORK/program.lz4"
case_ lz4-decompress same "$WORK" "$WORK/program.lz4" lz4 -d -c
case_ zstd-compress same "$WORK" "$WORK/program.bin" zstd -q -3 -c --single-thread
cp "$WORK/out/zstd-compress.ref" "$WORK/program.zst"
case_ zstd-decompress same "$WORK" "$WORK/program.zst" zstd -q -d -c
case_ zstd-level-19 same "$WORK" "$WORK/text.txt" zstd -q -19 -c --single-thread
case_ gzip-compress same "$WORK" "$WORK/program.bin" minigzip -9
cp "$WORK/out/gzip-compress.ref" "$WORK/program.gz"
case_ gzip-decompress same "$WORK" "$WORK/program.gz" minigzip -d
for h in 0 1 2 3; do
  case_ "xxhsum-H$h" same "$WORK" "$WORK/program.bin" xxhsum "-H$h"
done
case_ sqlite-queries same "$WORK" /dev/null sqlite3 :memory: -cmd ".mode tabs" \
  -cmd "create table z(cc,coord,tz,note)" -cmd ".import zones.tab z" \
  "select substr(tz,1,instr(tz,'/')-1) as area, count(*), min(tz), max(length(coord)), group_concat(cc)
   from z where tz like '%/%' group by area order by area;"
for t in math sort strings utf8 bitwise tpack; do
  # _port: the test suite's own switch for skipping what depends on the system, such as which locales it has
  case_ "lua-$t" steady "$WORK/testes" /dev/null lua -e "_port=true" "$t.lua"
done

{
  echo
  echo "$failed of $ran comparisons failed."
} >> "$RESULTS"
echo "wrote $RESULTS: $failed of $ran comparisons failed"
[ "$failed" -eq 0 ]
