#!/bin/sh
# Verify a downloaded ounce-core release archive before you run it:
# its SHA-256 against the release's SHA256SUMS, and its GitHub build
# provenance attestation when `gh` can check that.
#
# Usage: scripts/verify-release.sh <archive> [tag]
#
# Each check prints OK, MISMATCH or could-not-check. Exit 1 on a real
# mismatch; exit 3 if neither check could run at all (so the archive
# was not actually verified, even though nothing failed).
set -u

REPO=hffgzktbcc-blip/ounce-core

usage() {
  cat <<'EOF'
usage: verify-release.sh <archive> [tag]

Verify a downloaded ounce-core release archive before running it.

  <archive>  a release asset, e.g. ounce-core-macos-arm64.tar.gz
  [tag]      release tag (default: the latest release; needs gh)

Checks:
  sha256       the archive against the release's SHA256SUMS. A local
               SHA256SUMS next to the archive is used first; otherwise
               it is downloaded from the release with gh.
  attestation  GitHub build provenance for the archive, with
               `gh attestation verify` (skipped when gh is missing or
               the release has no attestation).

Every check prints OK or could-not-check. Exit 1 on a real checksum
mismatch, 2 on bad usage, 3 if neither check could run at all (so
nothing was actually verified).

Needs: sha256sum or shasum; gh for the download and the attestation.
EOF
}

case "${1:-}" in
  -h|--help) usage; exit 0 ;;
  '') usage >&2; exit 2 ;;
esac

archive=$1
tag=${2:-}
mismatch=0
verified=0

if [ ! -f "$archive" ]; then
  echo "no such file: $archive" >&2
  exit 2
fi

name=$(basename "$archive")
dir=$(dirname "$archive")
tmp=$(mktemp -d) || exit 2
trap 'rm -rf "$tmp"' 0 1 2 15

have_gh=0
command -v gh >/dev/null 2>&1 && have_gh=1

if [ -z "$tag" ] && [ "$have_gh" -eq 1 ]; then
  tag=$(gh release view --repo "$REPO" --json tagName -q .tagName 2>/dev/null) || tag=
fi

# The archive's own hash, always computed.
actual=
if command -v sha256sum >/dev/null 2>&1; then
  actual=$(sha256sum "$archive" | cut -d' ' -f1)
elif command -v shasum >/dev/null 2>&1; then
  actual=$(shasum -a 256 "$archive" | cut -d' ' -f1)
fi

if [ -z "$actual" ]; then
  echo "could-not-check sha256: neither sha256sum nor shasum is installed"
fi

# SHA256SUMS: prefer the copy beside the archive, else fetch it.
sums=
if [ -f "$dir/SHA256SUMS" ]; then
  sums=$dir/SHA256SUMS
elif [ "$have_gh" -eq 1 ] && [ -n "$tag" ]; then
  if gh release download "$tag" --repo "$REPO" --pattern SHA256SUMS --dir "$tmp" >/dev/null 2>&1; then
    sums=$tmp/SHA256SUMS
  fi
fi

hash_state=unknown
if [ -z "$actual" ]; then
  : # already reported above
elif [ -z "$sums" ]; then
  echo "could-not-check sha256: no SHA256SUMS beside the archive and none downloaded (local sha256 $actual)"
else
  expected=$(awk -v n="$name" '$2 == n { print $1; exit }' "$sums")
  if [ -z "$expected" ]; then
    echo "could-not-check sha256: $name is not listed in ${sums##*/} (local sha256 $actual)"
  elif [ "$expected" = "$actual" ]; then
    hash_state=ok
    verified=1
    echo "OK sha256: $name matches ${sums##*/}"
  else
    hash_state=mismatch
    mismatch=1
    echo "MISMATCH sha256: ${sums##*/} says $expected, archive is $actual"
  fi
fi

if [ "$have_gh" -eq 0 ]; then
  echo "could-not-check attestation: gh is not installed"
elif gh attestation verify "$archive" --repo "$REPO" >/dev/null 2>"$tmp/att.err"; then
  verified=1
  echo "OK attestation: $name was built by $REPO's release workflow"
else
  reason=$(sed -n 's/^[[:space:]]*//; /./{p;q;}' "$tmp/att.err" | cut -c1-200)
  case "$reason" in
    *404*|*"Not Found"*|*"no attestations"*)
      # The digest has no attestation. Say whether that is expected.
      case "$hash_state" in
        mismatch) echo "could-not-check attestation: no attestation for this file, which already mismatches SHA256SUMS; gh: $reason" ;;
        ok) echo "could-not-check attestation: this release has no attestation for the archive; gh: $reason" ;;
        *) echo "could-not-check attestation: no attestation found for this file; gh: $reason" ;;
      esac
      ;;
    *) echo "could-not-check attestation: ${reason:-gh attestation verify failed}" ;;
  esac
fi

if [ "$mismatch" -eq 1 ]; then
  exit 1
fi
if [ "$verified" -eq 0 ]; then
  echo "verify-release: nothing could be verified (no sha256 match, no attestation)" >&2
  exit 3
fi
exit 0
