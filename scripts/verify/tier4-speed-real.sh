#!/usr/bin/env bash
# Run time of this build against a baseline commit on programs from large projects, fed real public data.
#
#   webp       Google's cwebp encodes six photographs of the Kodak lossless image suite, one run each
#   zstd-c     Meta's zstd compresses eleven files of the Silesia corpus, one run each (level 3)
#   zstd-d     the same zstd decompresses them (osdb, a generated benchmark database, is left out)
#   simdjson   simdjson parses the Twitter, ticket catalogue and Amazon files it ships as examples
#
# cwebp and zstd are built unmodified, simdjson behind docs/verify/tier4-speed-real/sj_loop.cpp, at pinned
# commits with Zig 0.17.1 for static aarch64 Linux. Downloads are pinned by sha256 in
# docs/verify/tier4-speed-real/inputs.sha256. Every run's output must equal the reference run's, byte for
# byte. The old and new builds run alternately on the same host; the median of RUNS is reported.
#
#   ZIG=/path/to/zig OUNCE_CORE=target/release/ounce-core scripts/verify/tier4-speed-real.sh
#
# OUNCE_CORE must be built with --features native-jit. BASE is the commit to compare with (default: main
# before the #1089 coverage work). RUNS defaults to 3. REF runs an AArch64 Linux ELF for the reference
# (for example qemu-aarch64); by default it runs natively, which needs an AArch64 Linux host. WORK keeps
# the checkouts and downloads.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
H=$ROOT/docs/verify/tier4-speed-real
BASE=${BASE:-7517e8dec6b53e3ca56c9c37648982aa5d296d86}
RUNS=${RUNS:-3}
NEW=${OUNCE_CORE:-$ROOT/target/release/ounce-core}
ZIG=${ZIG:?set ZIG to a Zig 0.17.1 binary}
WORK=${WORK:-$(mktemp -d "${TMPDIR:-/tmp}/tier4-speed-real.XXXXXX")}
read -r -a REF <<< "${REF:-}"
MAX_INSNS=400000000000
WEBP_PIN=5eddebf239648449cbf97dc73ede61e4eddf58ae
ZSTD_PIN=9d728bb08622963fa95fbb0c788ac13162829916
SIMDJSON_PIN=14de4425703ba4cb5617da76b357b352cc87bf27
PHOTOS=(01 05 08 13 19 23)
SILESIA=(dickens mozilla mr nci ooffice reymont samba sao webster xml x-ray)
# file under jsonexamples/, parse passes, mode
JSON=("twitter.json 40 dom" "citm_catalog.json 20 dom" "amazon_cellphones.ndjson 40 ndjson")

[ -x "$NEW" ] || { echo "ounce-core not found at $NEW (set OUNCE_CORE)"; exit 2; }
"$ZIG" version | grep -qx '0.17.1' || { echo "ZIG must be Zig 0.17.1"; exit 2; }
mkdir -p "$WORK/src" "$WORK/data" "$WORK/run/silesia" "$WORK/base"

clone() { # name url commit
  if [ ! -d "$WORK/src/$1/.git" ]; then
    git init -q "$WORK/src/$1"
    git -C "$WORK/src/$1" fetch -q --depth 1 "$2" "$3"
    git -C "$WORK/src/$1" checkout -q FETCH_HEAD
  fi
  [ "$(git -C "$WORK/src/$1" rev-parse HEAD)" = "$3" ] || { echo "$1 checkout is not $3"; exit 1; }
}
clone libwebp https://github.com/webmproject/libwebp "$WEBP_PIN"
clone zstd https://github.com/facebook/zstd "$ZSTD_PIN"
clone simdjson https://github.com/simdjson/simdjson "$SIMDJSON_PIN"

while read -r sum url; do
  case "$sum" in '' | '#'*) continue ;; esac
  f=$WORK/data/${url##*/}
  [ -f "$f" ] || { curl -fsSL --retry 5 --retry-delay 10 -o "$f.part" "$url" && mv "$f.part" "$f"; }
  echo "$sum  $f" | sha256sum -c --quiet - || { echo "$url does not match its pinned sha256"; exit 1; }
done < "$H/inputs.sha256"

echo "== build the programs"
CC=("$ZIG" cc -target aarch64-linux-musl -static -no-pie -O2 -w)
cd "$WORK/run"
W=$WORK/src/libwebp
webp_src=()
for f in "$W"/src/{dec,demux,dsp,enc,utils}/*.c "$W"/sharpyuv/*.c; do
  case $f in *_sse* | *_avx* | *_mips* | *_msa* | *_wasm*) ;; *) webp_src+=("$f") ;; esac
done
"${CC[@]}" -I"$W" -I"$W/src" "$W/examples/cwebp.c" "$W/examples/example_util.c" "$W"/imageio/*.c \
  "${webp_src[@]}" -lm -o cwebp
Z=$WORK/src/zstd
"${CC[@]}" -I"$Z/lib" -I"$Z/lib/common" "$Z"/lib/{common,compress,decompress,dictBuilder}/*.c \
  "$Z"/programs/*.c -o zstd
J=$WORK/src/simdjson/singleheader
"$ZIG" c++ -target aarch64-linux-musl -static -no-pie -O2 -std=c++20 -w -I"$J" \
  "$H/sj_loop.cpp" "$J/simdjson.cpp" -o sj_loop

echo "== prepare the data"
python3 -I - "$WORK/data" "${PHOTOS[@]}" <<'EOF'
import struct, sys, zlib

def paeth(a, b, c):
    p = a + b - c
    pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
    return a if pa <= pb and pa <= pc else b if pb <= pc else c

# PNG (8-bit RGB, not interlaced) to PPM, which cwebp reads without libpng.
for name in sys.argv[2:]:
    png = open(f"{sys.argv[1]}/kodim{name}.png", "rb").read()
    pos, data = 8, b""
    while pos < len(png):
        size, kind = struct.unpack(">I4s", png[pos:pos + 8])
        chunk = png[pos + 8:pos + 8 + size]
        if kind == b"IHDR":
            width, height, depth, colour, _, _, interlace = struct.unpack(">IIBBBBB", chunk)
            assert (depth, colour, interlace) == (8, 2, 0), name
        elif kind == b"IDAT":
            data += chunk
        pos += size + 12
    raw, stride = zlib.decompress(data), width * 3
    out, prior = bytearray(), bytes(stride)
    for y in range(height):
        kind = raw[y * (stride + 1)]
        line = bytearray(raw[y * (stride + 1) + 1:(y + 1) * (stride + 1)])
        for i in range(stride):
            a = line[i - 3] if i >= 3 else 0
            b = prior[i]
            c = prior[i - 3] if i >= 3 else 0
            line[i] = (line[i] + (0, a, b, (a + b) // 2, paeth(a, b, c))[kind]) & 255
        out += line
        prior = line
    open(f"kodim{name}.ppm", "wb").write(b"P6\n%d %d\n255\n" % (width, height) + out)
EOF
# One file per run: the largest is under the 64 MiB that --stdin takes.
python3 -I -c 'import sys, zipfile
z = zipfile.ZipFile(sys.argv[1])
for name in sys.argv[2:]:
    open("silesia/" + name, "wb").write(z.read(name))' \
  "$WORK/data/silesia.zip" "${SILESIA[@]}"
echo "six photographs; ${#SILESIA[@]} Silesia files, $(cat silesia/* | wc -c) bytes"

# guest SIDE STDIN ELF [ARGS...]: one run of an ELF, its stdout on stdout.
guest() {
  local side=$1 input=$2 elf=$3 oc=$NEW cpu=tier4
  shift 3
  case $side in
    ref) ${REF[@]+"${REF[@]}"} "./$elf" "$@" < "$input" ;;
    *)
      [ "$side" != old ] || oc=$OLD
      [ "$side" != new3 ] || cpu=tier3
      "$oc" run-elf "./$elf" --cpu="$cpu" --max-insns="$MAX_INSNS" --stdin="$input" -- "$@" 2> "err.$side"
      ;;
  esac
}

# workload NAME SIDE: every program run of one workload, the outputs concatenated. Stops at a failed run.
workload() {
  local side=$2 photo file passes mode
  case $1 in
    webp)
      for photo in "${PHOTOS[@]}"; do
        guest "$side" "kodim$photo.ppm" cwebp -quiet -q 75 -o - -- - || return
      done
      ;;
    zstd-c)
      for file in "${SILESIA[@]}"; do
        guest "$side" "silesia/$file" zstd -3 -q -c || return
      done
      ;;
    zstd-d)
      for file in "${SILESIA[@]}"; do
        guest "$side" "zst.$file" zstd -d -q -c || return
      done
      ;;
    simdjson)
      for file in "${JSON[@]}"; do
        read -r file passes mode <<< "$file"
        guest "$side" "$WORK/src/simdjson/jsonexamples/$file" sj_loop "$passes" "$mode" || return
      done
      ;;
  esac
}

echo "== reference runs"
for file in "${SILESIA[@]}"; do
  guest ref "silesia/$file" zstd -3 -q -c > "zst.$file"
done
for w in webp zstd-c zstd-d simdjson; do
  workload "$w" ref > "ref.$w" || { echo "$w: the reference run failed"; exit 1; }
  [ -s "ref.$w" ] || { echo "$w: the reference run printed nothing"; exit 1; }
  echo "$w: $(wc -c < "ref.$w") bytes of output"
done
(cd silesia && cat "${SILESIA[@]}") | cmp -s - ref.zstd-d || { echo "the reference zstd did not give the input back"; exit 1; }

echo "== build the baseline"
git -C "$ROOT" cat-file -e "$BASE^{commit}" 2> /dev/null || git -C "$ROOT" fetch -q --depth 1 origin "$BASE"
git -C "$ROOT" archive "$BASE" | tar -x -C "$WORK/base"
(cd "$WORK/base" && CARGO_TARGET_DIR="$WORK/base-target" cargo build -q --release --locked --features native-jit)
OLD=$WORK/base-target/release/ounce-core
cpu=$(lscpu 2> /dev/null | awk -F: '/Model name/ {sub(/^ +/, "", $2); print $2; exit}')
echo "old: $BASE; new: $(git -C "$ROOT" rev-parse HEAD); $(uname -sm) ${cpu:-unknown CPU}, $RUNS runs each"

median() { sort -n "$1" | awk '{a[NR]=$1} END {print a[int((NR+1)/2)]}'; }
fail=0
table=()
for w in webp zstd-c zstd-d simdjson; do
  rm -f "ms.$w".*
  for run in $(seq "$RUNS"); do
    for side in old new new3; do
      s=$(date +%s%N)
      rc=0
      workload "$w" "$side" > "out.$w" || rc=$?
      ms=$((($(date +%s%N) - s) / 1000000))
      same=yes
      if [ "$rc" -ne 0 ] || ! cmp -s "out.$w" "ref.$w"; then
        same=NO
        fail=1
        tail -n 3 "err.$side" 2> /dev/null || true
      fi
      echo "$w $side run $run: $ms ms rc=$rc output-identical=$same"
      echo "$ms" >> "ms.$w.$side"
    done
  done
  table+=("$(awk -v w="$w" -v o="$(median "ms.$w.old")" -v n="$(median "ms.$w.new")" -v t="$(median "ms.$w.new3")" \
    'BEGIN {printf "| %s | %d | %d | %.1f%% | %d |", w, o, n, (o - n) * 100 / o, t}')")
done

echo "== medians in milliseconds"
echo "| workload | Tier-4 before | Tier-4 now | less time | Tier-3 now |"
echo "|---|---|---|---|---|"
printf '%s\n' "${table[@]}"
echo "RESULT: every output identical: $([ "$fail" -eq 0 ] && echo yes || echo NO)"
exit "$fail"
