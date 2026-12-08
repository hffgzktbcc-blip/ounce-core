#!/usr/bin/env bash
set -euo pipefail

cd "$SRC/ounce-core"
cargo fuzz build -O
TRIPLE=$(rustc -vV | sed -n 's/^host: //p')
for target in decode_a64 exec_a64_sequence elf_loader; do
  cp "fuzz/target/$TRIPLE/release/$target" "$OUT/$target"
done
