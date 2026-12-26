#!/usr/bin/env bash
# Fetch the pinned wheels, check their SHA-256, run h2.py under qemu-aarch64 (reference) and under
# ounce-core, and report the Machine Check and the Science Check separately.
#
# Usage: rerun.sh GUEST_ROOT OUNCE_BINARY [OUT_DIR]
#   GUEST_ROOT  Ubuntu 24.04 arm64 root with python3.12. Files go to GUEST_ROOT/home/h2; under
#               qemu, matplotlib also leaves a font cache in the host's /tmp/h2-mpl.
#   OUNCE_BINARY  the ounce-core executable.
#   OUT_DIR     wheels, outputs and report go here (default: a new temporary directory).
# Needs on the host: bash, curl, python3, sha256sum, qemu-aarch64.
set -euo pipefail

[ $# -ge 2 ] || { echo "usage: $0 GUEST_ROOT OUNCE_BINARY [OUT_DIR]" >&2; exit 2; }
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$1" && pwd)
ounce=$(realpath "$2")
out=${3:-$(mktemp -d)}
mkdir -p "$out/wheels"
out=$(cd "$out" && pwd)
qemu=$(command -v qemu-aarch64)

rm -rf "$root/home/h2/site"
mkdir -p "$root/home/h2/site"
while read -r sha url; do
  wheel="$out/wheels/${url##*/}"
  [ -f "$wheel" ] || curl --fail --silent --show-error --location --proto '=https' -o "$wheel" "$url"
  echo "$sha  $wheel" | sha256sum --check --quiet --strict -
  python3 -I -c 'import sys, zipfile; zipfile.ZipFile(sys.argv[1]).extractall(sys.argv[2])' \
    "$wheel" "$root/home/h2/site"
done < "$here/wheels.lock"
cp "$here/h2.py" "$root/home/h2/h2.py"

# Same environment for both runs: fixed hash seed, one BLAS thread, one BLAS kernel set.
guest_env=(LC_ALL=C.UTF-8 HOME=/tmp MPLCONFIGDIR=/tmp/h2-mpl PYTHONHASHSEED=0
  OPENBLAS_NUM_THREADS=1 OPENBLAS_CORETYPE=ARMV8)
python=$root/usr/bin/python3.12

qemu_rc=0
env -i "${guest_env[@]}" "$qemu" -L "$root" "$python" -P -S -B /home/h2/h2.py \
  > "$out/qemu.txt" 2> "$out/qemu.err" || qemu_rc=$?
ounce_rc=0
env -i "${guest_env[@]}" "$ounce" run-elf --root="$root" --max-insns=10000000000000 \
  --deterministic --inherit-env --report-json="$out/report.json" "$python" -- -P -S -B /home/h2/h2.py \
  > "$out/ounce.txt" 2> "$out/ounce.err" || ounce_rc=$?

status=0
echo "exit status: qemu $qemu_rc, ounce-core $ounce_rc"
grep '^\[run-elf\]' "$out/ounce.err" || true
if [ "$qemu_rc" = "$ounce_rc" ] && grep -q '^SCIENCE CHECK:' "$out/qemu.txt" \
  && cmp "$out/qemu.txt" "$out/ounce.txt"; then
  echo "MACHINE CHECK: PASS (identical output, $(wc -c < "$out/ounce.txt") bytes)"
else
  echo "MACHINE CHECK: FAIL"
  status=1
fi
if grep -qx 'SCIENCE CHECK: PASS' "$out/ounce.txt"; then
  grep -E '^(ground_total_energy_Ha|expected_total_Ha|difference_Ha|SCIENCE CHECK)' "$out/ounce.txt"
else
  echo "SCIENCE CHECK: FAIL or not reached"
  status=1
fi
(cd "$out" && sha256sum qemu.txt ounce.txt)
sha256sum "$ounce"
echo "outputs in $out"
exit "$status"
