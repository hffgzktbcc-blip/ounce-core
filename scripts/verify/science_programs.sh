#!/usr/bin/env bash
# Science programs: Ubuntu's own AArch64 binaries on real data, run natively on Linux and then under ounce-core,
# with the output compared byte for byte. Nothing is compiled here and no expected output is stored: every
# expectation is the native run in the same invocation.
#
# Inputs: the HMMER tutorial proteins (package hmmer-examples), the human and orangutan mitochondrial genomes
# (package minimap2), each pinned by SHA-256, and the datasets built into R.
#
# Needs AArch64 Ubuntu 24.04 with these packages installed:
#   hmmer hmmer-examples minimap2 samtools seqtk bwa bedtools mafft fasttree clustalo muscle3 phyml primer3
#   sqlite3 zstd xz-utils bzip2 r-base-core python3-numpy python3-scipy
#
# Usage:
#   OUNCE_CORE=target/release/ounce-core bash scripts/verify/science_programs.sh [options]
#
# Options:
#   --out-dir DIR   write RESULTS.md and the outputs of any differing case here
#                   (default /tmp/ounce-science-programs)
#   --work DIR      run directory, inside SYSROOT and, for SYSROOT=/, outside /tmp (default: a temporary one under
#                   $HOME, removed on exit)
#   --only NAME     run one case
#   -h, --help      this text
#
# Environment:
#   OUNCE_CORE      ounce-core binary (default target/release/ounce-core)
#   ENGINES         engines to run (default "tier3")
#   SYSROOT         where the packages are installed, given to ounce-core as --root (default /)
#   REF_PATH        PATH entries put first for the reference run, e.g. wrappers that start qemu-aarch64
#   MAX_INSNS       instruction budget per ounce-core run (default 1000000000000)
#
# Exit status: 0 every case matches; 1 a case failed or differed; 2 bad usage or a missing tool or input.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
OUT_DIR=/tmp/ounce-science-programs
WORK_ARG=""
ONLY=""
while [ $# -gt 0 ]; do
  case $1 in
    --out-dir) OUT_DIR=${2:?--out-dir needs a directory}; shift 2 ;;
    --work) WORK_ARG=${2:?--work needs a directory}; shift 2 ;;
    --only) ONLY=${2:?--only needs a case name}; shift 2 ;;
    -h | --help) sed -n '2,/^set -euo/p' "$0" | sed '$d' | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "unknown option: $1 (see --help)" >&2; exit 2 ;;
  esac
done

die() { echo "error: $*" >&2; exit 2; }
sha256() { sha256sum "$1" | cut -d' ' -f1; }

SYSROOT=${SYSROOT:-/}
SYSROOT=${SYSROOT%/}
read -r -a ENGINES <<< "${ENGINES:-tier3}"
MAX_INSNS=${MAX_INSNS:-1000000000000}
OC=${OUNCE_CORE:-$ROOT/target/release/ounce-core}
[ -x "$OC" ] || die "ounce-core not found at $OC (cargo build --release)"
OC=$(cd "$(dirname "$OC")" && pwd)/$(basename "$OC")
if [ -z "${REF_PATH:-}" ]; then
  [ "$(uname -s)/$(uname -m)" = Linux/aarch64 ] || die "no reference: need an AArch64 Linux host or REF_PATH"
  REFNAME="native AArch64 Linux"
else
  REFNAME="REF_PATH=$REF_PATH"
fi

if [ -n "$WORK_ARG" ]; then
  mkdir -p "$WORK_ARG"
  WORK=$(cd "$WORK_ARG" && pwd)
else
  WORK=$(mktemp -d "$HOME/science-programs.XXXXXX")
  trap 'rm -rf "$WORK"' EXIT
fi
# The directory as the guest sees it: the same path for SYSROOT=/, else the part below SYSROOT.
GUEST_WORK=$WORK
if [ -n "$SYSROOT" ]; then
  case $WORK in
    "$SYSROOT"/*) GUEST_WORK=${WORK#"$SYSROOT"} ;;
    *) die "--work must be inside SYSROOT" ;;
  esac
fi
case $GUEST_WORK in
  /tmp/* | /var/tmp/*) die "--work is under the guest's scratch /tmp, where ounce-core does not show host files" ;;
esac
mkdir -p "$OUT_DIR" "$WORK/data"
OUT_DIR=$(cd "$OUT_DIR" && pwd)

# --- inputs --------------------------------------------------------------------------------------
input() { # sha256 path-under-SYSROOT
  local from=$SYSROOT/$2 name
  name=$(basename "$2" .gz)
  [ -f "$from" ] || die "missing input $from (see the package list in --help)"
  [ "$(sha256 "$from")" = "$1" ] || die "$from differs from the pinned SHA-256"
  case $from in
    *.gz) gzip -dc "$from" > "$WORK/data/$name" ;;
    *) cp "$from" "$WORK/data/$name" ;;
  esac
}
HMMER=usr/share/doc/hmmer/examples/tutorial
input 8ebe534e622a992224c48f7c166accdf68a0aabfaed26c915932d56434656a85 $HMMER/globins4.sto
input a64cd91d934b7b43f962dbd6da1e18afa76e6623970a41116c11cf008d5d2c49 $HMMER/globins4.hmm
input f22ab65168f200b80fc7c2d6e567c9ffe88f3ebd499fa93c31631e69ae7ed64c $HMMER/globins45.fa
input 239fda955c5b6836b62288ec5c20bd6d16bea48739bd0ff8ef1574ec1da5d043 $HMMER/fn3.sto
input 0c47730946f72ba51d4e0fb82c167e4b77c70b3eab45d08bd8e068ea04000726 $HMMER/Pkinase.sto
input 1daa8f4357d71b60f2fe464d748241c3661f295543068e0cd255030de89f5e39 $HMMER/7LESS_DROME
input 3ed6e899f50dd375ca161dac3ec129f1ea9567e7bca5c42fe6fa785f35bf03e8 usr/share/doc/minimap2/test/MT-human.fa.gz
input 57fb8f75b4c6037eca897610862228f44ec93e812d7256949c420a686bb29804 usr/share/doc/minimap2/test/MT-orang.fa.gz

cat > "$WORK/data/stats.R" << 'R_END'
options(digits = 15, width = 200)
m <- lm(mpg ~ wt + hp, data = mtcars); print(coef(summary(m)))
print(summary(aov(weight ~ group, data = PlantGrowth)))
print(t.test(extra ~ group, data = sleep))
print(prcomp(iris[, 1:4], scale. = TRUE))
fit <- nls(rate ~ Vm * conc / (K + conc), data = Puromycin, subset = state == "treated",
           start = list(Vm = 200, K = 0.05))
print(summary(fit)$coefficients)
g <- glm(cbind(ncases, ncontrols) ~ agegp + alcgp, data = esoph, family = binomial()); print(deviance(g))
print(fft(as.numeric(co2))[1:4])
print(head(stl(co2, "periodic")$time.series))
set.seed(1); print(kmeans(scale(faithful), 2)$centers)
print(eigen(cor(airquality, use = "complete.obs"))$values)
print(optim(c(-1.2, 1), function(p) sum((faithful$eruptions - p[1] - p[2] * faithful$waiting)^2),
            method = "BFGS")$par)
R_END

cat > "$WORK/data/kmers.py" << 'PY_END'
import numpy as np
def load(p): return "".join(l.strip() for l in open(p) if not l.startswith(">")).upper()
h, o = load("data/MT-human.fa"), load("data/MT-orang.fa")
def kmers(s, k=6):
    code = {c: i for i, c in enumerate("ACGT")}
    v = np.zeros(4 ** k)
    for i in range(len(s) - k + 1):
        w = s[i:i + k]
        if all(c in code for c in w):
            n = 0
            for c in w: n = n * 4 + code[c]
            v[n] += 1
    return v / v.sum()
a, b = kmers(h), kmers(o)
print(len(h), len(o), repr(float(a @ b)), repr(float(np.linalg.norm(a - b))), repr(float(np.corrcoef(a, b)[0, 1])))
gc = np.array([1.0 if c in "GC" else 0.0 for c in h])
w = np.convolve(gc, np.ones(101) / 101, mode="valid")
print(repr(float(w.mean())), repr(float(w.std())), int(w.argmax()), int(w.argmin()))
f = np.abs(np.fft.rfft(gc - gc.mean()))
print(int(f.argmax()), repr(float(f.max())), repr(float(f.sum())))
m = np.vstack([a.reshape(64, 64), b.reshape(64, 64)])
e = np.linalg.eigvalsh(m.T @ m)
print(" ".join("%.12e" % x for x in e[-5:]))
print(" ".join("%.12e" % x for x in np.linalg.svd(m, compute_uv=False)[:5]))
PY_END

cat > "$WORK/data/fits.py" << 'PY_END'
import numpy as np
from scipy import stats, signal, optimize, linalg, integrate, interpolate, sparse
def load(p): return "".join(l.strip() for l in open(p) if not l.startswith(">")).upper()
h = load("data/MT-human.fa")
gc = np.array([1.0 if c in "GC" else 0.0 for c in h])
x = np.arange(len(h) // 500) * 500.0
y = gc[: len(x) * 500].reshape(len(x), 500).mean(axis=1)
print(stats.linregress(x, y))
print(stats.pearsonr(x, y))
print(stats.spearmanr(x, y))
print(stats.describe(y))
print(repr(float(integrate.trapezoid(y, x))), repr(float(integrate.simpson(y, x=x))))
p = signal.welch(gc, nperseg=1024)[1]
print(int(p.argmax()), repr(float(p.sum())))
popt, _ = optimize.curve_fit(lambda t, a, b, c: a * np.sin(b * t / 1000.0) + c, x, y, p0=[0.02, 1.0, 0.44])
print(" ".join("%.8e" % v for v in popt))
print(repr(float(interpolate.CubicSpline(x, y)(1234.5))))
A = np.outer(y, y) + np.eye(len(y))
print("%.12e" % linalg.det(A), " ".join("%.12e" % v for v in linalg.eigh(A, eigvals_only=True)[-3:]))
S = sparse.diags([y[1:], y, y[1:]], [-1, 0, 1]).tocsr() + sparse.identity(len(y))
print(repr(float(sparse.linalg.spsolve(S.tocsc(), y).sum())))
PY_END

# --- cases ---------------------------------------------------------------------------------------
# "== name", then the commands: run by dash in the work directory, which holds data/. Each run has its own /tmp.
CASES=$(
  cat << 'CASES_END'
== hmmbuild
hmmbuild /tmp/g.hmm data/globins4.sto | grep -v "^# CPU"; grep -v "^DATE" /tmp/g.hmm
== hmmsearch
hmmsearch --cpu 2 data/globins4.hmm data/globins45.fa | grep -v -e "^# CPU" -e "Mc/sec"
== hmmscan
hmmbuild /tmp/fn3.hmm data/fn3.sto > /dev/null; hmmbuild /tmp/pk.hmm data/Pkinase.sto > /dev/null
cat /tmp/fn3.hmm /tmp/pk.hmm > /tmp/db.hmm; hmmpress /tmp/db.hmm > /dev/null
hmmscan --cpu 2 /tmp/db.hmm data/7LESS_DROME | grep -v -e "^# CPU" -e "Mc/sec" -e "target HMM database"
== hmmalign
hmmalign data/globins4.hmm data/globins45.fa
== minimap2
minimap2 -a data/MT-human.fa data/MT-orang.fa 2> /dev/null | grep -v "^@PG"
== samtools-sort
minimap2 -a data/MT-human.fa data/MT-orang.fa 2> /dev/null | samtools sort --no-PG -o /tmp/a.bam -
samtools index /tmp/a.bam; samtools flagstat /tmp/a.bam; samtools idxstats /tmp/a.bam; samtools depth /tmp/a.bam
== samtools-pileup
minimap2 -a data/MT-human.fa data/MT-orang.fa 2> /dev/null | samtools sort --no-PG -o /tmp/m.bam -
samtools mpileup -f data/MT-human.fa /tmp/m.bam 2> /dev/null; samtools stats /tmp/m.bam | grep "^SN"
== seqtk
seqtk comp data/MT-human.fa data/MT-orang.fa; seqtk seq -r data/globins45.fa
== bwa
bwa index -p /tmp/h data/MT-human.fa 2> /dev/null; bwa mem /tmp/h data/MT-orang.fa 2> /dev/null | grep -v "^@PG"
== bedtools
minimap2 -a data/MT-human.fa data/MT-orang.fa 2> /dev/null | samtools view -b --no-PG - > /tmp/b.bam
bedtools bamtobed -i /tmp/b.bam | bedtools merge -i stdin
== mafft
mafft --quiet --thread 1 data/globins45.fa
== fasttree
mafft --quiet --thread 1 data/globins45.fa > /tmp/aln.fa; fasttree -quiet /tmp/aln.fa 2> /dev/null
== clustalo
clustalo -i data/globins45.fa --threads=1
== muscle3
muscle3 -in data/globins45.fa -quiet
== phyml
mafft --quiet --thread 1 data/globins45.fa > /tmp/aln.fa
awk '/^>/{n++; next} n<=8{s[n]=s[n] $0} END{print 8, length(s[1]); for(i=1;i<=8;i++) print "seq" i "  " s[i]}' /tmp/aln.fa > /tmp/p.phy
/usr/lib/phyml/bin/phyml -i /tmp/p.phy -d aa -b 0 --r_seed 1 --no_memory_check > /dev/null; cat /tmp/p.phy_phyml_tree*
== primer3
s=$(grep -v "^>" data/MT-human.fa | tr -d "\n" | head -c 900)
printf "SEQUENCE_ID=MT\nSEQUENCE_TEMPLATE=%s\nPRIMER_TASK=generic\n=\n" "$s" | primer3_core
== compression
for c in "gzip -9 -n" "bzip2 -9" "xz -9" "zstd -19"; do
  $c -c data/MT-human.fa | sha256sum; $c -c data/MT-human.fa | $c -dc | sha256sum
done
== sqlite3
seqtk comp data/globins45.fa > /tmp/c.tsv
sqlite3 -separator "	" /tmp/c.db "create table c(n text, len int, a, b, c, d, e, f, g, h, i, j, k)" ".import /tmp/c.tsv c" "select count(*), sum(len), avg(len), min(len), max(len) from c" "select n, len from c order by len desc, n limit 5"
== r-statistics
Rscript data/stats.R
== numpy
python3 data/kmers.py
== scipy
python3 data/fits.py
CASES_END
)

NAMES=()
BODIES=()
while IFS= read -r line; do
  case $line in
    "== "*) NAMES+=("${line#== }"); BODIES+=("") ;;
    *) BODIES[${#BODIES[@]} - 1]+="$line"$'\n' ;;
  esac
done <<< "$CASES"

# --- run -----------------------------------------------------------------------------------------
# OPENBLAS_CORETYPE: a host with OpenBLAS would otherwise pick its kernels by CPU model, which is not ounce-core's.
reference() { # body tmpdir
  (cd "$WORK" && env -i PATH="${REF_PATH:+$REF_PATH:}/usr/bin:/bin" HOME="$2" TMPDIR="$2" LC_ALL=C.UTF-8 \
    OPENBLAS_CORETYPE=ARMV8 /usr/bin/dash -c "${1//\/tmp\//$2/}" < /dev/null)
}
emulated() { # body engine
  local setup="cd $GUEST_WORK; PATH=/usr/bin:/bin; HOME=/tmp; TMPDIR=/tmp; LC_ALL=C.UTF-8; OPENBLAS_CORETYPE=ARMV8"
  "$OC" run-elf --root="${SYSROOT:-/}" "--cpu=$2" "--max-insns=$MAX_INSNS" "$SYSROOT/usr/bin/dash" -- \
    -c "$setup; export PATH HOME TMPDIR LC_ALL OPENBLAS_CORETYPE
$1" < /dev/null
}

FAILS=0
RUNS=0
ROWS=$WORK/rows.md
: > "$ROWS"
for i in "${!NAMES[@]}"; do
  name=${NAMES[$i]}
  [ -z "$ONLY" ] || [ "$ONLY" = "$name" ] || continue
  d=$WORK/ref-$name
  mkdir -p "$d"
  start=$SECONDS
  rc=0
  reference "${BODIES[$i]}" "$d" > "$WORK/$name.out" 2> "$WORK/$name.err" || rc=$?
  ref_s=$((SECONDS - start))
  sed "s|$d/|/tmp/|g" "$WORK/$name.out" > "$WORK/$name.ref"
  if [ "$rc" -ne 0 ] || [ ! -s "$WORK/$name.ref" ]; then
    tail -n 20 "$WORK/$name.err" >&2
    echo "FAIL reference $name exit=$rc bytes=$(wc -c < "$WORK/$name.ref")"
    FAILS=$((FAILS + 1))
    printf '| %s | reference | FAIL | %s | %s | | %s | |\n' "$name" "$rc" "$(wc -c < "$WORK/$name.ref")" "$ref_s" >> "$ROWS"
    continue
  fi
  for cpu in "${ENGINES[@]}"; do
    start=$SECONDS
    rc=0
    emulated "${BODIES[$i]}" "$cpu" > "$WORK/$name.$cpu" 2> "$WORK/$name.$cpu.err" || rc=$?
    ounce_s=$((SECONDS - start))
    RUNS=$((RUNS + 1))
    status=PASS
    if [ "$rc" -ne 0 ] || ! cmp -s "$WORK/$name.ref" "$WORK/$name.$cpu"; then
      status=FAIL
      FAILS=$((FAILS + 1))
      cp "$WORK/$name.ref" "$WORK/$name.$cpu" "$WORK/$name.$cpu.err" "$OUT_DIR/"
      echo "FAIL $cpu $name exit=$rc"
      diff "$WORK/$name.ref" "$WORK/$name.$cpu" | head -n 8 | cut -c1-200 || true
      grep -v "^\[run-elf\] engine" "$WORK/$name.$cpu.err" | tail -n 8 | cut -c1-300 || true
    else
      echo "PASS $cpu $name (${ref_s}s native, ${ounce_s}s ounce-core)"
    fi
    hash=$(sha256 "$WORK/$name.$cpu")
    # shellcheck disable=SC2016 # the backquotes are Markdown, not a command
    printf '| %s | %s | %s | %s | %s | `%s` | %s | %s |\n' "$name" "$cpu" "$status" "$rc" \
      "$(wc -c < "$WORK/$name.$cpu" | tr -d ' ')" "${hash:0:16}" "$ref_s" "$ounce_s" >> "$ROWS"
  done
done
[ "$RUNS" -gt 0 ] || [ "$FAILS" -gt 0 ] || die "no case named $ONLY"

{
  echo "# Science programs verification"
  echo
  echo "- Generated: $(date -u +%Y-%m-%dT%H:%M:%SZ); host: $(uname -sm); reference: **$REFNAME**"
  echo "- ounce-core commit: $(git -C "$ROOT" rev-parse HEAD 2> /dev/null || echo unknown)"
  echo "- Check: exit 0 and stdout byte-identical to the reference run of the same binaries"
  echo "- Failed: $FAILS of $RUNS comparisons"
  echo
  echo "| Case | Engine | Status | Exit | Bytes | SHA-256 | Reference s | ounce-core s |"
  echo "|---|---|---|---|---|---|---|---|"
  cat "$ROWS"
  if [ -z "$SYSROOT" ] && command -v dpkg-query > /dev/null 2>&1; then
    echo
    echo "## Package versions"
    echo
    echo '```'
    dpkg-query -W -f='${Package} ${Version}\n' libc6 hmmer minimap2 samtools seqtk bwa bedtools mafft fasttree \
      clustalo muscle3 phyml primer3 sqlite3 zstd xz-utils bzip2 gzip r-base-core python3 python3-numpy python3-scipy
    echo '```'
  fi
} > "$OUT_DIR/RESULTS.md"
echo "==> wrote $OUT_DIR/RESULTS.md: $FAILS of $RUNS comparisons failed"
[ "$FAILS" -eq 0 ]
