#!/usr/bin/env bash
# Paper check: TinyMT32 and TinyMT64. Usage: docs/verify/paper-checks/tinymt/check.sh <new out dir> [path to ounce-core]   (from the repo root)
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
source "$here/../common/lib.sh"
paper_check "$here" "${1:?usage: check.sh <new out dir> [ounce-core binary]}" "${2:-target/release/ounce-core}" tinymt.c yes
