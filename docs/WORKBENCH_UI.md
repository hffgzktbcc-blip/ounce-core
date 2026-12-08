# Workbench, lab and playground

This page is the one place that documents the browser and local-page frontends. Two different things share the name "lab". Keep them apart: the local workbench served by `ounce-core ui` is real; `site/lab.html` is a scripted design preview.

| Frontend | What it does | Where |
| :--- | :--- | :--- |
| Browser workbench | Checks a Linux ARM64 program on Tier-3 and Tier-4 (`ounce-core ui`) | [`src/lab.rs`](../src/lab.rs), [`assets/lab/`](../assets/lab/index.html), [the workbench section](#the-local-workbench-ounce-core-ui) |
| Interactive lab | Design preview plus local file inspection | [`site/lab.html`](../site/lab.html) |
| WebAssembly playground | Real AArch64 instruction stepping, compiled from the safe-Rust core | [`crates/ounce-learn`](../crates/ounce-learn), [the playground section](#real-arm64-browser-playground) |
| CLI | The runtime and verification commands | [`src/main.rs`](../src/main.rs) |

## The local workbench (`ounce-core ui`)


```sh
cargo run --release --features native-jit -- ui      # opens http://127.0.0.1:<port>/?t=<key>
ounce-core ui --no-open --port 8787 --dir ./checks --budget 2000000000 --timeout 120
```

A localhost-only server (safe Rust, no extra dependencies; `src/lab.rs`, page in `assets/lab/index.html`).
Drop a static AArch64 Linux ELF; it runs with `run-elf` on Tier-3 and Tier-4, as child processes of the same binary,
headless and under an instruction budget (Tier-4 needs `native-jit`, else it runs Tier-3). There is no run on this
computer's CPU: `run-elf` has no native engine.

Compared per run: how it stopped (`exited`, `budget`, `unimplemented`, `fault`, ...), exit code and the program's
console output (SHA-256, first differing line). If the file name matches a harness in `docs/verify/differential.json`
and you ask for it, the output is also checked against that harness's recorded host reference. Verdicts: `agrees`
(Tier-3 and Tier-4 agree), `diverges` (with the first differing line), `fails`, `unfinished` (nothing to compare:
still running at the limit), `unchecked`; the host-reference check reports `matches` or `differs` on its own.

`unchecked` shows as a grey **Could not check**, never as a pass, even if the engines agree: the program printed
nothing, its output contains `points=0`, a requested reference comparison did not happen, or only one engine ran with
no reference. A program that reports an empty result in some other wording is not detected.

Limits, stated on the page too: one run of one program is evidence about that run, not a proof; programs that
read input, timers or randomness can differ between runs; the first difference is an output line, not an
instruction (instruction-level first-divergence for an arbitrary program is not built). Console text is compared
as printed, so a program that prints timings will show a difference.

Security: 127.0.0.1 only; every API call needs the per-session key; requests with a foreign `Host` or `Origin`
get 403; uploads are capped at 64 MiB and must be AArch64 ELFs; programs never run inside the server process.
Checks are saved as `result.json` next to each program under the checks folder.

## Workbench page: flow and options

The workbench is the page `ounce-core ui` serves (`assets/lab/index.html`, `app.js`, `app.css`). It is
Ounce-Core's only GUI; the native Mac app that used to embed it was removed on 2026-11-29.

### The flow

1. **Choose a program.** A Linux ARM64 ELF program (`.elf` or no extension); the drop zone says "Linux ARM64 program". The server checks the content (ELF64 little-endian with machine AArch64); a name with any other extension is refused before upload. A drop zone that is also a button; once a program is chosen it becomes the file name, its size and
   a "Choose another" link. One line says the file stays on this computer.
   A short "What happens next" list shows until the first check has been made.
2. **Pick how to check it.** A one-sentence summary of the standard check, and one **Advanced** section:
   * *Engines to use*: both (default), interpreter only, recompiler only.
   * *Step limit*: the instruction budget. Empty means the server default.
   * *Compare with the recorded reference*. For the known test programs
     (matched by file name, like `scripts/verify_differential.py`), compares the program's result file with
     `<verify dir>/<harness>/expected-host.txt`. For a Linux program the name may end in `.elf` or have no extension, and what it printed is compared with the same file (the recorded output is that of a native build of the same source, not of this computer). A program that is not a known harness, or a harness with no recorded file (the ELF-only ones), says so instead of comparing. Disabled with a reason when the data is not installed.
3. **Result.** One large verdict, in plain words: **Results match**, **Results differ**, **Could not run this program** or **Could not check**, then a
   headline, one paragraph, and "What to do next" with buttons. *Evidence* (per-engine outcomes, first
   difference, recorded-reference comparison) and *Details* (hash, step limit, logs) are
   collapsed below.
4. **If it fails.** The headline is a diagnosis in plain words. **Report This Problem** opens the project's
   issue form with every field the app can know filled in; **Copy details** copies the same fields as text, under the
   form's headings. Nothing is sent until the person presses **Submit new issue** on GitHub; the form says so.

#### The problem report

`assets/lab/report.js` builds one report from a finished check, so the page button and **Copy details** always agree. The field ids are those of
`.github/ISSUE_TEMPLATE/emulation_bug.yml`:

| Field (`id`) | What is filled in |
|---|---|
| `program` | file name, kind (AArch64 Linux program), size, SHA-256, which engines ran and the step limit. The source, commit or release stays for the person to add. |
| `engine` | an exact dropdown label: the engine that stopped the run (`Tier-3 interpreter (default)`, `Tier-4 recompiler (--cpu=tier4)`), `Tier-3 and Tier-4 (both)` when both fault or differ, else `Not sure`. |
| `expected` | what was compared (*engine vs engine*, *engine vs this computer*, or the *recorded reference* with its harness and line count) and the expected output SHA-256: the recorded reference's (`expected_sha256` from the server), else the output of the run that finished, else "none". |
| `observed` | the result and headline, how each engine ended (an unimplemented instruction keeps its word and address), the first difference, the recorded-reference difference, the instruction-check mismatch and the last log lines of the failing engine. |
| `repro` | `ounce-core run-elf NAME --cpu=… --max-insns=N`, one line per engine involved. Only the file name is given, never a path. |
| `environment` | Ounce Core version and commit, OS version and chip (from `GET /api/config`: `version`, `commit`, `host`). |

Limits: the address stays under 6,500 characters (GitHub refuses about 8,000), so each long field is cut with an ellipsis
and, if needed, cut harder; program bytes are never sent. Home folders (`/Users/x`, `/home/x`, `C:\Users\x`) become `~` in
the page. Tests: `tests/lab/report.test.js` (run by `cargo test --test lab_report_js`).

Light and dark follow the system. The page works from 320 px wide, is fully keyboard-operable (the verdict
takes focus when a result arrives), and respects reduced motion. The page uses no inline script or style
(the smoke test enforces this).

### Server changes (additive; existing calls behave as before)

| Call | Notes |
| --- | --- |
| `POST /api/checks?name=NAME&native=0\|1` | Unchanged. New optional query: `engines=tier3,tier4` (any non-empty subset), `budget=N` (positive integer, overrides the server's `--budget`), `reference=1` (run the recorded-reference comparison). Bad values return `400` with a plain message. |
| `GET /api/checks`, `GET /api/checks/ID` | Unchanged. A check now also carries `budget` and, when requested, `host_reference` (`status` is `matches`, `differs`, `unknown-program`, `no-output`, `not-run` or `unavailable`). |
| `POST /api/checks` with a Linux program | A static AArch64 Linux ELF is accepted and run with `run-elf --cpu=tier3\|tier4 --max-insns=BUDGET`. `native=1` is ignored for it and the result carries `native_note` saying why. The result has `format` (`nro` or `elf`). Other files get `400` with a plain message (an x86-64 ELF is named as such). For an ELF the compared evidence is its stdout, Tier-3 against Tier-4. A run that ends without a `run-elf: DIAGNOSIS:` line counts as finished whatever its exit code; a diagnosis maps to the same stop kinds as for `.nro` (missing syscall = `unhandled-svc`, undecodable instruction = `unimplemented`, budget = unfinished). The `unchecked` kind (*Could not check*) applies to these checks too. |
| `GET /api/checks/ID/program` | New. The program the check was started with (`application/octet-stream`); `404` for an unknown id. |
| `GET /api/config` | New. `{native, default_budget, timeout_seconds, engines, reference_data}` (`native` is always `false`). Needs the session key like every `/api/` call. |

`ounce-core ui --verify-dir DIR` (or `OUNCE_VERIFY_DIR`) points at a folder laid out like `docs/verify`:
`differential.json` plus `<harness>/expected-host.txt`. Without the option the server uses `docs/verify` if it
exists in the working directory.

### Page-level actions

The page exposes a small `OunceWorkbench` object (the removed Mac app used it; a test or script can too):

* `OunceWorkbench.pick('<id>')`: show a check started through `POST /api/checks`.
* `OunceWorkbench.options()` returns `{engines, budget, native, reference}` as currently set in the page (`native` is always `false`);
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

### Not verified here

On 2026-11-29 the page was driven in headless Chromium against a release build: `tests/linux-elf/bin/hello.elf`
(*Results match*, both engines agreed) and `badsyscall.elf` (*Could not run this program* on that date, before unknown syscalls returned `-ENOSYS`; with the Evidence and
Details panels open and the report's repro line `ounce-core run-elf badsyscall.elf --cpu=tier3 --max-insns=…`), with
no page errors. The recorded-reference comparison is covered by unit tests, not an end-to-end run with a real harness.

## `site/lab.html`: scripted design preview

A browser workbench that shows how Ounce-Core could present ARM64 verification to people who do not
read assembly or use a command line. **It is a design preview.** The page's own banner says
"Scripted workbench design preview": most of what it shows is scripted values, not the real engines.
For real in-browser ARM64 execution use the [WebAssembly playground](#real-arm64-browser-playground).

Run it locally with `./scripts/open_lab.sh` or `cargo run --release -- ui` (also `-- lab`), or
`python3 -m http.server 8080 --directory site` and open `http://localhost:8080/lab.html`. The published
copy is at <https://hffgzktbcc-blip.github.io/ounce-core/lab.html>.

![Interactive lab screenshot](lab-screenshot.png)

The screenshot is a headless Chromium render of the page as committed. It shows the layout, not
verified results.

### What is real in site/lab.html

- **File intake, in your browser only.** Dropping a file computes its SHA-256 with the browser's Web
  Crypto (`crypto.subtle.digest`) and reads the header in JavaScript: ELF machine (`0xB7` is
  AArch64, other values are reported as other architectures). Nothing is uploaded. The page's messages about support (for
  example "Supported by run-elf") come from the header check alone. They do not mean the file runs.
- **Layout and wording.** The Simple / Advanced Lab switch, the maturity labels
  (`research-only`, `bounded-verified`, `independently reproduced`, `publicly supported`) and the
  inputs notice are fixed text on the page.

### What is scripted in site/lab.html (not executed)

- **The verification matrix and pass/fail cards.** They do not run the interpreter, Tier-3 or native
  engine, and they do not compare against hardware. For real comparisons use
  [REPRODUCE.md](REPRODUCE.md) and `python3 scripts/verify_linux_elf.py`; the results that are retained
  are listed in [LIMITS.md](LIMITS.md).
- **The divergence explorer.** It replays hand-written descriptions of historical bugs (such as the
  `PRFM` register overwrite and the `FMLA` sign error). It does not locate a divergence in
  anything you load. Arbitrary-program first divergence is not established.
- **The step-through and register views.** They step a fixed, hand-written sample program
  (it starts with `mov x0, #100`); register and flag values are scripted. The real instruction
  stepper is in the playground.

Nothing on this page is evidence for a compatibility, performance or correctness claim.

The page loads its Tailwind script from `gstatic.com` at view time, so it needs network access to
render as designed.

## Real ARM64 browser playground

The playground compiles the same safe Rust CPU and memory source used by the
native runtime to WebAssembly. A fresh browser loads the interpreter and steps
actual instructions; JavaScript displays returned register snapshots. It does
not substitute scripted register values. The older `site/lab.html` workbench is
labeled as a design preview and links to this execution path.

[Open the live playground](https://hffgzktbcc-blip.github.io/ounce-core/playground/).

### Run locally

From the repository root, install the Rust target and exact binding-tool version:

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.129 --locked
scripts/build_playground.sh
python3 -m http.server 8090 --bind 127.0.0.1 --directory target/playground
```

Open `http://127.0.0.1:8090/`. The builder needs Rust and wasm-bindgen; a visitor
needs only a WebAssembly-capable browser. `WASM_BINDGEN=/path/to/wasm-bindgen` can
select an already-installed tool. Generated outputs stay under `target/`.
The Pages workflow builds this same artifact into the existing website's
`playground/` route; publication is separate from building it locally.

The browser crate has its own workspace and lockfile. It reuses `src/cpu/` and
`src/mmu/` directly and includes no desktop, GPU, audio or console service adapter.
The native workspace manifest/lock and native app release approval stay unchanged.

### Try it

- **Move and add:** step MOV then ADD; X0 becomes 1 then 3. SVC stops execution.
- **Vector multiply:** V1 starts at zero and V2 at positive infinity. Step the
  actual vector FMUL and inspect V0's raw bits.
- **Branch loop:** run in batches until the fixed total budget stops execution.
- **Custom words:** load whitespace-separated 32-bit hex instructions. Invalid
  input keeps the prior machine unchanged. Reset restores the original program
  and its starting vector inputs.

Limits: 256 instruction words, 8 KiB input text, a 4 KiB code page and 4 KiB stack,
10,000 total steps, at most 1000 per Run action. This is an interpreter subset;
no OS services, arbitrary binary loader, native JIT, complete FPCR semantics or
complete floating-point exception flags are provided. Chromium is the tested
browser; Firefox/Safari acceptance is not claimed. It is a learning tool, not a
correctness certificate or a security sandbox claim.

### Checks and retained evidence

```sh
CARGO_TARGET_DIR="$PWD/target/learn" cargo test --release --locked \
  --manifest-path crates/ounce-learn/Cargo.toml
python3 tools/playground/check_artifact.py target/playground
# Requires Playwright and its Chromium, or --chromium /path/to/system/chromium.
python3 tools/playground/check_browser.py --output target/NEW-browser-check
```

Local acceptance: 117 browser-crate/CPU/memory tests pass. A clean Chromium context
fetched the actual generated `.wasm` and checked MOV/ADD register and PC changes,
SVC stop, transactional input errors, the hardware vector case, input-preserving
reset, bounded loops and a mobile viewport. Execution after loading also passed
with network access disabled. [Browser observations](verify/playground/acceptance.json)
identify the actual Wasm hash; screenshots are retained alongside them. Hosted
browser qualification passed in [run 42564695731](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/42564695731) at `26dac0c`. Its retained preview artifact is ID 13650454864
(digest `sha256:099cf1b5cb0a7da7294dce0751dfc172874ac3424153147c9cebba7f0e71ae56`).
The initial clean-runner attempt exposed an unfetched metadata dependency; the builder now fetches the complete locked graph before offline notice collection. Live deployment is separate from this hosted build/browser acceptance.

The build retains actual license texts from its locked Cargo graph and installed
Rust toolchain. A notice inventory is tied to the Wasm bytes. The artifact checker
checks declared asset/notice hashes and refuses paths escaping the artifact root.
These are correspondence checks, not a legal opinion, a source-provenance guarantee
or a legal opinion on a native Mac app (that app was removed on 29 November 2026, #625). Specialist review of the objc2 and Apple SDK terms remains relevant before any future prebuilt macOS application is distributed. The CI
preview includes notices and checksums; it does not include the binding-tool binary.

### Public deployment acceptance

PR #269 passed all 40 checks and merged at `2e07592`. [Pages run 42565903672](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/42565903672) deployed successfully. A fresh Chromium context loaded the public HTTPS page and actual Wasm, then passed MOV/ADD and hardware FMUL checks after network access was disabled. [Live observations](verify/playground/live-acceptance.json) retain the deployed binary hash, which differs from the local build hash. Its artifact manifest agrees with those Wasm bytes; public notice-inventory and project-notice hashes were checked. Individual remote third-party notice files were not all fetched again; the build/CI artifact checks cover their packaged hashes.
