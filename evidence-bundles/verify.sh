#!/usr/bin/env bash
# Verify this unzipped evidence bundle (arXiv:2202.03401). Run from the
# folder you get after unzipping:  bash verify.sh
#
# Bash 3.2 compatible (macOS and Linux). Python steps use the standard
# library only, except the Sector 86 control, whose own script needs
# numpy and scipy; without them that one step is COULD NOT CHECK.
# No pip, no downloads: check.py and sweep.py are run against the bundled
# archive-crosscheck/data tables, whose SHA-256 values the manifests and
# check.py itself confirm (they are the same tables, by hash, as the
# paper release tables).
#
# Each step prints PASS, FAIL or COULD NOT CHECK (with a reason).
# Exit 0 = every step PASS, 1 = any FAIL, 2 = no FAIL but some step
# could not be checked.
set -u

here="$(cd "$(dirname "$0")" && pwd)"
base="$here/docs/science/paper-receipts/2202.03401"
pass_n=0
fail_n=0
cc_n=0

report_pass() { pass_n=$((pass_n + 1)); printf 'PASS: %s\n' "$*"; }
report_fail() { fail_n=$((fail_n + 1)); printf 'FAIL: %s\n' "$*"; }
report_cc() { cc_n=$((cc_n + 1)); printf 'COULD NOT CHECK: %s\n' "$*"; }

finish() {
  printf 'verify.sh: %s PASS, %s FAIL, %s COULD NOT CHECK\n' \
    "$pass_n" "$fail_n" "$cc_n"
  if [ "$fail_n" -gt 0 ]; then exit 1; fi
  if [ "$cc_n" -gt 0 ]; then exit 2; fi
  exit 0
}

if [ ! -d "$base" ]; then
  report_fail "bundle layout: $base is missing (run from the unzipped folder)"
  finish
fi

tmpdir="$(mktemp -d "${TMPDIR:-/tmp}/evidence-verify.XXXXXX")" || {
  report_cc "cannot create a temporary folder"
  finish
}
trap 'rm -rf "$tmpdir"' EXIT

# --- tools ---------------------------------------------------------------
have_python=1
command -v python3 >/dev/null 2>&1 || have_python=0
sha_cmd=""
if command -v shasum >/dev/null 2>&1; then
  sha_cmd="shasum -a 256"
elif command -v sha256sum >/dev/null 2>&1; then
  sha_cmd="sha256sum"
fi

sha256_of() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | cut -d' ' -f1
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | cut -d' ' -f1
  else
    return 1
  fi
}

# --- (a) manifests -------------------------------------------------------
manifest_check() {
  label="$1"; manifest="$2"; want="$3"; dir="$4"; file="$5"
  if [ ! -f "$manifest" ]; then
    report_fail "$label (missing file: $manifest)"
    return
  fi
  if [ -z "$sha_cmd" ]; then
    report_cc "$label (neither shasum nor sha256sum is available)"
    return
  fi
  count="$(awk '!/^#/ && NF { c++ } END { print c + 0 }' "$manifest")"
  if [ "$count" != "$want" ]; then
    report_fail "$label (manifest lists $count files, expected $want)"
    return
  fi
  if (cd "$dir" && $sha_cmd -c "$file" >"$tmpdir/manifest.log" 2>&1); then
    report_pass "$label ($want files)"
  else
    report_fail "$label (hash mismatch; details below)"
    sed 's/^/  /' "$tmpdir/manifest.log"
  fi
}

manifest_check "manifest EVIDENCE_BUNDLE_MANIFEST.txt" \
  "$base/EVIDENCE_BUNDLE_MANIFEST.txt" 41 "$base" \
  EVIDENCE_BUNDLE_MANIFEST.txt
manifest_check "manifest archive-crosscheck/MANIFEST.txt" \
  "$base/archive-crosscheck/MANIFEST.txt" 33 \
  "$base/archive-crosscheck" MANIFEST.txt

# --- (b) check.py hash and output hash -----------------------------------
# Pinned values, as published in evidence-bundles/README.md in the repo.
check_pin="8ba11dc63c172681fcd254ff11aa269ae0a616c641e98dc67d84d4d12d879286"
output_pin="febec7dc66598b96f30bc6c4a4389e21e64c23345dcca6181cdc43a9ceb93c96"

if [ -z "$sha_cmd" ]; then
  report_cc "check.py sha256 (no sha256 tool available)"
else
  got_check="$(sha256_of "$base/check.py")"
  if [ "$got_check" = "$check_pin" ]; then
    report_pass "check.py sha256"
  else
    report_fail "check.py sha256 (got $got_check, pinned $check_pin)"
  fi
fi

if [ "$have_python" -eq 0 ]; then
  report_cc "check.py output sha256 (python3 is not available)"
elif [ -f "$base/archive-crosscheck/data/table3.csv" ] \
  && [ -f "$base/archive-crosscheck/data/table4.csv" ]; then
  if python3 -I "$base/check.py" "$base/archive-crosscheck/data" \
      >"$tmpdir/check.out" 2>"$tmpdir/check.err"; then
    got_out="$(sha256_of "$tmpdir/check.out")"
    if [ "$got_out" = "$output_pin" ]; then
      report_pass "check.py output sha256"
    else
      report_fail "check.py output sha256 (got $got_out, pinned $output_pin)"
    fi
  else
    report_fail "check.py output sha256 (check.py failed; details below)"
    sed 's/^/  /' "$tmpdir/check.err"
  fi
else
  if python3 -I "$base/check.py" >"$tmpdir/check.out" 2>"$tmpdir/check.err"; then
    got_out="$(sha256_of "$tmpdir/check.out")"
    if [ "$got_out" = "$output_pin" ]; then
      report_pass "check.py output sha256"
    else
      report_fail "check.py output sha256 (got $got_out, pinned $output_pin)"
    fi
  else
    report_cc "check.py output sha256 (needs the bundled data tables or a network download, and neither worked; details below)"
    sed 's/^/  /' "$tmpdir/check.err"
  fi
fi

# --- (c) sensitivity sweep -----------------------------------------------
if [ "$have_python" -eq 0 ]; then
  report_cc "sweep.py output equals sweep.txt (python3 is not available)"
elif python3 -I "$base/sweep.py" >"$tmpdir/sweep.out" 2>"$tmpdir/sweep.err" \
  && cmp -s "$tmpdir/sweep.out" "$base/sweep.txt"; then
  report_pass "sweep.py output equals sweep.txt"
else
  report_fail "sweep.py output equals sweep.txt (output or exit status differs; details below)"
  sed 's/^/  /' "$tmpdir/sweep.err"
fi

# --- (d) archive-crosscheck scripts --------------------------------------
archive_run() {
  label="$1"; script="$2"; expected="$3"
  if [ "$have_python" -eq 0 ]; then
    report_cc "$label ($script needs python3)"
    return
  fi
  if (cd "$base/archive-crosscheck" && python3 -I "$script") \
      >"$tmpdir/archive.out" 2>"$tmpdir/archive.err" \
    && cmp -s "$tmpdir/archive.out" "$base/archive-crosscheck/$expected"; then
    report_pass "$label"
  else
    report_fail "$label (output differs from $expected or the script failed; details below)"
    sed 's/^/  /' "$tmpdir/archive.err"
  fi
}

archive_run "archive 01-composite-compare.py output equals results-composite-rerun.txt" \
  scripts/01-composite-compare.py results-composite-rerun.txt
archive_run "archive 02-per-reference.py output equals results-per-reference-rerun.txt" \
  scripts/02-per-reference.py results-per-reference-rerun.txt
archive_run "archive 03-observations-recompute.py output equals results-observations-rerun.txt" \
  scripts/03-observations-recompute.py results-observations-rerun.txt

# Sector 86 control: its script needs numpy and scipy (not pip-installed here).
if [ "$have_python" -eq 0 ]; then
  report_cc "sector86_control.py output equals sector86_control.txt (python3 is not available)"
elif python3 -c "import numpy, scipy.optimize" >/dev/null 2>&1; then
  if (cd "$base/archive-crosscheck" && python3 scripts/sector86_control.py) \
      >"$tmpdir/sector86.out" 2>"$tmpdir/sector86.err" \
    && cmp -s "$tmpdir/sector86.out" "$base/archive-crosscheck/sector86_control.txt"; then
    report_pass "sector86_control.py output equals sector86_control.txt"
  elif grep -q "ModuleNotFoundError\|ImportError" "$tmpdir/sector86.err"; then
    report_cc "sector86_control.py output equals sector86_control.txt (numpy/scipy could not be imported)"
  else
    report_fail "sector86_control.py output equals sector86_control.txt (output differs or the script failed; details below)"
    sed 's/^/  /' "$tmpdir/sector86.err"
  fi
else
  report_cc "sector86_control.py output equals sector86_control.txt (numpy and/or scipy is not installed; this script does not install them)"
fi

# --- (e) rerun.sh --control ----------------------------------------------
if bash "$base/rerun.sh" --control >"$tmpdir/rerun.out" 2>&1; then
  report_pass "rerun.sh --control"
else
  report_fail "rerun.sh --control (details below)"
  sed 's/^/  /' "$tmpdir/rerun.out"
fi

finish
