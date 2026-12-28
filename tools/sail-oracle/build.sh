#!/usr/bin/env bash
# Builds Arm's Sail model (pinned C snapshot) behind the single-instruction fuzzer, as <dir>/sail_host.
#   bash tools/sail-oracle/build.sh <dir>
#   <dir>/sail_host --family sve --seed 20261213 --count 5000 | target/release/ounce-core fuzz-replay --engine tier3 -
# Needs a C compiler, zlib and GMP (Debian: libgmp-dev zlib1g-dev; elsewhere set GMP=<prefix of a GMP build>).
# Everything is downloaded into <dir>; nothing is added to the repository. The model file is 166 MB of C.
set -euo pipefail
out=${1:?usage: build.sh <dir>}
here=$(cd "$(dirname "$0")" && pwd)
MODEL=329d5009fe33afcf6fa2cda0e52c1c1ed3d8a1d8   # rems-project/sail-arm
SAIL=0.17.1                                      # rems-project/sail, the version that generated the snapshot
CC=${CC:-cc}
mkdir -p "$out/lib"
out=$(cd "$out" && pwd)

fetch() {   # url file sha256
  [ -f "$2" ] || curl -fsSL --retry 3 -o "$2" "$1"
  echo "$3  $2" | shasum -a 256 -c - >/dev/null || { echo "sha256 mismatch: $2" >&2; exit 2; }
}
raw=https://raw.githubusercontent.com/rems-project
fetch "$raw/sail-arm/$MODEL/arm-v9.4-a/snapshots/c/armv9.c.gz" "$out/armv9.c.gz" 44b10531cb18ebbaebf8ac63f1b7a2f73950e693aeef874f216e759f31463d6e
while read -r sha f; do fetch "$raw/sail/$SAIL/lib/$f" "$out/lib/$f" "$sha"; done < "$here/sail-lib.sha256"

[ -f "$out/armv9.c" ] || gunzip -kf "$out/armv9.c.gz"
awk '/^struct zProcState \{/,/^\};/' "$out/armv9.c" > "$out/model_types.h"
grep -m1 '^enum zFeature {' "$out/armv9.c" >> "$out/model_types.h"
inc=(-I "$out" -I "$out/lib"); libs=(-lgmp -lz -lm)
if [ -n "${GMP:-}" ]; then inc+=(-I "$GMP/include"); libs=("$GMP/lib/libgmp.a" -lz -lm); fi

deep=()   # clang stops at 256 nested brackets by default; the generated model goes deeper
if "$CC" --version | grep -q clang; then deep=(-fbracket-depth=1024); fi
[ -f "$out/armv9.o" ] || "$CC" -O1 -w ${deep[@]+"${deep[@]}"} -DHAVE_SETCONFIG -Dmain=sail_unused_main "${inc[@]}" -c "$out/armv9.c" -o "$out/armv9.o"
# The fuzzer is compiled without the model's include paths: Sail's lib/elf.h would shadow the system <elf.h>,
# which Linux's <sys/auxv.h> includes.
"$CC" -O1 -w -DFUZZ_HOST_MODEL -c "$here/../../docs/verify/insn-fuzzer/fuzz_host.c" -o "$out/fuzz_host.o"
"$CC" -O1 -w "${inc[@]}" "$out/fuzz_host.o" "$here/sail_model.c" "$out/armv9.o" "$out"/lib/*.c "${libs[@]}" -o "$out/sail_host"
echo "built $out/sail_host"
