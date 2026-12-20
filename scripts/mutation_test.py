#!/usr/bin/env python3
"""Standing mutation job for ounce-core.

Plants one-line source mutants from src/cpu/mutation_registry.json, runs the
specific expected-catching tests named for each mutant, records caught/survived,
reverts the mutant, and writes src/cpu/mutation_survivors.json.

Rules (from the gap plan):
  1. Registry is committed alone first - no results file in that commit.
  2. Clean-tree control run before the batch; if control is red the run aborts
     as "control red" instead of reporting mutant results.
  3. "Caught" means a test named in expected_catching_tests failed. Skips /
     ignored tests are recorded separately and never count as caught.
  4. The survivor file is the deliverable: green when every expected outcome
     matches, red only when an expected-caught mutant survives (or is not
     caught by its named rows) or an expected-survived mutant is caught.
  5. The target file is restored on exit, including on error or interrupt.

Usage:
  python3 scripts/mutation_test.py           # run all mutants
  python3 scripts/mutation_test.py --mutant adds64_v_bit62  # run one mutant
  python3 scripts/mutation_test.py --check   # verify survivor file matches registry expectations
"""

from __future__ import annotations

import argparse
import atexit
import hashlib
import json
import re
import signal
import subprocess
import sys
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
REGISTRY = REPO_ROOT / "src" / "cpu" / "mutation_registry.json"
SURVIVORS = REPO_ROOT / "src" / "cpu" / "mutation_survivors.json"

TEST_LINE_RE = re.compile(r"^test (\S+) \.\.\. (ok|FAILED|ignored)")

# Active restoration state so an interrupt or exit can always put the planted
# file back exactly as it was.
_restore_state: dict | None = None


def _restore_active() -> None:
    global _restore_state
    state, _restore_state = _restore_state, None
    if state is not None:
        state["path"].write_bytes(state["bytes"])


def _on_signal(signum, _frame):
    _restore_active()
    raise SystemExit(128 + signum)


atexit.register(_restore_active)
for _sig in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP):
    try:
        signal.signal(_sig, _on_signal)
    except (ValueError, OSError):
        pass


def run(cmd: list[str], cwd: Path = REPO_ROOT) -> tuple[int, str, str]:
    """Run a command, return (exit_code, stdout, stderr)."""
    proc = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True)
    return proc.returncode, proc.stdout, proc.stderr


def run_filter(test_filter: str) -> dict:
    """Run one named test filter and classify exactly what happened.

    status is one of: passed, failed, ignored, missing, build_failed, error.
    A filter only counts as passed/failed/ignored when at least one test whose
    full name ends with the filter actually ran.
    """
    code, out, err = run(["cargo", "test", "--release", "--locked", test_filter])
    matched: list[str] = []
    passed: list[str] = []
    failed: list[str] = []
    ignored: list[str] = []
    for line in out.splitlines():
        m = TEST_LINE_RE.match(line.strip())
        if not m:
            continue
        name, status = m.group(1), m.group(2)
        if name == test_filter or name.endswith("::" + test_filter):
            matched.append(name)
            if status == "ok":
                passed.append(name)
            elif status == "FAILED":
                failed.append(name)
            else:
                ignored.append(name)

    has_result_line = "test result:" in out
    if failed:
        status = "failed"
    elif ignored:
        status = "ignored"
    elif matched and passed and all(n in passed for n in matched):
        status = "passed"
    elif not matched and code == 0 and has_result_line:
        status = "missing"
    elif not has_result_line:
        status = "build_failed"
    else:
        status = "error"

    return {
        "filter": test_filter,
        "status": status,
        "matched": matched,
        "failed": failed,
        "ignored": ignored,
        "exit_code": code,
        "stderr_tail": "\n".join(err.strip().splitlines()[-3:]),
    }


def _occurrences(text: str, old: str) -> list[tuple[int, int]]:
    """Find all (position, line_number) occurrences of `old` in `text`."""
    result: list[tuple[int, int]] = []
    start = 0
    while True:
        pos = text.find(old, start)
        if pos == -1:
            break
        line = text[:pos].count("\n") + 1  # 1-indexed
        result.append((pos, line))
        start = pos + 1
    return result


def line_offsets(registry: dict) -> dict[str, int]:
    """Derive the per-file line drift from uniquely anchored registry entries.

    Entries whose `old` string occurs once give a direct (actual - registered)
    line shift. Every such entry in a file must agree; otherwise the registry
    anchors have drifted apart and ambiguous entries cannot be resolved safely.
    """
    by_file: dict[str, list[dict]] = {}
    for entry in registry["mutants"]:
        by_file.setdefault(entry["file"], []).append(entry)
    offsets: dict[str, int] = {}
    for file, entries in by_file.items():
        text = (REPO_ROOT / file).read_text()
        deltas: dict[int, list[str]] = {}
        for entry in entries:
            line_no = entry.get("line")
            if line_no is None:
                continue
            occs = _occurrences(text, entry["old"])
            if len(occs) == 1:
                deltas.setdefault(occs[0][1] - line_no, []).append(entry["id"])
        if len(deltas) > 1:
            detail = "; ".join(
                f"shift {delta:+d} ({', '.join(ids)})"
                for delta, ids in sorted(deltas.items())
            )
            raise ValueError(f"{file}: registry line numbers disagree ({detail})")
        if deltas:
            offsets[file] = next(iter(deltas))
    return offsets


def locate_mutant(entry: dict, text: str, line_offset: int | None) -> tuple[int, int] | None:
    """Return (byte offset, resolved line) of the mutant's `old` text, or None.

    Ambiguous anchors are resolved only by the file's consistent registered
    line shift, and only when exactly one occurrence lands on that line.
    """
    occs = _occurrences(text, entry["old"])
    if not occs:
        print(f"  ERROR: mutant '{entry['id']}': 'old' string not found in {entry['file']}")
        return None
    line_no = entry.get("line")
    if len(occs) == 1:
        pos, actual_line = occs[0]
        if line_no is not None and actual_line != line_no:
            print(f"  NOTE: mutant '{entry['id']}': unique match is on line {actual_line} (registry line {line_no})")
        return pos, actual_line
    if line_no is None:
        print(f"  ERROR: mutant '{entry['id']}': 'old' appears {len(occs)} times, need line number")
        return None
    if line_offset is None:
        print(f"  ERROR: mutant '{entry['id']}': 'old' appears {len(occs)} times and {entry['file']} has no unique line anchors")
        return None
    expected_line = line_no + line_offset
    matches = [(pos, line) for pos, line in occs if line == expected_line]
    if len(matches) != 1:
        found = ", ".join(str(line) for _, line in occs)
        print(
            f"  ERROR: mutant '{entry['id']}': 'old' appears at lines {found}; "
            f"expected line {expected_line} (registry {line_no}, shift {line_offset:+d})"
        )
        return None
    return matches[0]


def apply_mutant(entry: dict, offsets: dict[str, int]) -> int:
    """Apply the mutant in place, recording original bytes for exact restore.

    Returns the resolved source line where the mutant was planted.
    """
    global _restore_state
    path = REPO_ROOT / entry["file"]
    original_bytes = path.read_bytes()
    text = original_bytes.decode()
    match = locate_mutant(entry, text, offsets.get(entry["file"]))
    if match is None:
        raise LookupError(entry["id"])
    pos, resolved_line = match
    mutated = text[:pos] + entry["new"] + text[pos + len(entry["old"]):]
    _restore_state = {"path": path, "bytes": original_bytes}
    path.write_text(mutated)
    return resolved_line


def restore_mutant(entry: dict) -> None:
    """Restore the target file exactly and verify it matches the pre-mutant bytes."""
    global _restore_state
    state, _restore_state = _restore_state, None
    if state is None:
        return
    state["path"].write_bytes(state["bytes"])
    if state["path"].read_bytes() != state["bytes"]:
        raise RuntimeError(f"failed to restore {entry['file']} after mutant '{entry['id']}'")


def load_registry() -> dict:
    return json.loads(REGISTRY.read_text())


def registry_hash() -> str:
    return hashlib.sha256(REGISTRY.read_bytes()).hexdigest()[:16]


def dirty_registry_files(registry: dict) -> list[str]:
    """Return registry target files that differ from git HEAD."""
    files = sorted({m["file"] for m in registry["mutants"]})
    code, out, err = run(["git", "status", "--porcelain", "--", *files])
    if code != 0:
        raise RuntimeError(f"git status failed: {err.strip()}")
    return [line[3:] for line in out.splitlines() if line.strip()]


def control_run(registry: dict) -> dict:
    """Run every named expected-catching test on the clean tree, once per batch."""
    filters: list[str] = []
    for entry in registry["mutants"]:
        for t in entry["expected_catching_tests"]:
            if t not in filters:
                filters.append(t)
    results = {}
    red = []
    for t in filters:
        res = run_filter(t)
        results[t] = res
        if res["status"] != "passed":
            red.append({"filter": t, "status": res["status"]})
            print(f"  CONTROL RED: {t} -> {res['status']}")
        else:
            print(f"  control ok: {t}")
    return {"ok": not red, "red": red, "tests": results}


def main() -> int:
    parser = argparse.ArgumentParser(description="Run the standing mutation job")
    parser.add_argument("--mutant", help="Run only this mutant id")
    parser.add_argument("--check", action="store_true", help="Verify survivor file matches registry expectations")
    args = parser.parse_args()

    registry = load_registry()
    mutants = registry["mutants"]
    ids = [m["id"] for m in mutants]
    if len(ids) != len(set(ids)):
        print("ERROR: duplicate mutant ids in registry")
        return 2

    if args.check:
        return check_survivors(registry)

    if args.mutant:
        mutants = [m for m in mutants if m["id"] == args.mutant]
        if not mutants:
            print(f"Mutant '{args.mutant}' not found in registry")
            return 1

    # The tree must start clean for every registry target file (no planted
    # mutant left behind by an aborted earlier run).
    dirty = dirty_registry_files(registry)
    if dirty:
        print("CONTROL RED: registry target files have uncommitted changes:")
        for f in dirty:
            print(f"  dirty: {f}")
        return 2

    print("\n=== Clean-tree control run ===")
    control = control_run(registry)
    if not control["ok"]:
        print("\n=== CONTROL RED: aborting before any mutant is planted; no survivor file written ===")
        return 2

    try:
        offsets = line_offsets(registry)
    except ValueError as exc:
        print(f"ERROR: cannot anchor mutants safely: {exc}")
        return 2

    batch_control = {
        "git_head": run(["git", "rev-parse", "HEAD"])[1].strip(),
        "registry_hash": registry_hash(),
        "all_passed": True,
        "tests": {t: r["status"] for t, r in control["tests"].items()},
    }

    results = {}
    all_ok = True

    for entry in mutants:
        mid = entry["id"]
        expected = entry["expected_outcome"]
        tests = entry["expected_catching_tests"]
        print(f"\n== {mid} ({entry['family']}) expects {expected}")

        try:
            resolved_line = apply_mutant(entry, offsets)
        except LookupError:
            results[mid] = {
                "actual": "error",
                "expected": expected,
                "ok": False,
                "reason": "apply_fail",
                "resolved_line": None,
                "caught_by": [],
                "tests": {},
            }
            all_ok = False
            continue

        try:
            per_test = {}
            caught_by: list[str] = []
            skipped: list[str] = []
            errored: list[str] = []
            for t in tests:
                res = run_filter(t)
                per_test[t] = {
                    "status": res["status"],
                    "matched": res["matched"],
                    "failed": res["failed"],
                    "ignored": res["ignored"],
                }
                if res["status"] == "failed":
                    caught_by.append(t)
                    print(f"  CAUGHT: {t} failed with mutant ({', '.join(res['failed'])})")
                elif res["status"] == "ignored":
                    skipped.append(t)
                    print(f"  SKIPPED: {t} was ignored - never counts as caught")
                elif res["status"] == "passed":
                    print(f"  not caught: {t} passed with mutant")
                else:
                    errored.append(t)
                    print(f"  ERROR: {t} -> {res['status']}")
        finally:
            restore_mutant(entry)

        if caught_by:
            actual = "caught"
        elif errored:
            actual = "error"
        elif skipped:
            actual = "skipped"
        elif all(per_test.get(t, {}).get("status") == "passed" for t in tests):
            actual = "survived"
        else:
            actual = "error"

        ok = actual == expected
        print(f"  RESULT: actual={actual} expected={expected} {'OK' if ok else 'MISMATCH'}")
        results[mid] = {
            "actual": actual,
            "expected": expected,
            "ok": ok,
            "resolved_line": resolved_line,
            "caught_by": caught_by,
            "skipped": skipped,
            "errored": errored,
            "tests": per_test,
        }
        if not ok:
            all_ok = False

    survivor_doc = {
        "version": 2,
        "registry_hash": registry_hash(),
        "git_head": batch_control["git_head"],
        "control": batch_control,
        "all_expected_outcomes_met": all_ok,
        "results": results,
    }
    if args.mutant:
        print("\nSingle-mutant run: survivor file not written.")
    else:
        SURVIVORS.write_text(json.dumps(survivor_doc, indent=2) + "\n")

    print(f"\n=== Summary: {'ALL OK' if all_ok else 'MISMATCHES FOUND'} ===")
    for mid, r in results.items():
        status = "OK" if r["ok"] else "MISMATCH"
        extra = f" caught_by={r['caught_by']}" if r.get("caught_by") else ""
        print(f"  {mid}: {r['actual']} (expected {r['expected']}) [{status}]{extra}")

    return 0 if all_ok else 1


def check_survivors(registry: dict) -> int:
    """Verify the survivor file matches the committed registry and expectations."""
    if not SURVIVORS.exists():
        print("Survivor file does not exist. Run the job first (without --check).")
        return 1
    doc = json.loads(SURVIVORS.read_text())
    current_hash = registry_hash()
    if doc.get("registry_hash") != current_hash:
        print(f"  REGISTRY HASH MISMATCH: survivor file {doc.get('registry_hash')} != registry {current_hash}")
        return 1
    results = doc.get("results", {})
    all_ok = True
    for entry in registry["mutants"]:
        mid = entry["id"]
        expected = entry["expected_outcome"]
        if mid not in results:
            print(f"  {mid}: MISSING from survivor file")
            all_ok = False
            continue
        r = results[mid]
        resolved_line = r.get("resolved_line")
        line_ok = isinstance(resolved_line, int) and not isinstance(resolved_line, bool) and resolved_line > 0
        row_ok = (
            r.get("actual") == expected
            and r.get("expected") == expected
            and r.get("ok") is True
            and line_ok
            and (expected != "caught" or bool(r.get("caught_by")))
        )
        if not row_ok:
            all_ok = False
        print(
            f"  {mid}: expected={expected} actual={r.get('actual')} line={resolved_line} "
            f"caught_by={r.get('caught_by', [])} [{'OK' if row_ok else 'MISMATCH'}]"
        )
    extra = sorted(set(results) - {m["id"] for m in registry["mutants"]})
    for mid in extra:
        print(f"  EXTRA result not in registry: {mid}")
        all_ok = False
    if doc.get("all_expected_outcomes_met") is not True:
        print("  survivor file reports all_expected_outcomes_met is not true")
        all_ok = False
    print(f"\n=== Check: {'ALL OK' if all_ok else 'MISMATCHES FOUND'} ===")
    return 0 if all_ok else 1


if __name__ == "__main__":
    sys.exit(main())
