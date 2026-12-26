#!/usr/bin/env bash
# Everyday programs: Ubuntu's own AArch64 binaries (shell tools, compressors, scripting languages, git, CPython's own
# tests) on real files, run natively on Linux and then under ounce-core, with the output compared byte for byte.
# Nothing is compiled here and no expected output is stored: every expectation is the native run in the same
# invocation.
#
# Inputs: files that Ubuntu installs: licence texts, the CPython standard library's sources and its test suite.
#
# Not exercised: file times (nothing here sorts or selects by them) and `socket` (no networking, see docs/LIMITS.md;
# `socketpair` works and is exercised).
#
# Needs AArch64 Ubuntu 24.04 with these packages installed:
#   python3 libpython3.12-testsuite perl ruby lua5.4 gawk mawk jq bc sqlite3 git make patch diffutils findutils
#   file xz-utils zstd bzip2 gzip tar zip unzip openssl pandoc m4
#
# Usage:
#   OUNCE_CORE=target/release/ounce-core bash scripts/verify/everyday_programs.sh [options]
#
# Options:
#   --out-dir DIR   write RESULTS.md and the outputs of any differing case here
#                   (default /tmp/ounce-everyday-programs)
#   --work DIR      run directory, inside SYSROOT and, for SYSROOT=/, outside /tmp (default: a temporary one under
#                   $HOME, removed on exit)
#   --only NAME     run one case
#   -h, --help      this text
#
# Environment:
#   OUNCE_CORE      ounce-core binary (default target/release/ounce-core)
#   ENGINES         engines to run (default "tier3")
#   SYSROOT         where the packages are installed, given to ounce-core as --root (default /)
#   REF_PATH        PATH entries put first for the reference run, e.g. wrappers that start qemu-aarch64
#   MAX_INSNS       instruction budget per ounce-core run (default 1000000000000)
#   CASE_SECONDS    time allowed for one run (default 900)
#
# Exit status: 0 every case matches; 1 a case failed or differed; 2 bad usage or a missing tool or input.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
OUT_DIR=/tmp/ounce-everyday-programs
WORK_ARG=""
ONLY=""
while [ $# -gt 0 ]; do
  case $1 in
    --out-dir) OUT_DIR=${2:?--out-dir needs a directory}; shift 2 ;;
    --work) WORK_ARG=${2:?--work needs a directory}; shift 2 ;;
    --only) ONLY=${2:?--only needs a case name}; shift 2 ;;
    -h | --help) sed -n '2,/^set -euo/p' "$0" | sed '$d' | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "unknown option: $1 (see --help)" >&2; exit 2 ;;
  esac
done

die() { echo "error: $*" >&2; exit 2; }
sha256() { sha256sum "$1" | cut -d' ' -f1; }

SYSROOT=${SYSROOT:-/}
SYSROOT=${SYSROOT%/}
read -r -a ENGINES <<< "${ENGINES:-tier3}"
MAX_INSNS=${MAX_INSNS:-1000000000000}
CASE_SECONDS=${CASE_SECONDS:-900}
OC=${OUNCE_CORE:-$ROOT/target/release/ounce-core}
[ -x "$OC" ] || die "ounce-core not found at $OC (cargo build --release)"
OC=$(cd "$(dirname "$OC")" && pwd)/$(basename "$OC")
if [ -z "${REF_PATH:-}" ]; then
  [ "$(uname -s)/$(uname -m)" = Linux/aarch64 ] || die "no reference: need an AArch64 Linux host or REF_PATH"
  REFNAME="native AArch64 Linux"
else
  REFNAME="REF_PATH=$REF_PATH"
fi

if [ -n "$WORK_ARG" ]; then
  mkdir -p "$WORK_ARG"
  WORK=$(cd "$WORK_ARG" && pwd)
else
  WORK=$(mktemp -d "$HOME/everyday-programs.XXXXXX")
  trap 'rm -rf "$WORK"' EXIT
fi
# The directory as the guest sees it: the same path for SYSROOT=/, else the part below SYSROOT.
GUEST_WORK=$WORK
if [ -n "$SYSROOT" ]; then
  case $WORK in
    "$SYSROOT"/*) GUEST_WORK=${WORK#"$SYSROOT"} ;;
    *) die "--work must be inside SYSROOT" ;;
  esac
fi
case $GUEST_WORK in
  /tmp/* | /var/tmp/*) die "--work is under the guest's scratch /tmp, where ounce-core does not show host files" ;;
esac
mkdir -p "$OUT_DIR" "$WORK/data"
OUT_DIR=$(cd "$OUT_DIR" && pwd)

# --- inputs --------------------------------------------------------------------------------------
input() { # path-under-SYSROOT
  [ -f "$SYSROOT/$1" ] || die "missing input $SYSROOT/$1 (see the package list in --help)"
  cp "$SYSROOT/$1" "$WORK/data/"
}
input usr/share/common-licenses/GPL-3
input usr/share/common-licenses/GPL-2
input usr/share/common-licenses/Apache-2.0
for module in argparse difflib inspect tarfile typing; do input "usr/lib/python3.12/$module.py"; done
# one date for every file, so that archives of them are the same in both runs
touch -d @1798000000 "$WORK"/data/*
INPUT_SUMS=$(cd "$WORK" && sha256sum data/*)

# --- cases ---------------------------------------------------------------------------------------
# "== name", then the commands: run by dash in the work directory, which holds data/. Each run has its own /tmp.
CASES=$(
  cat << 'CASES_END'
== text-tools
cat data/GPL-3 data/GPL-2 data/Apache-2.0 | tr -cs 'A-Za-z' '\n' | tr A-Z a-z | sort | uniq -c | sort -k1,1nr -k2 | head -n 40
sort data/argparse.py | uniq -d | wc -l; sort -r data/typing.py | sha256sum; shuf --random-source=data/typing.py data/GPL-3 | sha256sum
cut -c1-20 data/GPL-3 | paste - - - | head -n 20; fmt -w 50 data/GPL-2 | sha256sum; fold -w 33 data/GPL-2 | sha256sum
nl -ba data/difflib.py | tail -n 3; tac data/difflib.py | rev | sha256sum; expand -t 4 data/GPL-3 | unexpand -a | sha256sum
comm -12 data/GPL-2 data/GPL-3 2> /dev/null | wc -l; od -A x -t x4z data/GPL-3 | head -n 5
== numbers
seq 100000 100400 | factor; seq -f '%.6f' 0 0.1 3 | paste -sd+ - | bc -l; numfmt --to=iec 123456789 987654321012
echo 'scale=300; 4*a(1); e(1); sqrt(2); l(10)' | bc -l; echo 'define f(n) { if (n <= 1) return 1; return n*f(n-1) }; f(120)' | bc
date -u -d @1798000000 '+%F %T %A %j %V %s'; date -u -d '2026-12-28 12:00' +%s; TZ=Africa/Johannesburg date -d @1798000000
== checksums
md5sum data/*; sha1sum data/*; sha224sum data/*; sha256sum data/*; sha384sum data/*; sha512sum data/*; b2sum data/*; cksum data/*; sum data/*
base64 data/GPL-3 | base64 -d | sha256sum; base32 data/GPL-3 | base32 -d | sha256sum
== openssl
for d in md5 sha1 sha256 sha512 sha3-256 sha3-512 blake2b512 sm3; do openssl dgst -$d data/GPL-3; done
for c in aes-128-cbc aes-256-ctr aes-256-gcm chacha20 camellia-256-cbc des-ede3-cbc; do
  openssl enc -$c -K 000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f -iv 000102030405060708090a0b0c0d0e0f -in data/difflib.py 2>&1 | sha256sum
done
openssl passwd -6 -salt ounce hello; openssl kdf -keylen 32 -kdfopt digest:SHA256 -kdfopt pass:hello -kdfopt salt:ounce -kdfopt iter:20000 PBKDF2
openssl prime 170141183460469231731687303715884105727 2305843009213693951
== sed-grep
sed -n 's/^class \([A-Za-z_]*\).*/\1/p' data/argparse.py data/typing.py; sed -E 's/([A-Z][a-z]+) ([a-z]+)/\2 \1/g' data/GPL-3 | sha256sum
sed '/^$/d;=' data/GPL-2 | sed 'N;s/\n/: /' | tail -n 5
grep -c the data/*; grep -ohE '[A-Za-z_]{12,}' data/*.py | sort | uniq -c | sort -k1,1nr -k2 | head -n 20
grep -nP '\bfree(dom|ly)?\b' data/GPL-3 | head -n 10; grep -rn 'def __init__' data | wc -l; grep -iwF -f data/GPL-2 data/GPL-3 | wc -l
== awk
for a in mawk gawk; do
  $a '{for (i = 1; i <= NF; i++) f[tolower($i)]++} END {for (w in f) if (f[w] > 40) print f[w], w}' data/GPL-3 | sort -k1,1nr -k2
  $a 'BEGIN {for (i = 1; i <= 20; i++) printf "%.15g %.15g %.15g %.15g %d\n", sin(i), log(i), exp(i / 3), sqrt(i) * atan2(i, 7), 2 ^ i}'
done
gawk '{n[length($0)]++} END {PROCINFO["sorted_in"] = "@ind_num_asc"; for (l in n) printf "%d:%d ", l, n[l]; print ""}' data/typing.py
== find-diff-patch
find data -type f -name '*.py' | sort | xargs wc -l; find data -type f -print0 | sort -z | xargs -0 -n 2 -P 4 cat | wc -c
diff -u data/GPL-2 data/GPL-3 | sed 1,2d > /tmp/g.patch; wc -l < /tmp/g.patch; cp data/GPL-2 /tmp/g.txt; patch -s /tmp/g.txt /tmp/g.patch; cmp /tmp/g.txt data/GPL-3 && echo patched
cmp data/GPL-2 data/GPL-3; diff data/GPL-2 data/Apache-2.0 | head -n 10; file data/* | sed 's/^/file: /'
== archives
tar -C data --sort=name --mtime=@1798000000 --owner=0 --group=0 --numeric-owner -cf /tmp/a.tar .; sha256sum < /tmp/a.tar
for c in "gzip -9 -n" "bzip2 -9" "xz -9" "xz -6 -T3" "zstd -19" "zstd -12 -T4"; do
  $c -c < /tmp/a.tar > /tmp/a.c; sha256sum < /tmp/a.c; ${c%% *} -dc < /tmp/a.c | sha256sum
done
mkdir /tmp/x; tar -C /tmp/x -xzf - < /dev/null 2> /dev/null; tar -C data -cz . | tar -C /tmp/x -xz; cat /tmp/x/*.py | sha256sum
(cd data && TZ=UTC zip -X -q -r /tmp/a.zip .); unzip -Z1 /tmp/a.zip | sort; unzip -p /tmp/a.zip argparse.py | sha256sum; unzip -tq /tmp/a.zip
== jq
jq -R -s -c '[splits("\n") | select(length > 0)] | {lines: length, longest: (map(length) | max), words: (map(splits(" +")) | group_by(.) | map({w: .[0], n: length}) | sort_by(-.n, .w) | .[:10])}' data/GPL-3
jq -n -c '[range(1; 30) | {i: ., sq: (. * . | sqrt), l: log, e: (./3 | exp), s: (. * 0.1 | sin)}] | (map(.l) | add), .[:5], (tojson | length)'
jq -R -s 'ascii_downcase | [scan("[a-z]+")] | unique | length' data/Apache-2.0
== sqlite3
grep -ohE '[a-z]+' data/*.py | awk '{print NR "," $1 "," length($1)}' > /tmp/w.csv
sqlite3 /tmp/w.db 'create table w(i integer, word text, n integer)' '.mode csv' '.import /tmp/w.csv w' \
  'create index wi on w(word)' 'select count(*), count(distinct word), avg(n), total(i) from w' \
  'select word, count(*) c from w group by word order by c desc, word limit 10' \
  'with recursive r(x) as (select 1 union all select x+1 from r where x < 20000) select sum(x), avg(sin(x)), sum(sqrt(x)), max(ln(x)) from r' \
  'select n, count(*), sum(count(*)) over (order by n) from w group by n order by n limit 12' 'pragma integrity_check'
== git
export GIT_AUTHOR_NAME=a GIT_AUTHOR_EMAIL=a@example.invalid GIT_COMMITTER_NAME=a GIT_COMMITTER_EMAIL=a@example.invalid
export GIT_AUTHOR_DATE='@1798000000 +0000' GIT_COMMITTER_DATE='@1798000000 +0000' GIT_CONFIG_NOSYSTEM=1
cp -r data /tmp/repo; cd /tmp/repo; git init -q -b main; git add .; git commit -qm one; sed -i 's/the/THE/g' GPL-3; git commit -qam two
git checkout -qb side HEAD~1; sed -i 's/def /DEF /' argparse.py; git commit -qam three; git merge -q --no-edit main
git log --format='%h %s %T' --graph; git gc -q; git fsck --full 2>&1 | wc -l; git diff --stat HEAD~2; git grep -c 'DEF ' | head; git archive HEAD | sha256sum
git bundle create -q /tmp/r.bundle --all; git clone -q /tmp/r.bundle /tmp/clone; git -C /tmp/clone rev-parse HEAD
== make
printf 'all: %s\n\t@cat $^ | sha256sum\n%%.gz: data/%%\n\t@gzip -n -9 -c $< > $@ && echo built $@\n' "$(cd data && ls | sed 's/$/.gz/' | tr '\n' ' ')" > /tmp/Makefile
cp -r data /tmp/data; cd /tmp/.; make -s -j4 -f Makefile 2>&1 | sort; make -f Makefile 2>&1 | tail -n 1
== perl
perl -ne 'for (/\w+/g) { $f{lc $_}++ } END { print "$_ $f{$_}\n" for (sort { $f{$b} <=> $f{$a} || $a cmp $b } keys %f)[0..14] }' data/GPL-3
perl -MDigest::SHA=sha256_hex -MPOSIX -e 'my $s = do { local $/; <> }; print sha256_hex($s), "\n"; printf "%.17g %.17g %s\n", POSIX::floor(-2.5), exp(1) ** 3.5, join(",", unpack("NnVv", substr($s, 0, 12)))' data/typing.py
perl -e 'my @k; for my $i (1..8) { pipe(my $r, my $w); if (!fork) { close $r; print $w $i * $i; exit $i } close $w; push @k, $r } my $sum = 0; $sum += <$_> for @k; my $st = 0; while (wait != -1) { $st += $? >> 8 } print "$sum $st\n"'
perl -e '$SIG{ALRM} = sub { print "alarm\n"; }; alarm 1; select(undef, undef, undef, 2); $SIG{INT} = sub { print "int\n" }; kill "INT", $$; print "done\n"'
== ruby
ruby -rdigest -rzlib -rjson -e 's = File.read("data/inspect.py"); puts Digest::SHA256.hexdigest(s), Zlib.crc32(s), Zlib::Deflate.deflate(s, 9).bytesize; puts JSON.generate(s.scan(/\w+/).tally.sort_by { |w, n| [-n, w] }.first(10))'
ruby -e 'q = Queue.new; t = 8.times.map { |i| Thread.new { 1000.times { |j| q << i * j } } }; t.each(&:join); a = []; a << q.pop until q.empty?; puts a.sum; f = Fiber.new { |x| loop { x = Fiber.yield(x * 2) } }; puts (1..10).map { |i| f.resume(i) }.inspect'
ruby -e 'r, w = IO.pipe; pid = fork { r.close; w.puts (1..100).reduce(:*); exit 3 }; w.close; puts r.read; Process.wait(pid); puts $?.exitstatus; puts IO.popen(["sort", "-r", "data/GPL-2"]).read.lines.first(3); puts Math.gamma(0.5), Math.erf(1), 2**100, Rational(1, 3) + Rational(1, 6)'
== lua
lua5.4 -e 'local f = io.open("data/GPL-3"):read("a"); local c = {}; for w in f:gmatch("%a+") do c[w] = (c[w] or 0) + 1 end; local k = {}; for w in pairs(c) do k[#k+1] = w end; table.sort(k, function(a, b) if c[a] ~= c[b] then return c[a] > c[b] end return a < b end); for i = 1, 8 do print(k[i], c[k[i]]) end'
lua5.4 -e 'for i = 1, 15 do print(string.format("%.14g %.14g %.14g %d %s", math.sin(i), math.pow and 0 or i ^ 0.5, i / 7, i // 3, math.type(i * 1.0))) end; local co = coroutine.wrap(function(a) while true do a = coroutine.yield(a + 1) end end); print(co(1), co(10), string.pack("<i4d", 7, 2.5):byte(1, -1))'
== python
python3 - << 'PY'
import asyncio, bz2, collections, concurrent.futures, decimal, fractions, hashlib, json, lzma, math, mmap, multiprocessing
import os, re, select, signal, socket, sqlite3, statistics, struct, subprocess, tempfile, threading, zlib
src = open("data/tarfile.py", "rb").read()
print(hashlib.sha256(src).hexdigest(), zlib.crc32(src), len(zlib.compress(src, 9)), len(bz2.compress(src)), len(lzma.compress(src)))
print(collections.Counter(re.findall(rb"[a-z_]{5,}", src)).most_common(8))
decimal.getcontext().prec = 60
print(decimal.Decimal(2).sqrt(), sum(fractions.Fraction(1, n) for n in range(1, 30)), math.factorial(60), math.fsum([0.1] * 100))
print(statistics.pstdev(src[:5000]), struct.pack("<dfe", math.pi, math.e, 1.5).hex(), json.dumps({"a": [math.tau, 2**70]}))
def work(n): return sum(i * i for i in range(n))
with multiprocessing.Pool(4) as p: print(p.map(work, range(2000, 2020)))
with concurrent.futures.ThreadPoolExecutor(8) as e: print(sum(e.map(work, range(500))))
with concurrent.futures.ProcessPoolExecutor(3) as e: print(list(e.map(len, ["abc", "de", "fghij"])))
async def main():
    p = await asyncio.create_subprocess_exec("sort", "-r", "data/GPL-2", stdout=asyncio.subprocess.PIPE)
    out, _ = await p.communicate()
    async def one(i):
        await asyncio.sleep(0.01 * (5 - i)); return i
    print(hashlib.md5(out).hexdigest(), p.returncode, [await f for f in asyncio.as_completed([one(i) for i in range(5)])])
    ours, theirs = socket.socketpair()
    r, w = await asyncio.open_connection(sock=ours); theirs.sendall(b"hello\n"); theirs.close()
    print(await r.read()); w.close()
asyncio.run(main())
with tempfile.TemporaryFile() as f:
    f.write(src); f.flush(); m = mmap.mmap(f.fileno(), 0); print(m.find(b"class TarFile"), m[:40]); m.close()
a, b = socket.socketpair(); a.send(b"ping"); print(select.select([b], [], [], 5)[0] != [], b.recv(10))
signal.signal(signal.SIGALRM, lambda *x: print("alarm")); signal.setitimer(signal.ITIMER_REAL, 0.05); signal.pause()
print(subprocess.run("echo $((6*7)) | cat; exit 5", shell=True, capture_output=True))
e = threading.Event(); threading.Timer(0.05, e.set).start(); print(e.wait(5))
print(sorted(os.listdir("data")), os.stat("data/GPL-3").st_size, os.getcwd() != "", os.cpu_count() > 0)
PY
== cpython-tests-numbers
python3 -W ignore -m unittest test.test_math test.test_cmath test.test_float test.test_long test.test_int test.test_complex test.test_decimal test.test_fractions test.test_statistics test.test_struct test.test_random 2>&1 | grep -E '^(Ran|OK|FAILED|ERROR:|FAIL:)' | sed 's/ in [0-9.]*s$//'
== cpython-tests-data
python3 -W ignore -m unittest test.test_zlib test.test_gzip test.test_bz2 test.test_lzma test.test_hashlib test.test_json test.test_re test.test_codecs test.test_unicodedata test.test_array test.test_bytes test.test_collections 2>&1 | grep -E '^(Ran|OK|FAILED|ERROR:|FAIL:)' | sed 's/ in [0-9.]*s$//'
== cpython-tests-linux
for t in test_os test_posix test_select test_selectors test_signal test_subprocess test_threading test_mmap test_fcntl test_pty test_resource test_time test_tempfile test_shutil; do
  echo "$t: $(timeout 600 python3 -W ignore -m unittest test.$t 2>&1 | grep -E '^(Ran|OK|FAILED|ERROR:|FAIL:)' | sed 's/ in [0-9.]*s$//' | tr '\n' ' ')"
done
== pandoc
pandoc -f markdown -t html data/Apache-2.0 | sha256sum; pandoc -f markdown -t latex data/GPL-3 | sha256sum; pandoc -f markdown -t plain data/GPL-2 | head -n 5
== m4
printf 'define(`fib'"'"', `ifelse(eval($1 < 2), 1, $1, `eval(fib(decr($1)) + fib(decr(decr($1))))'"'"')'"'"')dnl\nfib(14)\nsyscmd(`wc -l < data/GPL-3'"'"')dnl\n' | m4
CASES_END
)

NAMES=()
BODIES=()
while IFS= read -r line; do
  case $line in
    "== "*) NAMES+=("${line#== }"); BODIES+=("") ;;
    *) BODIES[${#BODIES[@]} - 1]+="$line"$'\n' ;;
  esac
done <<< "$CASES"

# --- run -----------------------------------------------------------------------------------------
reference() { # body tmpdir
  (cd "$WORK" && env -i PATH="${REF_PATH:+$REF_PATH:}/usr/bin:/bin" HOME="$2" TMPDIR="$2" LC_ALL=C.UTF-8 \
    timeout "$CASE_SECONDS" /usr/bin/dash -c "${1//\/tmp\//$2/}" < /dev/null)
}
emulated() { # body engine
  local setup="cd $GUEST_WORK; PATH=/usr/bin:/bin; HOME=/tmp; TMPDIR=/tmp; LC_ALL=C.UTF-8"
  timeout "$CASE_SECONDS" "$OC" run-elf --root="${SYSROOT:-/}" "--cpu=$2" "--max-insns=$MAX_INSNS" \
    "$SYSROOT/usr/bin/dash" -- -c "$setup; export PATH HOME TMPDIR LC_ALL
$1" < /dev/null
}

FAILS=0
RUNS=0
ROWS=$WORK/rows.md
: > "$ROWS"
for i in "${!NAMES[@]}"; do
  name=${NAMES[$i]}
  [ -z "$ONLY" ] || [ "$ONLY" = "$name" ] || continue
  d=$WORK/ref-$name
  rm -rf "$d"
  mkdir -p "$d"
  start=$SECONDS
  rc=0
  reference "${BODIES[$i]}" "$d" > "$WORK/$name.out" 2> "$WORK/$name.err" || rc=$?
  ref_s=$((SECONDS - start))
  sed "s|$d/|/tmp/|g" "$WORK/$name.out" > "$WORK/$name.ref"
  if [ ! -s "$WORK/$name.ref" ] || [ "$rc" -eq 124 ]; then
    tail -n 20 "$WORK/$name.err" >&2
    echo "FAIL reference $name exit=$rc bytes=$(wc -c < "$WORK/$name.ref")"
    FAILS=$((FAILS + 1))
    printf '| %s | reference | FAIL | %s | %s | | %s | |\n' "$name" "$rc" "$(wc -c < "$WORK/$name.ref")" "$ref_s" >> "$ROWS"
    continue
  fi
  want=$rc
  for cpu in "${ENGINES[@]}"; do
    start=$SECONDS
    rc=0
    emulated "${BODIES[$i]}" "$cpu" > "$WORK/$name.$cpu" 2> "$WORK/$name.$cpu.err" || rc=$?
    ounce_s=$((SECONDS - start))
    RUNS=$((RUNS + 1))
    status=PASS
    if [ "$rc" -ne "$want" ] || ! cmp -s "$WORK/$name.ref" "$WORK/$name.$cpu"; then
      status=FAIL
      FAILS=$((FAILS + 1))
      cp "$WORK/$name.ref" "$WORK/$name.$cpu" "$WORK/$name.$cpu.err" "$OUT_DIR/"
      echo "FAIL $cpu $name exit=$rc (reference $want)"
      diff "$WORK/$name.ref" "$WORK/$name.$cpu" | head -n 8 | cut -c1-200 || true
      grep -v "^\[run-elf\] engine" "$WORK/$name.$cpu.err" | tail -n 8 | cut -c1-300 || true
    else
      echo "PASS $cpu $name (${ref_s}s native, ${ounce_s}s ounce-core)"
    fi
    hash=$(sha256 "$WORK/$name.$cpu")
    # shellcheck disable=SC2016 # the backquotes are Markdown, not a command
    printf '| %s | %s | %s | %s | %s | `%s` | %s | %s |\n' "$name" "$cpu" "$status" "$rc" \
      "$(wc -c < "$WORK/$name.$cpu" | tr -d ' ')" "${hash:0:16}" "$ref_s" "$ounce_s" >> "$ROWS"
  done
done
[ "$RUNS" -gt 0 ] || [ "$FAILS" -gt 0 ] || die "no case named $ONLY"

{
  echo "# Everyday programs verification"
  echo
  echo "- Generated: $(date -u +%Y-%m-%dT%H:%M:%SZ); host: $(uname -sm); reference: **$REFNAME**"
  echo "- ounce-core commit: $(git -C "$ROOT" rev-parse HEAD 2> /dev/null || echo unknown)"
  echo "- Check: the reference run's exit status and stdout, byte for byte, from the same binaries"
  echo "- Failed: $FAILS of $RUNS comparisons"
  echo
  echo "| Case | Engine | Status | Exit | Bytes | SHA-256 | Reference s | ounce-core s |"
  echo "|---|---|---|---|---|---|---|---|"
  cat "$ROWS"
  echo
  echo "## Inputs, sha256"
  echo
  echo '```'
  echo "$INPUT_SUMS"
  echo '```'
} > "$OUT_DIR/RESULTS.md"
echo "==> wrote $OUT_DIR/RESULTS.md: $FAILS of $RUNS comparisons failed"
[ "$FAILS" -eq 0 ]
