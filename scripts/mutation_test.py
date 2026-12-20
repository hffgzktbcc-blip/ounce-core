#!/usr/bin/env python3
"""Standing mutation job for ounce-core.

Plants one-line source mutants from src/cpu/mutation_registry.json, runs the
expected-catching tests on each, records caught/survived, reverts the mutant,
and writes src/cpu/mutation_survivors.json.

Rules (from the gap plan):
  1. Registry is committed alone first - no results file in that commit.
  2. Control run on clean tree before every mutant.
  3. Skips are recorded separately, never as caught.
  4. Survivor file is the deliverable: green when every expected outcome
     matches, red only when expected-caught survives or expected-survived is caught.

Usage:
  python3 scripts/mutation_test.py           # run all mutants
  python3 scripts/mutation_test.py --mutant adds64_v_bit62  # run one mutant
  python3 scripts/mutation_test.py --check   # verify survivor file matches registry expectations
"""

from __future__ import annotations

import json
import subprocess
import sys
import tempfile
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
REGISTRY = REPO_ROOT / "src" / "cpu" / "mutation_registry.json"
SURVIVORS = REPO_ROOT / "src" / "cpu" / "mutation_survivors.json"


def run(cmd: list[str], cwd: Path = REPO_ROOT) -> tuple[int, str, str]:
    """Run a command, return (exit_code, stdout, stderr)."""
    proc = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True)
    return proc.returncode, proc.stdout, proc.stderr


def cargo_test(test_filter: str) -> bool:
    """Run `cargo test --release <test_filter>`. True if all matching tests pass."""
    code, out, err = run(["cargo", "test", "--release", "--locked", test_filter])
    if code != 0:
        return False
    # cargo test exits 0 even when some tests fail unless --no-fail-fast? Actually cargo
    # test exits non-zero if any test fails. Check output for 'test result: FAILED'.
    for line in out.splitlines():
        if "test result: FAILED" in line:
            return False
    return True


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


def apply_mutant(registry_entry: dict) -> str | None:
    """Apply the one-line mutant. Uses `line` to disambiguate duplicate strings."""
    path = REPO_ROOT / registry_entry["file"]
    text = path.read_text()
    old = registry_entry["old"]
    new = registry_entry["new"]
    line_no = registry_entry.get("line")

    occs = _occurrences(text, old)
    if not occs:
        print(f"  ERROR: mutant '{registry_entry['id']}': 'old' string not found in {path}")
        return None

    if len(occs) == 1:
        pos = occs[0][0]
    else:
        if line_no is None:
            print(f"  ERROR: mutant '{registry_entry['id']}': 'old' appears {len(occs)} times, need line number")
            return None
        # Pick the occurrence whose line is closest to the specified line
        best_pos, best_diff = None, float("inf")
        for pos, ol in occs:
            diff = abs(ol - line_no)
            if diff < best_diff:
                best_diff = diff
                best_pos = pos
        if best_diff > 0:
            actual_line = next(ol for pos, ol in occs if pos == best_pos)
            print(f"  WARNING: mutant '{registry_entry['id']}': no occurrence starts exactly on line {line_no}; using line {actual_line}")
        pos = best_pos

    original = old
    text = text[:pos] + new + text[pos + len(old):]
    path.write_text(text)
    return original


def revert_mutant(registry_entry: dict, original: str) -> None:
    """Restore the original text. Uses `line` to disambiguate."""
    path = REPO_ROOT / registry_entry["file"]
    text = path.read_text()
    new = registry_entry["new"]
    line_no = registry_entry.get("line")

    occs = _occurrences(text, new)
    if not occs:
        print(f"  WARNING: mutant '{registry_entry['id']}': 'new' string not found for revert")
        return

    if len(occs) == 1:
        pos = occs[0][0]
    else:
        if line_no is None:
            print(f"  WARNING: mutant '{registry_entry['id']}': 'new' appears {len(occs)} times, cannot safely revert")
            return
        best_pos, best_diff = None, float("inf")
        for pos, ol in occs:
            diff = abs(ol - line_no)
            if diff < best_diff:
                best_diff = diff
                best_pos = pos
        pos = best_pos

    text = text[:pos] + original + text[pos + len(new):]
    path.write_text(text)


def load_registry() -> dict:
    return json.loads(REGISTRY.read_text())


def main() -> int:
    import argparse

    parser = argparse.ArgumentParser(description="Run the standing mutation job")
    parser.add_argument("--mutant", help="Run only this mutant id")
    parser.add_argument("--check", action="store_true", help="Verify survivor file matches registry expectations")
    args = parser.parse_args()

    registry = load_registry()
    mutants = registry["mutants"]
    if args.mutant:
        mutants = [m for m in mutants if m["id"] == args.mutant]
        if not mutants:
            print(f"Mutant '{args.mutant}' not found in registry")
            return 1

    if args.check:
        return check_survivors(registry)

    results = {}
    all_ok = True

    for entry in mutants:
        mid = entry["id"]
        expected = entry["expected_outcome"]
        tests = entry["expected_catching_tests"]
        print(f"\n== {mid} ({entry['family']}) expects {expected}")

        # Control run on clean tree
        control_ok = True
        for t in tests:
            if not cargo_test(t):
                print(f"  CONTROL FAIL: {t} fails on clean tree")
                control_ok = False
        if not control_ok:
            print(f"  SKIPPED: control run failed, cannot trust mutant result")
            results[mid] = {"actual": "skipped", "expected": expected, "ok": False, "reason": "control_fail"}
            all_ok = False
            continue

        # Apply mutant
        original = apply_mutant(entry)
        if original is None:
            print(f"  SKIPPED: could not apply mutant")
            results[mid] = {"actual": "skipped", "expected": expected, "ok": False, "reason": "apply_fail"}
            all_ok = False
            continue

        try:
            # Run with mutant
            any_caught = False
            for t in tests:
                if not cargo_test(t):
                    print(f"  CAUGHT: {t} fails with mutant")
                    any_caught = True
            actual = "caught" if any_caught else "survived"
        finally:
            revert_mutant(entry, original)

        ok = actual == expected
        print(f"  RESULT: actual={actual} expected={expected} {'OK' if ok else 'MISMATCH'}")
        results[mid] = {"actual": actual, "expected": expected, "ok": ok}
        if not ok:
            all_ok = False

    # Write survivor file
    survivor_doc = {
        "version": 1,
        "registry_hash": __import__("hashlib").sha256(REGISTRY.read_bytes()).hexdigest()[:16],
        "all_expected_outcomes_met": all_ok,
        "results": results,
    }
    SURVIVORS.write_text(json.dumps(survivor_doc, indent=2) + "\n")

    print(f"\n=== Summary: {'ALL OK' if all_ok else 'MISMATCHES FOUND'} ===")
    for mid, r in results.items():
        status = "OK" if r["ok"] else "MISMATCH"
        print(f"  {mid}: {r['actual']} (expected {r['expected']}) [{status}]")

    return 0 if all_ok else 1


def check_survivors(registry: dict) -> int:
    """Verify the survivor file matches registry expectations."""
    if not SURVIVORS.exists():
        print("Survivor file does not exist. Run the job first (without --check).")
        return 1
    doc = json.loads(SURVIVORS.read_text())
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
        if r["expected"] != expected or r["actual"] != expected:
            print(f"  {mid}: expected={expected} actual={r.get('actual')} expected_in_file={r.get('expected')} [{'OK' if r.get('ok') else 'MISMATCH'}]")
            if not r.get("ok"):
                all_ok = False
        else:
            print(f"  {mid}: {r['actual']} matches expected [{'OK' if r.get('ok') else 'MISMATCH'}]")
    print(f"\n=== Check: {'ALL OK' if all_ok else 'MISMATCHES FOUND'} ===")
    return 0 if all_ok else 1


if __name__ == "__main__":
    sys.exit(main())
