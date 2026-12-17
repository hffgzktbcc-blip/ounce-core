#!/usr/bin/env bash
# External conformance scoreboards: run third-party AArch64 test suites under ounce-core and compare every
# test with a named reference (native AArch64 Linux, or qemu-aarch64). Nothing is skipped or hidden: every
# test lands in exactly one bucket and the failing/unsupported names are listed in the report.
#
#   scripts/verify/external_scoreboards.sh <qemu-tcg|musl-libc-test|gcc-torture|compcert-c|micropython|csmith|yarpgen|all> [options]
#
#   --bin <path>        ounce-core binary (default target/release/ounce-core). Tier-4 is run only if the
#                       binary reports "native-jit (Tier-4): enabled" (build with --features native-jit).
#   --out <dir>         report directory (default ./external-scoreboards-<date>)
#   --limit <N>         run only the first N tests of each suite (smoke runs)
#   --timeout <sec>     wall-clock limit per run, reference included (default 15; 1200 for compcert-c,
#                       whose programs take minutes on the interpreter)
#   --ref <native|qemu|auto>
#                       reference: native needs an AArch64 Linux host; qemu uses $QEMU (default
#                       qemu-aarch64); auto picks native on AArch64 Linux, else qemu. Default auto.
#   --no-fail-on-gap    exit 0 even when a test mismatches (the report still lists it)
#   --build-only        fetch and compile only (no reference, no ounce-core runs); exit 1 on BUILD_FAIL
#   -h, --help
#
# Environment: ZIG (command that runs Zig 0.17.1, default "zig"; e.g. ZIG="python3 -m ziglang"),
# QEMU (qemu-aarch64 command), WORK (scratch dir; kept when set), KEEP_WORK=1.
#
# Per-test target features for the qemu-tcg sources are in suite_qemu_tcg (zig takes -mcpu=generic+feature); a source Zig
# cannot build stays a visible BUILD_FAIL.
# csmith builds Csmith from a pinned commit (host C++ compiler, cmake and m4 needed), generates one program per
# seed 1..N (N = 100, or --limit), compiles each with Zig at -O1, -O2 and -O3 and compares every run with the
# reference run of the same ELF. A Csmith program prints a checksum of its globals, so a wrong value shows up as
# a stdout mismatch. Generation is deterministic per seed for a given Csmith commit, so a run can be repeated.
# yarpgen builds YARPGen (v2, the loop-oriented generator on intel/yarpgen main) from a pinned commit with the host
# C++ compiler (no cmake), generates one program per seed 1..N (N = 100, or --limit), compiles driver.c and func.c
# with Zig at -O1, -O2 and -O3 and compares every run with the reference run of the same ELF. A YARPGen program
# prints one decimal hash of its globals, so a wrong value shows up as a stdout mismatch.
# micropython builds the unix port and runs every tests/basics/*.py with that ELF. PASS means "same as the
# reference run of the same build", not "what MicroPython's own run-tests.py expects".
# Buckets: PASS, FAIL_OUTPUT_MISMATCH, FAIL_EXIT_MISMATCH, FAIL_SIGNAL_MISMATCH, UNSUPPORTED_SYSCALL,
# UNSUPPORTED_INSN, TIMEOUT, BUILD_FAIL (engine "build", separate from runtime results). A run is judged
# against the reference run of the same ELF: killing signal first, then exit status, then stdout bytes.
# For each test that ran and did not pass, <out>/failure-logs/<suite>/ keeps the first 64 KiB of stdout and
# stderr from the engine run and from the reference run; MANIFEST.txt lists their checksums.
# Exit status: 1 if any FAIL_* bucket is non-empty (unless --no-fail-on-gap), 2 on usage/tool errors, including
# an engine run that exits 126 or 127 (even with --no-fail-on-gap).
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
QEMU_URL="https://github.com/qemu/qemu"
QEMU_TAG="v9.2.0"
QEMU_PIN="ae35f033b874c627d81d51070187fbf55f0bf1a7"
LIBCTEST_URL="https://repo.or.cz/libc-test.git"
LIBCTEST_PIN="63e36e934e8f2bedf645303a90b64098e2af6c8f"
GCC_URL="https://github.com/gcc-mirror/gcc"
GCC_TAG="releases/gcc-14.2.0"
GCC_PIN="04696df09633baf97cdbbdd6e9929b9d472161d3"
MANIFEST_IN="$ROOT/scripts/verify/gcc_torture_manifest.txt"
# The test/ submodule of CompCert v3.16; its C programs are in c/. Fetched at run time, never committed here.
CCTESTS_URL="https://github.com/AbsInt/CompCert-small-tests"
CCTESTS_PIN="ddb2ea33a776bb576edb79a4476b06280087fb84"
UPY_URL="https://github.com/micropython/micropython"
UPY_TAG="v1.29.0"
UPY_PIN="0fd6c573ea815774668bbb16b8e197c8822368b2"
# Csmith has no 2.4.0 tag upstream; the commit below is master as of 2 Mar 2026.
CSMITH_URL="https://github.com/csmith-project/csmith"
CSMITH_PIN="0cdc710315cfee9035e22ef4363ca479270d1934"
CSMITH_SEEDS=100
CS_TIMEOUT=120  # per run, reference included; the interpreter is slow on the larger programs
YG_URL="https://github.com/intel/yarpgen"
YG_PIN="95bbeab657f1dbcbc37d3b55c6f06455aed02b54"  # main as of 29 Nov 2026 (no release tags)
YG_SEEDS=100
YG_TIMEOUT=120  # per run, reference included
MAX_INSNS=2000000000000
LOG_CAP=65536

BIN="$ROOT/target/release/ounce-core"
OUT=""
LIMIT=""
TIMEOUT=15
TIMEOUT_SET=0
CC_TIMEOUT=1200
REFMODE=auto
FAIL_ON_GAP=1
BUILD_ONLY=0
CMD=""

usage() { sed -n '2,/^set -euo/p' "$0" | sed '$d' | sed 's/^# \{0,1\}//'; }
die() { echo "error: $*" >&2; exit 2; }

while [ $# -gt 0 ]; do
  case "$1" in
    qemu-tcg|musl-libc-test|gcc-torture|compcert-c|micropython|csmith|yarpgen|all) [ -z "$CMD" ] || die "more than one subcommand"; CMD=$1 ;;
    --bin) [ $# -ge 2 ] || die "--bin needs a value"; BIN=$2; shift ;;
    --bin=*) BIN=${1#*=} ;;
    --out) [ $# -ge 2 ] || die "--out needs a value"; OUT=$2; shift ;;
    --out=*) OUT=${1#*=} ;;
    --limit) [ $# -ge 2 ] || die "--limit needs a value"; LIMIT=$2; shift ;;
    --limit=*) LIMIT=${1#*=} ;;
    --timeout) [ $# -ge 2 ] || die "--timeout needs a value"; TIMEOUT=$2; TIMEOUT_SET=1; shift ;;
    --timeout=*) TIMEOUT=${1#*=}; TIMEOUT_SET=1 ;;
    --ref) [ $# -ge 2 ] || die "--ref needs a value"; REFMODE=$2; shift ;;
    --ref=*) REFMODE=${1#*=} ;;
    --no-fail-on-gap) FAIL_ON_GAP=0 ;;
    --build-only) BUILD_ONLY=1 ;;
    -h|--help) usage; exit 0 ;;
    *) die "unknown argument: $1 (see --help)" ;;
  esac
  shift
done
[ -n "$CMD" ] || { usage >&2; exit 2; }
case "$TIMEOUT" in ''|*[!0-9]*) die "--timeout must be a positive integer" ;; esac
[ "$TIMEOUT" -gt 0 ] || die "--timeout must be a positive integer"
[ "$TIMEOUT_SET" = 0 ] || CC_TIMEOUT=$TIMEOUT
if [ -n "$LIMIT" ]; then
  case "$LIMIT" in ''|*[!0-9]*) die "--limit must be a positive integer" ;; esac
  [ "$LIMIT" -gt 0 ] || die "--limit must be a positive integer"
fi
case "$REFMODE" in native|qemu|auto) ;; *) die "--ref must be native, qemu or auto" ;; esac
[ -n "$OUT" ] || OUT="$PWD/external-scoreboards-$(date +%F)"

sha256() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1
  else shasum -a 256 "$1" | cut -d' ' -f1; fi
}

# ---- tools ------------------------------------------------------------------------------------------
read -r -a ZIGCMD <<< "${ZIG:-zig}"
ZIGV=$("${ZIGCMD[@]}" version 2>/dev/null) || die "cannot run Zig (set ZIG to a Zig 0.17.1 command)"
[ "$ZIGV" = "0.17.1" ] || die "expected Zig 0.17.1, got $ZIGV"
for t in git make python3; do command -v "$t" >/dev/null 2>&1 || die "$t not found"; done

if [ "$BUILD_ONLY" = 0 ]; then
  [ -x "$BIN" ] || die "ounce-core not found at $BIN (build with cargo build --release --features native-jit)"
  BIN="$(cd "$(dirname "$BIN")" && pwd)/$(basename "$BIN")"  # each test runs from its own directory
  TO=$(command -v timeout || command -v gtimeout || true)
  [ -n "$TO" ] || die "timeout (coreutils) not found"
  HOST_OS_ARCH="$(uname -s)/$(uname -m)"
  NATIVE_OK=0
  case "$HOST_OS_ARCH" in Linux/aarch64|Linux/arm64) NATIVE_OK=1 ;; esac
  REF=()
  case "$REFMODE" in
    native) [ "$NATIVE_OK" = 1 ] || die "--ref native needs an AArch64 Linux host (this is $HOST_OS_ARCH)"
            REFNAME="native AArch64 Linux" ;;
    qemu)   read -r -a REF <<< "${QEMU:-qemu-aarch64}"
            command -v "${REF[0]}" >/dev/null 2>&1 || die "${REF[0]} not found"
            REFNAME="QEMU user mode (${REF[*]})" ;;
    auto)   if [ "$NATIVE_OK" = 1 ] && [ -z "${QEMU:-}" ]; then REFNAME="native AArch64 Linux"
            else
              read -r -a REF <<< "${QEMU:-qemu-aarch64}"
              command -v "${REF[0]}" >/dev/null 2>&1 || die "no reference: this is $HOST_OS_ARCH and ${REF[0]} was not found"
              REFNAME="QEMU user mode (${REF[*]})"
            fi ;;
  esac
  ENGINES="interpreter tier3"
  if "$BIN" --version 2>/dev/null | grep -q 'native-jit (Tier-4): *enabled'; then ENGINES="$ENGINES tier4"; fi
  OUNCE_VERSION=$("$BIN" --version 2>/dev/null | grep -o 'v[0-9][0-9.]*' | head -1 || true)
else
  REFNAME="none (--build-only)"; ENGINES=""; OUNCE_VERSION=""
fi

mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"
KEEP=${WORK:+1}; KEEP=${KEEP:-${KEEP_WORK:-}}
WORK=${WORK:-$(mktemp -d "${TMPDIR:-/tmp}/ext-scoreboards.XXXXXX")}
mkdir -p "$WORK"
WORK="$(cd "$WORK" && pwd)"
if [ -z "$KEEP" ]; then trap 'rm -rf "$WORK"' EXIT; fi

RECORDS="$OUT/records.tsv"
: > "$RECORDS"
rm -rf "$OUT/failure-logs"  # logs from an earlier run into the same --out
PINS="$OUT/.pins"
: > "$PINS"

# ---- recording and classification -------------------------------------------------------------------
clean() { printf '%s' "$1" | tr '\t\r\n' '   ' | cut -c1-240; }
record() { # suite test engine bucket detail
  printf '%s\t%s\t%s\t%s\t%s\n' "$1" "$2" "$3" "$4" "$(clean "${5:-}")" >> "$RECORDS"
}
sig_of() { if [ "$1" -gt 128 ] && [ "$1" -le 192 ]; then echo $(($1 - 128)); else echo 0; fi; }

RC=0
run_capture() { # prefix dir cmd...   (stdout -> prefix.out, stderr -> prefix.err, status -> RC)
  local pfx=$1 dir=$2; shift 2
  RC=0
  ( cd "$dir" && "$TO" "$TIMEOUT" "$@" </dev/null >"$pfx.out" 2>"$pfx.err" ) || RC=$?
}

classify() { # suite test engine prefix refprefix rc refrc
  local suite=$1 test=$2 eng=$3 p=$4 rp=$5 rc=$6 rrc=$7 sc nr nm
  if [ "$rc" = 124 ]; then record "$suite" "$test" "$eng" TIMEOUT "no result within ${TIMEOUT}s (ref rc=$rrc)"; return; fi
  sc=$(grep -Eio 'unimplemented (linux )?syscall [0-9]+ *(\([A-Za-z0-9_]+\))?' "$p.err" | head -1 || true)
  if [ -n "$sc" ]; then
    nr=$(printf '%s' "$sc" | grep -Eo '[0-9]+' | head -1)
    nm=$(printf '%s' "$sc" | grep -Eo '\([A-Za-z0-9_]+\)' | tr -d '()' | head -1 || true)
    record "$suite" "$test" "$eng" UNSUPPORTED_SYSCALL "syscall $nr ${nm:-unnamed}"; return
  fi
  if grep -qi 'unimplemented instruction' "$p.err"; then
    record "$suite" "$test" "$eng" UNSUPPORTED_INSN "$(grep -i -m1 'unimplemented instruction' "$p.err")"; return
  fi
  local s rs; s=$(sig_of "$rc"); rs=$(sig_of "$rrc")
  if [ "$s" != "$rs" ]; then record "$suite" "$test" "$eng" FAIL_SIGNAL_MISMATCH "signal $s (rc=$rc), ref signal $rs (rc=$rrc)"; return; fi
  if [ "$rc" != "$rrc" ]; then record "$suite" "$test" "$eng" FAIL_EXIT_MISMATCH "rc=$rc, ref rc=$rrc"; return; fi
  if ! cmp -s "$p.out" "$rp.out"; then
    record "$suite" "$test" "$eng" FAIL_OUTPUT_MISMATCH "stdout differs: $(cmp "$rp.out" "$p.out" 2>&1 | head -1)"; return
  fi
  record "$suite" "$test" "$eng" PASS "rc=$rc"
}

keep_logs() { # suite safe-name engine|ref   (copy that run's and the reference run's output into the report)
  local from="$WORK/run/$1/$2" to="$OUT/failure-logs/$1" who ext
  mkdir -p "$to"
  for who in "$3" ref; do
    for ext in out err; do head -c "$LOG_CAP" "$from.$who.$ext" > "$to/$2.$who.$ext"; done
  done
}

GUEST_FLAGS=()  # extra run-elf flags a suite needs
GUEST_ARGS=()   # arguments for the test program, the same for the reference and every engine
run_test() { # suite test elf
  local suite=$1 test=$2 elf=$3 t eng rrc safe
  safe=$(printf '%s' "$test" | tr '/@ ' '___')
  t="$WORK/run/$suite"; mkdir -p "$t"
  run_capture "$t/$safe.ref" "$(dirname "$elf")" ${REF[@]+"${REF[@]}"} "$elf" ${GUEST_ARGS[@]+"${GUEST_ARGS[@]}"}
  rrc=$RC
  if [ "$rrc" = 124 ]; then record "$suite" "$test" ref TIMEOUT "reference timed out after ${TIMEOUT}s; engines not run"; keep_logs "$suite" "$safe" ref; return; fi
  for eng in $ENGINES; do
    run_capture "$t/$safe.$eng" "$(dirname "$elf")" "$BIN" run-elf --deterministic ${GUEST_FLAGS[@]+"${GUEST_FLAGS[@]}"} --cpu="$eng" --max-insns=$MAX_INSNS "$elf" ${GUEST_ARGS[@]+-- "${GUEST_ARGS[@]}"}
    # 126/127: the shell or timeout could not execute the binary. That is a broken run, not a test result.
    case "$RC" in 126|127) die "engine $eng on $suite $test exited $RC: $(clean "$(head -c 200 "$t/$safe.$eng.err")")" ;; esac
    classify "$suite" "$test" "$eng" "$t/$safe.$eng" "$t/$safe.ref" "$RC" "$rrc"
    [ "$(tail -n 1 "$RECORDS" | cut -f4)" = PASS ] || keep_logs "$suite" "$safe" "$eng"
  done
}

# ---- fetching ---------------------------------------------------------------------------------------
fetch_pin() { # dir url sha filter(yes|no) [sparse paths...]
  local dir=$1 url=$2 sha=$3 filter=$4; shift 4
  mkdir -p "$dir"; git -C "$dir" init -q
  if [ "$filter" = yes ]; then
    git -C "$dir" fetch -q --depth 1 --filter=blob:none "$url" "$sha"
    if [ $# -gt 0 ]; then git -C "$dir" sparse-checkout set --no-cone "$@"; fi
  else
    git -C "$dir" fetch -q --depth 1 "$url" "$sha"
  fi
  git -C "$dir" checkout -q FETCH_HEAD
  [ "$(git -C "$dir" rev-parse HEAD)" = "$sha" ] || die "checkout of $url is not $sha"
}

CCARGS=(cc -target aarch64-linux-musl -static)
zcc() { "${ZIGCMD[@]}" "${CCARGS[@]}" "$@"; }

# ---- suites -----------------------------------------------------------------------------------------
suite_qemu_tcg() {
  local s=qemu-tcg src="$WORK/qemu" bdir="$WORK/build/qemu-tcg" n=0 f name flags d
  echo "==> $s: fetching qemu/qemu $QEMU_TAG ($QEMU_PIN)"
  fetch_pin "$src" "$QEMU_URL" "$QEMU_PIN" yes '/tests/tcg/aarch64/' '/tests/tcg/multiarch/'
  printf 'qemu-tcg\t%s\t%s (%s)\n' "$QEMU_PIN" "$QEMU_URL" "$QEMU_TAG" >> "$PINS"
  d="$src/tests/tcg/aarch64"; mkdir -p "$bdir"
  for f in $(ls "$d" | grep -E '\.(c|S)$' | grep -v '\.inc\.c$' | LC_ALL=C sort); do
    [ -z "$LIMIT" ] || [ "$n" -lt "$LIMIT" ] || break
    n=$((n + 1)); name=${f%.*}
    case "$name" in
      sve-*|sme-*) flags="-mcpu=generic+v8_2a+sve" ;;
      mte-*)       flags="-mcpu=generic+v8_5a+mte" ;;
      pauth-*)     flags="-mcpu=generic+v8_3a+pauth" ;;
      bti-1|bti-3) flags="-mcpu=generic+v8_5a -nostdlib" ;;
      bti-*)       flags="-mcpu=generic+v8_5a" ;;
      dcpop)       flags="-mcpu=generic+v8_2a" ;;
      dcpodp)      flags="-mcpu=generic+v8_5a" ;;
      test-826)    flags="-mcpu=generic+v8_2a+sve" ;;
      test-aes)    flags="-mcpu=generic+aes" ;;
      *)           flags="-mcpu=generic" ;;
    esac
    # shellcheck disable=SC2086
    if zcc -O1 -w $flags -I"$d" -I"$src/tests/tcg/multiarch" -o "$bdir/$name" "$d/$f" -lm 2> "$bdir/$name.build.err"; then
      [ "$BUILD_ONLY" = 1 ] && record "$s" "$name" build BUILT "" || run_test "$s" "$name" "$bdir/$name"
    else
      record "$s" "$name" build BUILD_FAIL "$(head -c 200 "$bdir/$name.build.err")"
    fi
  done
  echo "    $s: $n tests"
}

suite_musl_libc_test() {
  local s=musl-libc-test src="$WORK/libc-test" cat n=0 f name target out
  echo "==> $s: fetching libc-test ($LIBCTEST_PIN)"
  fetch_pin "$src" "$LIBCTEST_URL" "$LIBCTEST_PIN" no
  printf 'musl-libc-test\t%s\t%s\n' "$LIBCTEST_PIN" "$LIBCTEST_URL" >> "$PINS"
  echo "==> $s: building functional, math, regression (aarch64-linux-musl)"
  local cc="${ZIGCMD[*]} ${CCARGS[*]} -O1 -w"
  ( cd "$src" && make -k -j"$(getconf _NPROCESSORS_ONLN 2>/dev/null || echo 2)" B=build \
      CC="$cc" AR="${ZIGCMD[*]} ar" RANLIB="${ZIGCMD[*]} ranlib" build/common/libtest.a \
      >"$WORK/libc-test.libtest.log" 2>&1 ) || true
  for cat in functional math regression; do
    for f in $(ls "$src/src/$cat" | grep -E '\.c$' | LC_ALL=C sort); do
      [ -z "$LIMIT" ] || [ "$n" -lt "$LIMIT" ] || break 2
      name=${f%.c}
      if [ "$cat" = math ]; then target="build/math/$name.exe"; else target="build/$cat/$name-static.exe"; fi
      n=$((n + 1))
      out="$src/$target"
      ( cd "$src" && make -k B=build CC="$cc" AR="${ZIGCMD[*]} ar" RANLIB="${ZIGCMD[*]} ranlib" \
          LDLIBS="build/common/libtest.a -lm" "$target" >"$WORK/libc-test.$cat.$name.log" 2>&1 ) || true
      if [ -x "$out" ] && ! grep -q '^BUILDERROR' "$WORK/libc-test.$cat.$name.log"; then
        [ "$BUILD_ONLY" = 1 ] && record "$s/$cat" "$name" build BUILT "" || run_test "$s/$cat" "$name" "$out"
      else
        record "$s/$cat" "$name" build BUILD_FAIL "$(grep -m1 -E 'error:|^BUILDERROR' "$WORK/libc-test.$cat.$name.log" || echo 'no binary produced')"
      fi
    done
  done
  echo "    $s: $n tests"
}

suite_gcc_torture() {
  local s=gcc-torture src="$WORK/gcc" bdir="$WORK/build/gcc-torture" n=0 name opt bin d paths=()
  [ -f "$MANIFEST_IN" ] || die "missing $MANIFEST_IN"
  while read -r name; do case "$name" in ''|'#'*) ;; *) paths+=("/gcc/testsuite/gcc.c-torture/execute/$name") ;; esac; done < "$MANIFEST_IN"
  echo "==> $s: fetching gcc $GCC_TAG ($GCC_PIN), ${#paths[@]} tests from the manifest"
  fetch_pin "$src" "$GCC_URL" "$GCC_PIN" yes "${paths[@]}"
  printf 'gcc-torture\t%s\t%s (%s)\n' "$GCC_PIN" "$GCC_URL" "$GCC_TAG" >> "$PINS"
  d="$src/gcc/testsuite/gcc.c-torture/execute"; mkdir -p "$bdir"
  for p in ${paths[@]+"${paths[@]}"}; do
    [ -z "$LIMIT" ] || [ "$n" -lt "$LIMIT" ] || break
    name=$(basename "$p"); n=$((n + 1))
    for opt in O0 O3; do
      bin="$bdir/${name%.c}.$opt"
      if zcc -"$opt" -w -std=gnu89 -I"$d" -o "$bin" "$d/$name" -lm 2> "$bin.build.err"; then
        [ "$BUILD_ONLY" = 1 ] && record "$s" "${name%.c}@$opt" build BUILT "" || run_test "$s" "${name%.c}@$opt" "$bin"
      else
        record "$s" "${name%.c}@$opt" build BUILD_FAIL "$(head -c 200 "$bin.build.err")"
      fi
    done
  done
  echo "    $s: $n tests x 2 optimisation levels"
}

suite_compcert_c() {
  local s=compcert-c src="$WORK/compcert-tests" bdir="$WORK/build/compcert-c" n=0 f name opt bin
  local TIMEOUT=$CC_TIMEOUT  # seen by run_test and run_capture (bash dynamic scope)
  echo "==> $s: fetching CompCert-small-tests ($CCTESTS_PIN)"
  fetch_pin "$src" "$CCTESTS_URL" "$CCTESTS_PIN" no
  printf 'compcert-c\t%s\t%s\n' "$CCTESTS_PIN" "$CCTESTS_URL" >> "$PINS"
  mkdir -p "$bdir/Results"
  local GUEST_FLAGS=(--root="$bdir" --host-cwd)  # run-elf hides host files unless asked
  # knucleotide.c opens this path relative to its working directory, which is the folder of the ELF.
  cp "$src/c/Results/knucleotide-input.txt" "$bdir/Results/"
  for f in $(ls "$src/c" | grep -E '\.c$' | LC_ALL=C sort); do
    [ -z "$LIMIT" ] || [ "$n" -lt "$LIMIT" ] || break
    n=$((n + 1)); name=${f%.c}
    for opt in O0 O2 O3; do
      bin="$bdir/$name.$opt"
      # Zig turns on undefined-behaviour traps at -O0; they stop sha3 and nsievebits early on any host.
      if zcc -"$opt" -w -fno-sanitize=undefined -o "$bin" "$src/c/$f" -lm 2> "$bin.build.err"; then
        [ "$BUILD_ONLY" = 1 ] && record "$s" "$name@$opt" build BUILT "" || run_test "$s" "$name@$opt" "$bin"
      else
        record "$s" "$name@$opt" build BUILD_FAIL "$(head -c 200 "$bin.build.err")"
      fi
    done
  done
  echo "    $s: $n programs x 3 optimisation levels"
}

suite_csmith() {
  local s=csmith src="$WORK/csmith" bdir="$WORK/build/csmith" n=0 seed opt bin total=$CSMITH_SEEDS cs t
  [ -z "$LIMIT" ] || [ "$LIMIT" -ge "$total" ] || total=$LIMIT
  for t in cmake m4 c++; do command -v "$t" >/dev/null 2>&1 || die "csmith needs $t on the host"; done
  echo "==> $s: fetching Csmith ($CSMITH_PIN) and building it with the host compiler"
  fetch_pin "$src" "$CSMITH_URL" "$CSMITH_PIN" no
  printf 'csmith\t%s\t%s\n' "$CSMITH_PIN" "$CSMITH_URL" >> "$PINS"
  mkdir -p "$bdir"
  if ! { cmake -S "$src" -B "$src/build" -DCMAKE_BUILD_TYPE=Release -DCMAKE_POLICY_VERSION_MINIMUM=3.5 \
           && cmake --build "$src/build" -j 4; } > "$bdir/csmith-build.log" 2>&1; then
    record "$s" csmith-itself build BUILD_FAIL "$(grep -m1 -i 'error' "$bdir/csmith-build.log" || echo 'cmake failed')"
    return
  fi
  cs="$src/build/src/csmith"
  local TIMEOUT=$CS_TIMEOUT  # seen by run_test and run_capture (bash dynamic scope)
  for seed in $(seq 1 "$total"); do
    n=$((n + 1))
    if ! "$cs" --seed "$seed" > "$bdir/s$seed.c" 2> "$bdir/s$seed.gen.err"; then
      record "$s" "seed$seed" build BUILD_FAIL "csmith failed: $(head -c 200 "$bdir/s$seed.gen.err")"
      continue
    fi
    for opt in O1 O2 O3; do
      bin="$bdir/s$seed.$opt"
      if zcc -"$opt" -w -fno-sanitize=undefined -I"$src/runtime" -I"$src/build/runtime" -o "$bin" "$bdir/s$seed.c" -lm 2> "$bin.build.err"; then
        [ "$BUILD_ONLY" = 1 ] && record "$s" "seed$seed@$opt" build BUILT "" || run_test "$s" "seed$seed@$opt" "$bin"
      else
        record "$s" "seed$seed@$opt" build BUILD_FAIL "$(head -c 200 "$bin.build.err")"
      fi
    done
  done
  echo "    $s: $n generated programs x 3 optimisation levels"
}

suite_yarpgen() {
  local s=yarpgen src="$WORK/yarpgen" bdir="$WORK/build/yarpgen" n=0 seed opt bin total=$YG_SEEDS yg gd
  [ -z "$LIMIT" ] || [ "$LIMIT" -ge "$total" ] || total=$LIMIT
  command -v c++ >/dev/null 2>&1 || die "yarpgen needs c++ on the host"
  echo "==> $s: fetching YARPGen ($YG_PIN) and building it with the host compiler"
  fetch_pin "$src" "$YG_URL" "$YG_PIN" no
  printf 'yarpgen\t%s\t%s\n' "$YG_PIN" "$YG_URL" >> "$PINS"
  mkdir -p "$bdir"
  yg="$bdir/yarpgen"
  # The generator is a handful of .cpp files, so it is built directly instead of through cmake.
  # shellcheck disable=SC2046
  if ! c++ -std=c++17 -O1 -w -o "$yg" $(ls "$src"/src/*.cpp | grep -v '_test\.cpp$') > "$bdir/yarpgen-build.log" 2>&1; then
    record "$s" yarpgen-itself build BUILD_FAIL "$(grep -m1 -i 'error' "$bdir/yarpgen-build.log" || echo 'c++ failed')"
    return
  fi
  local TIMEOUT=$YG_TIMEOUT  # seen by run_test and run_capture (bash dynamic scope)
  for seed in $(seq 1 "$total"); do
    n=$((n + 1)); gd="$bdir/s$seed"; mkdir -p "$gd"
    if ! "$yg" --std=c -s "$seed" -o "$gd" > "$gd/gen.out" 2> "$gd/gen.err"; then
      record "$s" "seed$seed" build BUILD_FAIL "yarpgen failed: $(head -c 200 "$gd/gen.err")"
      continue
    fi
    for opt in O1 O2 O3; do
      bin="$gd/prog.$opt"
      if zcc -"$opt" -w -fno-sanitize=undefined -I"$gd" -o "$bin" "$gd/driver.c" "$gd/func.c" 2> "$bin.build.err"; then
        [ "$BUILD_ONLY" = 1 ] && record "$s" "seed$seed@$opt" build BUILT "" || run_test "$s" "seed$seed@$opt" "$bin"
      else
        record "$s" "seed$seed@$opt" build BUILD_FAIL "$(head -c 200 "$bin.build.err")"
      fi
    done
  done
  echo "    $s: $n generated programs x 3 optimisation levels"
}

suite_micropython() {
  local s=micropython src="$WORK/micropython" bdir="$WORK/build/micropython" n=0 f skipped=0 refbad=0 wrap t
  echo "==> $s: fetching micropython $UPY_TAG ($UPY_PIN)"
  fetch_pin "$src" "$UPY_URL" "$UPY_PIN" no
  printf 'micropython\t%s\t%s (%s)\n' "$UPY_PIN" "$UPY_URL" "$UPY_TAG" >> "$PINS"
  mkdir -p "$bdir"
  # MicroPython preprocesses several sources, or stdin, in one -E call, and zig cc then loses the libc
  # include paths. Give it one real file at a time.
  wrap="$WORK/upy-cc"
  {
    echo '#!/usr/bin/env bash'
    printf 'ZCC=(%s)\n' "$(printf '%q ' "${ZIGCMD[@]}" "${CCARGS[@]}")"
    cat <<'WRAP'
opts=(); srcs=(); pp=0; tmp=""
for a in "$@"; do
  case "$a" in
    -E) pp=1; opts+=("$a") ;;
    -) tmp=$(mktemp -d) || exit; cat > "$tmp/stdin.c"; srcs+=("$tmp/stdin.c") ;;
    *.c) srcs+=("$a") ;;
    *) opts+=("$a") ;;
  esac
done
[ "$pp" = 1 ] || exec "${ZCC[@]}" "$@"
rc=0
for f in "${srcs[@]}"; do "${ZCC[@]}" "${opts[@]}" -I. "$f" || { rc=$?; break; }; done
[ -z "$tmp" ] || rm -rf "$tmp"
exit $rc
WRAP
  } > "$wrap"
  chmod +x "$wrap"
  echo "==> $s: building the unix port (standard variant, static; no ffi, btree, ssl or frozen modules)"
  # LDFLAGS_ARCH is set because on a macOS build host the Makefile would pass Apple linker flags.
  if ! make -C "$src/ports/unix" -j"$(getconf _NPROCESSORS_ONLN 2>/dev/null || echo 2)" VARIANT=standard \
      BUILD="$bdir/obj" CC="$wrap" LDFLAGS_EXTRA=-static LDFLAGS_ARCH=-Wl,--gc-sections \
      CFLAGS_EXTRA=-fno-sanitize=undefined FROZEN_MANIFEST= MICROPY_PY_FFI=0 MICROPY_PY_BTREE=0 \
      MICROPY_PY_SSL=0 STRIP= SIZE=true > "$bdir/build.log" 2>&1; then
    record "$s" micropython build BUILD_FAIL "$(grep -m1 'error' "$bdir/build.log" || echo 'make failed')"
    return
  fi
  cp "$bdir/obj/micropython" "$src/tests/basics/micropython.elf"
  if [ "$BUILD_ONLY" = 1 ]; then record "$s" micropython build BUILT ""; return; fi
  local GUEST_FLAGS=(--root="$src/tests/basics" --host-cwd) GUEST_ARGS=()
  for f in $(ls "$src/tests/basics" | grep -E '\.py$' | LC_ALL=C sort); do
    [ -z "$LIMIT" ] || [ "$n" -lt "$LIMIT" ] || break
    n=$((n + 1)); GUEST_ARGS=("$f")
    run_test "$s" "${f%.py}" "$src/tests/basics/micropython.elf"
    t="$WORK/run/$s/${f%.py}.ref"
    if [ "$(head -n 1 "$t.out")" = SKIP ]; then skipped=$((skipped + 1)); fi
    case "$(awk -F'\t' -v s="$s" -v n="${f%.py}" '$1 == s && $2 == n && $4 == "PASS" {print $5; exit}' "$RECORDS")" in
      ''|rc=0) ;; *) refbad=$((refbad + 1)) ;;
    esac
  done
  echo "    $s: $n tests; the reference printed SKIP for $skipped; $refbad passing tests exit nonzero"
}

case "$CMD" in
  csmith) suite_csmith ;;
  yarpgen) suite_yarpgen ;;
  qemu-tcg) suite_qemu_tcg ;;
  musl-libc-test) suite_musl_libc_test ;;
  gcc-torture) suite_gcc_torture ;;
  compcert-c) suite_compcert_c ;;
  micropython) suite_micropython ;;
  all) suite_qemu_tcg; suite_musl_libc_test; suite_gcc_torture; suite_compcert_c; suite_micropython; suite_csmith; suite_yarpgen ;;
esac

# ---- report -----------------------------------------------------------------------------------------
CPU=$( { lscpu 2>/dev/null | sed -n 's/^Model name:[[:space:]]*//p' | head -1; } || true)
[ -n "$CPU" ] || CPU=$(sysctl -n machdep.cpu.brand_string 2>/dev/null || true)
[ -n "$CPU" ] || CPU=$(uname -m)
CCV=$("${ZIGCMD[@]}" "${CCARGS[@]}" --version 2>/dev/null | head -1 || true)
REFV=""
if [ "$BUILD_ONLY" = 0 ]; then
  if [ ${#REF[@]} -gt 0 ]; then REFV=$("${REF[@]}" --version 2>/dev/null | head -1 || true); else REFV="$(uname -sr) (kernel)"; fi
fi
META="$OUT/.meta"
{
  printf 'date\t%s\n' "$(date -u +%FT%TZ)"
  printf 'subcommand\t%s\n' "$CMD"
  printf 'host\t%s\n' "$(uname -srm)"
  printf 'cpu\t%s\n' "$CPU"
  printf 'zig\t%s\n' "$ZIGV"
  printf 'c_compiler\t%s\n' "$CCV"
  printf 'ounce_core\t%s\n' "${OUNCE_VERSION:-n/a}"
  printf 'ounce_core_sha\t%s\n' "$(git -C "$ROOT" rev-parse HEAD 2>/dev/null || echo unknown)"
  printf 'ounce_core_bin_sha256\t%s\n' "$( [ -x "$BIN" ] && sha256 "$BIN" || echo n/a)"
  printf 'reference\t%s\n' "$REFNAME"
  printf 'reference_version\t%s\n' "${REFV:-n/a}"
  printf 'engines\t%s\n' "${ENGINES:-none}"
  printf 'limit\t%s\n' "${LIMIT:-none}"
  printf 'timeout_s\t%s\n' "$TIMEOUT"
  case "$CMD" in compcert-c|all) printf 'compcert_c_timeout_s\t%s\n' "$CC_TIMEOUT" ;; esac
  case "$CMD" in csmith|all) printf 'csmith_timeout_s\t%s\n' "$CS_TIMEOUT" ;; esac
  case "$CMD" in yarpgen|all) printf 'yarpgen_timeout_s\t%s\n' "$YG_TIMEOUT" ;; esac
  printf 'build_only\t%s\n' "$BUILD_ONLY"
  printf 'fail_on_gap\t%s\n' "$FAIL_ON_GAP"
} > "$META"

python3 -I - "$OUT" <<'PY'
import collections, json, os, sys
out = sys.argv[1]
def rd(name):
    with open(os.path.join(out, name), encoding="utf-8") as f:
        return [l.rstrip("\n").split("\t") for l in f if l.strip()]
meta = {r[0]: r[1] if len(r) > 1 else "" for r in rd(".meta")}
pins = [dict(suite=r[0], sha=r[1], source=r[2]) for r in rd(".pins")]
recs = [dict(suite=r[0], test=r[1], engine=r[2], bucket=r[3], detail=r[4] if len(r) > 4 else "") for r in rd("records.tsv")]
buckets = ["PASS", "FAIL_OUTPUT_MISMATCH", "FAIL_EXIT_MISMATCH", "FAIL_SIGNAL_MISMATCH",
           "UNSUPPORTED_SYSCALL", "UNSUPPORTED_INSN", "TIMEOUT", "BUILD_FAIL"]
table = collections.OrderedDict()
for r in recs:
    key = (r["suite"], r["engine"])
    table.setdefault(key, collections.Counter())[r["bucket"]] += 1
gap = sum(1 for r in recs if r["bucket"].startswith("FAIL_"))
doc = {"schema": "ounce.external-scoreboards.v1", "meta": meta, "pinned_upstream": pins,
       "buckets": buckets,
       "summary": [dict(suite=k[0], engine=k[1], counts={b: c[b] for b in buckets if c[b]}) for k, c in table.items()],
       "mismatches": gap, "records": recs}
with open(os.path.join(out, "scoreboard.json"), "w", encoding="utf-8") as f:
    json.dump(doc, f, indent=2, sort_keys=False); f.write("\n")
L = ["# External conformance scoreboards", "",
     "Reference: **%s**. Each test is judged against the reference run of the same ELF (killing signal, then exit status, then stdout bytes). "
     "The engines share one decoder, so agreement between them is regression evidence only. Counts are for the tests listed below; limit: %s."
     % (meta["reference"], meta["limit"]), ""]
if meta["build_only"] == "1":
    L += ["**Build-only run: nothing was executed, so there are no runtime results.**", ""]
if meta["fail_on_gap"] == "0" and gap:
    L += ["**%d runtime mismatch(es) recorded (run with --no-fail-on-gap); see the failing list.**" % gap, ""]
L += ["## Summary", "", "| suite | engine | " + " | ".join(b for b in buckets + ["BUILT"]) + " | total |",
      "|---|---|" + "---|" * (len(buckets) + 2)]
for (suite, eng), c in table.items():
    L.append("| %s | %s | %s | %d |" % (suite, eng, " | ".join(str(c[b]) for b in buckets + ["BUILT"]), sum(c.values())))
L += ["", "## Environment", ""]
for k in ["date", "host", "cpu", "zig", "c_compiler", "ounce_core", "ounce_core_sha", "ounce_core_bin_sha256",
          "reference", "reference_version", "engines", "timeout_s", "compcert_c_timeout_s", "csmith_timeout_s", "yarpgen_timeout_s"]:
    L.append("- %s: `%s`" % (k, meta.get(k, "")))
L += ["", "## Pinned upstream", ""]
for p in pins:
    L.append("- %s: `%s` (%s)" % (p["suite"], p["sha"], p["source"]))
L += ["", "## Failing, unsupported, timed-out and unbuilt tests", ""]
bad = [r for r in recs if r["bucket"] not in ("PASS", "BUILT")]
if not bad:
    L.append("None.")
else:
    L += ["| suite | test | engine | category | detail |", "|---|---|---|---|---|"]
    for r in bad:
        L.append("| %s | `%s` | %s | %s | %s |" % (r["suite"], r["test"], r["engine"], r["bucket"], r["detail"].replace("|", "\\|")))
L.append("")
with open(os.path.join(out, "SCOREBOARD.md"), "w", encoding="utf-8") as f:
    f.write("\n".join(L))
print("mismatches:%d" % gap)
PY
GAP=$(awk -F'\t' '$4 ~ /^FAIL_/ {n++} END {print n+0}' "$RECORDS")
rm -f "$META" "$PINS"

{
  echo "# external-validation scoreboards: sha256 of each file in this folder (ounce-artifacts ./verify.sh format), generated $(date -u +%FT%TZ) by scripts/verify/external_scoreboards.sh $CMD"
  for f in SCOREBOARD.md scoreboard.json records.tsv; do printf '%s  %s\n' "$(sha256 "$OUT/$f")" "$f"; done
  if [ -d "$OUT/failure-logs" ]; then
    (cd "$OUT" && find failure-logs -type f | LC_ALL=C sort) |
      while IFS= read -r f; do printf '%s  %s\n' "$(sha256 "$OUT/$f")" "$f"; done
  fi
} > "$OUT/MANIFEST.txt"

echo "==> report: $OUT/SCOREBOARD.md"
awk -F'\t' '{c[$1" "$3" "$4]++} END {for (k in c) print "    " k ": " c[k]}' "$RECORDS" | LC_ALL=C sort
if [ "$BUILD_ONLY" = 1 ]; then
  if grep -q -F "	BUILD_FAIL	" "$RECORDS"; then echo "RESULT: build-only: BUILD_FAIL present"; exit 1; fi
  echo "RESULT: build-only: all built"; exit 0
fi
if [ "$GAP" -gt 0 ]; then
  echo "RESULT: $GAP mismatch(es) against $REFNAME"
  [ "$FAIL_ON_GAP" = 0 ] || exit 1
  echo "(--no-fail-on-gap: exiting 0)"
else
  echo "RESULT: no mismatches against $REFNAME (unsupported/timeouts/build failures, if any, are in the report)"
fi
exit 0
