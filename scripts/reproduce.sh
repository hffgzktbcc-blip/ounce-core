#!/usr/bin/env bash
# Outsider reproduction: three checks with the v1.2.0 release download, no Rust build.
#
#   bash scripts/reproduce.sh paper|sgp4|tcc
#
# The last line is MATCH (exit 0), DIFFERENT (exit 1) or COULD NOT RUN (exit 2).
# Needs bash, curl, tar, python3 with venv, and git (sgp4, tcc). Linux x86-64/arm64 or Apple Silicon.
# Optional: ZIG=/path/to/zig-0.17.1/zig, OUNCE_CORE=/path/to/ounce-core, WORK=<dir>.
set -uo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
WORK=${WORK:-$(mktemp -d "${TMPDIR:-/tmp}/ounce-repro.XXXXXX")}
mkdir -p "$WORK" || exit 2
WORK=$(cd "$WORK" && pwd)
REL=https://github.com/hffgzktbcc-blip/ounce-core/releases/download/v1.2.0
PAPER_SHA=dd769a0d9bc152361bd59ace53d695a388e7a7e780b941c9c859826b90e717ac
SGP4_SHA=530a725b7f1198bc24f4733e1040dc9e933f5caf2b065c1332d0766d35f9d26b
TCC_SHA=f45e541e1b083699eb865b3b4fcf4d6c39e279febac3f25f1b4f07b9ef8b4447
TLE_URL=https://raw.githubusercontent.com/hffgzktbcc-blip/ounce-artifacts/5425e9d382b211814071ce7d3af1e5cf2599254e/spacetrack-sgp4/2026-12-02/spacetrack-tles.tle
TLE_SHA=dca6f900fd0501eb9fc0d769ce9d848d1320ffcd84af571f7515b831fe97b4cb

could_not() { echo "COULD NOT RUN: $* (work dir: $WORK)"; exit 2; }
different() { echo "DIFFERENT: $* (work dir: $WORK)"; exit 1; }
sha256() { if command -v sha256sum >/dev/null; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi; }

case "${1:-}" in paper|sgp4|tcc) CHECK=$1 ;; *) echo "usage: bash scripts/reproduce.sh paper|sgp4|tcc"; exit 2 ;; esac
case "$(uname -s) $(uname -m)" in
  "Linux x86_64") PLAT=linux-x86_64 ;;
  "Linux aarch64"|"Linux arm64") PLAT=linux-arm64 ;;
  "Darwin arm64") PLAT=macos-arm64 ;;
  *) could_not "no v1.2.0 release binary for $(uname -sm)" ;;
esac

if [ -z "${OUNCE_CORE:-}" ]; then
  tgz=ounce-core-$PLAT.tar.gz
  curl -fsSL --retry 3 -o "$WORK/$tgz" "$REL/$tgz" && curl -fsSL --retry 3 -o "$WORK/$tgz.sha256" "$REL/$tgz.sha256" \
    || could_not "release download failed"
  [ "$(sha256 "$WORK/$tgz")" = "$(cut -d' ' -f1 "$WORK/$tgz.sha256")" ] || could_not "release archive does not match its .sha256"
  tar xzf "$WORK/$tgz" -C "$WORK" || could_not "could not unpack $tgz"
  OUNCE_CORE=$WORK/ounce-core
fi
[ -x "$OUNCE_CORE" ] || could_not "ounce-core not found at $OUNCE_CORE"

if [ -z "${ZIG:-}" ]; then
  python3 -m venv "$WORK/venv" && "$WORK/venv/bin/python" -m pip install -q ziglang==0.17.1 \
    || could_not "could not install the Zig compiler (python3 -m venv, pip install ziglang==0.17.1)"
  ZIG=$("$WORK/venv/bin/python" -c 'import os, ziglang; print(os.path.join(os.path.dirname(ziglang.__file__), "zig"))')
fi
"$ZIG" version >/dev/null 2>&1 || could_not "Zig does not run: $ZIG"
export ZIG OUNCE_CORE
echo "host: $(uname -sm); ounce-core: $OUNCE_CORE; zig: $("$ZIG" version)"

case "$CHECK" in
paper)
  "$ZIG" cc -target aarch64-linux-musl -O2 -static -o "$WORK/check.elf" "$ROOT/docs/science/paper-receipts/32678530/check.c" -lm \
    || could_not "the C program did not compile"
  for cpu in interpreter tier3 tier4; do
    "$OUNCE_CORE" run-elf "$WORK/check.elf" --cpu=$cpu --deterministic > "$WORK/out.$cpu" 2> "$WORK/err.$cpu" \
      || could_not "$cpu stopped with an error: $(tail -n 1 "$WORK/err.$cpu")"
    got=$(sha256 "$WORK/out.$cpu")
    echo "$cpu output sha256 $got"
    [ "$got" = "$PAPER_SHA" ] || different "$cpu printed something else than the recorded output (docs/science/paper-receipts/32678530/output.txt)"
  done
  if [ "$PLAT" = linux-arm64 ]; then
    "$WORK/check.elf" > "$WORK/out.native" || could_not "the program did not run natively"
    [ "$(sha256 "$WORK/out.native")" = "$PAPER_SHA" ] || different "the native run on this machine printed something else"
    echo "real-chip comparison: done, the same program run natively here printed the same (if this is an emulated arm64 container, that is QEMU, not a real chip)"
  else
    echo "real-chip comparison: SKIPPED, this machine cannot run the ARM64 program itself; compared with the recorded hash only"
  fi
  echo "MATCH: Paper Check RECOVERY, 3 engines, output sha256 $PAPER_SHA (the paper's two death percentages reproduce; its age-adjusted headline was not checked)" ;;
sgp4)
  command -v git >/dev/null || could_not "git is not installed"
  WORK="$WORK/sgp4" SGP4_TLE_URL=$TLE_URL SGP4_TLE_SHA256=$TLE_SHA bash "$ROOT/scripts/verify/sgp4.sh" 2>&1 | tee "$WORK/sgp4.log"
  got=$(sed -n 's/^output sha256: //p' "$WORK/sgp4.log")
  if [ -z "$got" ]; then
    grep -q '^RESULT: .*FAILED' "$WORK/sgp4.log" && different "the SGP4 runs did not all succeed and agree, see $WORK/sgp4.log"
    could_not "the SGP4 script stopped early, see $WORK/sgp4.log"
  fi
  [ "$got" = "$SGP4_SHA" ] || different "output sha256 $got, recorded $SGP4_SHA"
  echo "MATCH: SGP4 on 407 real Space-Track element sets, 6 runs, output sha256 $SGP4_SHA" ;;
tcc)
  command -v git >/dev/null || could_not "git is not installed"
  WORK="$WORK/tcc" EXPECT_SHA256=$TCC_SHA bash "$ROOT/scripts/verify/tcc.sh" 2>&1 | tee "$WORK/tcc.log"
  rc=${PIPESTATUS[0]}
  if [ "$rc" != 0 ]; then
    grep -q '^RESULT: .*FAILED' "$WORK/tcc.log" && different "see $WORK/tcc.log"
    could_not "the TinyCC script stopped early, see $WORK/tcc.log"
  fi
  echo "MATCH: TinyCC compiled itself on 3 engines, object sha256 $TCC_SHA" ;;
esac
