# v1.0 contract: what callers can depend on (Stages 1 & 2 Frozen; Stage 3 released as v1.0.0)

> **Progressive Freeze (#481).** Rather than locking everything at once, v1.0 freezes in three stages.
> **Stage 1 is FROZEN (owner decision 2026-12-04):** the 19-key `ounce.run.v1` JSON report schema (with the 7 dead
> Switch-only keys removed and `insns_counted` confirmed), the additive-only rule, reachable `stop_kind` ->
> `exit_code` mappings, `--report-json` on `run-elf`, and `0`/`1`/`2` exit semantics on `diverge`/`trace-diff`.
> **Stage 2 is FROZEN (owner decision 2026-12-05):** core `run-elf` CLI flags (`--cpu`, `--deterministic`,
> `--max-insns`, `--root`, `--stdin`, and all 3 `--report-json` spellings) and the cleaned-up public Rust library
> API (`EngineKind`, `RunOptions` without `headless`, `StopClass` without dead Switch-era variants, `StopReport`,
> `run_elf`). `ounce.trace.v1` remains unfrozen; **Stage 3** was released as `v1.0.0` on **2026-12-07**, and `v1.2.0` is the current release.

| Stage | Status | Scope |
|---|---|---|
| **Stage 1** | **FROZEN (2026-12-04)** | `ounce.run.v1` (19 keys including `insns_counted`, 7 dead Switch keys removed), additive-only rule, reachable `stop_kind` -> `exit_code` (`0`, `10`, `11`, `12`, `14`, `16`, `17`), open enums (`tier`, `stop_kind`), `--report-json` on `run-elf`, `diverge`/`trace-diff` `0`/`1`/`2` |
| **Stage 2** | **FROZEN (2026-12-05)** | Core `run-elf` CLI flags (`--cpu`, `--deterministic`, `--max-insns`, `--root`, `--stdin`, and all 3 `--report-json` spellings) and public Rust library API (`src/lib.rs`: `EngineKind`, `RunOptions`, `StopClass`, `StopReport`, `run_elf`). `ounce.trace.v1` remains unfrozen pending a second active consumer. |
| **Stage 3** | **RELEASED (`v1.0.0` tagged 2026-12-07; `v1.2.0` current)** | `Cargo.toml` `1.0.x` and release notes in `docs/releases/` |

> **Switch homebrew removed (2026-11-29).** The `run` and `run-nro` commands, their flags (`--max-frames`, `--sdmc`,
> `--present`, `--press`) and the NRO test programs were removed with the Switch runtime (#620). This draft now
> describes `run-elf`, the only command that writes `ounce.run.v1`. Earlier answers about the removed commands are in
> git history.

> **Archived sibling context:** `ounce-hb` and `ounce-runtime` are archived. References below describe the roles those
> repositories had when this draft was written; they are not current owners, consumers, or active implementations.

Every statement below was checked against the code or by running the binary; the last column of each table names the
test that pins it. Where the issue text and the code disagree, this file says what the code does and flags it.

## The additive-only rule (proposed)

Once a contract item is frozen:

1. **Allowed:** adding a new key to a JSON document; adding a new `stop_kind`; adding a new flag or command; adding a
   new value for an enumerated string that consumers are told to treat as open (`tier`, `stop_kind`).
2. **Not allowed:** removing or renaming a key; changing a key's JSON type (including making a non-null key nullable
   or the reverse); changing the meaning of an existing value (an `exit_code` for a `stop_kind`, the unit of a
   number, the encoding of a hash); changing the process exit status for an existing situation; removing a flag or
   changing what an accepted value means.
3. **Consumers** must ignore keys they do not know (already stated in
   [OUNCE_RUN_V1_SCHEMA.md](OUNCE_RUN_V1_SCHEMA.md)).
4. **How an addition is made on purpose:** change the code, the schema doc and the baseline file in
   `tests/contract/` in one commit. The tests fail on an addition that skips the baseline (the same way they fail on
   a removal), so no key slips in unnoticed.
5. A breaking change needs a new schema name (`ounce.run.v2`), not an edit.

## Findings that differ from the issue text

| Issue says | What the code does | Consequence |
|---|---|---|
| Exit codes `0`, `2-5`, `10-17` | ounce-core's own process statuses are `0`, `1`, `2` (plus `70`-`73`, `132` and `135` on `run-elf`, and the guest's status). It never exits `3`, `4`, `5` or `10`-`17`. `10`-`17` are the value of the `exit_code` **field** in the report. The historical family roadmap assigned `2..5` infrastructure exits to archived `ounce-hb`. | `2-5` are not implemented in this repo and the repository once assigned them is archived, so they are not verifiable or testable here. See [Exit codes](#exit-codes). |
| Flag `--timeout` | Not an option of `run-elf`. Only `ounce-core ui --timeout SECS` exists. The historical roadmap put it on archived `ounce-hb run`. | Pinned as "not a run flag here". |
| Flag `--json` | Not an option of `run-elf`. `--json <path>` exists on `diverge` and `trace-diff`; `census --json` is a boolean switch. The run report flag is `--report-json=<path>` (or `OUNCE_REPORT_JSON`). | Owner decides whether `--report-json` joins the frozen flags. |
| `ounce.repro.v1` | No definition or manifest exists in this repository (the NRO repro manifests under `tests/repro/` were removed with the Switch runtime); the historical plan assigned the contract to now-archived `ounce-hb`. | Nothing here can freeze it. |

## `ounce.run.v1` (Stage 1 Frozen)

Schema doc: [OUNCE_RUN_V1_SCHEMA.md](OUNCE_RUN_V1_SCHEMA.md). Written by `run-elf` with
`--report-json=<path>`. Pinned by `run_v1_keys_and_json_types_are_pinned` against
[`tests/contract/run-v1-keys.json`](../tests/contract/run-v1-keys.json): the 19-key set is exact, each value has one of
the listed types, and each listed type occurs in at least one of 8 representative `run-elf` runs (`tests/native_cli.rs` checks `insns_counted == false` on `--cpu=native`). The 7 Switch-only keys (`sm_service`, `cmif_cmd_id`, `break_result`, `framebuffer_hash`, `audio_hash`, `frames_presented`, `audio_frames_mixed`) were removed before the Stage 1 freeze.

| Key | JSON type | First released |
|---|---|---|
| `schema`, `engine`, `engine_version`, `tier`, `stop_kind`, `message` | string (`message`: string or null) | v0.9.0 |
| `silent_fallback` | bool | v0.9.0 |
| `exit_code`, `insns_executed` | number | v0.9.0 |
| `insns_counted` | bool (`false` only for tier `nce`, where `insns_executed` is `0` and not a count) | Stage 1 Frozen (#787, #481) |
| `pc`, `opcode`, `fault_addr`, `svc_id` | number or null | v0.9.0 |
| `lr`, `sp` | number or null (set exactly when `pc` is) | v0.10.0 (#475, #513) |
| `fault_symbol` | string or null (resolved ELF `.symtab` symbol at `pc` on faults) | v0.11.0 (#475) |
| `backtrace` | string or null (bounded `X29`/`LR` frame chain on faults/`svc_break`) | v0.11.0 (#475) |
| `guest_exit_status` | number or null (`run-elf` clean exit only) | v0.10.0 (#473) |

v0.9.0 (`d3380a0`) had 14 keys; the 19 keys above (removing the 7 dead Switch-only fields and confirming `insns_counted`) are **Stage 1 Frozen** as of 2026-12-04. `tier` is `interpreter`, `tier3`, `tier4`, or `nce` (open set). Details pinned beyond the key set (`run_v1_stop_details_follow_the_stop`): a fault's `fault_addr`, `fault_symbol` and `backtrace`, `guest_exit_status` 42 with `exit_code` 0 for a guest that calls `exit(42)`, `svc_id` 280 for an unknown syscall, and a `message` on a loader error.

## Exit codes

### The report's `exit_code` field (`0`, `10`-`17`)

Mapping from `stop_kind` (`run_report::exit_code_for`). Pinned by `run_v1_exit_code_follows_stop_kind`, which
provokes each reachable `stop_kind` with a real program and checks the pair against the baseline.

| `exit_code` | `stop_kind` | Provoked by (test program) |
|---|---|---|
| 0 | `clean_exit` | `exitcode.elf` |
| 0 | `frame_limit`, `window_closed` | **not reachable**: only the removed Switch runtime produced them |
| 10 | `unimplemented_insn` | `rmif x0, #0, #1`, a valid encoding not implemented yet |
| 11 | `memory_fault` | load from unmapped `0x10` |
| 12 | `cpu_error` | `udf #0` (the guest dies of SIGILL, process status 132) |
| 13 | `svc_break` | **not reachable**: only the removed Switch runtime (`svcBreak`) produced it |
| 14 | `unhandled_svc` | `badsyscall.elf` (Linux syscall 280) with `--strict-syscalls` |
| 15 | `cpu_halted` | **reserved, not currently emitted**: nothing in the tree constructs `StepResult::Halt` |
| 16 | `budget_exhausted` | `b .` with `--max-insns=1000` |
| 17 | `loader_error` | `run-elf` on a file that is not an ELF |

Unlisted or unclassified faults map to `12`.

### Process exit status of the `ounce-core` binary

Pinned by `run_elf_process_exit_statuses`, `run_elf_usage_errors_are_status_2`, `trace_diff_exit_statuses_are_0_1_2` and `diverge_exit_statuses_that_need_no_compiler_are_status_2`.

| Command | Status | Meaning |
|---|---|---|
| `run-elf` | guest status & 0xff | the program's own `exit`/`exit_group` status (42 for `exitcode.elf`) |
| | 70 / 71 / 72 / 73 | unimplemented syscall (an unknown syscall number only under `--strict-syscalls`; by default it returns `-ENOSYS`) / instruction or memory fault / cannot load ELF / instruction budget (73 also reports a futex deadlock, `budget_exhausted`) |
| | 132 / 135 | the guest died of an unhandled `SIGILL` (`stop_kind` `cpu_error`) / `SIGBUS` (`stop_kind` `memory_fault`); pinned by `src/linux/tests.rs`, not by `contract_v1` |
| | 2 | usage error: no ELF named, unknown option, bad `--max-insns` |
| `trace-diff` | 0 / 1 / 2 | no divergence / divergence / bad input |
| `diverge` | 0 / 1 / 2 | no disagreement / disagreement / could not run (only the status-2 paths are tested: the rest need a C compiler and the host CPU) |

Not tested: `run-elf` guest status that collides with 70-73 is indistinguishable from an engine stop (a property of
the design; the report's `stop_kind` tells them apart); `census`, `fuzz-replay`, `replay-instruction` statuses.

### `2`-`5`

Not produced by ounce-core as distinct codes (`2` is its usage-error status; `3`-`5` do not occur). If these are the
infrastructure exits historically assigned to `ounce-hb`, they cannot now be frozen and tested in that archived repository.

## `ounce.trace.v1`

Schema doc: [OUNCE_TRACE_V1_SCHEMA.md](OUNCE_TRACE_V1_SCHEMA.md). Status: **released in ounce-core v0.10.0** (#477), but not frozen across projects; no second implementation or consumer has checked it. Pinned by
`trace_v1_keys_and_json_types_are_pinned` against
[`tests/contract/trace-v1-keys.json`](../tests/contract/trace-v1-keys.json): exact keys and types for the trace
document, a step, the divergence summary (match, opcode divergence and register divergence documents) and a window
entry. `trace_v1_numbers_are_hex_strings_and_counts_are_integers` pins the number formats (`pc` 16 hex digits,
`opcode` 8, counts as integers). The optional `mem` step field is not recorded by ounce-core and is **not** pinned.
Recording uses `OUNCE_TRACE_SUMMARY` / `OUNCE_TRACE_STEPS`, and `trace-diff <expected> <actual> [--window N]
[--json out]`; the env variable names are not covered by any test beyond `OUNCE_TRACE_SUMMARY` being used to produce
the traces.

## CLI flags

| Flag | Where it exists | What is pinned (test) |
|---|---|---|
| `--timeout` | `ui` / `lab` only (`--timeout SECS`) | missing or non-numeric value is status 2 (`ui_timeout_*`); not an option of `run-elf` (an unknown option there is status 2) |
| `--json <path>` | `diverge`, `trace-diff` (`census --json` is a switch, untested) | `diverge --json` without a path is status 2; `trace-diff --json out` writes the summary (`trace_v1_*`); not an option of `run-elf` |

`--report-json=<path>` (also `--report-json <path>` and `OUNCE_REPORT_JSON`) is pinned in all three spellings by `stage2_run_elf_report_json_spellings_are_accepted`.

## Stage 2: Core CLI flags and Rust library API (FROZEN 2026-12-05, #481)

Stage 2 freezes the core `run-elf` CLI flags and the public Rust library surface in `src/lib.rs`, pinned by `stage2_run_elf_*` in `tests/contract_v1.rs` and `tests/lib_api.rs`:

- **Core `run-elf` CLI flags** (`stage2_run_elf_core_cli_flags_behave_as_specified`):
  - `--cpu=<interpreter|tier3|tier4|native>`: selects execution tier (default `tier3`).
  - `--deterministic`: enables deterministic clock and `CNTVCT_EL0` accounting.
  - `--max-insns=<N>`: sets the instruction budget (stopping with `budget_exhausted` / `exit_code` 16 / process status 73; invalid values are status 2).
  - `--root=<DIR>`: attaches a read-only chroot for dynamically linked ELFs and guest file access.
  - `--stdin` / `--stdin=<PATH>`: enables host stdin or reads standard input from a file (64 MiB limit; missing file is status 2).
  - `--report-json=<PATH>`, `--report-json <PATH>`, and `OUNCE_REPORT_JSON=<PATH>` (`stage2_run_elf_report_json_spellings_are_accepted`).
- **Public Rust library API (`src/lib.rs`, `tests/lib_api.rs`)**:
  - `EngineKind` (`Interpreter`, `Tier3`, `Tier4`, `Native`).
  - `RunOptions` (`engine`, `max_instructions`, `deterministic`, `guest_args`; unused Switch-era `headless` field removed pre-freeze) with `Default`.
  - `StopClass` (`CleanExit`, `UnimplementedInsn`, `MemoryFault`, `CpuError`, `UnhandledSvc`, `CpuHalted`, `BudgetExhausted`, `LoaderError`; unreachable Switch-era `WindowClosed`, `FrameLimit`, `SvcBreak` variants removed pre-freeze), `StopReport` (`run_report::RunReport`), `StopReport::stop_class()`, `StopReport::to_json()` (19-key `ounce.run.v1` object matching `tests/contract/run-v1-keys.json`).
  - `run_elf(bytes: &[u8], options: &RunOptions) -> StopReport` (static and static-PIE ELFs in memory; `CleanExit`, `UnhandledSvc`, `LoaderError`, `BudgetExhausted` tested).
- **Unfrozen additions (not part of the Stage 2 freeze):** `run-elf --strict-syscalls` (stop with status 70 on an unknown Linux syscall number, the behaviour before this flag; see [LIMITS](LIMITS.md)). `run-elf --inherit-env` (guest environment is the host's, with `TMPDIR=/tmp`) and `run-elf --host-cwd` (guest working directory is the host's, status 2 unless `--root` contains it); both are status 2 with `--cpu=native`. The `ounce-core cargo-test` command is unfrozen too.
- **Unfrozen:** `ounce.trace.v1` remains unfrozen until a second active consumer exists.
- **Unfrozen additive report keys:** `insns_native` and `insns_fallback` (number or null; a number only when `tier` is `tier4`) are in `ounce.run.v1` beside the 19 frozen keys, and are public fields on `StopReport`.
- **Unfrozen additive library API:** `run_elf_captured(bytes: &[u8], options: &RunOptions) -> RunOutput` and `RunOutput { report, stdout, stderr, stdout_truncated, stderr_truncated }` sit beside the frozen `run_elf`: the same run, with what it wrote to fd 1 and 2 collected (16 MiB per stream, the remainder dropped and flagged). They are not part of the Stage 2 freeze, and `RunOptions` is unchanged (no fields were added).

## What the tests do and do not show

- 19 integration tests in `tests/contract_v1.rs` (default features), about two seconds, no new dependencies, no C
  compiler. Programs are tiny ELFs assembled in the test plus the in-repo fixtures `exitcode.elf` and
  `badsyscall.elf`.
- They detect regressions in **this** binary. They do not show that another active consumer parses these documents, and
  they say nothing about guest correctness. The named historical consumers `ounce-hb` and `ounce-runtime` are archived;
  `deckstream` is an independent project.
- Red check, done once while writing them and reverted: renaming `lr`, changing `memory_fault` to 21, changing the
  `run-elf` fault status 71 to 75, turning `pc` into a string and adding an unlisted key each fail a named test.
- Not reachable or not tested: `window_closed`, `frame_limit`, `svc_break`, `cpu_halted`, `tier4` reports, historical `ounce-hb` statuses
  `2-5`, `ounce.repro.v1`, the `diverge` hardware-replay statuses.

## Owner questions

1. **Scope of "exit codes `2-5`".** Were these the infrastructure exits assigned to archived `ounce-hb`? If so, no
   active repository currently owns their freeze; ounce-core's own statuses (`0`, `1`, `2`, `70`-`73`) are not in the issue's list. Should they be
   frozen too, or marked implementation detail?
2. **`--timeout` and `--json` were assigned to archived `ounce-hb`.** Should the frozen set for ounce-core be
   `--report-json` (and perhaps `--cpu`, `--deterministic` and `--max-insns`) instead, leaving those historical flags
   outside this contract?
3. **Which of the nine fields first shipped in v0.10.0 should join the frozen v1.0 contract?** (`frames_presented`, `framebuffer_hash`, `lr`, `sp`,
   `sm_service`, `cmif_cmd_id`, `audio_frames_mixed`, `audio_hash`, `guest_exit_status`.) They are published but not yet frozen as a cross-project compatibility contract. Specific doubts: `sm_service`,
   `cmif_cmd_id`, `framebuffer_hash` and `audio_hash` are now always null and `frames_presented` and
   `audio_frames_mixed` always 0; `lr` / `sp` mean "at the stop".
4. **Keys that no longer carry data.** Keep the Switch-only keys in `ounce.run.v1` with fixed values (today's
   choice, so existing consumers do not break), or drop them in an `ounce.run.v2`?
5. **`cpu_halted` / `15` is reserved and not currently emitted.** Freeze a value nothing can produce, or drop it from the table?
6. **`ounce.repro.v1`.** No definition exists in this repository. With its former owner `ounce-hb` archived, should a
   copy of its contract doc and key baseline be added here, or is it frozen only there?
7. **`ounce.trace.v1`** has one active implementation and no active consumer. Freeze before an active second
   implementation has been checked against it? The formerly named candidates (`ounce-runtime`, `ounce-hb diff-trace`) are archived.
8. **Status 70-73 on `run-elf`** share the number space with guest statuses. Keep as is and freeze, or move engine
   stops to a distinct channel (the report already has one)?
9. **Open enumerations.** Confirm `tier` and `stop_kind` are open sets (additions allowed), as the additive-only rule
   above assumes.
10. **Versioning.** Does the freeze coincide with a release tag (v1.0.0), and is the `schema` string the only version
    marker, or should `engine_version` ranges be stated?

## Stage 1 Owner Decisions (2026-12-04)

| # | Decision |
|---|---|
| 1 | **Stage 1 Frozen:** `0`, `1`, and `2` on `diverge` / `trace-diff` (and `2` for usage errors on `run-elf`). Statuses `70`–`73` stay unfrozen implementation details; callers read `stop_kind` in `ounce.run.v1`. |
| 2 | **Stage 1 Frozen:** `--report-json` on `run-elf`. `--timeout` and `--json` stay outside Stage 1; core CLI flags (`--cpu`, `--deterministic`, `--max-insns`, `--root`, `--stdin`) wait for Stage 2. |
| 3 | **Stage 1 Frozen:** `ounce.run.v1` freezes with 19 flat keys (`lr`, `sp`, `fault_symbol`, `backtrace`, `guest_exit_status`, and confirmed `insns_counted` `#787`). |
| 4 | **Stage 1 Decision:** Removed the 7 dead Switch-only keys (`sm_service`, `cmif_cmd_id`, `break_result`, `framebuffer_hash`, `audio_hash`, `frames_presented`, `audio_frames_mixed`) pre-v1.0 rather than freezing dead fields. |
| 5 | **Stage 1 Frozen:** Only reachable `stop_kind` -> `exit_code` mappings (`0`, `10`, `11`, `12`, `14`, `16`, `17`) are frozen; `cpu_halted` / `15` and removed Switch `stop_kind`s are not part of the frozen guarantee. |
| 6 | **Dropped:** `ounce.repro.v1` belonged to archived `ounce-hb` and is dropped from the v1.0 freeze. |
| 7 | **Unfrozen (Stage 2):** `ounce.trace.v1` remains unfrozen until a second active implementation/consumer exists. |
| 8 | **Unfrozen:** `run-elf` statuses `70`–`73` remain an implementation detail. |
| 9 | **Stage 1 Frozen:** `tier` and `stop_kind` are open enumerations (additive values allowed). |
| 10 | **Stage 3:** Progressive freeze: Stage 1 is frozen now while still `v0.x`; Stage 2 freezes CLI flags and Rust library API; Stage 3 tags `v1.0.0`. Issue `#481` stays open as the Stage 1 -> 2 -> 3 tracker. |

**Historical sibling check (2026-11-19).** Before it was archived, `ounce-runtime` wrote `lr`, `sp` and `guest_exit_status` (its PR #25) and
`audio_frames_mixed` and `audio_hash` (its PR #26). Running both tools on the 11 shared programs, every program agrees on
the five agreed keys (`schema`, `stop_kind`, `exit_code`, `frames_presented`, `framebuffer_hash`) and no advisory key is missing from either tool. `insns_executed` still differs: ounce-core counts 15
more on 10 programs and 1 fewer on `threads`. Until that is explained it stays advisory, and nothing here is frozen.
