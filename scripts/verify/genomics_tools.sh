#!/usr/bin/env bash
# Genomics verification: a short-read alignment and variant-evidence pipeline with unmodified
# samtools/htslib, bcftools, BWA and seqtk under ounce-core, on real SARS-CoV-2 Illumina read pairs.
#
# Builds the four pinned upstream tools as static aarch64-linux-musl ELFs (-O2, Zig 0.17.1), runs
# every pipeline step on a reference (native AArch64 Linux, or a REF prefix such as qemu-aarch64) and
# then on each ounce-core engine, and compares the SHA-256 of each step's stdout byte for byte.
# CRAM is written and read without -T: htslib then takes the reference from the UR:ref.fa set in the
# bwa mem header. With -T it records the absolute path, which differs between host and guest.
# Each engine chains its own outputs: its BWA index feeds its alignment, its BAM feeds samtools.
# No expected output is stored; every expectation is the reference run in the same invocation.
#
#   samtools 1.22.1 (release tarball, bundles htslib 1.22.1; built without bz2, lzma, libcurl, curses)
#   bcftools 1.22 (release tarball, same htslib options)
#   BWA v0.7.19, seqtk v1.5, zlib v1.3.1
#   reads: nf-core/test-datasets (MIT), SARS-CoV-2 genome MT192765.1 and 100 Illumina read pairs
#
# One link-time shim, genomics-tools/realloc_zero.c, is added to BWA: this Zig toolchain returns NULL
# from realloc(NULL, 0), which makes `bwa mem` abort on real AArch64 too. No upstream source is edited.
#
# ounce-core keeps guest writes in memory, so each step writes to stdout. `bwa index` creates five
# files; docs/verify/genomics-tools/bwa_index_stdout.c calls upstream bwa_index() and streams them.
#
# Usage:
#   ZIG=/path/to/zig OUNCE_CORE=target/release/ounce-core bash scripts/verify/genomics_tools.sh [options]
#
# Options:
#   --out-dir DIR   write RESULTS.md and MANIFEST.txt here (default /tmp/ounce-genomics-tools)
#   --work DIR      build and run directory (default: a temporary one, removed on exit)
#   -h, --help      this text
#
# Environment:
#   ZIG             Zig 0.17.1 binary (default: zig on PATH)
#   OUNCE_CORE      ounce-core binary, built with --features native-jit for Tier-4
#   REF             command prefix that runs an AArch64 Linux ELF in the current directory
#                   (e.g. "qemu-aarch64"); default: run natively on an AArch64 Linux host
#   ENGINES         engines to run (default "interpreter tier3 tier4")
#   MAX_INSNS       instruction budget per ounce-core run (default 100000000000)
#
# Exit status: 0 every step matches; 1 a step failed or differed; 2 bad usage or missing tool.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
OUT_DIR=/tmp/ounce-genomics-tools
WORK_ARG=""
while [ $# -gt 0 ]; do
  case $1 in
    --out-dir) OUT_DIR=${2:?--out-dir needs a directory}; shift 2 ;;
    --work) WORK_ARG=${2:?--work needs a directory}; shift 2 ;;
    -h | --help) sed -n '2,/^set -euo/p' "$0" | sed '$d' | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "unknown option: $1 (see --help)" >&2; exit 2 ;;
  esac
done

ST_VER=1.22.1
ST_URL=https://github.com/samtools/samtools/releases/download/$ST_VER/samtools-$ST_VER.tar.bz2
ST_SHA=02aa5cd0ba52e06c2080054e059d7d77a885dfe9717c31cd89dfe7a4047eda0e
BCF_VER=1.22
BCF_URL=https://github.com/samtools/bcftools/releases/download/$BCF_VER/bcftools-$BCF_VER.tar.bz2
BCF_SHA=f2ab9e2f605b1203a7e9cbfb0a3eb7689322297f8c34b45dc5237fe57d98489f
BWA_PIN=b92993c1161e73167181558856567ef2f367e3f0   # v0.7.19
SEQTK_PIN=94e707082d39b0a038f234df676e32d9802c0dc7 # v1.5
ZLIB_PIN=51b7f2abdade71cd9bb0e7a373ef2610ec6f9daf  # v1.3.1
DATA_URL=https://raw.githubusercontent.com/nf-core/test-datasets/e5a49a97da999f18313b24727683506f89ddce37/data/genomics/sarscov2
TARGET=aarch64-linux-musl
read -r -a ENGINES <<< "${ENGINES:-interpreter tier3 tier4}"
MAX_INSNS=${MAX_INSNS:-100000000000}
OC=${OUNCE_CORE:-$ROOT/target/release/ounce-core}
ZIG=${ZIG:-$(command -v zig || true)}

say() { echo "==> $*"; }
die() { echo "error: $*" >&2; exit 2; }
sha256() {
  if command -v sha256sum > /dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi
}

for t in git curl make tar; do command -v "$t" > /dev/null 2>&1 || die "$t is required"; done
if [ -z "$ZIG" ] || [ ! -x "$ZIG" ]; then die "set ZIG to a Zig 0.17.1 binary"; fi
"$ZIG" version | grep -qx '0.17.1' || die "ZIG must be Zig 0.17.1"
[ -x "$OC" ] || die "ounce-core not found at $OC (cargo build --release --features native-jit)"
OC=$(cd "$(dirname "$OC")" && pwd)/$(basename "$OC")
if [ -n "${REF:-}" ]; then
  read -r -a REF_CMD <<< "$REF"
  REFNAME="REF=$REF"
else
  [ "$(uname -s)/$(uname -m)" = Linux/aarch64 ] || die "no reference: need an AArch64 Linux host or REF=qemu-aarch64"
  REF_CMD=(env)
  REFNAME="native AArch64 Linux"
fi

if [ -n "$WORK_ARG" ]; then
  mkdir -p "$WORK_ARG"
  WORK=$(cd "$WORK_ARG" && pwd)
else
  WORK=$(mktemp -d "${TMPDIR:-/tmp}/genomics-tools.XXXXXX")
  trap 'rm -rf "$WORK"' EXIT
fi
mkdir -p "$OUT_DIR"
OUT_DIR=$(cd "$OUT_DIR" && pwd)

# --- fetch ---------------------------------------------------------------------------------------
fetch_pin() { # url sha dir
  [ -d "$3/.git" ] || git init -q "$3"
  if [ "$(git -C "$3" rev-parse -q --verify HEAD 2> /dev/null || true)" != "$2" ]; then
    git -C "$3" fetch -q --depth 1 "$1" "$2"
    git -C "$3" checkout -q FETCH_HEAD
  fi
  [ "$(git -C "$3" rev-parse HEAD)" = "$2" ] || die "fetched $1 is not $2"
}
fetch_file() { # url sha path
  [ -f "$3" ] || curl -fsSL --retry 3 --max-time 300 -o "$3" "$1"
  [ "$(sha256 "$3")" = "$2" ] || die "sha256 of $1 differs from the pin"
}
mkdir -p "$WORK/src" "$WORK/dl" "$WORK/bin" "$WORK/zobj"
say "Fetching pinned sources and reads"
fetch_pin https://github.com/madler/zlib "$ZLIB_PIN" "$WORK/src/zlib"
fetch_pin https://github.com/lh3/bwa "$BWA_PIN" "$WORK/src/bwa"
fetch_pin https://github.com/lh3/seqtk "$SEQTK_PIN" "$WORK/src/seqtk"
fetch_file "$ST_URL" "$ST_SHA" "$WORK/dl/samtools.tar.bz2"
fetch_file "$BCF_URL" "$BCF_SHA" "$WORK/dl/bcftools.tar.bz2"
fetch_file "$DATA_URL/genome/genome.fasta" 1833c8720be7a62a4f132beefb68d2cbc32c3e20bd85a8939dba178850ba1ba4 "$WORK/dl/ref.fa"
fetch_file "$DATA_URL/illumina/fastq/test_1.fastq.gz" 0515ba304cb1bf7abcdd9c156b6affad7e580273f983dfed2e8fe2d918e800ff "$WORK/dl/r1.fq.gz"
fetch_file "$DATA_URL/illumina/fastq/test_2.fastq.gz" 0080f40cab58c7e7b85443e37de22775e3ed6b7afdef9a3271ac3147576f3027 "$WORK/dl/r2.fq.gz"

# --- build ---------------------------------------------------------------------------------------
CC="$ZIG cc -target $TARGET"
build() {
  say "Building zlib, seqtk, BWA, samtools and bcftools ($TARGET, -O2, static)"
  local f
  for f in adler32 crc32 deflate infback inffast inflate inftrees trees zutil compress uncompr gzclose gzlib gzread gzwrite; do
    $CC -O2 -DHAVE_UNISTD_H -c "$WORK/src/zlib/$f.c" -o "$WORK/zobj/$f.o"
  done
  "$ZIG" ar rcs "$WORK/zobj/libz.a" "$WORK"/zobj/*.o
  $CC -static -O2 -I"$WORK/src/zlib" "$WORK/src/seqtk/seqtk.c" -o "$WORK/bin/seqtk" -L"$WORK/zobj" -lz -lm
  $CC -O2 -c "$ROOT/docs/verify/genomics-tools/realloc_zero.c" -o "$WORK/realloc.o"
  make -C "$WORK/src/bwa" -B -j4 bwa CC="$CC" AR="$ZIG ar" CFLAGS="-O2 -fsigned-char" \
    INCLUDES="-I$WORK/src/zlib" LDFLAGS="-static -L$WORK/zobj -Wl,--wrap=realloc" \
    LIBS="$WORK/realloc.o -lz -lm -lpthread"
  cp "$WORK/src/bwa/bwa" "$WORK/bin/bwa"
  $CC -static -O2 -fsigned-char "$ROOT/docs/verify/genomics-tools/bwa_index_stdout.c" "$WORK/src/bwa/libbwa.a" \
    "$WORK/realloc.o" -Wl,--wrap=realloc -o "$WORK/bin/bwaidx" -L"$WORK/zobj" -lz -lm -lpthread
  rm -rf "$WORK/src/samtools"
  mkdir -p "$WORK/src/samtools"
  tar -xjf "$WORK/dl/samtools.tar.bz2" -C "$WORK/src/samtools" --strip-components=1
  (
    cd "$WORK/src/samtools"
    ./configure --host=aarch64-linux-musl CC="$CC" AR="$ZIG ar" RANLIB="$ZIG ranlib" CFLAGS=-O2 \
      CPPFLAGS="-I$WORK/src/zlib" LDFLAGS="-static -L$WORK/zobj" \
      --without-curses --disable-bz2 --disable-lzma --disable-libcurl
    # AR and PLATFORM are repeated so that a macOS host does not leave empty archives or dylib rules.
    make -j4 samtools AR="$ZIG ar" RANLIB="$ZIG ranlib" PLATFORM=Linux
  )
  cp "$WORK/src/samtools/samtools" "$WORK/bin/samtools"
  rm -rf "$WORK/src/bcftools"
  mkdir -p "$WORK/src/bcftools"
  tar -xjf "$WORK/dl/bcftools.tar.bz2" -C "$WORK/src/bcftools" --strip-components=1
  (
    cd "$WORK/src/bcftools"
    ./configure --host=aarch64-linux-musl CC="$CC" AR="$ZIG ar" RANLIB="$ZIG ranlib" CFLAGS=-O2 \
      CPPFLAGS="-I$WORK/src/zlib" LDFLAGS="-static -L$WORK/zobj" --disable-bz2 --disable-lzma --disable-libcurl --disable-ref-cache
    make -j4 bcftools AR="$ZIG ar" RANLIB="$ZIG ranlib" PLATFORM=Linux
  )
  cp "$WORK/src/bcftools/bcftools" "$WORK/bin/bcftools"
}
build > "$WORK/build.log" 2>&1 || { tail -n 40 "$WORK/build.log" >&2; die "build failed"; }

# --- pipeline ------------------------------------------------------------------------------------
# Each line: NAME OUTPUT TOOL ARGS... . Inputs are the files in the run directory.
STEPS=$(
  cat << 'STEPS_END'
bwa-index        idx.bin        bwaidx   ref.fa
seqtk-comp       comp.tsv       seqtk    comp ref.fa
seqtk-fqchk      fqchk.tsv      seqtk    fqchk r1.fq.gz
seqtk-sample     sample.fq      seqtk    sample -s100 r1.fq.gz 50
seqtk-revcomp    rc.fq          seqtk    seq -r r1.fq.gz
seqtk-trimfq-1   t1.fq          seqtk    trimfq r1.fq.gz
seqtk-trimfq-2   t2.fq          seqtk    trimfq r2.fq.gz
bwa-mem          aln.sam        bwa      mem -t 1 -H @SQ\tSN:MT192765.1\tLN:29829\tUR:ref.fa -R @RG\tID:s1\tSM:sars-cov-2 ref t1.fq t2.fq
bwa-aln-1        r1.sai         bwa      aln -t 1 ref t1.fq
bwa-aln-2        r2.sai         bwa      aln -t 1 ref t2.fq
bwa-sampe        sampe.sam      bwa      sampe ref r1.sai r2.sai t1.fq t2.fq
st-sort-name     name.bam       samtools sort -n -m 32M -o - aln.sam
st-fixmate       fix.bam        samtools fixmate -m name.bam -
st-sort          sorted.bam     samtools sort -m 32M -o - fix.bam
st-markdup       dedup.bam      samtools markdup -s sorted.bam -
st-index         dedup.bam.bai  samtools index -o - dedup.bam
st-faidx         ref.fa.fai     samtools faidx --fai-idx - -o /dev/null ref.fa
st-flagstat      flagstat.txt   samtools flagstat dedup.bam
st-idxstats      idxstats.txt   samtools idxstats dedup.bam
st-stats         stats.txt      samtools stats -r ref.fa dedup.bam
st-depth         depth.tsv      samtools depth -a dedup.bam
st-coverage      coverage.tsv   samtools coverage dedup.bam
st-mpileup       pileup.txt     samtools mpileup -f ref.fa dedup.bam
st-consensus     consensus.fa   samtools consensus -f fasta dedup.bam
st-region        region.sam     samtools view -h dedup.bam MT192765.1:5000-10000
st-calmd         calmd.sam      samtools calmd dedup.bam ref.fa
st-fastq         back.fq        samtools fastq dedup.bam
st-cram-write    aln.cram       samtools view --no-PG -C -o - dedup.bam
st-cram-read     cram.sam       samtools view --no-PG -h aln.cram
bcf-mpileup      raw.vcf        bcftools mpileup --no-version -Ov -f ref.fa dedup.bam
bcf-call         calls.vcf      bcftools call --no-version -mv --ploidy 1 -Ov raw.vcf
bcf-view-bcf     calls.bcf      bcftools view --no-version -Ob calls.vcf
bcf-stats        vcfstats.txt   bcftools stats calls.bcf
STEPS_END
)

split_index() { # DIR: split idx.bin into ref.amb ref.ann ref.bwt ref.pac ref.sa
  local d=$1 off=0 line tag ext n total
  total=$(wc -c < "$d/idx.bin")
  while [ "$off" -lt "$total" ]; do
    line=$(tail -c +$((off + 1)) "$d/idx.bin" | head -n 1 || true)
    read -r tag ext n <<< "$line"
    [ "$tag" = FILE ] || return 1
    off=$((off + ${#line} + 1))
    tail -c +$((off + 1)) "$d/idx.bin" | head -c "$n" > "$d/ref.$ext" || true
    [ "$(wc -c < "$d/ref.$ext")" -eq "$n" ] || return 1
    off=$((off + n))
  done
}

new_run_dir() {
  rm -rf "$1"
  mkdir -p "$1"
  cp "$WORK/dl/ref.fa" "$WORK/dl/r1.fq.gz" "$WORK/dl/r2.fq.gz" "$1/"
}

say "Reference run ($REFNAME)"
new_run_dir "$WORK/run-reference"
while read -r name out tool args; do
  read -r -a argv <<< "$args"
  rc=0
  (cd "$WORK/run-reference" && "${REF_CMD[@]}" "$WORK/bin/$tool" "${argv[@]}" < /dev/null > "$out" 2> "$name.stderr") || rc=$?
  if [ "$rc" -ne 0 ] || [ ! -s "$WORK/run-reference/$out" ]; then
    tail -n 20 "$WORK/run-reference/$name.stderr" >&2
    echo "error: reference step $name failed (exit $rc)" >&2
    exit 1
  fi
  [ "$name" != bwa-index ] || split_index "$WORK/run-reference"
done <<< "$STEPS"

FAILS=0
RUNS=0
ROWS=$WORK/rows.md
: > "$ROWS"
for cpu in "${ENGINES[@]}"; do
  say "ounce-core $cpu"
  d=$WORK/run-$cpu
  new_run_dir "$d"
  while read -r name out tool args; do
    read -r -a argv <<< "$args"
    rc=0
    (cd "$d" && "$OC" run-elf "$WORK/bin/$tool" "--cpu=$cpu" "--max-insns=$MAX_INSNS" --root=. -- "${argv[@]}" < /dev/null > "$out" 2> "$name.stderr") || rc=$?
    [ "$name" != bwa-index ] || split_index "$d" || rc="split"
    RUNS=$((RUNS + 1))
    want=$(sha256 "$WORK/run-reference/$out")
    got=$(sha256 "$d/$out")
    status=PASS
    detail=""
    if [ "$rc" != 0 ] || [ "$want" != "$got" ]; then
      status=FAIL
      FAILS=$((FAILS + 1))
      detail=$(grep -h -m 1 -E 'DIAGNOSIS|unimplemented|rror' "$d/$name.stderr" | tr '|' ' ' || true)
      echo "FAIL $cpu $name exit=$rc $detail"
    fi
    # shellcheck disable=SC2016 # the backquotes are Markdown, not a command
    printf '| %s | %s | %s | %s | %s | `%s` | %s |\n' "$name" "$cpu" "$status" "$rc" "$(wc -c < "$d/$out" | tr -d ' ')" "${got:0:16}" "$detail" >> "$ROWS"
  done <<< "$STEPS"
done

{
  echo "# Genomics tools verification"
  echo
  echo "- Generated: $(date -u +%Y-%m-%dT%H:%M:%SZ); host: $(uname -sm); reference: **$REFNAME**; Zig $("$ZIG" version)"
  echo "- ounce-core commit: $(git -C "$ROOT" rev-parse HEAD 2> /dev/null || echo unknown)"
  echo "- samtools/htslib $ST_VER, bcftools $BCF_VER, BWA $BWA_PIN, seqtk $SEQTK_PIN, zlib $ZLIB_PIN; reads from nf-core/test-datasets"
  echo "- Check: exit 0 and stdout byte-identical to the reference run of the same ELF"
  echo
  echo "| Step | Engine | Status | Exit | Bytes | SHA-256 | Detail |"
  echo "|---|---|---|---|---|---|---|"
  cat "$ROWS"
  echo
  echo "**Result: $((RUNS - FAILS)) of $RUNS engine steps match the reference.**"
} > "$OUT_DIR/RESULTS.md"
(
  cd "$WORK"
  for f in bin/* run-reference/*; do
    case $f in *.stderr) continue ;; esac
    printf '%s  %s\n' "$(sha256 "$f")" "$f"
  done > "$OUT_DIR/MANIFEST.txt"
)
tail -n 1 "$OUT_DIR/RESULTS.md"
[ "$FAILS" = 0 ] || exit 1
