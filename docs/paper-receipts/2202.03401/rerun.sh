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
#        bash docs/paper-receipts/2202.03401/rerun.sh --control
#   runs natively on any AArch64 Linux (e.g. the ubuntu-24.04-arm runner) or macOS.
#   --control checks the comparison itself: the output recorded in RECEIPT.md must
#   match the pin, and altered copies of it must come back MISMATCH.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
out="${OUT:-$here/out.txt}"
expected="febec7dc66598b96f30bc6c4a4389e21e64c23345dcca6181cdc43a9ceb93c96"
check_pin="8ba11dc63c172681fcd254ff11aa269ae0a616c641e98dc67d84d4d12d879286"

sha() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | cut -d' ' -f1
  else
    shasum -a 256 "$1" | cut -d' ' -f1
  fi
}

if [ "${1:-}" = "--control" ]; then
  # The comparison must pass the recorded output and fail altered copies.
  # Without this, a MATCH would only show that the script ran.
  python3 - "$here/RECEIPT.md" "$expected" <<'PY'
import hashlib, re, sys

receipt, pin = sys.argv[1], sys.argv[2]
text = open(receipt, encoding="utf-8").read()
m = re.search(r"## Full output\n\n```\n(.*?)\n```\n?$", text, re.S)
if not m:
    sys.exit("control FAILED: no '## Full output' block in RECEIPT.md")
good = (m.group(1) + "\n").encode()


def verdict(blob):
    return "MATCH" if hashlib.sha256(blob).hexdigest() == pin else "MISMATCH"


lines = good.decode().splitlines(keepends=True)
cases = [
    ("recorded output unchanged", good, "MATCH"),
    ("one number changed by 50%", good.replace(b"8667", b"13000", 1), "MISMATCH"),
    ("one word changed", good.replace(b"reproduces", b"reproduce5", 1), "MISMATCH"),
    ("one line removed", "".join(lines[:5] + lines[6:]).encode(), "MISMATCH"),
]
ok = True
for i, (name, blob, want) in enumerate(cases, 1):
    got = verdict(blob)
    mark = "ok" if got == want else "FAILED"
    ok = ok and got == want
    print("control %d/%d: %s -> %s (wanted %s) %s" % (i, len(cases), name, got, want, mark))
print("control:", "all cases behaved as expected" if ok else "FAILED")
sys.exit(0 if ok else 1)
PY
  exit
fi

got_check="$(sha "$here/check.py")"
if [ "$got_check" != "$check_pin" ]; then
  echo "NOT RUN: check.py sha256 is $got_check, the receipt pins $check_pin - the receipt is stale"
  exit 2
fi

echo "host: $(uname -sm)  python: $(python3 --version 2>&1)"
python3 -I "$here/check.py" | tee "$out"

got="$(sha "$out")"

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
