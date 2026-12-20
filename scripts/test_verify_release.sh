#!/bin/sh
# Exercises scripts/verify-release.sh's three exit codes without network:
# 0 on a verified match, 1 on a real mismatch, 3 when neither check ran.
set -u

here=$(cd "$(dirname "$0")/.." && pwd)
script="$here/scripts/verify-release.sh"
# A fixed PATH without gh (gh lives outside /usr/bin,/bin,/sbin on every
# supported platform) so the attestation check reports could-not-check
# instead of making a network call.
export PATH=/usr/bin:/bin:/sbin

tmp=$(mktemp -d) || exit 1
trap 'rm -rf "$tmp"' 0 1 2 15
fail=0

sha256() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | cut -d' ' -f1
  else
    shasum -a 256 "$1" | cut -d' ' -f1
  fi
}

archive="$tmp/ounce-core-fake.tar.gz"
printf 'not a real archive\n' > "$archive"
hash=$(sha256 "$archive")

# 1) Matching SHA256SUMS: should print OK and exit 0.
printf '%s  ounce-core-fake.tar.gz\n' "$hash" > "$tmp/SHA256SUMS"
out=$("$script" "$archive"); code=$?
case "$out" in *"OK sha256"*) : ;; *) echo "FAIL: expected OK sha256 in match case, got: $out"; fail=1 ;; esac
[ "$code" -eq 0 ] || { echo "FAIL: match case exited $code, want 0"; fail=1; }

# 2) Wrong hash in SHA256SUMS: should print MISMATCH and exit 1.
printf '%s  ounce-core-fake.tar.gz\n' "0000000000000000000000000000000000000000000000000000000000000000" > "$tmp/SHA256SUMS"
out=$("$script" "$archive"); code=$?
case "$out" in *"MISMATCH sha256"*) : ;; *) echo "FAIL: expected MISMATCH sha256 in mismatch case, got: $out"; fail=1 ;; esac
[ "$code" -eq 1 ] || { echo "FAIL: mismatch case exited $code, want 1"; fail=1; }

# 3) No SHA256SUMS and no gh: nothing can be verified, must not exit 0.
rm -f "$tmp/SHA256SUMS"
out=$("$script" "$archive"); code=$?
case "$out" in *"could-not-check sha256"*) : ;; *) echo "FAIL: expected could-not-check sha256 in nothing-verified case, got: $out"; fail=1 ;; esac
case "$out" in *"could-not-check attestation"*) : ;; *) echo "FAIL: expected could-not-check attestation in nothing-verified case, got: $out"; fail=1 ;; esac
[ "$code" -eq 3 ] || { echo "FAIL: nothing-verified case exited $code, want 3"; fail=1; }

if [ "$fail" -eq 0 ]; then
  echo "verify-release.sh exit-code tests passed."
fi
exit "$fail"
