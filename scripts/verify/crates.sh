#!/usr/bin/env bash
# Run the unit and integration test suites of real Rust crates under `ounce-core run-elf` and
# compare them with the same tests run natively.
#
# Downloads each pinned .crate from static.crates.io (sha256 checked), builds its test binaries for
# aarch64-unknown-linux-musl (static, rust-lld) and for the host, runs the AArch64 ones with
# `run-elf --deterministic --cpu=tier4` and the native ones directly, then compares the per-test
# `test NAME ... ok|FAILED|ignored` lines. A test that exists on only one side is reported; it is
# not a failure only when it is architecture-specific (memchr's arch::aarch64:: / arch::x86_64::, aho-corasick's
# packed::vector::tests_aarch64_neon:: / tests_x86_64_*).
# Any other difference, any FAILED, or a nonzero exit from either side fails the run.
#
#   OUNCE_CORE=target/release/ounce-core scripts/verify/crates.sh [memchr smallvec ...]
#
# With no NAME it runs all crates in the table below. OUNCE_CORE must be built with
# `cargo build --release --features native-jit`. WORK (optional) is the scratch directory; by
# default a new temporary one, removed on success. Needs cargo, rustup, curl and python3.
set -euo pipefail

CRATES="memchr 2.8.3 cf8baf1c55e62ffcace7a9f06f4bd9cd3f0c4beb022d3b367256b91b87513d98
regex-syntax 0.8.12 d902046e6a28a1e4c3cab97258a0ce11e994903f01c2d97a9447a0b3df85f4f6
bytes 1.12.2 776dfebd015e2d8732c684a2c71003674ccb49457b539b9e82151ba38e96dd7c
smallvec 1.16.6 3244542535d5de959d90ec55d1b5ff0fd2bb7b1310223907d5f11932847f7b59
miniz_oxide 0.9.1 b63fbc4a50860e98e7b2aa7804ded1db5cbc3aff9193adaff57a6931bf7c4b4c
byteorder 1.5.0 1fd0f2584146f6f2ef48085050886acf353beff7305ebd1ae69500e27c67f64b
bitflags 2.9.0 5c8214115b7bf84099f1309324e63141d4c5d7cc26862f97a0a857dbefe165bd
cfg-if 1.0.5 4e7648175b45a9a48536d676f68d918270699102aa8dab5496df06904c914600
either 1.15.0 48c757948c5ede0e46177b7add2e67155f70e33c07fea8284df6576da70b3719
proc-macro2 1.0.103 5ee95bc4ef87b8d5ba32e8b7714ccc834865276eab0aed5c9958d00ec45f49e8
triomphe 0.1.17 0d15f4f5898bcfc5d8a8e45ed30b2f108d710c1a2e5489dbf80e078f707181bc
percent-encoding 2.3.2 9b4f627cb1b25917193a259e49bdad08f671f8d9708acfd5fe0a8c1455d87220
adler2 2.0.1 320119579fcad9c21884f5c4861d16174d0e06250625266f50fe6898340abefa
rustc-hash 2.1.5 2af34bff64b5830c0d8e220b4e63492bc310b6abc7a97cd7dd4e28899b98ffbf
arrayvec 0.7.9 47a64a0fd06e123e9e3cf3ad01432af17dcab8185e8023edcf184fe696f9675d
slab 0.4.12 0c790de23124f9ab44544d7ac05d60440adc586479ce501c1d6d7da3cd8c9cf5
fixedbitset 0.5.9 5905ec755cc8386d7928353e4d356d2be3e89e81e5ca01fe630a1ca4d08dc175
scopeguard 1.2.0 94143f37725109f92c262ed2cf5e59bce7498c01bcc1502d7b9afe439a4e9f49
bytemuck 1.25.2 95832e849adfb21180ccb6826a99da14e5d266ae5c2e668e1602cf234f153797
siphasher 1.0.5 54b968a05db2b6e4775083dace666558c5ebb5fce602385006c48dfe8d68454e
rustc-demangle 0.1.28 b74b56ffa8bb2830709a538c2cbcae9aa062db0d2a42563bfb09bdaae44020eb
bit-vec 0.10.2 72503af1e72be411d74ca45cd6b309878fcb35354e252fc2a3a8bda3a97082a0
bit-set 0.11.1 56d87354e4229f54a44f7bf2435906a4656dba36026ab6eaca629a2c436a691c
bumpalo 3.20.4 87a0cf66fd1eb2fb7b822cb78370d82303750809bc6ba855f3f58e517d3238db
aho-corasick 1.1.5 c982642fa9e8606056828ee9a8505737230110bb1099153c79efe865c59d12ba
fastrand 2.5.0 da7c62ceae207dd37ea5b845da6a0696c799f85e97da1ab5b7910be3c1c80223
bytecount 0.6.9 175812e0be2bccb6abe50bb8d566126198344f707e304f45c648fd8f2cc0365e
hashbrown 0.17.2 735eaa21a6a5ffb2e84362faaeb90c05ba8e19797ca30428478cb6ea3a4921bc
indexmap 2.15.0 79f7d9f3c5adb32b20c91a75e49ba642d67cf8a0c3df7432e685f2bfefa14b78
crossbeam-utils 0.8.23 a31eee39dddec8330830986fcd7625edb5a24ec90ea038215273bbc3adb08ac6
num-traits 0.2.19 071dfc062690e90b734c0b2273ce72ad0ffa95f0c74596bc250dcfd960262841
num-integer 0.1.47 7ce2d95d4b3734dc35aa2f45e1aa22cd416814592a4f9d9205e11affd5b8e10b
unicode-segmentation 1.14.0 8d309bcbf7a8c8c9b320728bfe9b8c49c0f177e26fd5bff47528db4cb7df8ddc
log 0.4.35 5d15f86d12da44cd8d4ec3c73984537eb7f4cadcb9776a575a0a8a05ca11005c
ipnet 2.12.3 007d6e6b91097094791302ccc6cd0588e0700ddac5c6829035bcd71eff4dc433
heapless 0.9.4 411fdef4df93751117bd9ef8caa0e7f99c65dafec5bd84313eb8e2fdd75e32f2
parking_lot 0.13.0 a9cf937ca4e1d0b7578784559063422fc39ae7c5a00f02471f2614d5486fd226
once_cell 1.21.4 9f7c3e4beb33f85d45ae3e3a1792185706c8e16d043238c593331cc7cd313b50
crossbeam-channel 0.5.17 98b0cc327b5bc766e7fda9c9260cc0fa81b43a8e240440422dff70788e3f9ef1"
TARGET=aarch64-unknown-linux-musl
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
OC=${OUNCE_CORE:-$ROOT/target/release/ounce-core}
KEEP=${WORK:+1}
WORK=${WORK:-$(mktemp -d "${TMPDIR:-/tmp}/crates-verify.XXXXXX")}

sha256() { if command -v sha256sum >/dev/null; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi; }
# shellcheck disable=SC2207 # crate names contain no spaces or globs
if [ "$#" -gt 0 ]; then names=("$@"); else names=($(echo "$CRATES" | cut -d' ' -f1)); fi
for n in "${names[@]}"; do
  echo "$CRATES" | cut -d' ' -f1 | grep -qx -- "$n" || { echo "unknown crate '$n' (known: $(echo "$CRATES" | cut -d' ' -f1 | tr '\n' ' '))"; exit 2; }
done
[ -x "$OC" ] || { echo "ounce-core not found at $OC (set OUNCE_CORE)"; exit 2; }
OC=$(cd "$(dirname "$OC")" && pwd)/$(basename "$OC")
mkdir -p "$WORK"; WORK=$(cd "$WORK" && pwd)
echo "host: $(uname -sm); work: $WORK"
# The crates are built outside this repository, where rust-toolchain.toml does not apply. Name the
# repository's toolchain explicitly, or the target below is added to one Rust and the crates are
# built by another.
if [ -z "${RUSTUP_TOOLCHAIN:-}" ]; then
  RUSTUP_TOOLCHAIN=$(cd "$ROOT" && rustup show active-toolchain | cut -d' ' -f1)
  export RUSTUP_TOOLCHAIN
fi
echo "toolchain: $(rustc --version)"
rustup target list --installed | grep -qx "$TARGET" || rustup target add "$TARGET"

# Print "name<TAB>kind<TAB>path" for each test executable in a cargo JSON stream.
executables() {
  python3 -I -c '
import json, sys
for line in open(sys.argv[1]):
    try: m = json.loads(line)
    except ValueError: continue
    if m.get("reason") == "compiler-artifact" and m.get("executable") and m["profile"]["test"]:
        print(m["target"]["name"], m["target"]["kind"][0], m["executable"], sep="\t")' "$1"
}

# compare ELF_OUT NATIVE_OUT: print "pe fe ie pn fn in diffs", exit 1 if they differ.
compare() {
  python3 -I - "$@" <<'PY'
import re, sys
def parse(p):
    r = {}
    for l in open(p, errors="replace"):
        m = re.match(r"test (.+) \.\.\. (ok|FAILED|ignored)\b", l)
        if m: r[m[1]] = m[2]
    return r
a, n = parse(sys.argv[1]), parse(sys.argv[2])
cnt = lambda d, k: sum(v == k for v in d.values())
arch = lambda t: any(m in t for m in ("arch::aarch64::", "arch::x86_64::", "packed::vector::tests_aarch64_neon::",
                                      "packed::vector::tests_x86_64_"))
diffs = [f"{t}: elf={a.get(t, 'absent')} native={n.get(t, 'absent')}" for t in sorted(set(a) | set(n))
         if a.get(t) != n.get(t) and not (arch(t) and (t not in a or t not in n))]
only = len([t for t in set(a) ^ set(n) if arch(t)])
# A binary with no tests (bytes test_serde without its feature) passes if libtest still summarises it.
summary = lambda p: any(l.startswith("test result: ok.") for l in open(p, errors="replace"))
bad = diffs or cnt(a, "FAILED") or cnt(n, "FAILED") or not summary(sys.argv[1]) or not summary(sys.argv[2])
print(f"{cnt(a, 'ok')}/{cnt(a, 'FAILED')}/{cnt(a, 'ignored')} {cnt(n, 'ok')}/{cnt(n, 'FAILED')}/{cnt(n, 'ignored')} {len(diffs)} {only}")
for d in diffs[:20]: print("    " + d, file=sys.stderr)
sys.exit(1 if bad else 0)
PY
}

fail=0; bins=0; tests=0
for name in "${names[@]}"; do
  read -r _ ver sum < <(echo "$CRATES" | grep "^$name ")
  d="$WORK/$name"; mkdir -p "$d"
  [ -f "$d/$name-$ver.crate" ] || curl -fsSL --retry 3 -o "$d/$name-$ver.crate" "https://static.crates.io/crates/$name/$name-$ver.crate"
  [ "$(sha256 "$d/$name-$ver.crate")" = "$sum" ] || { echo "$name-$ver.crate sha256 differs from the pin"; exit 1; }
  [ -d "$d/$name-$ver" ] || tar -xzf "$d/$name-$ver.crate" -C "$d"
  cd "$d/$name-$ver"
  echo "== $name $ver (sha256 $sum)"
  [ -f Cargo.lock ] && lock=--locked || lock=
  RUSTFLAGS="-C linker=rust-lld -C target-feature=+crt-static -C relocation-model=static" \
    cargo test $lock --no-run --target "$TARGET" --target-dir "$WORK/target-arm" --message-format=json > "$d/arm.json" 2> "$d/arm.log" \
    || { tail -n 20 "$d/arm.log"; echo "$name: AArch64 test build failed"; fail=1; continue; }
  cargo test --locked --no-run --target-dir "$WORK/target-native" --message-format=json > "$d/native.json" 2> "$d/native.log" \
    || { tail -n 20 "$d/native.log"; echo "$name: native test build failed"; fail=1; continue; }
  executables "$d/arm.json" > "$d/arm.bins"; executables "$d/native.json" > "$d/native.bins"
  [ -s "$d/arm.bins" ] || { echo "$name: no test binaries found"; fail=1; continue; }
  # once_cell needs two settings. Its get_or_init_stress test starts 1,000 threads, whose default 2 MiB stacks are
  # over run-elf's 1 GiB mmap limit, so both sides get 256 KiB stacks. Its reentrant_init test starts an example
  # program built beside the test binary, which the guest can only see under --root.
  stacks=(); guest=()
  if [ "$name" = once_cell ]; then
    stacks=(env RUST_MIN_STACK=262144); guest=(--inherit-env "--root=$WORK/target-arm")
    echo "$name: RUST_MIN_STACK=262144 on both sides"
  fi
  while IFS=$'\t' read -r tname kind path; do
    nat=$(awk -F'\t' -v n="$tname" -v k="$kind" '$1 == n && $2 == k {print $3}' "$d/native.bins")
    [ -n "$nat" ] || { echo "$name $tname($kind): no native twin"; fail=1; continue; }
    o="$d/$tname.$kind"; rc_e=0; rc_n=0
    ${stacks[@]+"${stacks[@]}"} "$OC" run-elf --deterministic --cpu=tier4 --max-insns=1000000000000 \
      ${guest[@]+"${guest[@]}"} "$path" > "$o.elf" 2> "$o.elf.err" || rc_e=$?
    ${stacks[@]+"${stacks[@]}"} "$nat" > "$o.native" 2> "$o.native.err" || rc_n=$?
    bins=$((bins + 1)); rc_c=0
    counts=$(compare "$o.elf" "$o.native" 2> "$o.diff") || rc_c=$?
    read -r e n nd only <<< "$counts"
    tests=$((tests + ${e%%/*}))
    if [ "$rc_e" -ne 0 ] || [ "$rc_n" -ne 0 ] || [ "$rc_c" -ne 0 ]; then fail=1; cat "$o.diff"; tail -n 5 "$o.elf.err"; fi
    echo "$name $tname($kind): elf ok/failed/ignored $e rc=$rc_e; native $n rc=$rc_n; differences $nd; arch-only tests $only"
  done < "$d/arm.bins"
done

summary="${names[*]}: $bins test binaries, $tests tests"
if [ "$fail" -eq 0 ]; then
  echo "RESULT: crates $summary, run-elf matches native"
  [ -n "$KEEP" ] || rm -rf "$WORK"
else
  echo "RESULT: crates $summary: FAILED (work dir kept: $WORK)"
fi
exit "$fail"
