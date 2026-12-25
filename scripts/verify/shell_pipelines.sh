#!/usr/bin/env bash
# Shell pipelines of real distribution programs (static busybox and bash) under `run-elf`, compared with
# the same commands run natively. Each command runs several processes with two different program
# images, so one process must never run another's code.
#
# Usage, on AArch64 Linux with the busybox-static and bash-static packages installed:
#   OUNCE_CORE=target/release/ounce-core bash scripts/verify/shell_pipelines.sh
# BUSYBOX, BASH_STATIC, TEXT and ENGINES (default "interpreter tier3 tier4") override the defaults.
set -euo pipefail

OC=${OUNCE_CORE:?set OUNCE_CORE to the ounce-core binary}
OC=$(realpath "$OC")
BUSYBOX=${BUSYBOX:-/bin/busybox}
BASH_STATIC=${BASH_STATIC:-/bin/bash-static}
TEXT=${TEXT:-/usr/share/common-licenses/GPL-3}
read -r -a engines <<<"${ENGINES:-interpreter tier3 tier4}"

root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
mkdir -p "$root/bin" "$root/data"
cp "$BUSYBOX" "$root/bin/busybox"
cp "$BASH_STATIC" "$root/bin/bash-static"
cp "$TEXT" "$root/data/text"
(cd "$root" && sha256sum bin/busybox bin/bash-static data/text)

# Paths are relative: the guest starts in "/" (the --root), the native run in the same directory.
# The guest's shells expand the $ in these, not this script.
# shellcheck disable=SC2016
commands=(
  'bin/busybox cat data/text | bin/bash-static -c "n=0; while IFS= read -r line; do n=\$((n + 1)); done; echo \$n"'
  'bin/busybox gzip -c data/text | bin/bash-static -c "bin/busybox gzip -dc | bin/busybox sha256sum"'
  'bin/bash-static -c "bin/busybox tr A-Z a-z <data/text | bin/busybox sort | bin/busybox uniq -c | bin/busybox sort -rn | bin/busybox head -n 5"'
  'for i in 1 2 3; do bin/bash-static -c "echo $((i * 7))" | bin/busybox cat; bin/busybox sha256sum data/text; done'
  'bin/bash-static -c "bytes=\$(bin/busybox wc -c <data/text); echo bytes=\$bytes; bin/busybox md5sum data/text"'
  '(bin/busybox sleep 1; bin/busybox md5sum data/text) & wait; echo status=$?; (bin/busybox sleep 1; exit 7) & wait $!; echo status=$?'
  'bin/bash-static -c "bin/busybox wc -c <data/text & wait \$!; echo status=\$?; bin/busybox false & wait \$!; echo status=\$?"'
  'bin/busybox seq 1 20000 | bin/busybox sha256sum; bin/busybox cat bin/busybox | bin/busybox wc -c'
  'bin/bash-static -c "bin/busybox yes | bin/busybox head -n 2; echo \${PIPESTATUS[0]}"'
  'bin/busybox dd if=/dev/zero bs=4096 count=64 2>/dev/null | bin/busybox sha256sum; bin/busybox head -c 100000 /dev/zero | bin/busybox wc -c'
  # timeout's watcher process kills an earlier one, while the shell above waits
  'bin/busybox timeout 1 bin/busybox sleep 5; echo status=$?; bin/busybox timeout 5 bin/busybox true; echo status=$?'
  # process substitution and /dev/stdin open what a descriptor refers to
  'bin/bash-static -c "n=0; while IFS= read -r line; do n=\$((n + 1)); done < <(bin/busybox cat data/text); echo \$n; bin/busybox diff <(bin/busybox sort data/text) <(bin/busybox sort data/text) && echo same"; echo x | bin/busybox cat /dev/stdin'
)

failed=0
n=0
for command in "${commands[@]}"; do
  n=$((n + 1))
  want_status=0
  # CI runners start with SIGPIPE ignored, which children inherit; the guest starts with default signals
  want=$(cd "$root" && env --default-signal=PIPE -i bin/busybox sh -c "$command") || want_status=$?
  for engine in "${engines[@]}"; do
    status=0
    got=$("$OC" run-elf --cpu="$engine" --root="$root" "$root/bin/busybox" -- sh -c "$command" 2>"$root/err") || status=$?
    if [ "$status" = "$want_status" ] && [ "$got" = "$want" ]; then
      echo "PASS command $n $engine"
    else
      echo "FAIL command $n $engine: status $status (native $want_status)"
      diff <(printf '%s\n' "$want") <(printf '%s\n' "$got") | head -n 10 || true
      tail -n 3 "$root/err"
      failed=1
    fi
  done
done

[ "$failed" = 0 ] && echo "RESULT: ${#commands[@]} pipelines match the native runs on: ${engines[*]}"
exit "$failed"
