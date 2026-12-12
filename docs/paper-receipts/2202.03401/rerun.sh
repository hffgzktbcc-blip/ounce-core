#!/usr/bin/env bash
# One-command rerun of the 2202.03401 receipt (Ivshina & Winn 2022).
#
# Downloads the paper's pinned data release (27 MB from Zenodo, sha256-checked by
# check.py itself), runs check.py, and compares the output hash with the frozen
# receipt's native-reference pin.
#
# Machine Check (T1: output identity) and Science Check (T2-T5: the marks printed
# by check.py) are reported separately. This never says "proof".
#
# Usage: bash docs/paper-receipts/2202.03401/rerun.sh
#   runs natively on any AArch64 Linux (e.g. the ubuntu-24.04-arm runner) or macOS.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
out="${OUT:-$here/out.txt}"
expected="febec7dc66598b96f30bc6c4a4389e21e64c23345dcca6181cdc43a9ceb93c96"

echo "host: $(uname -sm)  python: $(python3 --version 2>&1)"
python3 -I "$here/check.py" | tee "$out"

if command -v sha256sum >/dev/null 2>&1; then
  got="$(sha256sum "$out" | cut -d' ' -f1)"
else
  got="$(shasum -a 256 "$out" | cut -d' ' -f1)"
fi

echo
echo "== Machine Check (T1: output identity vs the frozen receipt) =="
echo "expected $expected"
echo "got      $got"
if [ "$got" = "$expected" ]; then
  echo "MATCH: the output is byte-identical to the frozen receipt's native reference."
else
  echo "MISMATCH: the output differs from the frozen receipt's pin."
  echo "Report it as a discrepancy; do not tune the pin to make it pass."
  exit 1
fi

echo
echo "== Science Check (T2-T5) =="
echo "check.py printed the per-claim marks above; the frozen receipt's verdicts are in"
echo "docs/paper-receipts/2202.03401/RECEIPT.md. Matching output is not a correct orbit."
