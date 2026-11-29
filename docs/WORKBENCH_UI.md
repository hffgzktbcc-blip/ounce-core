# Workbench page: flow and options

> **Switch homebrew removed (2026-11-29).** The server (`src/lab.rs`) now accepts only static AArch64 Linux ELFs and runs them with `run-elf`. The `.nro` paths this page describes (the drop-zone wording, `run-nro` repro lines, the NRO kind) are still in `assets/lab/` but no longer work; they will be removed from the page in a later change.

The workbench is the page `ounce-core ui` serves (`assets/lab/index.html`, `app.js`, `app.css`). It is
Ounce-Core's only GUI; the native Mac app that used to embed it was removed on 2026-11-29.

## The flow

1. **Choose a program.** A Switch homebrew `.nro` or a static Linux ARM64 program (`.elf` or no extension); the drop zone says ".nro or Linux ARM64 program". The kind is decided by the file's content on the server (NRO magic at 0x10; ELF64 little-endian with machine AArch64), never by its name. A drop zone that is also a button; once a program is chosen it becomes the file name, its size and
   a "Choose another" link. One line says the file stays on this computer.
   A short "What happens next" list shows until the first check has been made.
2. **Pick how to check it.** A one-sentence summary of the standard check, and one **Advanced** section:
   * *Engines to use*: both (default), interpreter only, recompiler only.
   * *Step limit*: the instruction budget. Empty means the server default.
   * *Also run on this computer and compare*: the native reference run. Disabled with a reason when the
     build cannot do it, and always disabled for a Linux program (`run-elf` has no native engine, so there is
     nothing to compare with on this Mac; the page and the saved result say so).
   * *Compare with the recorded reference*. For the known test programs
     (matched by file name, like `scripts/verify_differential.py`), compares the program's result file with
     `<verify dir>/<harness>/expected-host.txt`. For a Linux program the name may end in `.elf` or have no extension, and what it printed is compared with the same file (the recorded output is that of a native build of the same source, not of this Mac). A program that is not a known harness, or a harness with no recorded file (the ELF-only ones), says so instead of comparing. Disabled with a reason when the data is not installed.
3. **Result.** One large verdict, in plain words: **Results match**, **Results differ** or **Could not run this program**, then a
   headline, one paragraph, and "What to do next" with buttons. *Evidence* (per-engine outcomes, first
   difference, recorded-reference comparison, instruction check) and *Details* (hash, step limit, logs) are
   collapsed below.
4. **If it fails.** The headline is a diagnosis in plain words. **Report This Problem** opens the project's
   issue form with every field the app can know filled in; **Copy details** copies the same fields as text, under the
   form's headings. Nothing is sent until the person presses **Submit new issue** on GitHub; the form says so.

### The problem report

`assets/lab/report.js` builds one report from a finished check, so the page button and **Copy details** always agree. The field ids are those of
`.github/ISSUE_TEMPLATE/emulation_bug.yml`:

| Field (`id`) | What is filled in |
|---|---|
| `program` | file name, kind (static AArch64 Linux program or `.nro`), size, SHA-256, which engines ran and the step limit. The source, commit or release stays for the person to add. |
| `engine` | an exact dropdown label: the engine that stopped the run (`Tier-3 interpreter (default)`, `Tier-4 recompiler (--cpu=tier4)`), `Tier-3 and Tier-4 (both)` when both fault or differ, `Native (--cpu=native)`, else `Not sure`. |
| `expected` | what was compared (*engine vs engine*, *engine vs this computer*, or the *recorded reference* with its harness and line count) and the expected output SHA-256: the recorded reference's (`expected_sha256` from the server), else the output of the run that finished, else "none". |
| `observed` | the result and headline, how each engine ended (an unimplemented instruction keeps its word and address), the first difference, the recorded-reference difference, the instruction-check mismatch and the last log lines of the failing engine. |
| `repro` | `ounce-core run-elf NAME --cpu=… --max-insns=N` (or `run-nro NAME --cpu=…`), one line per engine involved. Only the file name is given, never a path. |
| `environment` | Ounce Core version and commit, OS version and chip (from `GET /api/config`: `version`, `commit`, `host`). |

Limits: the address stays under 6,500 characters (GitHub refuses about 8,000), so each long field is cut with an ellipsis
and, if needed, cut harder; program bytes are never sent. Home folders (`/Users/x`, `/home/x`, `C:\Users\x`) become `~` in
the page. Tests: `tests/lab/report.test.js` (run by `cargo test --test lab_report_js`).

Light and dark follow the system. The page works from 320 px wide, is fully keyboard-operable (the verdict
takes focus when a result arrives), and respects reduced motion. The page uses no inline script or style
(the smoke test enforces this).

## Server changes (additive; existing calls behave as before)

| Call | Notes |
| --- | --- |
| `POST /api/checks?name=NAME&native=0\|1` | Unchanged. New optional query: `engines=tier3,tier4` (any non-empty subset), `budget=N` (positive integer, overrides the server's `--budget`), `reference=1` (run the recorded-reference comparison). Bad values return `400` with a plain message. |
| `GET /api/checks`, `GET /api/checks/ID` | Unchanged. A check now also carries `budget` and, when requested, `host_reference` (`status` is `matches`, `differs`, `unknown-program`, `no-output`, `not-run` or `unavailable`). |
| `POST /api/checks` with a Linux program | A static AArch64 Linux ELF is accepted and run with `run-elf --cpu=tier3\|tier4 --max-insns=BUDGET`. `native=1` is ignored for it and the result carries `native_note` saying why. The result has `format` (`nro` or `elf`). Other files get `400` with a plain message (an x86-64 ELF is named as such). For an ELF the compared evidence is its stdout, Tier-3 against Tier-4. A run that ends without a `run-elf: DIAGNOSIS:` line counts as finished whatever its exit code; a diagnosis maps to the same stop kinds as for `.nro` (missing syscall = `unhandled-svc`, undecodable instruction = `unimplemented`, budget = unfinished). The verdict kinds and the *Results match / differ / could not run* labels are unchanged. |
| `GET /api/checks/ID/program` | New. The `.nro` (or `.elf`) the check was started with (`application/octet-stream`); `404` for an unknown id. |
| `GET /api/config` | New. `{native, default_budget, timeout_seconds, engines, reference_data}`. Needs the session key like every `/api/` call. |

`ounce-core ui --verify-dir DIR` (or `OUNCE_VERIFY_DIR`) points at a folder laid out like `docs/verify`:
`differential.json` plus `<harness>/expected-host.txt`. Without the option the server uses `docs/verify` if it
exists in the working directory.

## Page-level actions

The page exposes a small `OunceWorkbench` object (the removed Mac app used it; a test or script can too):

* `OunceWorkbench.pick('<id>')`: show a check started through `POST /api/checks`.
* `OunceWorkbench.options()` returns `{engines, budget, native, reference}` as currently set in the page;
  `OunceWorkbench.queryString()` returns them as query text for `POST /api/checks?name=...`;
  `OunceWorkbench.setOptions({...})` sets any subset. The page also remembers settings in `localStorage`, but the
  origin changes with the random port, so that does not survive a server restart.
* `OunceWorkbench.stage(fileOrId)` stages a program for the next check, without starting one: a `File`, or the id of a
  check the server holds (fetched from `GET /api/checks/ID/program`).
* `OunceWorkbench.reportRequest()` returns `{url, text}`, the same report *Report This Problem* sends, or `null` when
  no check has finished.
* `OunceWorkbench.choose()` opens the file picker; `OunceWorkbench.reset()` returns to "Choose a program".
* *Report This Problem* opens the form with `window.open`, falling back to `location.assign`; *Save Report…*
  downloads a text file.

Test only: `OUNCE_LAB_TEST_FIXTURES=<folder>` makes the server list every `*.json` in the folder as a finished check
(a crafted result, nothing is run). It exists so a state the machine cannot produce on demand, such as *Results differ*,
can be looked at in the real window. Fixture names should say so (`TEST-FIXTURE-…`).

## Not verified here

The page was exercised in a browser against a debug build (empty, failed and matched states; upload through
the file input; Advanced section). The "this computer" comparison is unavailable in the
build used (no `nce` feature, not AArch64 Linux), so its result states were not seen; the recorded-reference
comparison is covered by unit tests, not an end-to-end run with a real harness `.nro`.
