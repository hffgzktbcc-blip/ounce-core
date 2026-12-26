#!/usr/bin/env bash
# Differential verification of real AArch64 Linux workloads on a native arm64 host
# (e.g. GitHub Actions ubuntu-24.04-arm): runs each workload natively and under
# `ounce-core run-elf --root=/` and fails on any exit-code or stdout mismatch.
set -euo pipefail

START_TS=$(date +%s)
OUNCE_CORE="target/release/ounce-core"
WORK_DIR="$PWD/target/real-workloads-arm-work"
CPU="tier4"
SUMMARY=""

while [ "$#" -gt 0 ]; do
  case "$1" in
    --ounce-core) OUNCE_CORE="$2"; shift 2 ;;
    --work-dir) WORK_DIR="$2"; shift 2 ;;
    --cpu) CPU="$2"; shift 2 ;;
    --summary) SUMMARY="$2"; shift 2 ;;
    -h|--help)
      echo "usage: $0 [--ounce-core PATH] [--work-dir DIR] [--cpu interpreter|tier3|tier4] [--summary FILE]"
      exit 0
      ;;
    *) echo "unknown option: $1" >&2; exit 2 ;;
  esac
done

case "$(uname -s)-$(uname -m)" in
  Linux-aarch64) ;;
  *) echo "real_workloads_arm.sh requires an AArch64 Linux host (got $(uname -s)-$(uname -m))" >&2; exit 2 ;;
esac

mkdir -p "$WORK_DIR"
WORK_DIR="$(cd "$WORK_DIR" && pwd)"

case "$WORK_DIR" in
  /tmp|/tmp/*|/var/tmp|/var/tmp/*)
    echo "--work-dir must not be under /tmp or /var/tmp (guest /tmp is an in-memory scratch area): $WORK_DIR" >&2
    exit 2
    ;;
esac

if [ ! -x "$OUNCE_CORE" ]; then
  echo "ounce-core binary not executable: $OUNCE_CORE" >&2
  exit 2
fi

mkdir -p "$WORK_DIR/bin" "$WORK_DIR/data" "$WORK_DIR/out"
umask 022

# Build compiled C++ and OpenBLAS driver binaries once (reused across cached runs).
if [ ! -x "$WORK_DIR/bin/cpp_o2.elf" ]; then
  cat > "$WORK_DIR/data/cpp_o2.cpp" <<'EOF'
#include <algorithm>
#include <cmath>
#include <cstdint>
#include <iomanip>
#include <iostream>
#include <numeric>
#include <stdexcept>
#include <string>
#include <unordered_map>
#include <vector>

int main() {
    std::vector<int> v(2000);
    std::iota(v.begin(), v.end(), 1);
    std::reverse(v.begin(), v.end());
    std::sort(v.begin(), v.end(), [](int a, int b) {
        return (a * 2654435761u) < (b * 2654435761u);
    });
    std::unordered_map<std::string, int64_t> counts;
    int64_t acc = 0;
    for (int i = 0; i < 2000; ++i) {
        counts["k" + std::to_string(v[i] % 17)] += v[i];
        acc += static_cast<int64_t>(v[i]) * (i + 1);
    }
    int caught = 0;
    try {
        throw std::runtime_error("expected-cpp-exc");
    } catch (const std::runtime_error& e) {
        if (std::string(e.what()) == "expected-cpp-exc") caught = 1;
    }
    double trig = 0.0;
    for (int i = 1; i <= 500; ++i) trig += std::sin(i * 0.01) * std::cos(i * 0.02);
    std::cout << "acc=" << acc << " k5=" << counts["k5"] << " caught=" << caught
              << " trig=" << std::fixed << std::setprecision(9) << trig << "\n";
    return 0;
}
EOF
  g++ -O2 "$WORK_DIR/data/cpp_o2.cpp" -o "$WORK_DIR/bin/cpp_o2.elf"
fi

if [ ! -x "$WORK_DIR/bin/cpp_mt.elf" ]; then
  cat > "$WORK_DIR/data/cpp_mt.cpp" <<'EOF'
#include <atomic>
#include <iostream>
#include <mutex>
#include <thread>
#include <vector>

int main() {
    std::atomic<long long> total{0};
    std::mutex m;
    long long guarded = 0;
    std::vector<std::thread> ts;
    for (int t = 0; t < 4; ++t) {
        ts.emplace_back([&, t]() {
            long long local = 0;
            for (int i = 1; i <= 5000; ++i) local += (t + 1) * i;
            total.fetch_add(local, std::memory_order_relaxed);
            std::lock_guard<std::mutex> lk(m);
            guarded += local;
        });
    }
    for (auto &th : ts) th.join();
    std::cout << "cpp_mt: total=" << total.load() << " guarded=" << guarded << "\n";
    return 0;
}
EOF
  g++ -O2 -pthread "$WORK_DIR/data/cpp_mt.cpp" -o "$WORK_DIR/bin/cpp_mt.elf"
fi

if [ ! -x "$WORK_DIR/bin/openblas_dgemm.elf" ]; then
  cat > "$WORK_DIR/data/openblas_dgemm.c" <<'EOF'
#include <cblas.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>

int main(void) {
    const int M = 128, N = 128, K = 128;
    double *A = malloc((size_t)M * K * sizeof(double));
    double *B = malloc((size_t)K * N * sizeof(double));
    double *C = calloc((size_t)M * N, sizeof(double));
    if (!A || !B || !C) return 2;
    for (int i = 0; i < M * K; ++i) A[i] = sin((double)(i + 1) * 0.001);
    for (int i = 0; i < K * N; ++i) B[i] = cos((double)(i + 1) * 0.002);
    cblas_dgemm(CblasRowMajor, CblasNoTrans, CblasNoTrans, M, N, K, 1.0, A, K, B, N, 0.0, C, N);
    double sum = 0.0, maxv = -1e300;
    for (int i = 0; i < M * N; ++i) {
        sum += C[i];
        if (C[i] > maxv) maxv = C[i];
    }
    printf("dgemm 128x128: sum=%.9f max=%.9f c0=%.9f c_last=%.9f\n",
           sum, maxv, C[0], C[M * N - 1]);
    free(A);
    free(B);
    free(C);
    return 0;
}
EOF
  gcc -O2 "$WORK_DIR/data/openblas_dgemm.c" -lopenblas -lm -o "$WORK_DIR/bin/openblas_dgemm.elf"
fi

# Preloaded into the coreutils file-operation cases. Guest /tmp lives only as long as the guest
# process, so the program that created the files has to report them: at exit this prints each
# scratch path's type, permission bits, contents, link target and directory entries to stdout.
if [ ! -x "$WORK_DIR/bin/fs_inspect.so" ]; then
  cat > "$WORK_DIR/data/fs_inspect.c" <<'EOF'
#define _GNU_SOURCE
#include <dirent.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/stat.h>
#include <unistd.h>

/* coreutils closes stdout before destructors run, so keep a duplicate. */
static int out = -1;

__attribute__((constructor)) static void save_stdout(void) { out = dup(1); }

static void describe(const char *path) {
    struct stat st;
    if (lstat(path, &st) != 0) {
        dprintf(out, "%s absent\n", path);
        return;
    }
    unsigned mode = st.st_mode & 07777;
    if (S_ISLNK(st.st_mode)) {
        char target[4096];
        ssize_t n = readlink(path, target, sizeof target);
        dprintf(out, "%s symlink mode=%o target=%.*s\n", path, mode, n < 0 ? 0 : (int)n, target);
    } else if (S_ISREG(st.st_mode)) {
        dprintf(out, "%s file mode=%o size=%lld contents:\n", path, mode, (long long)st.st_size);
        int fd = open(path, O_RDONLY);
        char buf[4096];
        ssize_t n = -1;
        while (fd >= 0 && (n = read(fd, buf, sizeof buf)) > 0)
            if (write(out, buf, (size_t)n) != n) break;
        if (fd >= 0) close(fd);
        dprintf(out, "\n%s end read=%s\n", path, n == 0 ? "ok" : "error");
    } else if (S_ISDIR(st.st_mode)) {
        dprintf(out, "%s dir mode=%o\n", path, mode);
        struct dirent **names;
        int count = scandir(path, &names, NULL, alphasort);
        if (count < 0) dprintf(out, "%s unreadable\n", path);
        for (int i = 0; i < count; ++i) {
            const char *name = names[i]->d_name;
            if (!(name[0] == '.' && (name[1] == 0 || (name[1] == '.' && name[2] == 0)))) {
                char child[4096];
                snprintf(child, sizeof child, "%s/%s", path, name);
                describe(child);
            }
            free(names[i]);
        }
        if (count >= 0) free(names);
    } else {
        dprintf(out, "%s other type=%o mode=%o\n", path, st.st_mode & S_IFMT, mode);
    }
}

__attribute__((destructor)) static void inspect(void) {
    dprintf(out, "fs-inspect:\n");
    describe("/tmp/ounce_rw_cp.out");
    describe("/tmp/ounce_rw_dir");
    describe("/tmp/ounce_rw_touch");
    describe("/tmp/ounce_rw_sym");
}
EOF
  gcc -O2 -Wall -Werror -shared -fPIC "$WORK_DIR/data/fs_inspect.c" -o "$WORK_DIR/bin/fs_inspect.so"
fi

# Deterministic input fixtures (outside /tmp so both native and --root=/ see them).
printf 'cherry\napple\nbanana\napple\ncherry\ncherry\ndate\nbanana\n' > "$WORK_DIR/data/sort.in"
python3 -c 'import sys; open(sys.argv[1], "wb").write(("The quick brown fox jumps over the lazy dog 0123456789.\n" * 40).encode())' \
  "$WORK_DIR/data/fox.in"
gzip -nc "$WORK_DIR/data/fox.in" > "$WORK_DIR/data/fox.gz"
xz -c "$WORK_DIR/data/fox.in" > "$WORK_DIR/data/fox.xz"
# A non-default mode, so `cp -p` has permission bits to preserve.
cp "$WORK_DIR/data/fox.in" "$WORK_DIR/data/cp_src"
chmod 751 "$WORK_DIR/data/cp_src"

# Pinned PyPI NumPy wheel: the owner's numpy-on-ARM64 check wants a real wheel, pinned and hashed,
# not the distribution package. The wheel is fetched once, its published sha256 is checked, and it
# is unpacked to a scratch directory that the case puts on sys.path itself (`python3 -S` adds no
# site-packages of its own). Bump the URL and the hash together; the tag must match the host python.
NUMPY_WHEEL_URL="https://files.pythonhosted.org/packages/c2/22/82184e9a5b50a4a298e9f8fe0bd8cfc483672dbfea8a3b57c78e2376b139/numpy-2.5.5-cp312-cp312-manylinux_2_27_aarch64.manylinux_2_28_aarch64.whl"
NUMPY_WHEEL_SHA256="a0750f2156d53446caca85663d0b65d67214e1664b9050454a731ea1418d176a"
NUMPY_SITE="$WORK_DIR/numpy-2.5.5-site"
PY_TAG=$(python3 -c 'import sys; print("cp%d%d" % sys.version_info[:2])')
if [ "$PY_TAG" != "cp312" ]; then
  echo "the pinned NumPy wheel is cp312 but this host's python3 is $PY_TAG; update NUMPY_WHEEL_URL and NUMPY_WHEEL_SHA256" >&2
  exit 2
fi
if [ ! -f "$NUMPY_SITE/numpy/__init__.py" ]; then
  curl -fsSL --retry 3 --retry-delay 2 -o "$WORK_DIR/data/numpy-2.5.5.whl" "$NUMPY_WHEEL_URL"
  echo "$NUMPY_WHEEL_SHA256  $WORK_DIR/data/numpy-2.5.5.whl" | sha256sum -c -
  python3 - "$WORK_DIR/data/numpy-2.5.5.whl" "$NUMPY_SITE" <<'EOF'
import sys, zipfile
zipfile.ZipFile(sys.argv[1]).extractall(sys.argv[2])
EOF
fi

PASS=0
FAIL=0
ROWS=""
CURRENT_CASE="setup"
# python3/numpy-matmul-fft has taken about 3.0e9 instructions and 143 s on ubuntu-24.04-arm,
# above run-elf's default budget of 2e9.
MAX_INSNS=6000000000
CASE_TIMEOUT=300
REQUIRE_LINE=""
# Bash runs this as soon as the foreground command returns, before diff_case can report it, and $?
# still holds that command's exit status.
on_term() {
  local rc=$? reason
  reason=$(kill_reason "$rc")
  echo "Received SIGTERM during case: $CURRENT_CASE (script wall time $(($(date +%s) - START_TS))s)" >&2
  echo "Interrupted command exit status: $rc${reason:+ ($reason)}" >&2
  free -m >&2 || true
  dmesg 2>/dev/null | grep -iE 'oom|killed process' | tail -n 5 >&2 || true
  exit 143
}
trap on_term TERM

# What terminated ounce-core, judged from the exit status of its `timeout` wrapper.
# Prints nothing for an ordinary exit.
kill_reason() {
  case "$1" in
    124) echo "per-case timeout limit reached (${CASE_TIMEOUT}s)" ;;
    137) echo "SIGKILL: kernel OOM killer or timeout --kill-after=5 escalation" ;;
    143) echo "SIGTERM: external/runner cancellation or job-level timeout" ;;
    *) if [ "$1" -gt 128 ]; then echo "signal $(($1 - 128))"; fi ;;
  esac
}

cleanup_native_tmp() {
  rm -rf /tmp/ounce_rw_cp.out /tmp/ounce_rw_dir /tmp/ounce_rw_touch /tmp/ounce_rw_sym \
    /tmp/ounce_rw_100k.db /tmp/ounce_rw_100k.db-journal \
    /tmp/ounce_rw_wal.db /tmp/ounce_rw_wal.db-wal /tmp/ounce_rw_wal.db-shm
}

diff_case() {
  local name="$1"
  local stdin_path="$2"
  local prog="$3"
  shift 3
  CURRENT_CASE="$name"

  local safe_name="${name//\//_}"
  local nat_out="$WORK_DIR/out/${safe_name}.native.out"
  local nat_err="$WORK_DIR/out/${safe_name}.native.err"
  local oc_out="$WORK_DIR/out/${safe_name}.ounce.out"
  local oc_err="$WORK_DIR/out/${safe_name}.ounce.err"

  cleanup_native_tmp
  local nat_rc=0
  if [ -n "$stdin_path" ]; then
    OPENBLAS_NUM_THREADS=1 OMP_NUM_THREADS=1 LC_ALL=C "$prog" "$@" < "$stdin_path" > "$nat_out" 2> "$nat_err" || nat_rc=$?
  else
    OPENBLAS_NUM_THREADS=1 OMP_NUM_THREADS=1 LC_ALL=C "$prog" "$@" > "$nat_out" 2> "$nat_err" || nat_rc=$?
  fi
  cleanup_native_tmp

  local oc_rc=0
  local -a oc_cmd=(timeout --kill-after=5 "$CASE_TIMEOUT" "$OUNCE_CORE" run-elf --root=/ "--cpu=$CPU"
    "--max-insns=$MAX_INSNS")
  if [ -n "$stdin_path" ]; then
    oc_cmd+=("--stdin=$stdin_path")
  fi
  oc_cmd+=("$prog" -- "$@")
  local t0 t1 elapsed
  t0=$(date +%s)
  "${oc_cmd[@]}" > "$oc_out" 2> "$oc_err" || oc_rc=$?
  t1=$(date +%s)
  elapsed=$((t1 - t0))

  local insns
  insns=$(sed -n 's/.*instructions=\([0-9]*\).*/\1/p' "$oc_err" | tail -n 1)
  insns="${insns:-n/a}"

  local status="PASS"
  if [ "$nat_rc" -ne 0 ] || [ "$oc_rc" -ne 0 ]; then
    local reason
    reason=$(kill_reason "$oc_rc")
    status="FAIL (exit native=$nat_rc ounce=$oc_rc${reason:+; $reason})"
  elif ! cmp -s "$nat_out" "$oc_out"; then
    status="FAIL (stdout diff)"
  elif [ -n "$REQUIRE_LINE" ] && ! grep -qx -- "$REQUIRE_LINE" "$nat_out"; then
    status="FAIL (native stdout lacks '$REQUIRE_LINE')"
  fi

  if [ "$status" = "PASS" ]; then
    PASS=$((PASS + 1))
    printf 'PASS  %-30s insns=%-12s %ss\n' "$name" "$insns" "$elapsed"
  else
    FAIL=$((FAIL + 1))
    printf 'FAIL  %-30s %s (insns=%s, %ss)\n' "$name" "$status" "$insns" "$elapsed"
    echo "--- native stderr ---"
    cat "$nat_err"
    echo "--- ounce-core stderr ---"
    cat "$oc_err"
    if ! cmp -s "$nat_out" "$oc_out"; then
      echo "--- stdout diff (first 40 lines) ---"
      diff -u "$nat_out" "$oc_out" | head -n 40 || true
    fi
  fi
  ROWS="${ROWS}| \`${name}\` | ${nat_rc} | ${oc_rc} | ${insns} | ${status} |\n"
}

# 1. GNU coreutils
diff_case "coreutils/sort" "" "$(command -v sort)" "$WORK_DIR/data/sort.in"
diff_case "coreutils/uniq" "" "$(command -v uniq)" -c "$WORK_DIR/data/sort.in"
diff_case "coreutils/wc" "" "$(command -v wc)" "$WORK_DIR/data/fox.in"
diff_case "coreutils/sha256sum" "" "$(command -v sha256sum)" "$WORK_DIR/data/fox.in"
diff_case "coreutils/base64" "" "$(command -v base64)" "$WORK_DIR/data/fox.in"
diff_case "coreutils/factor" "" "$(command -v factor)" 123456789012345 987654321098765
diff_case "coreutils/seq" "" "$(command -v seq)" 1 50
# File operations: run through the dynamic loader with fs_inspect.so preloaded, so stdout carries
# the resulting files, directories, links, contents and modes.
fs_case() {
  local name="$1" prog
  prog="$(command -v "$2")"
  shift 2
  REQUIRE_LINE="fs-inspect:"
  diff_case "$name" "" /lib/ld-linux-aarch64.so.1 --preload "$WORK_DIR/bin/fs_inspect.so" "$prog" "$@"
  REQUIRE_LINE=""
}

fs_case "coreutils/cp-p" cp -p "$WORK_DIR/data/cp_src" /tmp/ounce_rw_cp.out
fs_case "coreutils/mkdir-p" mkdir -p /tmp/ounce_rw_dir/sub
fs_case "coreutils/touch" touch /tmp/ounce_rw_touch
fs_case "coreutils/ln-s" ln -s "$WORK_DIR/data/fox.in" /tmp/ounce_rw_sym

# 2. Compression: gzip and xz
diff_case "gzip/compress" "$WORK_DIR/data/fox.in" "$(command -v gzip)" -nc
diff_case "gzip/decompress" "$WORK_DIR/data/fox.gz" "$(command -v gzip)" -dc
diff_case "xz/compress" "$WORK_DIR/data/fox.in" "$(command -v xz)" -c
diff_case "xz/decompress" "$WORK_DIR/data/fox.xz" "$(command -v xz)" -dc

# 3. C++ (-O2: STL, exceptions, cmath, std::thread + std::mutex + std::atomic)
diff_case "cpp/stl-exc-cmath" "" "$WORK_DIR/bin/cpp_o2.elf"
diff_case "cpp/std-thread-mutex" "" "$WORK_DIR/bin/cpp_mt.elf"

# 4. SQLite (100k rows file-backed + EXCLUSIVE WAL mode)
SQL_100K="CREATE TABLE items(id INTEGER PRIMARY KEY, grp INT, val REAL, label TEXT);
WITH RECURSIVE cnt(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM cnt WHERE x<100000)
INSERT INTO items SELECT x, x%97, x*0.25, printf('row-%06d', x) FROM cnt;
CREATE INDEX idx_grp ON items(grp);
DELETE FROM items WHERE id % 2 = 0;
SELECT count(*), round(sum(val), 1), min(label), max(label) FROM items;"
diff_case "sqlite/100k-rows-file" "" "$(command -v sqlite3)" /tmp/ounce_rw_100k.db "$SQL_100K"
diff_case "sqlite/exclusive-wal" "" "$(command -v sqlite3)" /tmp/ounce_rw_wal.db \
  "PRAGMA locking_mode=EXCLUSIVE; PRAGMA journal_mode=WAL; CREATE TABLE t(x INT); INSERT INTO t VALUES (1),(2),(3); SELECT sum(x) FROM t;"

# 5. Python 3 (stdlib filesystem/archives/sqlite3) + NumPy (import, matmul, solve, FFT)
PY_STDLIB='
import gzip, hashlib, json, lzma, os, pathlib, shutil, sqlite3, stat, tarfile, tempfile, zipfile
with tempfile.TemporaryDirectory() as d:
    p = pathlib.Path(d)
    (p / "sub").mkdir()
    (p / "sub" / "a.txt").write_text("ounce-real-workload\n" * 50)
    os.symlink("a.txt", p / "sub" / "a.link")
    os.link(p / "sub" / "a.txt", p / "sub" / "a.hard")
    assert os.readlink(p / "sub" / "a.link") == "a.txt"
    assert stat.S_ISLNK(os.lstat(p / "sub" / "a.link").st_mode)
    assert os.path.realpath(p / "sub" / "a.link") == str(p / "sub" / "a.txt")
    shutil.copytree(p / "sub", p / "sub2", symlinks=True)
    shutil.move(str(p / "sub2"), str(p / "sub3"))
    tf = p / "a.tar.gz"
    with tarfile.open(tf, "w:gz") as t:
        t.add(p / "sub3", arcname="sub3")
    with tarfile.open(tf, "r:gz") as t:
        names = sorted(t.getnames())
    zf = p / "a.zip"
    with zipfile.ZipFile(zf, "w", zipfile.ZIP_DEFLATED) as z:
        z.write(p / "sub" / "a.txt", "a.txt")
    with zipfile.ZipFile(zf, "r") as z:
        zbytes = z.read("a.txt")
    raw = b"scientific workload " * 100
    assert lzma.decompress(lzma.compress(raw)) == raw
    assert gzip.decompress(gzip.compress(raw)) == raw
    con = sqlite3.connect(str(p / "py.db"))
    con.execute("CREATE TABLE kv(k INT PRIMARY KEY, v TEXT)")
    con.executemany("INSERT INTO kv VALUES (?, ?)", [(i, f"v{i}") for i in range(500)])
    con.commit()
    rows = con.execute("SELECT count(*), sum(k) FROM kv").fetchone()
    con.close()
    print(json.dumps({"names": len(names), "zhash": hashlib.sha256(zbytes).hexdigest()[:16], "rows": list(rows)}, sort_keys=True))
'
diff_case "python3/stdlib-fs-archives" "" "$(command -v python3)" -c "$PY_STDLIB"

# 5b. NumPy dot product (pinned wheel, OPENBLAS_NUM_THREADS=1)
PY_NUMPY_DOT='
import numpy as np
a = np.array([1.0, 2.0, 3.0, 4.0], dtype=np.float64)
b = np.array([5.0, 6.0, 7.0, 8.0], dtype=np.float64)
result = np.dot(a, b)
print(f"dot_result={result:.9f}")
'
diff_case "python3/numpy-dot" "" "$(command -v python3)" -c "$PY_NUMPY_DOT"

PY_NUMPY='
import numpy as np
n = 64
i = np.arange(1, n * n + 1, dtype=np.float64).reshape(n, n)
A = np.sin(i * 0.01)
B = np.cos(i * 0.02)
C = A @ B
M = A @ A.T + np.eye(n) * 5.0
rhs = np.linspace(1.0, 2.0, n)
sol = np.linalg.solve(M, rhs)
sig = np.sin(np.linspace(0.0, 8.0 * np.pi, 256)) + 0.5 * np.cos(np.linspace(0.0, 14.0 * np.pi, 256))
fft = np.fft.rfft(sig)
print(f"matmul_sum={C.sum():.9f} solve_sum={sol.sum():.9f} fft0={fft[0].real:.9f} fft_abs={np.abs(fft).sum():.9f}")
'
diff_case "python3/numpy-matmul-fft" "" "$(command -v python3)" -c "$PY_NUMPY"

# The same wheel question the owner asked, against the pinned PyPI wheel instead of the distribution
# package: `-S` adds no site-packages, so the only NumPy on the path is the unpacked wheel.
PY_NUMPY_WHEEL='
import sys
sys.path.insert(0, sys.argv[1])
import numpy
n = 64
a = numpy.arange(1, n * n + 1, dtype=numpy.float64).reshape(n, n)
b = numpy.arange(n * n, 0, -1, dtype=numpy.float64).reshape(n, n)
c = numpy.dot(a, b)
print(f"numpy={numpy.__version__} dot_trace={numpy.trace(c):.9f} dot_sum={c.sum():.9f} c00={c[0, 0]:.9f}")
'
diff_case "python3/numpy-pinned-wheel" "" "$(command -v python3)" -S -c "$PY_NUMPY_WHEEL" "$NUMPY_SITE"

# 6. OpenBLAS cblas_dgemm 128x128
diff_case "openblas/dgemm-128" "" "$WORK_DIR/bin/openblas_dgemm.elf"

# 7. Rydberg-atom blockade: the two scripts of the 15 December receipt, a classical simulation of 2 and 6 atoms (no
# quantum hardware). They and their recorded outputs are fetched from the assay repository at one commit and checked
# against the SHA-256 in docs/science/paper-receipts/pasqal-rydberg/RECEIPT.md. They run on the runner's NumPy 1.26.4.
RYDBERG_BASE="https://raw.githubusercontent.com/hffgzktbcc-blip/assay/5da5ea279993e7889ada8921cb0ed126a132cdbb/examples/pasqal-rydberg"
RYDBERG_DIR="$WORK_DIR/data/pasqal-rydberg"
mkdir -p "$RYDBERG_DIR"
while read -r sha name; do
  curl -fsSL --retry 3 --retry-delay 2 -o "$RYDBERG_DIR/$name" "$RYDBERG_BASE/$name"
  echo "$sha  $RYDBERG_DIR/$name" | sha256sum -c -
done <<'EOF'
f1523e15be943e876b13e99383ff99822d5d915814cc6f24d0c7fdaf10482acc check.py
1a518e1ed427529861e94a337a325c2ead16eaf1dbef95262918191cdadb600e check_6atom.py
308faa88ecbd0dd38babc68e3cbe1098c3d205a92b7b50f01394dcdd4b710456 expected-out.txt
7c3ac941d07dc44b3da22977e976772711c1d97f283c83bfa851bbc1ab128085 expected-6atom-out.txt
EOF
# The emulator must agree with the native run (diff_case), and the native run with the recorded output, in which the
# far-apart control prints FAIL.
rydberg_case() {
  local name="$1" script="$2" expected="$3"
  diff_case "$name" "" "$(command -v python3)" "$RYDBERG_DIR/$script"
  if cmp -s "$RYDBERG_DIR/$expected" "$WORK_DIR/out/${name//\//_}.native.out"; then
    echo "PASS  $name matches the recorded output"
    PASS=$((PASS + 1))
  else
    echo "FAIL  $name differs from the recorded output"
    diff -u "$RYDBERG_DIR/$expected" "$WORK_DIR/out/${name//\//_}.native.out" || true
    FAIL=$((FAIL + 1))
    ROWS="${ROWS}| \`${name}\` recorded output | - | - | - | FAIL |\n"
  fi
}
rydberg_case "quantum-sim/rydberg-2atom" check.py expected-out.txt
rydberg_case "quantum-sim/rydberg-6atom" check_6atom.py expected-6atom-out.txt

echo ""
echo "Real workloads differential summary (native ubuntu-24.04-arm vs ounce-core --cpu=$CPU): $PASS passed, $FAIL failed."

if [ -n "$SUMMARY" ]; then
  {
    echo "### Real workloads differential (\`ubuntu-24.04-arm\` native vs \`ounce-core --cpu=$CPU\`)"
    echo ""
    echo "| Workload | Native exit | ounce-core exit | Instructions | Result |"
    echo "|---|---:|---:|---:|---|"
    printf '%b' "$ROWS"
    echo ""
    echo "Total: **$PASS passed**, **$FAIL failed**."
  } >> "$SUMMARY"
fi

[ "$FAIL" -eq 0 ]
