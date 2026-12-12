#!/usr/bin/env bash
# CI-friendly tier check: interpreter vs Tier-3 vs Tier-4 on random words, no host needed (any OS).
# Usage: run_tiers.sh [words-per-seed] [first-seed]
#   Defaults: 20000 words; first seed is $FUZZ_SEED, else today's UTC date x 1000 (YYYYMMDD000). The run uses the
#   first seed and the next two, and prints them, so a log is reproducible with `FUZZ_SEED=<printed seed> run_tiers.sh`.
# On Apple Silicon macOS it also replays host traces through tier3 and tier4 (needs fuzz_host.c).
# Exit status is non-zero if any engine differs. Takes about 15 s for the defaults.
set -eu -o pipefail
here="$(cd "$(dirname "$0")" && pwd)"
words="${1:-20000}"
seed="${2:-${FUZZ_SEED:-}}"
if [ -z "$seed" ]; then
  seed=$(($(date -u +%Y%m%d) * 1000))
fi
case "$seed" in
  '' | 0* | *[!0-9]*)
    echo "run_tiers.sh: seed must be a positive decimal integer, got '$seed'" >&2
    exit 2
    ;;
esac
cargo build --release --features native-jit
bin=target/release/ounce-core
rc=0
echo "run_tiers.sh: words=$words seeds=$seed $((seed + 1)) $((seed + 2))"
for offset in 0 1 2; do
  s=$((seed + offset))
  "$bin" fuzz-replay --engine-vs-engine --seed "$s" --count "$words" --show 5 | tail -n 8 || rc=1
done
if [ "$(uname -s)" = Darwin ] && [ "$(uname -m)" = arm64 ]; then
  cc -O1 -Wall -o "${TMPDIR:-/tmp}/fuzz_host" "$here/fuzz_host.c"
  # Every family the host can run, under the same mixed FPCR values the FP checks use, so a bug
  # outside the default family/rounding is not invisible. `sve` is left out: no Apple Silicon has SVE.
  for family in default mem int atomic branch; do
    for engine in tier3 tier4; do
      "${TMPDIR:-/tmp}/fuzz_host" --seed "$seed" --count "$words" --family "$family" --fpcr-mix \
        | "$bin" fuzz-replay --engine "$engine" - > "${TMPDIR:-/tmp}/tiers_${family}_$engine.txt" || rc=1
      echo "family=$family"
      grep -E "engine:|  MISMATCH|other errors" "${TMPDIR:-/tmp}/tiers_${family}_$engine.txt"
    done
  done
fi
exit "$rc"
