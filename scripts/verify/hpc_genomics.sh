#!/usr/bin/env bash
# Scientific-code verification: minimap2 (genomics) and HPCG (TOP500 benchmark) under ounce-core.
#
# Builds two pinned, unmodified upstream codebases as static aarch64-linux-musl ELFs (-O2, Zig 0.17.1)
# and runs each on a reference (native AArch64 Linux, or QEMU user mode where given) and on the
# interpreter, Tier-3 and Tier-4 engines of ounce-core.
#
#   minimap2  lh3/minimap2 tag v2.31, built with arm_neon=1 aarch64=1 and a static zlib (madler/zlib v1.3.1).
#             Runs `-x asm5 -c -t 1` on its bundled test/MT-human.fa vs test/MT-orang.fa.
#             Pass: exit 0 and the PAF on stdout has the same SHA-256 as the reference's.
#   HPCG      hpcg-benchmark/hpcg commit 114602d, serial build (-DHPCG_NO_MPI -DHPCG_NO_OPENMP).
#             Runs `--nx=16 --ny=16 --nz=16 --rt=0`. HPCG writes its results only to files in the
#             working directory. The reference's deterministic lines (PASSED/FAILED results, symmetry
#             departures, iteration counts, scaled residuals, the run log's per-call residuals) are
#             hashed. An ounce-core engine passes only if it exits 0 and shows the same lines on stdout.
#
# Inputs: minimap2's two bundled mitochondrial genomes are recorded sequences. HPCG takes no input data:
# it generates its own sparse system by design, as the standard benchmark does.
#
# Nothing is patched and no expected value is stored: every expectation comes from the reference run in
# the same invocation. A failure (missing syscall, instruction, runtime dependency, mismatch) is recorded
# with its category in RESULTS.md and results.json, and the script exits non-zero.
#
# Usage:
#   ZIG=/path/to/zig OUNCE_CORE=target/release/ounce-core bash scripts/verify/hpc_genomics.sh [options]
#
# Options:
#   --out-dir DIR   write RESULTS.md, results.json, MANIFEST.txt here (default /tmp/ounce-hpc-genomics)
#   --work DIR      scratch directory (default: a new temporary one, removed on exit unless KEEP_WORK=1)
#   --only NAME     run only `minimap2` or `hpcg`
#   --dry-run       check tools and print the plan; fetch, build and run nothing
#   -h, --help      this text
#
# Environment:
#   ZIG             Zig 0.17.1 binary (default: zig on PATH)
#   OUNCE_CORE      ounce-core binary, built with --features native-jit for Tier-4 (default target/release/ounce-core)
#   QEMU            e.g. qemu-aarch64, used as the reference on a non-AArch64-Linux host
#   ALLOW_NO_REFERENCE=1
#                   with no native or QEMU reference, compare engines to the interpreter instead. The run is
#                   labelled "no reference" and is regression evidence only. Without it, no reference is exit 2.
#   MAX_INSNS       instruction budget per ounce-core run (default 400000000000)
#
# Exit status: 0 all runs pass; 1 a run failed or could not be verified; 2 bad usage or missing tool.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
OUT_DIR=/tmp/ounce-hpc-genomics
WORK_ARG=""
ONLY=""
DRY=0
while [ $# -gt 0 ]; do
  case $1 in
    --out-dir) OUT_DIR=${2:?--out-dir needs a directory}; shift 2 ;;
    --work) WORK_ARG=${2:?--work needs a directory}; shift 2 ;;
    --only) ONLY=${2:?--only needs minimap2 or hpcg}; shift 2 ;;
    --dry-run) DRY=1; shift ;;
    -h | --help) sed -n '2,/^set -euo/p' "$0" | sed '$d' | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "unknown option: $1 (see --help)" >&2; exit 2 ;;
  esac
done
case $ONLY in "" | minimap2 | hpcg) ;; *) echo "--only must be minimap2 or hpcg" >&2; exit 2 ;; esac

MM_URL=https://github.com/lh3/minimap2
MM_TAG=v2.31
MM_PIN=3c28777e7e2dcc90f825de1b9f17a89cca7d4452
ZLIB_URL=https://github.com/madler/zlib
ZLIB_TAG=v1.3.1
ZLIB_PIN=51b7f2abdade71cd9bb0e7a373ef2610ec6f9daf
HPCG_URL=https://github.com/hpcg-benchmark/hpcg
HPCG_PIN=114602d458d1034faa52b71e4c15aba9b3a17698
TARGET=aarch64-linux-musl
ENGINES=(interpreter tier3 tier4)
MAX_INSNS=${MAX_INSNS:-400000000000}
OC=${OUNCE_CORE:-$ROOT/target/release/ounce-core}
ZIG=${ZIG:-$(command -v zig || true)}

say() { echo "==> $*"; }
die() { echo "error: $*" >&2; exit 2; }

sha256() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi
}

# --- tools and reference -----------------------------------------------------------------------
command -v jq >/dev/null 2>&1 || die "jq is required"
command -v git >/dev/null 2>&1 || die "git is required"
[ -n "$ZIG" ] && [ -x "$ZIG" ] || die "set ZIG to a Zig 0.17.1 binary"
"$ZIG" version | grep -qx '0.17.1' || die "ZIG must be Zig 0.17.1 (got $("$ZIG" version))"
[ -x "$OC" ] || die "ounce-core not found at $OC (set OUNCE_CORE; cargo build --release --features native-jit)"

REF=()
if [ -n "${QEMU:-}" ]; then
  read -r -a REF <<< "$QEMU"
  REFNAME="QEMU user mode ($QEMU)"
elif [ "$(uname -s)/$(uname -m)" = Linux/aarch64 ]; then
  REFNAME="native AArch64 Linux"
else
  REFNAME="none"
  [ "${ALLOW_NO_REFERENCE:-}" = 1 ] || die "no reference: need an AArch64 Linux host, or QEMU=qemu-aarch64, or ALLOW_NO_REFERENCE=1"
fi
HAVE_REF=1
[ "$REFNAME" = none ] && HAVE_REF=0

say "host: $(uname -sm); zig: $("$ZIG" version); reference: $REFNAME; ounce-core: $OC"
if [ "$DRY" = 1 ]; then
  echo "dry run: would fetch minimap2 $MM_TAG ($MM_PIN), zlib $ZLIB_TAG ($ZLIB_PIN), HPCG $HPCG_PIN"
  echo "dry run: would build for $TARGET and run reference + ${ENGINES[*]}; output to $OUT_DIR"
  exit 0
fi

if [ -n "$WORK_ARG" ]; then
  WORK=$WORK_ARG
  mkdir -p "$WORK"
else
  WORK=$(mktemp -d "${TMPDIR:-/tmp}/hpc-genomics.XXXXXX")
  [ -n "${KEEP_WORK:-}" ] || trap 'rm -rf "$WORK"' EXIT
fi
mkdir -p "$OUT_DIR"
OUT_DIR=$(cd "$OUT_DIR" && pwd)
WORK=$(cd "$WORK" && pwd)
ROWS=$OUT_DIR/rows.tsv
: > "$ROWS"

fetch_pin() { # url sha dir
  mkdir -p "$3"
  git -C "$3" init -q
  git -C "$3" fetch -q --depth 1 "$1" "$2"
  git -C "$3" checkout -q FETCH_HEAD
  [ "$(git -C "$3" rev-parse HEAD)" = "$2" ] || die "fetched $1 is not $2"
}

# row WORKLOAD ENGINE STATUS CATEGORY EXIT INSNS SHA DETAIL
row() {
  local detail=${8//$'\t'/ }
  detail=${detail//$'\n'/ }
  printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$1" "$2" "$3" "$4" "$5" "$6" "$7" "$detail" >> "$ROWS"
}

# classify REPORT_JSON STDERR_FILE EXIT -> failure category on stdout
classify() {
  local report=$1 err=$2 rc=$3 msg kind
  msg=$(jq -r '.message // ""' "$report" 2>/dev/null || true)
  kind=$(jq -r '.stop_kind // ""' "$report" 2>/dev/null || true)
  [ -n "$msg" ] || msg=$(grep -h 'DIAGNOSIS' "$err" 2>/dev/null | head -n 1 || true)
  if [[ $msg =~ unimplemented\ Linux\ syscall\ ([0-9]+)\ \(([a-z0-9_]+)\) ]]; then
    echo "missing-syscall:${BASH_REMATCH[2]}(${BASH_REMATCH[1]})"
  elif [[ $msg =~ unimplemented\ Linux\ syscall\ ([0-9]+) ]]; then
    echo "missing-syscall:${BASH_REMATCH[1]}"
  elif [[ $msg =~ [Ii]nstruction|[Oo]pcode|[Uu]ndefined|SIGILL ]]; then
    echo "unsupported-instruction"
  elif [[ $kind =~ budget|insn|limit ]] || [[ $msg =~ budget|max-insns ]]; then
    echo "instruction-budget"
  elif [[ $msg =~ __cxa|libc\+\+|libstdc|pthread|TLS ]]; then
    echo "runtime-dependency"
  elif [ -n "$kind" ] && [ "$kind" != clean_exit ]; then
    echo "stop:$kind"
  else
    echo "nonzero-exit:$rc"
  fi
}

# run_ounce WORKLOAD ENGINE ELF DIR OUTFILE ARGS... : runs the ELF under ounce-core, sets RC, REPORT, ERRF, INSNS
run_ounce() {
  local wl=$1 cpu=$2 elf=$3 dir=$4 outfile=$5
  shift 5
  REPORT=$dir/$wl-$cpu.report.json
  ERRF=$dir/$wl-$cpu.stderr
  RC=0
  "$OC" run-elf "$elf" "--cpu=$cpu" "--max-insns=$MAX_INSNS" "--report-json=$REPORT" "$@" > "$outfile" 2> "$ERRF" || RC=$?
  INSNS=$(jq -r 'if .insns_counted then .insns_executed else "n/a" end' "$REPORT" 2>/dev/null || echo n/a)
}

[ -z "$ONLY" ] || [ "$ONLY" = minimap2 ] && DO_MM=1 || DO_MM=0
[ -z "$ONLY" ] || [ "$ONLY" = hpcg ] && DO_HPCG=1 || DO_HPCG=0
BUILD_FAIL=0

# --- zlib (static, built from the pinned source; minimap2 needs gzopen/gzread) -------------------
build_zlib() {
  say "Fetching madler/zlib $ZLIB_TAG ($ZLIB_PIN)"
  fetch_pin "$ZLIB_URL" "$ZLIB_PIN" "$WORK/zlib"
  mkdir -p "$WORK/zlib-obj"
  local f
  for f in adler32 crc32 deflate infback inffast inflate inftrees trees zutil compress uncompr gzclose gzlib gzread gzwrite; do
    "$ZIG" cc -target "$TARGET" -O2 -DHAVE_UNISTD_H -D_LARGEFILE64_SOURCE=1 -c "$WORK/zlib/$f.c" -o "$WORK/zlib-obj/$f.o"
  done
  "$ZIG" ar rcs "$WORK/zlib-obj/libz.a" "$WORK"/zlib-obj/*.o
}

# --- minimap2 ----------------------------------------------------------------------------------
run_minimap2() {
  local wl=minimap2 d=$WORK/minimap2-run
  mkdir -p "$d/root"
  say "Fetching lh3/minimap2 $MM_TAG ($MM_PIN)"
  fetch_pin "$MM_URL" "$MM_PIN" "$WORK/minimap2"
  say "Building minimap2 ($TARGET, -O2, arm_neon=1 aarch64=1, static zlib)"
  build_zlib
  if ! make -C "$WORK/minimap2" -j4 minimap2 \
    CC="$ZIG cc -target $TARGET" AR="$ZIG ar" arm_neon=1 aarch64=1 \
    CFLAGS="-O2 -fsigned-char -D_FILE_OFFSET_BITS=64" \
    INCLUDES="-Isse2neon -I$WORK/zlib" LIBS="-L$WORK/zlib-obj -lz -lm -lpthread" \
    > "$d/build.log" 2>&1; then
    tail -n 30 "$d/build.log" >&2
    row $wl build FAIL "build-failure" - - - "make failed; see build log"
    BUILD_FAIL=1
    return
  fi
  local elf=$WORK/minimap2/minimap2
  local a=MT-human.fa b=MT-orang.fa
  [ -f "$WORK/minimap2/test/$a" ] && [ -f "$WORK/minimap2/test/$b" ] || {
    row $wl inputs FAIL "missing-input" - - - "test/$a or test/$b is not in the pinned checkout"
    BUILD_FAIL=1
    return
  }
  cp "$WORK/minimap2/test/$a" "$WORK/minimap2/test/$b" "$d/root/"
  local margs=(-x asm5 -c -t 1)

  local ref_sha=""
  if [ "$HAVE_REF" = 1 ]; then
    say "minimap2 on reference ($REFNAME)"
    local rc=0
    (cd "$d/root" && "${REF[@]}" "$elf" "${margs[@]}" "$a" "$b" > "$d/ref.paf" 2> "$d/ref.stderr") || rc=$?
    if [ "$rc" -ne 0 ] || [ ! -s "$d/ref.paf" ]; then
      row $wl reference FAIL "reference-failed" "$rc" - - "reference run exit $rc or empty PAF"
      BUILD_FAIL=1
      return
    fi
    ref_sha=$(sha256 "$d/ref.paf")
    row $wl reference PASS "-" 0 n/a "$ref_sha" "$(wc -l < "$d/ref.paf" | tr -d ' ') PAF lines, $REFNAME"
    cp "$d/ref.paf" "$OUT_DIR/minimap2-reference.paf"
  fi
  local cpu base=$ref_sha
  for cpu in "${ENGINES[@]}"; do
    say "minimap2 on $cpu"
    run_ounce $wl "$cpu" "$elf" "$d" "$d/$cpu.paf" --root="$d/root" -- "${margs[@]}" "/$a" "/$b"
    if [ "$RC" -ne 0 ]; then
      row $wl "$cpu" FAIL "$(classify "$REPORT" "$ERRF" "$RC")" "$RC" "$INSNS" - "$(grep -h DIAGNOSIS "$ERRF" | head -n 1)"
      continue
    fi
    local s
    s=$(sha256 "$d/$cpu.paf")
    [ -n "$base" ] || base=$s # no reference: the interpreter is the baseline
    if [ -s "$d/$cpu.paf" ] && [ "$s" = "$base" ]; then
      row $wl "$cpu" PASS "-" 0 "$INSNS" "$s" "PAF identical to ${ref_sha:+reference}${ref_sha:-interpreter baseline (no reference)}"
    else
      row $wl "$cpu" FAIL "output-mismatch" 0 "$INSNS" "$s" "PAF sha256 differs from ${ref_sha:+reference}${ref_sha:-interpreter baseline}"
    fi
  done
  if [ -s "$d/${ENGINES[0]}.paf" ]; then cp "$d/${ENGINES[0]}.paf" "$OUT_DIR/minimap2-${ENGINES[0]}.paf"; fi
}

# --- HPCG --------------------------------------------------------------------------------------
hpcg_lines() { # DIR : the deterministic lines of HPCG's output files in DIR
  local f
  for f in "$1"/HPCG-Benchmark*.txt; do
    [ -f "$f" ] && grep -E 'Result=|^Departure|^Iteration Count Information|Scaled residual|Global n[xyz]=' "$f"
  done
  for f in "$1"/hpcg[0-9]*.txt; do
    [ -f "$f" ] && grep -E '^(Call \[|Departure from symmetry|SpMV call|WARNING)' "$f"
  done
  return 0
}

run_hpcg() {
  local wl=hpcg d=$WORK/hpcg-run
  mkdir -p "$d/ref"
  say "Fetching hpcg-benchmark/hpcg ($HPCG_PIN)"
  fetch_pin "$HPCG_URL" "$HPCG_PIN" "$WORK/hpcg"
  say "Building HPCG ($TARGET, -O2, serial)"
  mkdir -p "$d/obj"
  local f
  for f in "$WORK"/hpcg/src/*.cpp; do
    if ! "$ZIG" c++ -target "$TARGET" -O2 -DHPCG_NO_MPI -DHPCG_NO_OPENMP -I"$WORK/hpcg/src" \
      -c "$f" -o "$d/obj/$(basename "$f" .cpp).o" > "$d/build.log" 2>&1; then
      tail -n 30 "$d/build.log" >&2
      row $wl build FAIL "build-failure" - - - "compile of $(basename "$f") failed"
      BUILD_FAIL=1
      return
    fi
  done
  local elf=$d/hpcg.elf
  if ! "$ZIG" c++ -target "$TARGET" -static -O2 "$d"/obj/*.o -o "$elf" > "$d/link.log" 2>&1; then
    tail -n 30 "$d/link.log" >&2
    row $wl build FAIL "build-failure" - - - "link failed"
    BUILD_FAIL=1
    return
  fi
  local hargs=(--nx=16 --ny=16 --nz=16 --rt=0)

  local ref_sha="" ref_lines=$d/ref.lines
  if [ "$HAVE_REF" = 1 ]; then
    say "HPCG on reference ($REFNAME)"
    local rc=0
    (cd "$d/ref" && "${REF[@]}" "$elf" "${hargs[@]}" > "$d/ref.stdout" 2> "$d/ref.stderr") || rc=$?
    hpcg_lines "$d/ref" > "$ref_lines"
    if [ "$rc" -ne 0 ] || ! grep -q 'Result=PASSED' "$ref_lines"; then
      row $wl reference FAIL "reference-failed" "$rc" - - "reference run exit $rc or no PASSED line"
      BUILD_FAIL=1
      return
    fi
    ref_sha=$(sha256 "$ref_lines")
    row $wl reference PASS "-" 0 n/a "$ref_sha" "$(grep -c 'Result=PASSED' "$ref_lines") PASSED lines, $(wc -l < "$ref_lines" | tr -d ' ') deterministic lines, $REFNAME"
    cp "$ref_lines" "$OUT_DIR/hpcg-reference.lines"
  fi
  local cpu
  for cpu in "${ENGINES[@]}"; do
    say "HPCG on $cpu"
    run_ounce $wl "$cpu" "$elf" "$d" "$d/$cpu.stdout" -- "${hargs[@]}"
    if [ "$RC" -ne 0 ]; then
      row $wl "$cpu" FAIL "$(classify "$REPORT" "$ERRF" "$RC")" "$RC" "$INSNS" - "$(grep -h DIAGNOSIS "$ERRF" | head -n 1)"
      continue
    fi
    # HPCG reports only through files in its working directory. Look for its lines on stdout.
    grep -E 'Result=|^Departure|^Iteration Count Information|Scaled residual|Global n[xyz]=|^Call \[' "$d/$cpu.stdout" > "$d/$cpu.lines" || true
    if [ ! -s "$d/$cpu.lines" ]; then
      row $wl "$cpu" FAIL "no-guest-output-channel" 0 "$INSNS" "$(sha256 "$d/$cpu.lines")" \
        "exit 0 but no residual or verification line reached stdout: HPCG writes results to files in its cwd, and the ounce-core guest's cwd / is not writable"
    elif [ -n "$ref_sha" ] && [ "$(sha256 "$d/$cpu.lines")" = "$ref_sha" ]; then
      row $wl "$cpu" PASS "-" 0 "$INSNS" "$ref_sha" "deterministic lines identical to reference"
    else
      row $wl "$cpu" FAIL "output-mismatch" 0 "$INSNS" "$(sha256 "$d/$cpu.lines")" "deterministic lines differ from reference"
    fi
  done
}

[ "$DO_MM" = 1 ] && run_minimap2
[ "$DO_HPCG" = 1 ] && run_hpcg

# --- reports -----------------------------------------------------------------------------------
GENERATED=$(date -u +%Y-%m-%dT%H:%M:%SZ)
OC_VERSION=""
[ -z "${REPORT:-}" ] || OC_VERSION="ounce-core $(jq -r '.engine_version // "unknown"' "$REPORT" 2> /dev/null || echo unknown)"
FAILS=$(awk -F'\t' '$3 != "PASS"' "$ROWS" | wc -l | tr -d ' ')

jq -R -s \
  --arg generated "$GENERATED" --arg host "$(uname -sm)" --arg reference "$REFNAME" \
  --arg zig "$("$ZIG" version)" --arg oc "$OC_VERSION" --arg fails "$FAILS" \
  --arg mm "$MM_TAG $MM_PIN" --arg zl "$ZLIB_TAG $ZLIB_PIN" --arg hp "$HPCG_PIN" '
  { schema: "ounce.verify.hpc_genomics.v1", generated: $generated, host: $host, reference: $reference,
    zig: $zig, ounce_core: $oc,
    pins: { minimap2: $mm, zlib: $zl, hpcg: $hp },
    pass: (($fails | tonumber) == 0),
    runs: [ split("\n") | .[] | select(length > 0) | split("\t")
            | { workload: .[0], engine: .[1], status: .[2], category: .[3],
                exit: .[4], insns: .[5], sha256: .[6], detail: .[7] } ] }' "$ROWS" > "$OUT_DIR/results.json"

{
  echo "# HPC and genomics verification"
  echo
  echo "- Generated: $GENERATED"
  echo "- Host: $(uname -sm); reference: **$REFNAME**; Zig $("$ZIG" version)"
  echo "- ounce-core: ${OC_VERSION:-unknown}"
  echo "- minimap2 $MM_TAG ($MM_PIN), zlib $ZLIB_TAG ($ZLIB_PIN), HPCG $HPCG_PIN. All unmodified, -O2, single-threaded."
  [ "$HAVE_REF" = 1 ] || echo "- **No reference ran.** Engines were compared with the interpreter only: regression evidence, not a hardware check."
  echo
  echo "| Workload | Engine | Status | Failure category | Exit | Instructions | SHA-256 | Detail |"
  echo "|---|---|---|---|---|---|---|---|"
  awk -F'\t' '{ sha = ($7 == "-" ? "-" : substr($7, 1, 16) "…");
                printf "| %s | %s | %s | %s | %s | %s | `%s` | %s |\n", $1, $2, $3, $4, $5, $6, sha, $8 }' "$ROWS"
  echo
  if [ "$FAILS" = 0 ]; then
    echo "**Result: all $(wc -l < "$ROWS" | tr -d ' ') runs pass.**"
  else
    echo "**Result: $FAILS of $(wc -l < "$ROWS" | tr -d ' ') runs did not pass. Nothing was patched or loosened.**"
  fi
} > "$OUT_DIR/RESULTS.md"

rm -f "$ROWS"
(
  cd "$OUT_DIR"
  for f in RESULTS.md results.json *.paf *.lines; do
    if [ -f "$f" ]; then printf '%s  %s\n' "$(sha256 "$f")" "$f"; fi
  done > MANIFEST.txt
)

cat "$OUT_DIR/RESULTS.md"
[ "$FAILS" = 0 ] && [ "$BUILD_FAIL" = 0 ] || exit 1
