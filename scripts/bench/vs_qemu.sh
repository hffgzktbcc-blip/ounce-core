#!/usr/bin/env bash
# Wall-clock, peak-RSS and output-parity comparison of ounce-core engines against native AArch64 and qemu-aarch64.
#
#   scripts/bench/vs_qemu.sh [--out-dir DIR] [--runs N] [--workloads a,b,c,d] [--allow-self-comparison]
#
# Workloads are harnesses from docs/verify/differential.json. Each ELF is built by scripts/verify_linux_elf.py
# (static aarch64-linux-musl via Zig), so the build logic is the repo's own. Without --workloads the script takes the
# first four of xxhash, lz4, sqlite, lua, zlib, cjson that build on this host. An explicit --workloads list must all build.
# (XSBench is not a harness: scripts/verify/xsbench.sh builds it with its own stub and is not reused here.)
#
# Engines, each only when this host can run it:
#   native       the ELF run directly (Linux aarch64 only)
#   qemu         qemu-aarch64 from PATH
#   interpreter  ounce-core run-elf --cpu=interpreter
#   tier3        ounce-core run-elf --cpu=tier3
#   tier4        ounce-core run-elf --cpu=tier4 (build with --features native-jit)
#   nce          ounce-core run-elf --cpu=native (Linux aarch64, build with --features nce)
#
# Parity reference must be independent: native AArch64, else qemu-aarch64. When neither is available the interpreter
# alone would be a self-comparison (the engines share one decoder), so the script exits non-zero before running unless
# --allow-self-comparison is given; that flag runs anyway and labels RESULTS.md and results.json as a self-comparison.
# Any stdout difference or failed run exits non-zero; the output files are still written.
# Timing is wall clock around /usr/bin/time (bash 5 $EPOCHREALTIME, else perl Time::HiRes, ~ms overhead) and includes
# ounce-core startup and ELF load. Peak RSS comes from /usr/bin/time (-v on Linux, -l on macOS).
# Tier-4 "fallback" is the report's `silent_fallback` flag (ounce.run.v1), 0 or 1 per run.
#
# Environment: OUNCE_CORE (default target/release/ounce-core), ZIG (a zig binary; default: python3 -m ziglang, then zig).
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
OC=${OUNCE_CORE:-$ROOT/target/release/ounce-core}
OUT=/tmp/ounce-bench-vs-qemu
RUNS=3
WORKLOADS=
SELFCMP=0
BUDGET=4000000000

die() { echo "vs_qemu: $*" >&2; exit 2; }

while [ $# -gt 0 ]; do
  case "$1" in
    --out-dir) [ $# -ge 2 ] || die "--out-dir needs a value"; OUT=$2; shift 2;;
    --runs) [ $# -ge 2 ] || die "--runs needs a value"; RUNS=$2; shift 2;;
    --workloads) [ $# -ge 2 ] || die "--workloads needs a value"; WORKLOADS=$2; shift 2;;
    --allow-self-comparison) SELFCMP=1; shift;;
    -h|--help) sed -n '2,/^set -euo/p' "$0" | sed '$d;s/^# \{0,1\}//'; exit 0;;
    *) die "unknown argument: $1";;
  esac
done
case "$RUNS" in ''|*[!0-9]*|0) die "--runs must be a positive integer";; esac
[ -x "$OC" ] || die "ounce-core not found at $OC (cargo build --release --features native-jit, or set OUNCE_CORE)"
command -v python3 >/dev/null || die "python3 is required"

case "$(uname -s)" in
  Linux) TIMEBIN=/usr/bin/time; TIMEFLAG=-v;;
  Darwin) TIMEBIN=/usr/bin/time; TIMEFLAG=-l;;
  *) die "unsupported OS $(uname -s)";;
esac
[ -x "$TIMEBIN" ] || die "$TIMEBIN not found (Debian/Ubuntu: apt-get install time)"

if [ -n "${ZIG:-}" ]; then
  ZIGCMD=$ZIG
elif python3 -m ziglang version >/dev/null 2>&1; then
  ZIGCMD='python3 -m ziglang'
elif command -v zig >/dev/null; then
  ZIGCMD=zig
else
  die "no Zig compiler: set ZIG, or pip install ziglang==0.17.1"
fi

now_us() {
  if [ -n "${EPOCHREALTIME:-}" ]; then local t=$EPOCHREALTIME; echo "${t/[.,]/}"
  else perl -MTime::HiRes=time -e 'printf "%d\n", time * 1000000'; fi
}

sha() {
  if command -v sha256sum >/dev/null; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi
}

HOST_OS=$(uname -s)
HOST_ARCH=$(uname -m)
QEMU=
if command -v qemu-aarch64 >/dev/null; then QEMU=$(command -v qemu-aarch64); fi

# --- engines available on this host (probed before building so a missing independent reference fails fast) -----------
probe() { "$OC" run-elf "$ROOT/tests/linux-elf/bin/hello.elf" "$@" >/dev/null 2>&1; }
ENGINES=()
[ "$HOST_OS/$HOST_ARCH" = Linux/aarch64 ] && ENGINES+=(native)
[ -n "$QEMU" ] && ENGINES+=(qemu)
ENGINES+=(interpreter tier3)
if probe --cpu=tier4; then ENGINES+=(tier4); else echo "tier4 unavailable in this ounce-core build" >&2; fi
if [ "$HOST_OS/$HOST_ARCH" = Linux/aarch64 ] && probe --cpu=native; then ENGINES+=(nce); else echo "nce (--cpu=native) not run on this host/build" >&2; fi

# --- the parity reference must be independent: native AArch64 or qemu, never the interpreter alone ------------------
REF_INDEPENDENT=0
for e in "${ENGINES[@]}"; do
  if [ "$e" = native ] || [ "$e" = qemu ]; then REF_INDEPENDENT=1; fi
done
if [ "$REF_INDEPENDENT" -eq 0 ]; then
  if [ "$SELFCMP" -eq 1 ]; then
    echo "vs_qemu: WARNING no native or qemu-aarch64 independent reference; every engine is compared against the interpreter, which shares the decoder. This run is a self-comparison and is labelled as such." >&2
  else
    die "no independent parity reference on this host: neither native AArch64 nor qemu-aarch64 is available. Comparing engines against the interpreter would be a self-comparison (they share one decoder), not independent evidence. Install qemu-aarch64, run on AArch64 Linux, or pass --allow-self-comparison to label this run explicitly."
  fi
fi

mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
rm -rf "$OUT/work" "$OUT/elf" "$OUT/raw"
mkdir -p "$OUT/work" "$OUT/elf" "$OUT/raw"
RECORDS=$OUT/raw/records.tsv
: > "$RECORDS"

# --- build the ELFs through the existing harness builder -----------------------------------------------------------
build_one() {
  local h=$1 args=()
  [ -n "$QEMU" ] && args=(--qemu "$QEMU")
  # ZIGCMD is a command prefix ("python3 -m ziglang"); verify_linux_elf.py splits it itself.
  python3 "$ROOT/scripts/verify_linux_elf.py" --harness "$h" --engines interpreter --budget "$BUDGET" \
    --ounce "$OC" --work "$OUT/work/$h" ${args[@]+"${args[@]}"} \
    --host-cc "$ZIGCMD cc" --elf-cc "$ZIGCMD cc -target aarch64-linux-musl" >"$OUT/raw/build-$h.log" 2>&1 &&
    cp "$OUT/work/$h/$h.elf" "$OUT/elf/$h.elf"
}

BUILT=()
if [ -n "$WORKLOADS" ]; then
  IFS=, read -r -a want <<< "$WORKLOADS"
  for h in "${want[@]}"; do
    case "$h" in ''|*[!A-Za-z0-9._-]*) die "bad workload name '$h'";; esac
    echo "building $h" >&2
    build_one "$h" || die "build of $h failed; see $OUT/raw/build-$h.log"
    BUILT+=("$h")
  done
else
  for h in xxhash lz4 sqlite lua zlib cjson; do
    [ ${#BUILT[@]} -ge 4 ] && break
    echo "building $h" >&2
    if build_one "$h"; then BUILT+=("$h"); else echo "  skipped $h (see $OUT/raw/build-$h.log)" >&2; fi
  done
  [ ${#BUILT[@]} -ge 4 ] || die "only ${#BUILT[@]} default workloads built; see $OUT/raw/build-*.log"
fi

# --- measure ---------------------------------------------------------------------------------------------------------
measure() { # workload engine run
  local h=$1 e=$2 n=$3 elf=$OUT/elf/$1.elf
  local base=$OUT/raw/$h.$e.$n rc=0 fb=-
  local cmd=()
  case "$e" in
    native) cmd=("$elf");;
    qemu) cmd=("$QEMU" "$elf");;
    interpreter|tier3|tier4) cmd=("$OC" run-elf "$elf" "--cpu=$e" "--max-insns=$BUDGET" "--report-json=$base.report.json");;
    nce) cmd=("$OC" run-elf "$elf" --cpu=native "--report-json=$base.report.json");;
  esac
  local t0 t1 us rss
  t0=$(now_us)
  "$TIMEBIN" "$TIMEFLAG" -o "$base.time" "${cmd[@]}" >"$base.stdout" 2>"$base.stderr" || rc=$?
  t1=$(now_us)
  us=$((t1 - t0))
  if [ "$TIMEFLAG" = -v ]; then
    rss=$(awk -F': ' '/Maximum resident set size/{print $2}' "$base.time")
  else
    rss=$(awk '/maximum resident set size/{printf "%d", $1/1024; exit}' "$base.time")
  fi
  if [ "$e" = tier4 ]; then
    if grep -q '"silent_fallback": true' "$base.report.json" 2>/dev/null; then fb=1; else fb=0; fi
  fi
  printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$h" "$e" "$n" "$us" "${rss:-0}" "$(sha "$base.stdout")" "$fb" "$rc" >> "$RECORDS"
}

for h in "${BUILT[@]}"; do
  for e in "${ENGINES[@]}"; do
    echo "run $h on $e x$RUNS" >&2
    n=1
    while [ "$n" -le "$RUNS" ]; do measure "$h" "$e" "$n"; n=$((n + 1)); done
  done
done

# --- aggregate, check parity, write RESULTS.md and results.json ------------------------------------------------------
cpu=unknown
if [ "$HOST_OS" = Darwin ]; then cpu=$(sysctl -n machdep.cpu.brand_string 2>/dev/null || echo unknown)
elif [ -r /proc/cpuinfo ]; then
  cpu=$(awk -F': ' '/^model name/{print $2; exit}' /proc/cpuinfo)
  [ -n "$cpu" ] || cpu=$(lscpu 2>/dev/null | awk -F': +' '/^Model name/{print $2; exit}')
  [ -n "$cpu" ] || cpu=unknown
fi
firstline() { "$@" 2>&1 | head -n 1 || true; }
GIT_SHA=$(git -C "$ROOT" rev-parse HEAD 2>/dev/null || echo unknown)
GIT_DIRTY=$([ -n "$(git -C "$ROOT" status --porcelain 2>/dev/null)" ] && echo true || echo false)
OC_VERSION=unknown
for rep in "$OUT"/raw/*.report.json; do
  OC_VERSION=$(python3 -I -c 'import json,sys; print(json.load(open(sys.argv[1]))["engine_version"])' "$rep" 2>/dev/null || echo unknown)
  break
done
QEMU_VERSION=none
[ -n "$QEMU" ] && QEMU_VERSION=$(firstline "$QEMU" --version)
read -r -a ZIGARR <<< "$ZIGCMD"
ZIG_VERSION=$(firstline "${ZIGARR[@]}" version)
CC_VERSION=$(firstline cc --version)
HOST_UNAME=$(uname -srm)
export B_OUT=$OUT B_RUNS=$RUNS B_CPU=$cpu B_OS=$HOST_UNAME B_SHA=$GIT_SHA B_DIRTY=$GIT_DIRTY \
  B_OCV=$OC_VERSION B_QEMUV=$QEMU_VERSION B_ZIGV=$ZIG_VERSION B_CCV=$CC_VERSION \
  B_WORKLOADS="${BUILT[*]}" B_ENGINES="${ENGINES[*]}" B_REF_INDEPENDENT=$REF_INDEPENDENT

parity=0
python3 -I - <<'PY' || parity=$?
import json, os, statistics, sys
out = os.environ['B_OUT']
rows = []
for line in open(out + '/raw/records.tsv'):
    h, e, n, ms, rss, sha, fb, rc = line.rstrip('\n').split('\t')
    rows.append(dict(workload=h, engine=e, run=int(n), wall_ms=round(int(ms) / 1000, 1), peak_rss_kb=int(rss), stdout_sha256=sha,
                     tier4_fallback=None if fb == '-' else int(fb), exit_code=int(rc)))
workloads = os.environ['B_WORKLOADS'].split()
engines = os.environ['B_ENGINES'].split()
ref_independent = os.environ['B_REF_INDEPENDENT'] == '1'
order = ['native', 'qemu', 'interpreter']
errors, summary = [], {}
for h in workloads:
    ref_engine = next(e for e in order if e in engines)
    ref_rows = [r for r in rows if r['workload'] == h and r['engine'] == ref_engine]
    ref = ref_rows[0]['stdout_sha256'] if ref_rows else None
    summary[h] = {}
    for e in engines:
        rs = [r for r in rows if r['workload'] == h and r['engine'] == e]
        bad = [r for r in rs if r['exit_code'] != 0]
        diff = sorted({r['stdout_sha256'] for r in rs if r['stdout_sha256'] != ref})
        if bad:
            errors.append(f'{h}/{e}: {len(bad)} run(s) exited non-zero')
        if diff:
            errors.append(f'{h}/{e}: stdout sha256 differs from {ref_engine} reference ({ref})')
        fbs = [r['tier4_fallback'] for r in rs if r['tier4_fallback'] is not None]
        summary[h][e] = dict(median_wall_ms=statistics.median([r['wall_ms'] for r in rs]),
                             peak_rss_kb=max(r['peak_rss_kb'] for r in rs),
                             stdout_sha256=rs[0]['stdout_sha256'],
                             tier4_fallbacks=sum(fbs) if fbs else None,
                             parity='identical' if not diff and not bad else 'FAILED')
    summary[h]['_reference'] = ref_engine
doc = dict(schema='ounce-core/bench-vs-qemu-v1',
           host=dict(cpu=os.environ['B_CPU'], os=os.environ['B_OS']),
           git=dict(sha=os.environ['B_SHA'], dirty=os.environ['B_DIRTY'] == 'true'),
           tools=dict(ounce_core=os.environ['B_OCV'], qemu_aarch64=os.environ['B_QEMUV'], zig=os.environ['B_ZIGV'], cc=os.environ['B_CCV']),
           runs=int(os.environ['B_RUNS']), engines=engines, workloads=workloads,
           reference_independent=ref_independent, self_comparison=not ref_independent,
           parity_ok=not errors, errors=errors, summary=summary, per_run=rows)
open(out + '/results.json', 'w').write(json.dumps(doc, indent=2, sort_keys=True) + '\n')

def ratio(a, b):
    return '—' if a is None or b is None or b == 0 else f'{a / b:.2f}×'
md = ['# ounce-core vs native and qemu-aarch64', '',
      f"- Host: {doc['host']['cpu']} ({doc['host']['os']})",
      f"- Commit: `{doc['git']['sha']}`{' (dirty tree)' if doc['git']['dirty'] else ''}",
      f"- Tools: ounce-core {doc['tools']['ounce_core']}; qemu: {doc['tools']['qemu_aarch64']}; zig {doc['tools']['zig']}",
      f"- Runs per cell: {doc['runs']}; time is the median wall clock (includes startup and ELF load); RSS is the peak over runs.",
      f"- Parity: {'every stdout SHA-256 matched the reference' if not errors else 'FAILED, see below'}. Reference per workload: native, else qemu-aarch64, else interpreter.",
      '- "vs native" and "vs qemu" are engine time ÷ that engine\'s time: above 1× is slower, below 1× is faster. "—" means that engine did not run on this host.',
      '- Fallbacks: the Tier-4 report\'s `silent_fallback` flag, summed over runs. Engines share one decoder, so agreement is regression evidence, not proof.', '']
if not ref_independent:
    md += ['> **SELF-COMPARISON**: no native AArch64 or qemu-aarch64 reference was available, so every engine is compared',
           '> against the interpreter, which shares the decoder. These parity results are regression evidence only, not',
           '> independent parity. Re-run on AArch64 Linux or with qemu-aarch64 for an outside reference.', '']
for h in workloads:
    s = summary[h]
    nat = s.get('native', {}).get('median_wall_ms')
    q = s.get('qemu', {}).get('median_wall_ms')
    md += [f'## {h}', '', '| Engine | Median ms | Peak RSS KB | vs native | vs qemu | Tier-4 fallbacks | stdout SHA-256 (first 12) |',
           '| :--- | ---: | ---: | ---: | ---: | ---: | :--- |']
    for e in engines:
        c = s[e]
        fb = '—' if c['tier4_fallbacks'] is None else str(c['tier4_fallbacks'])
        md.append(f"| {e} | {c['median_wall_ms']:g} | {c['peak_rss_kb']} | {ratio(c['median_wall_ms'], nat)} | {ratio(c['median_wall_ms'], q)} | {fb} | `{c['stdout_sha256'][:12]}` |")
    md.append('')
if errors:
    md += ['## Parity failures', ''] + [f'- {x}' for x in errors] + ['']
open(out + '/RESULTS.md', 'w').write('\n'.join(md))
for x in errors:
    print('PARITY FAILURE:', x, file=sys.stderr)
sys.exit(1 if errors else 0)
PY

# --- MANIFEST.txt (`<sha256>  <file>`, paths relative to this folder, as ounce-artifacts/verify.sh expects) --------------
{
  printf '%s  %s\n' "$(sha "$OUT/RESULTS.md")" RESULTS.md "$(sha "$OUT/results.json")" results.json
  for h in "${BUILT[@]}"; do printf '%s  elf/%s.elf\n' "$(sha "$OUT/elf/$h.elf")" "$h"; done
} > "$OUT/MANIFEST.txt"

echo "wrote $OUT/RESULTS.md $OUT/results.json $OUT/MANIFEST.txt" >&2
[ "$parity" -eq 0 ] || { echo "vs_qemu: parity check failed" >&2; exit 1; }
