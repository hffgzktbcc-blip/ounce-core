#!/bin/sh
# Peak host memory on guests with far more basic blocks than the engine caches hold (13 Dec audit M1).
# Usage: scripts/verify/tier3_memory.sh [ounce-core binary]   (macOS or Linux; needs clang and ld.lld or rustc's rust-lld)
# LIMIT_MB (default 512) and ENGINE (default tier3) can be set. Exits 1 if a peak is over the limit.
set -eu
bin=${1:-target/release/ounce-core}
bin=$(cd "$(dirname "$bin")" && pwd)/$(basename "$bin")
limit=${LIMIT_MB:-512}
engine=${ENGINE:-tier3}
if command -v ld.lld >/dev/null; then
    lld=ld.lld
else
    lld="$(find "$(rustc --print sysroot)/lib/rustlib" -name rust-lld | head -1) -flavor gnu"
fi
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
status=0
for n in 1000000 4000000; do
    # n one-instruction blocks (a branch never taken), run 6 times so that they are hot enough to cache.
    cat > g.s <<EOT
.globl _start
.text
_start:
  mov x19, #6
outer:
  .rept $n
  cbnz xzr, .+4
  .endr
  subs x19, x19, #1
  b.eq done
  b outer
done:
  mov x0, #0
  mov x8, #93
  svc #0
EOT
    clang -target aarch64-linux-gnu -c g.s -o g.o
    $lld -static g.o -o g.elf
    if [ "$(uname)" = Darwin ]; then
        /usr/bin/time -l "$bin" run-elf g.elf --cpu="$engine" --max-insns=1000000000 >/dev/null 2>time.txt
        mb=$(awk '/peak memory footprint/ { printf "%d", $1 / 1048576 }' time.txt)
    else
        /usr/bin/time -v "$bin" run-elf g.elf --cpu="$engine" --max-insns=1000000000 >/dev/null 2>time.txt
        mb=$(awk '/Maximum resident set size/ { printf "%d", $NF / 1024 }' time.txt)
    fi
    verdict=ok
    if [ "${mb:?no memory figure}" -gt "$limit" ]; then verdict=OVER status=1; fi
    echo "$engine blocks=$n peak=${mb}MB limit=${limit}MB $verdict"
done
exit $status
