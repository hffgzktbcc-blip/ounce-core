#!/usr/bin/env bash
# One-command cold check of the 2202.03401 evidence bundle.
#
# Usage: bash evidence-bundles/cold-check.sh
#
# 1. Compares the bundle zip's SHA-256 with the pin published in
#    evidence-bundles/README.md.
# 2. Unzips it into a fresh temporary folder and runs the bundle's own
#    verify.sh there (the two manifests, the check.py hash and output hash,
#    the sweep, the archive cross-checks, the Sector 86 control and
#    rerun.sh --control).
# 3. Negative control: the same check on a copy with one byte of an input
#    table changed must fail. A check that cannot fail is not a check.
#
# Exit codes: 0 = every step passed and the control failed as it must,
# 1 = a check or the control did not behave, 2 = nothing failed but a step
# could not be checked here (for example no numpy/scipy for Sector 86).
# Needs bash, python3, unzip and shasum or sha256sum. No network: the
# bundle carries the data tables.
set -u

here="$(cd "$(dirname "$0")" && pwd)"
zip="$here/2202.03401-evidence-bundle.zip"
readme="$here/README.md"

pass_n=0
fail_n=0
cc_n=0
report_pass() { pass_n=$((pass_n + 1)); printf 'PASS: %s\n' "$*"; }
report_fail() { fail_n=$((fail_n + 1)); printf 'FAIL: %s\n' "$*"; }
report_cc() { cc_n=$((cc_n + 1)); printf 'COULD NOT CHECK: %s\n' "$*"; }

finish() {
  printf 'cold-check.sh: %s PASS, %s FAIL, %s COULD NOT CHECK\n' \
    "$pass_n" "$fail_n" "$cc_n"
  if [ "$fail_n" -gt 0 ]; then exit 1; fi
  if [ "$cc_n" -gt 0 ]; then exit 2; fi
  exit 0
}

sha256_of() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | cut -d' ' -f1
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | cut -d' ' -f1
  else
    return 1
  fi
}

missing=""
for t in unzip python3; do
  command -v "$t" >/dev/null 2>&1 || missing="$missing $t"
done
if [ -n "$missing" ]; then
  report_cc "cannot run: missing tools:$missing"
  finish
fi
if [ ! -f "$zip" ]; then
  report_fail "bundle not found: $zip"
  finish
fi

# --- 1. the bundle hash ---------------------------------------------------
want="$(python3 - "$readme" <<'PY'
import re, sys
text = open(sys.argv[1], encoding="utf-8").read()
found = re.findall(r"\*\*SHA-256:\*\*\s*`([0-9a-f]{64})`", text)
if len(found) != 1:
    sys.exit(1)
print(found[0])
PY
)" || want=""
got="$(sha256_of "$zip")" || got=""
if [ -z "$want" ]; then
  report_fail "cannot read exactly one published SHA-256 pin from $readme"
elif [ -z "$got" ]; then
  report_cc "no shasum or sha256sum to hash the bundle"
elif [ "$got" = "$want" ]; then
  report_pass "bundle SHA-256 matches the published pin ($got)"
else
  report_fail "bundle SHA-256 is $got, README.md pins $want"
  finish
fi

tmp="$(mktemp -d "${TMPDIR:-/tmp}/tess-cold-check.XXXXXX")" || {
  report_cc "cannot create a temporary folder"
  finish
}
trap 'rm -rf "$tmp"' EXIT

# --- 2. the bundle's own check -------------------------------------------
if unzip -q "$zip" -d "$tmp/full"; then
  ( cd "$tmp/full" && bash verify.sh ) >"$tmp/verify.out" 2>&1
  verify_code=$?
  sed 's/^/  /' "$tmp/verify.out"
  if [ "$verify_code" -eq 0 ]; then
    report_pass "verify.sh exit 0"
  elif [ "$verify_code" -eq 2 ] && ! grep -q 'FAIL:' "$tmp/verify.out"; then
    report_cc "verify.sh exit 2 (no FAIL; a step could not be checked, see above)"
  else
    report_fail "verify.sh exit $verify_code"
  fi
else
  report_fail "unzip failed"
fi

# --- 3. negative control: a tampered input must fail ----------------------
if unzip -q "$zip" -d "$tmp/tampered"; then
  table="$tmp/tampered/docs/science/paper-receipts/2202.03401/archive-crosscheck/data/table3.csv"
  if python3 - "$table" <<'PY'
import sys
path = sys.argv[1]
data = bytearray(open(path, "rb").read())
for i, b in enumerate(data):
    if 48 <= b <= 57:
        data[i] = ord("7") if b != ord("7") else ord("8")
        print("tampered byte %d: %r -> %r" % (i, chr(b), chr(data[i])))
        open(path, "wb").write(bytes(data))
        break
else:
    sys.exit("no digit found to tamper with")
PY
  then
    ( cd "$tmp/tampered/docs/science/paper-receipts/2202.03401" \
        && python3 -I check.py archive-crosscheck/data ) >"$tmp/tampered.out" 2>&1
    tamper_code=$?
    if [ "$tamper_code" -eq 0 ]; then
      report_fail "tampered input still passed (exit 0): the check cannot fail"
    else
      report_pass "tampered input failed as it must (exit $tamper_code: $(tail -n 1 "$tmp/tampered.out"))"
    fi
  else
    report_fail "could not tamper with $table"
  fi
else
  report_fail "unzip failed for the tampered copy"
fi

finish
