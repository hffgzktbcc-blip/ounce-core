#!/usr/bin/env bash
# TinyCC compiles itself under ounce-core, compared byte for byte with a native AArch64 run.
#
# Fetches TinyCC at the pinned commit, builds it once as a static aarch64-linux-musl ELF (with the
# first-party driver docs/verify/tcc-selfhost/tcc_driver.c, which streams the object file to
# stdout), then makes that one ELF compile TinyCC's own single-file build (tcc.c with ONE_SOURCE)
# to an AArch64 object: natively, and under `ounce-core run-elf --root` on the interpreter,
# Tier-3 and Tier-4. Every engine's object must equal the native run's byte for byte.
#
#   ZIG=/path/to/zig-0.17.1/zig OUNCE_CORE=target/release/ounce-core scripts/verify/tcc.sh
#
# OUNCE_CORE must be built with `cargo build --release --features native-jit` (Tier-4).
# WORK (optional) is the scratch directory; by default a new temporary one, removed on success.
# The reference is the same ELF run directly, so it needs an AArch64 Linux host. On another host,
# set QEMU=qemu-aarch64 to use QEMU user mode (not a real chip) as the reference instead, or set
# EXPECT_SHA256 to compare with a recorded object hash. With EXPECT_SHA256 set, every object must
# also have that hash.
set -euo pipefail

PIN=79ba990875c3c316f8cd06672896063e38f40887
URL=https://github.com/TinyCC/tinycc
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
OC=${OUNCE_CORE:-$ROOT/target/release/ounce-core}
ZIG=${ZIG:?set ZIG to a Zig 0.17.1 binary}
KEEP=${WORK:+1}
WORK=${WORK:-$(mktemp -d "${TMPDIR:-/tmp}/tcc-verify.XXXXXX")}
OUT=/tmp/ounce-tcc-selfhost.o   # guest path; under run-elf it lives in the in-memory /tmp

[ -x "$OC" ] || { echo "ounce-core not found at $OC (set OUNCE_CORE)"; exit 2; }
"$ZIG" version | grep -qx '0.17.1' || { echo "ZIG must be Zig 0.17.1 (got $("$ZIG" version))"; exit 2; }
sha256() { if command -v sha256sum >/dev/null; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi; }
RECORDED=""
if [ "$(uname -s)/$(uname -m)" = Linux/aarch64 ] && [ -z "${QEMU:-}" ]; then
  REF=(); REFNAME="native AArch64 Linux"
elif [ -n "${QEMU:-}" ]; then
  read -r -a REF <<< "$QEMU"; REFNAME="QEMU user mode ($QEMU), not a real chip"
elif [ -n "${EXPECT_SHA256:-}" ]; then
  REF=(); REFNAME="the recorded hash"; RECORDED=1
else
  echo "the reference needs an AArch64 Linux host; elsewhere set QEMU=qemu-aarch64"; exit 2
fi
case "$REFNAME" in
  "native AArch64 Linux") echo "real-chip comparison: will run (an emulated arm64 container would be QEMU, not a real chip)" ;;
  *) echo "real-chip comparison: SKIPPED, reference is $REFNAME" ;;
esac
ZLIB=$(cd "$(dirname "$(command -v "$ZIG")")" && pwd)/lib
[ -d "$ZLIB/libc/include/generic-musl" ] || { echo "musl headers not found under $ZLIB/libc/include"; exit 2; }
echo "host: $(uname -sm); ounce-core: $("$OC" --version 2>/dev/null | grep -o 'v[0-9.]*' | head -1); zig: $("$ZIG" version); reference: $REFNAME; work: $WORK"

mkdir -p "$WORK"
if [ ! -d "$WORK/tinycc/.git" ]; then
  git init -q "$WORK/tinycc"
  git -C "$WORK/tinycc" fetch -q --depth 1 "$URL" "$PIN"
  git -C "$WORK/tinycc" checkout -q FETCH_HEAD
fi
got=$(git -C "$WORK/tinycc" rev-parse HEAD)
[ "$got" = "$PIN" ] || { echo "TinyCC checkout is $got, expected $PIN"; exit 1; }
echo "TinyCC at $got"

# Fixed configuration (instead of ./configure, whose config.h records the build host).
T="$WORK/tinycc"
cat > "$T/config.h" <<'CFG'
#define TCC_VERSION "0.9.28rc"
#define TCC_TARGET_ARM64 1
#define CONFIG_TCC_MUSL 1
#define CONFIG_TCC_ELFINTERP "/lib/ld-musl-aarch64.so.1"
#define CONFIG_TRIPLET "aarch64-linux-musl"
#define CONFIG_TCCDIR "lib/tcc"
#define CONFIG_TCC_SYSINCLUDEPATHS "inc/musl"
#define CONFIG_TCC_PREDEFS 1
CFG
( cd "$T" && "$ZIG" cc -DC2STR conftest.c -o c2str.exe && ./c2str.exe include/tccdefs.h tccdefs_.h )

# The compiler under test: one static AArch64 ELF.
G="$ZIG cc -target aarch64-linux-musl -O2"
$G -c -DONE_SOURCE=1 -Dmain=tcc_main -I"$T" "$T/tcc.c" -o "$WORK/tcc-one.o" 2> "$WORK/build.err"
$G -c "$ROOT/docs/verify/tcc-selfhost/tcc_driver.c" -o "$WORK/tcc_driver.o" 2>> "$WORK/build.err"
$G -static -no-pie "$WORK/tcc-one.o" "$WORK/tcc_driver.o" -o "$WORK/tcc.elf" 2>> "$WORK/build.err"
echo "tcc.elf sha256 $(sha256 "$WORK/tcc.elf")"

# Its input tree, seen as / by the guest and as the working directory by the native run.
R="$WORK/root"
rm -rf "$R"; mkdir -p "$R/src" "$R/inc/musl" "$R/lib/tcc"
cp "$T"/*.c "$T"/*.h "$T"/*.def "$R/src/"
cp -R "$T/include" "$R/lib/tcc/include"
for d in generic-musl aarch64-linux-musl aarch64-linux-any any-linux-any; do
  cp -R "$ZLIB/libc/include/$d/." "$R/inc/musl/"
done
ARGS=(-nostdinc -Ilib/tcc/include -Iinc/musl -Isrc -DONE_SOURCE=1 -c src/tcc.c -o "$OUT")
echo "command: tcc ${ARGS[*]}"

fail=0
if [ -z "$RECORDED" ]; then
rm -f "$OUT"
start=$(date +%s); rc=0
( cd "$R" && ${REF[@]+"${REF[@]}"} "$WORK/tcc.elf" "${ARGS[@]}" ) > "$WORK/out.ref" 2> "$WORK/err.ref" || rc=$?
rm -f "$OUT"
size=$(wc -c < "$WORK/out.ref" | tr -d ' ')
echo "reference ($REFNAME) rc=$rc bytes=$size sha256=$(sha256 "$WORK/out.ref") time=$(( $(date +%s) - start ))s"
if [ "$rc" != 0 ] || [ "$size" = 0 ]; then echo "reference run failed:"; tail -5 "$WORK/err.ref"; fail=1; fi
if [ -n "${EXPECT_SHA256:-}" ] && [ "$(sha256 "$WORK/out.ref")" != "$EXPECT_SHA256" ]; then echo "reference object differs from EXPECT_SHA256"; fail=1; fi
fi

for cpu in interpreter tier3 tier4; do
  start=$(date +%s); rc=0
  "$OC" run-elf --deterministic --cpu=$cpu --max-insns=1000000000000 --root="$R" "$WORK/tcc.elf" -- "${ARGS[@]}" \
    > "$WORK/out.$cpu" 2> "$WORK/err.$cpu" || rc=$?
  summary=$(grep -o '\[run-elf\] engine=.*' "$WORK/err.$cpu" | tail -1 || true)
  same=""
  if [ -n "$RECORDED" ]; then [ "$(sha256 "$WORK/out.$cpu")" != "$EXPECT_SHA256" ] || same=1
  elif [ "$fail" = 0 ] && cmp -s "$WORK/out.ref" "$WORK/out.$cpu"; then same=1; fi
  if [ "$rc" = 0 ] && [ -n "$same" ]; then verdict=identical
  else
    verdict=DIFFERENT; fail=1
    first=""
    [ -n "$RECORDED" ] || first=$(cmp "$WORK/out.ref" "$WORK/out.$cpu" 2>&1 | head -1 || true)
    echo "  first difference: ${first:-none (rc=$rc)}"; tail -3 "$WORK/err.$cpu"
  fi
  echo "$cpu rc=$rc bytes=$(wc -c < "$WORK/out.$cpu" | tr -d ' ') time=$(( $(date +%s) - start ))s $verdict $summary"
done

if [ "$fail" = 0 ]; then
  size=$(wc -c < "$WORK/out.tier4" | tr -d ' ')
  echo "object sha256: $(sha256 "$WORK/out.tier4")"
  echo "RESULT: TinyCC $PIN compiled itself ($size-byte AArch64 object) identically on interpreter, Tier-3 and Tier-4 and $REFNAME"
  [ -n "$KEEP" ] || rm -rf "$WORK"
else
  echo "RESULT: TinyCC $PIN: FAILED (work dir kept: $WORK)"
fi
exit "$fail"
