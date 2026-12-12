//! v1.0 Stage 1 compatibility tests (issue #481, docs/CONTRACT_V1.md). They run the real binary and pin the
//! Stage 1 frozen `ounce.run.v1` contract (19 keys including `insns_counted`, `--report-json`, reachable
//! `stop_kind` -> `exit_code` mappings, `diverge`/`trace-diff` `0`/`1`/`2`), alongside still-unfrozen `ounce.trace.v1`,
//! `--timeout` and `--json`.
//!
//! The key sets live in `tests/contract/*.json`. Changing a baseline file is how an additive contract change is made
//! on purpose; a test failing without a baseline change is a regression.
//!
//! Programs are tiny ELFs assembled in this file (one PT_LOAD), plus the in-repo fixtures. Nothing needs a C compiler.
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

const BIN: &str = env!("CARGO_BIN_EXE_ounce-core");
const ROOT: &str = env!("CARGO_MANIFEST_DIR");

// ---------------------------------------------------------------------------------------------------------------
// Fixture construction

fn scratch(tag: &str) -> PathBuf {
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "ounce_contract_{tag}_{}_{}",
        std::process::id(),
        CALLS.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn words(code: &[u32]) -> Vec<u8> {
    code.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// A minimal static AArch64 Linux ELF with one executable PT_LOAD at 0x400000 whose entry (0x400078) is `code`.
fn elf(code: &[u32]) -> Vec<u8> {
    let text = words(code);
    let total = (0x78 + text.len()) as u64;
    let mut b = Vec::new();
    b.extend_from_slice(&[0x7f, b'E', b'L', b'F', 2, 1, 1, 0]);
    b.extend_from_slice(&[0u8; 8]);
    b.extend_from_slice(&2u16.to_le_bytes()); // ET_EXEC
    b.extend_from_slice(&183u16.to_le_bytes()); // EM_AARCH64
    b.extend_from_slice(&1u32.to_le_bytes());
    b.extend_from_slice(&0x40_0078u64.to_le_bytes()); // entry
    b.extend_from_slice(&64u64.to_le_bytes()); // phoff
    b.extend_from_slice(&0u64.to_le_bytes()); // shoff
    b.extend_from_slice(&0u32.to_le_bytes()); // flags
    for v in [64u16, 56, 1, 0, 0, 0] {
        b.extend_from_slice(&v.to_le_bytes()); // ehsize, phentsize, phnum, shentsize, shnum, shstrndx
    }
    b.extend_from_slice(&1u32.to_le_bytes()); // PT_LOAD
    b.extend_from_slice(&5u32.to_le_bytes()); // R+X
    for v in [0u64, 0x40_0000, 0x40_0000, total, total, 0x1000] {
        b.extend_from_slice(&v.to_le_bytes()); // offset, vaddr, paddr, filesz, memsz, align
    }
    assert_eq!(b.len(), 0x78);
    b.extend_from_slice(&text);
    b
}

/// Static AArch64 Linux ELF with an unstripped `.symtab` + `.strtab` for fault symbolication tests (#475).
fn elf_with_symtab(code: &[u32], syms: &[(&str, u64, u64)]) -> Vec<u8> {
    let mut b = elf(code);
    // Align to 8 bytes before appending .strtab, .symtab, and 3 section headers (NULL, SYMTAB, STRTAB).
    while !b.len().is_multiple_of(8) {
        b.push(0);
    }
    let strtab_off = b.len() as u64;
    b.push(0); // empty string at index 0
    let mut name_offsets = Vec::with_capacity(syms.len());
    for &(name, _, _) in syms {
        name_offsets.push((b.len() as u64 - strtab_off) as u32);
        b.extend_from_slice(name.as_bytes());
        b.push(0);
    }
    let strtab_size = b.len() as u64 - strtab_off;
    while !b.len().is_multiple_of(8) {
        b.push(0);
    }
    let symtab_off = b.len() as u64;
    b.extend_from_slice(&[0u8; 24]); // STN_UNDEF
    for (&(_, addr, size), &name_off) in syms.iter().zip(&name_offsets) {
        b.extend_from_slice(&name_off.to_le_bytes()); // st_name
        b.push((1 << 4) | 2); // STB_GLOBAL | STT_FUNC
        b.push(0); // st_other
        b.extend_from_slice(&1u16.to_le_bytes()); // st_shndx (non-zero)
        b.extend_from_slice(&addr.to_le_bytes()); // st_value
        b.extend_from_slice(&size.to_le_bytes()); // st_size
    }
    let symtab_size = b.len() as u64 - symtab_off;
    let shoff = b.len() as u64;
    let push_sh = |buf: &mut Vec<u8>, sh_type: u32, offset: u64, size: u64, link: u32, entsize: u64| {
        buf.extend_from_slice(&0u32.to_le_bytes()); // sh_name
        buf.extend_from_slice(&sh_type.to_le_bytes());
        buf.extend_from_slice(&0u64.to_le_bytes()); // sh_flags
        buf.extend_from_slice(&0u64.to_le_bytes()); // sh_addr
        buf.extend_from_slice(&offset.to_le_bytes());
        buf.extend_from_slice(&size.to_le_bytes());
        buf.extend_from_slice(&link.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes()); // sh_info
        buf.extend_from_slice(&8u64.to_le_bytes()); // sh_addralign
        buf.extend_from_slice(&entsize.to_le_bytes());
    };
    push_sh(&mut b, 0, 0, 0, 0, 0); // [0] SHT_NULL
    push_sh(&mut b, 2, symtab_off, symtab_size, 2, 24); // [1] SHT_SYMTAB -> link 2 (.strtab)
    push_sh(&mut b, 3, strtab_off, strtab_size, 0, 0); // [2] SHT_STRTAB
    // Patch e_shoff (offset 40), e_shentsize (58), e_shnum (60).
    b[40..48].copy_from_slice(&shoff.to_le_bytes());
    b[58..60].copy_from_slice(&64u16.to_le_bytes());
    b[60..62].copy_from_slice(&3u16.to_le_bytes());
    b
}

/// `_start` pushes an AAPCS64 frame record and calls `crash_fn`, which pushes a frame record and loads `0x10` (#475).
const SYMBOLICATED_FAULT_CODE: [u32; 8] = [
    0xA9BF_7BFD, // _start+0x0:   stp x29, x30, [sp, #-16]!
    0x9100_03FD, // _start+0x4:   mov x29, sp
    0x9400_0002, // _start+0x8:   bl crash_fn (+8 bytes -> 0x400088)
    0xD503_201F, // _start+0xc:   nop
    0xA9BF_7BFD, // crash_fn+0x0: stp x29, x30, [sp, #-16]!
    0x9100_03FD, // crash_fn+0x4: mov x29, sp
    0xD280_0201, // crash_fn+0x8: movz x1, #0x10
    0xF940_0020, // crash_fn+0xc: ldr x0, [x1] -> memory_fault at 0x400094
];

// Hand-assembled A64 words (the encodings are listed in docs/CONTRACT_V1.md).
const UDF_0: u32 = 0x0000_0000;
/// `ZERO {ZA}`: a valid FEAT_SME encoding that ounce-core does not decode yet.
const SME_ZERO: u32 = 0xC008_00FF;
const B_SELF: u32 = 0x1400_0000;
/// `movz x1,#0x10; ldr x0,[x1]`: a load from unmapped memory.
const LOAD_UNMAPPED: [u32; 2] = [0xD280_0201, 0xF940_0020];
// ---------------------------------------------------------------------------------------------------------------
// Running the binary

struct Outcome {
    /// Process exit status.
    status: i32,
    /// The `--report-json` file, if the run wrote one.
    report: Option<Value>,
    stderr: String,
}

fn finish(output: Output, report: &Path) -> Outcome {
    Outcome {
        status: output
            .status
            .code()
            .expect("the process ended by exit, not by a signal"),
        report: std::fs::read(report)
            .ok()
            .map(|b| serde_json::from_slice(&b).expect("the report is JSON")),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

/// `ounce-core <command> <program> <args...> --report-json=<tmp>` with extra environment variables.
fn run_program(tag: &str, command: &str, program: &Path, args: &[&str], env: &[(&str, &str)]) -> Outcome {
    let dir = scratch(tag);
    let report = dir.join("report.json");
    let mut cmd = Command::new(BIN);
    cmd.arg(command)
        .arg(program)
        .args(args)
        .arg(format!("--report-json={}", report.display()));
    for (k, v) in env {
        cmd.env(k, v);
    }
    let outcome = finish(cmd.output().unwrap(), &report);
    let _ = std::fs::remove_dir_all(&dir);
    outcome
}

/// Writes `bytes` to a scratch file and runs it with `command`.
fn run_bytes(tag: &str, command: &str, bytes: &[u8], args: &[&str], env: &[(&str, &str)]) -> Outcome {
    let dir = scratch(tag);
    let file = dir.join("prog.elf");
    std::fs::write(&file, bytes).unwrap();
    let outcome = run_program(tag, command, &file, args, env);
    let _ = std::fs::remove_dir_all(&dir);
    outcome
}

fn fixture(rel: &str) -> PathBuf {
    Path::new(ROOT).join(rel)
}

fn command(args: &[&str]) -> Output {
    Command::new(BIN).args(args).output().unwrap()
}

fn code(output: &Output) -> i32 {
    output.status.code().unwrap()
}

// ---------------------------------------------------------------------------------------------------------------
// Representative runs: every stop_kind a test can reach, on both entry points that write reports.

struct Case {
    name: &'static str,
    /// Process exit status the contract promises for this run.
    status: i32,
    /// `(stop_kind, exit_code)` the report must carry.
    stop: (&'static str, i64),
    outcome: Outcome,
}

fn cases() -> &'static [Case] {
    static CASES: OnceLock<Vec<Case>> = OnceLock::new();
    CASES.get_or_init(|| {
        let mut v = Vec::new();
        let mut add = |name, status, stop, outcome| {
            v.push(Case {
                name,
                status,
                stop,
                outcome,
            })
        };
        // run-elf: the guest's own status on a clean exit, 70..73 for engine stops.
        let elf_args = ["--deterministic"];
        let bin = |name: &str| fixture(&format!("tests/linux-elf/bin/{name}.elf"));
        add(
            "run-elf exit 42",
            42,
            ("clean_exit", 0),
            run_program("e42", "run-elf", &bin("exitcode"), &elf_args, &[]),
        );
        add(
            "run-elf unknown syscall",
            70,
            ("unhandled_svc", 14),
            run_program(
                "e70",
                "run-elf",
                &bin("badsyscall"),
                &["--deterministic", "--strict-syscalls"],
                &[],
            ),
        );
        add(
            "run-elf unmapped load",
            71,
            ("memory_fault", 11),
            run_bytes("e71a", "run-elf", &elf(&LOAD_UNMAPPED), &elf_args, &[]),
        );
        add(
            "run-elf symbolicated fault",
            71,
            ("memory_fault", 11),
            run_bytes(
                "e71sym",
                "run-elf",
                &elf_with_symtab(
                    &SYMBOLICATED_FAULT_CODE,
                    &[("_start", 0x40_0078, 16), ("crash_fn", 0x40_0088, 16)],
                ),
                &elf_args,
                &[],
            ),
        );
        add(
            "run-elf unimplemented insn",
            71,
            ("unimplemented_insn", 10),
            run_bytes("e71b", "run-elf", &elf(&[SME_ZERO]), &elf_args, &[]),
        );
        // UDF is architecturally UNDEFINED: with no handler the Linux guest dies of SIGILL (128 + 4).
        add(
            "run-elf udf",
            132,
            ("cpu_error", 12),
            run_bytes("e72b", "run-elf", &elf(&[UDF_0]), &elf_args, &[]),
        );
        add(
            "run-elf not an ELF",
            72,
            ("loader_error", 17),
            run_bytes("e72", "run-elf", b"not an elf", &elf_args, &[]),
        );
        add(
            "run-elf budget",
            73,
            ("budget_exhausted", 16),
            run_bytes("e73", "run-elf", &elf(&[B_SELF]), &["--max-insns=1000"], &[]),
        );
        v
    })
}

fn baseline(file: &str) -> Value {
    serde_json::from_slice(&std::fs::read(fixture(&format!("tests/contract/{file}"))).unwrap()).unwrap()
}

fn json_type(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "bool",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

/// Allowed JSON types per key, from a baseline object like `{"pc": ["null", "number"]}`.
fn allowed(spec: &Value) -> BTreeMap<String, BTreeSet<String>> {
    spec.as_object()
        .unwrap()
        .iter()
        .map(|(k, types)| {
            (
                k.clone(),
                types
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|t| t.as_str().unwrap().to_string())
                    .collect(),
            )
        })
        .collect()
}

/// Checks `docs` (labelled documents of one kind) against the baseline `spec`: exactly the same keys, every value of
/// a listed type, and every listed type seen somewhere, so the baseline cannot promise more than a run shows.
fn check_documents(what: &str, docs: &[(String, &Value)], spec: &Value, baseline_file: &str) {
    let allowed = allowed(spec);
    let mut seen: BTreeMap<&str, BTreeSet<&'static str>> = BTreeMap::new();
    for (label, doc) in docs {
        let object = doc
            .as_object()
            .unwrap_or_else(|| panic!("{what} [{label}] is not a JSON object: {doc}"));
        let keys: BTreeSet<&String> = object.keys().collect();
        let expected: BTreeSet<&String> = allowed.keys().collect();
        let missing: Vec<_> = expected.difference(&keys).collect();
        let extra: Vec<_> = keys.difference(&expected).collect();
        assert!(
            missing.is_empty(),
            "{what} [{label}] lost key(s) {missing:?}: removing or renaming a key breaks the additive-only contract (docs/CONTRACT_V1.md)"
        );
        assert!(
            extra.is_empty(),
            "{what} [{label}] has new key(s) {extra:?}: if this is intended, add them to tests/contract/{baseline_file} and the schema \
             doc in the same change (docs/CONTRACT_V1.md, 'Additive-only rule')"
        );
        for (key, value) in object {
            let t = json_type(value);
            assert!(
                allowed[key].contains(t),
                "{what} [{label}] key `{key}` is {t} ({value}); the contract allows {:?}: changing a type breaks it",
                allowed[key]
            );
            seen.entry(key.as_str()).or_default().insert(t);
        }
    }
    for (key, types) in &allowed {
        let observed: BTreeSet<String> = seen
            .get(key.as_str())
            .into_iter()
            .flatten()
            .map(|t| t.to_string())
            .collect();
        assert_eq!(
            &observed, types,
            "{what} key `{key}`: the representative runs produced {observed:?} but the baseline lists {types:?}; either a run no longer \
             reaches a case or the baseline promises a type nothing produces"
        );
    }
}

// ---------------------------------------------------------------------------------------------------------------
// ounce.run.v1

#[test]
fn run_v1_keys_and_json_types_are_pinned() {
    let mut base = baseline("run-v1-keys.json");
    // Only a run on Tier-4 gives the instruction-mix keys a number; without Tier-4 they can only be null.
    // A build without native-jit refuses --cpu=tier4 (like --cpu=native), so then there is no report to pin.
    let tier4 = cfg!(feature = "native-jit").then(|| {
        run_bytes("mix", "run-elf", &elf(&ELF_EXIT_0), &["--cpu=tier4"], &[])
            .report
            .expect("tier4 report")
    });
    if tier4.as_ref().is_none_or(|report| report["tier"] != "tier4") {
        for key in ["insns_native", "insns_fallback"] {
            base["keys"][key] = serde_json::json!(["null"]);
        }
    }
    let mut docs: Vec<(String, &Value)> = cases()
        .iter()
        .map(|c| {
            (
                c.name.to_string(),
                c.outcome
                    .report
                    .as_ref()
                    .unwrap_or_else(|| panic!("{}: no report written", c.name)),
            )
        })
        .collect();
    if let Some(tier4) = &tier4 {
        docs.push(("run-elf --cpu=tier4".to_string(), tier4));
    }
    check_documents("ounce.run.v1 report", &docs, &base["keys"], "run-v1-keys.json");
    for (label, doc) in &docs {
        assert_eq!(doc["schema"], base["schema"], "[{label}]");
        assert_eq!(doc["engine"], "ounce-core", "[{label}]");
        assert_eq!(doc["engine_version"], env!("CARGO_PKG_VERSION"), "[{label}]");
    }
}

#[test]
fn run_v1_exit_code_follows_stop_kind() {
    let base = baseline("run-v1-keys.json");
    let table = base["stop_kinds"].as_object().unwrap();
    let mut reached = BTreeSet::new();
    for c in cases() {
        let report = c.outcome.report.as_ref().unwrap();
        let (kind, exit_code) = (
            report["stop_kind"].as_str().unwrap(),
            report["exit_code"].as_i64().unwrap(),
        );
        assert_eq!((kind, exit_code), c.stop, "{}: {report}", c.name);
        assert_eq!(
            table[kind].as_i64(),
            Some(exit_code),
            "{}: `{kind}` must map to the baseline's exit_code",
            c.name
        );
        reached.insert(kind.to_string());
    }
    let unreachable: BTreeSet<String> = base["stop_kinds_not_reachable_in_tests"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    let all: BTreeSet<String> = table.keys().cloned().collect();
    assert_eq!(
        reached.union(&unreachable).cloned().collect::<BTreeSet<_>>(),
        all,
        "every stop_kind is either tested or listed as not reachable"
    );
    assert!(
        reached.is_disjoint(&unreachable),
        "a stop_kind listed as not reachable was reached: update the baseline"
    );
    // The exit codes the contract names: 0 and 10..=17.
    let codes: BTreeSet<i64> = table.values().map(|v| v.as_i64().unwrap()).collect();
    assert_eq!(codes, [0, 10, 11, 12, 13, 14, 15, 16, 17].into_iter().collect());
}

#[test]
fn run_v1_stop_details_follow_the_stop() {
    let by_name = |name: &str| {
        cases()
            .iter()
            .find(|c| c.name == name)
            .unwrap()
            .outcome
            .report
            .as_ref()
            .unwrap()
    };
    assert_eq!(by_name("run-elf exit 42")["guest_exit_status"], 42);
    assert_eq!(
        by_name("run-elf exit 42")["exit_code"],
        0,
        "exit_code is how the engine stopped; the guest's own status is separate"
    );
    assert_eq!(by_name("run-elf unknown syscall")["svc_id"], 280);
    assert!(by_name("run-elf unknown syscall")["guest_exit_status"].is_null());
    assert!(by_name("run-elf not an ELF")["message"].is_string());
    let sym = by_name("run-elf symbolicated fault");
    assert_eq!(sym["fault_addr"], 0x10);
    assert_eq!(sym["fault_symbol"], "crash_fn+0xc");
    assert!(
        sym["backtrace"]
            .as_str()
            .is_some_and(|bt| bt.contains("crash_fn+0xc") && bt.contains("_start+0x8")),
        "expected symbolicated FP backtrace, got {:?}",
        sym["backtrace"]
    );
    assert!(
        sym["message"].as_str().is_some_and(|m| m.contains("crash_fn+0xc")),
        "expected symbol in fault message, got {:?}",
        sym["message"]
    );
    assert!(by_name("run-elf exit 42")["fault_symbol"].is_null());
    assert!(by_name("run-elf exit 42")["backtrace"].is_null());
}

// ---------------------------------------------------------------------------------------------------------------
// Process exit statuses

#[test]
fn run_elf_process_exit_statuses() {
    for c in cases() {
        assert_eq!(c.outcome.status, c.status, "{}: stderr: {}", c.name, c.outcome.stderr);
    }
}

#[test]
fn run_elf_unknown_syscall_returns_enosys_unless_strict() {
    let program = fixture("tests/linux-elf/bin/badsyscall.elf");
    let o = run_program("enosys", "run-elf", &program, &["--deterministic"], &[]);
    assert_eq!(o.status, 0, "{}", o.stderr);
    let report = o.report.expect("report");
    assert_eq!(report["stop_kind"], "clean_exit");
    assert_eq!(report["svc_id"], Value::Null);
    let notes: Vec<&str> = o.stderr.lines().filter(|l| l.contains("syscall 280")).collect();
    assert_eq!(
        notes,
        ["[run-elf] unimplemented Linux syscall 280 (bpf): returning -ENOSYS"]
    );

    let o = run_program("strict", "run-elf", &program, &["--strict-syscalls"], &[]);
    assert_eq!(o.status, 70, "{}", o.stderr);
    let report = o.report.expect("report");
    assert_eq!(report["stop_kind"], "unhandled_svc");
    assert_eq!(report["svc_id"], 280);
}

#[test]
fn run_elf_usage_errors_are_status_2() {
    assert_eq!(code(&command(&["run-elf"])), 2, "no ELF named");
    assert_eq!(code(&command(&["run-elf", "--no-such-flag"])), 2, "unknown option");
    assert_eq!(
        code(&command(&["run-elf", "x.elf", "--max-insns=abc"])),
        2,
        "bad --max-insns"
    );
}

#[test]
fn trace_diff_exit_statuses_are_0_1_2() {
    let (traces, _) = recorded_traces("status");
    let (a, b) = (&traces[0], &traces[1]);
    assert_eq!(
        code(&command(&["trace-diff", a.to_str().unwrap(), a.to_str().unwrap()])),
        0,
        "no divergence"
    );
    assert_eq!(
        code(&command(&["trace-diff", a.to_str().unwrap(), b.to_str().unwrap()])),
        1,
        "divergence"
    );
    assert_eq!(
        code(&command(&[
            "trace-diff",
            a.to_str().unwrap(),
            "/nonexistent/ounce_contract.json"
        ])),
        2,
        "unreadable input"
    );
    assert_eq!(code(&command(&["trace-diff"])), 2, "missing arguments");
}

#[test]
fn diverge_exit_statuses_that_need_no_compiler_are_status_2() {
    assert_eq!(code(&command(&["diverge"])), 2, "no program named");
    assert_eq!(
        code(&command(&["diverge", "/nonexistent/ounce_contract.elf"])),
        2,
        "not a file"
    );
}

// ---------------------------------------------------------------------------------------------------------------
// Flags: --timeout --json

#[test]
fn ui_timeout_takes_seconds_and_diverge_json_takes_a_path() {
    let bad = command(&["ui", "--timeout", "abc"]);
    assert_eq!(
        (
            code(&bad),
            String::from_utf8_lossy(&bad.stderr).contains("--timeout must be seconds")
        ),
        (2, true)
    );
    let none = command(&["ui", "--timeout"]);
    assert_eq!(
        (
            code(&none),
            String::from_utf8_lossy(&none.stderr).contains("--timeout needs a value")
        ),
        (2, true)
    );
    let json = command(&["diverge", "--json"]);
    assert_eq!(
        (
            code(&json),
            String::from_utf8_lossy(&json.stderr).contains("--json needs a path")
        ),
        (2, true)
    );
}

// ---------------------------------------------------------------------------------------------------------------
// ounce.trace.v1

/// Two traces of the same tiny program that differ in the opcode of step 1, written by the real binary and then
/// edited, so `trace-diff` has something to find. Returns the two paths and the scratch directory.
fn recorded_traces(tag: &str) -> (Vec<PathBuf>, PathBuf) {
    let dir = scratch(tag);
    let program = dir.join("p.elf");
    std::fs::write(&program, elf(&[0xD503_201F, LOAD_UNMAPPED[0], LOAD_UNMAPPED[1]])).unwrap(); // nop first
    let (a, b) = (dir.join("a.json"), dir.join("b.json"));
    let out = Command::new(BIN)
        .args(["run-elf", program.to_str().unwrap(), "--deterministic"])
        .env("OUNCE_TRACE_SUMMARY", &a)
        .env("OUNCE_TRACE_STEPS", "1024") // do not inherit the caller's limit
        .output()
        .unwrap();
    assert_eq!(
        code(&out),
        71,
        "the program faults on purpose; the trace is written on every stop"
    );
    let mut edited: Value = serde_json::from_slice(&std::fs::read(&a).unwrap()).unwrap();
    edited["steps"][1]["opcode"] = Value::String("0xd503201f".into());
    std::fs::write(&b, serde_json::to_vec(&edited).unwrap()).unwrap();
    (vec![a, b], dir)
}

#[test]
fn trace_v1_keys_and_json_types_are_pinned() {
    let base = baseline("trace-v1-keys.json");
    let (traces, dir) = recorded_traces("keys");
    let (a, b) = (&traces[0], &traces[1]);
    let trace: Value = serde_json::from_slice(&std::fs::read(a).unwrap()).unwrap();
    assert_eq!(trace["schema"], base["schema"]);
    assert_eq!(trace["kind"], "trace");
    check_documents(
        "ounce.trace.v1 trace",
        &[("trace".to_string(), &trace)],
        &base["trace"],
        "trace-v1-keys.json",
    );
    let steps: Vec<(String, &Value)> = trace["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| (format!("step {}", s["i"]), s))
        .collect();
    check_documents("ounce.trace.v1 step", &steps, &base["step"], "trace-v1-keys.json");

    let (matched, differ, reg_trace, reg_differ) = (
        dir.join("match.json"),
        dir.join("differ.json"),
        dir.join("reg.json"),
        dir.join("reg_differ.json"),
    );
    assert_eq!(
        code(&command(&[
            "trace-diff",
            a.to_str().unwrap(),
            a.to_str().unwrap(),
            "--json",
            matched.to_str().unwrap()
        ])),
        0
    );
    assert_eq!(
        code(&command(&[
            "trace-diff",
            a.to_str().unwrap(),
            b.to_str().unwrap(),
            "--json",
            differ.to_str().unwrap()
        ])),
        1
    );
    let read = |p: &Path| -> Value { serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap() };
    // A register divergence fills `name`: x1 differs at step 1.
    let mut edited = trace.clone();
    edited["steps"][1]["regs"]["x1"] = Value::String("0x0000000000000011".into());
    std::fs::write(&reg_trace, serde_json::to_vec(&edited).unwrap()).unwrap();
    assert_eq!(
        code(&command(&[
            "trace-diff",
            a.to_str().unwrap(),
            reg_trace.to_str().unwrap(),
            "--json",
            reg_differ.to_str().unwrap()
        ])),
        1
    );
    let (m, d, r) = (read(&matched), read(&differ), read(&reg_differ));
    assert_eq!(
        (r["field"].as_str(), r["name"].as_str(), r["actual"].as_str()),
        (Some("register"), Some("x1"), Some("0x0000000000000011"))
    );
    assert_eq!(
        (m["kind"].as_str(), d["kind"].as_str()),
        (Some("divergence"), Some("divergence"))
    );
    assert_eq!((m["match"].as_bool(), d["match"].as_bool()), (Some(true), Some(false)));
    assert_eq!((d["step"].as_u64(), d["field"].as_str()), (Some(1), Some("opcode")));
    check_documents(
        "ounce.trace.v1 divergence",
        &[
            ("match".to_string(), &m),
            ("divergence".to_string(), &d),
            ("register".to_string(), &r),
        ],
        &base["divergence"],
        "trace-v1-keys.json",
    );
    let window: Vec<(String, &Value)> = d["window"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| (format!("window {}", w["i"]), w))
        .collect();
    assert!(!window.is_empty(), "the divergence at step 1 has step 0 in its window");
    check_documents(
        "ounce.trace.v1 window entry",
        &window,
        &base["window_entry"],
        "trace-v1-keys.json",
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn trace_v1_numbers_are_hex_strings_and_counts_are_integers() {
    let (traces, dir) = recorded_traces("hex");
    let trace: Value = serde_json::from_slice(&std::fs::read(&traces[0]).unwrap()).unwrap();
    let first = &trace["steps"][0];
    assert_eq!(first["pc"], "0x0000000000400078", "pc is 16 hex digits");
    assert_eq!(
        first["opcode"].as_str().map(str::len),
        Some(10),
        "opcode is 0x + 8 hex digits"
    );
    assert_eq!(trace["steps"][1]["regs"]["x1"], "0x0000000000000010");
    assert_eq!(
        (
            trace["steps_executed"].as_u64(),
            trace["steps_recorded"].as_u64(),
            trace["truncated"].as_bool()
        ),
        (Some(2), Some(2), Some(false))
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn report_json_dash_emits_pure_json_to_stdout() {
    let bin = fixture("tests/linux-elf/bin/exitcode.elf");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_ounce-core"))
        .args([
            "run-elf",
            bin.to_str().unwrap(),
            "--deterministic",
            "--report-json=-",
            "--",
            "--guest-flag",
            "-v",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(42));
    let stdout = String::from_utf8(out.stdout).unwrap();
    let parsed: Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("expected pure JSON on stdout, got error {e}: {stdout:?}"));
    assert_eq!(parsed["schema"], "ounce.run.v1");
    assert_eq!(parsed["stop_kind"], "clean_exit");
    assert_eq!(parsed["guest_exit_status"], 42);
}

/// Runs `ounce-core <args>` and requires stdout to be exactly one `ounce.run.v1` JSON document, with the
/// guest's own output (`needle`) visible on stderr instead.
fn assert_pure_json_stdout(args: &[&str], envs: &[(&str, &str)], needle: &str) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_ounce-core"))
        .args(args)
        .envs(envs.iter().copied())
        .output()
        .unwrap();
    let stdout = String::from_utf8(out.stdout).unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    let parsed: Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("stdout must be only the JSON report ({args:?}, {envs:?}): {e}: {stdout:?}"));
    assert_eq!(parsed["schema"], "ounce.run.v1");
    assert_eq!(parsed["stop_kind"], "clean_exit");
    assert!(
        stderr.contains(needle),
        "guest output must stay visible on stderr: {stderr:?}"
    );
}

#[test]
fn report_json_dash_keeps_guest_output_off_stdout() {
    let elf = fixture("tests/linux-elf/bin/hello.elf");
    let elf = elf.to_str().unwrap();
    // run-elf: the guest writes to fd 1 (a flag and the environment variable both select stdout).
    assert_pure_json_stdout(&["run-elf", elf, "--report-json=-"], &[], "hello from aarch64 linux");
    assert_pure_json_stdout(
        &["run-elf", elf],
        &[("OUNCE_REPORT_JSON", "-")],
        "hello from aarch64 linux",
    );
}

#[test]
fn report_json_file_leaves_guest_output_on_stdout() {
    let elf = fixture("tests/linux-elf/bin/hello.elf");
    let path = std::env::temp_dir().join(format!("ounce-report-file-{}.json", std::process::id()));
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_ounce-core"))
        .args([
            "run-elf",
            elf.to_str().unwrap(),
            &format!("--report-json={}", path.display()),
        ])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8(out.stdout).unwrap(), "hello from aarch64 linux\n");
    let report: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(report["schema"], "ounce.run.v1");
    let _ = std::fs::remove_file(&path);
}

// ---------------------------------------------------------------------------------------------------------------
// Engine selection: one name parser everywhere, and a requested engine that cannot run is never silent.

const ELF_EXIT_0: [u32; 3] = [0xD280_0BA8, 0xD280_0000, 0xD400_0001]; // movz x8,#93; movz x0,#0; svc #0

/// Runs `run-elf` with `--cpu=<value>` (deterministic) and returns the outcome under its command name.
fn run_both_with_cpu(tag: &str, value: &str) -> [(&'static str, Outcome); 1] {
    let flag = format!("--cpu={value}");
    [(
        "run-elf",
        run_bytes(
            &format!("{tag}e"),
            "run-elf",
            &elf(&ELF_EXIT_0),
            &["--deterministic", &flag],
            &[],
        ),
    )]
}

#[test]
fn unknown_engine_name_is_a_usage_error_everywhere() {
    for (cmd, out) in run_both_with_cpu("badcpu", "bogus") {
        assert_eq!(out.status, 2, "{cmd} --cpu=bogus must be a usage error: {}", out.stderr);
        assert!(out.report.is_none(), "{cmd}: nothing ran, so there is no report");
        for name in ["interpreter", "tier3", "tier4", "native"] {
            assert!(out.stderr.contains(name), "{cmd}: error lists '{name}': {}", out.stderr);
        }
    }
    // OUNCE_CPU takes the same parser.
    let dir = scratch("badcpu_run");
    let file = dir.join("p.elf");
    std::fs::write(&file, elf(&ELF_EXIT_0)).unwrap();
    let out = Command::new(BIN)
        .args(["run-elf", file.to_str().unwrap()])
        .env("OUNCE_CPU", "bogus")
        .output()
        .unwrap();
    assert_eq!(
        code(&out),
        2,
        "OUNCE_CPU=bogus: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    // The block-engine commands that name engines reject the same unknown values.
    let out = command(&["fuzz-replay", "--engine", "bogus", "-"]);
    assert_eq!(code(&out), 2, "fuzz-replay --engine bogus");
    assert!(String::from_utf8_lossy(&out.stderr).contains("tier3"));
    let out = command(&["diverge", file.to_str().unwrap(), "--engine", "bogus"]);
    assert_eq!(code(&out), 2, "diverge --engine bogus");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn engine_names_and_aliases_are_the_same_for_run_run_elf_and_fuzz_replay() {
    for (value, tier) in [
        ("interp", "interpreter"),
        ("Interpreter", "interpreter"),
        ("tier1", "interpreter"),
        ("3", "tier3"),
    ] {
        for (cmd, out) in run_both_with_cpu("alias", value) {
            assert_eq!(out.status, 0, "{cmd} --cpu={value}: {}", out.stderr);
            let report = out.report.expect("report");
            assert_eq!(report["tier"], tier, "{cmd} --cpu={value}");
            assert_eq!(report["silent_fallback"], false, "{cmd} --cpu={value}");
        }
    }
    let dir = scratch("alias_fuzz");
    let trace = dir.join("t.trace");
    std::fs::write(&trace, "U 00000000\n").unwrap();
    for args in [
        vec!["--engine", "interp"],
        vec!["--engine", "interpreter"],
        vec!["--cpu=interp"],
        vec!["--cpu=tier3"],
    ] {
        let out = Command::new(BIN)
            .arg("fuzz-replay")
            .args(&args)
            .arg(&trace)
            .output()
            .unwrap();
        assert_ne!(
            code(&out),
            2,
            "fuzz-replay {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let out = command(&["fuzz-replay", "--cpu=native", trace.to_str().unwrap()]);
    assert_eq!(code(&out), 2, "native is not a block engine");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A requested engine that did not run: stderr says so, `tier` names what ran, `silent_fallback` is true.
#[cfg(feature = "native-jit")]
fn assert_visible_fallback(cmd: &str, out: &Outcome, requested: &str, expected_ran: &str) {
    assert_eq!(
        out.status, 0,
        "{cmd}: the program itself exited cleanly: {}",
        out.stderr
    );
    let report = out.report.as_ref().expect("report");
    assert_eq!(report["tier"], expected_ran, "{cmd}: tier says what ran");
    assert_eq!(report["silent_fallback"], true, "{cmd}: silent_fallback is true");
    assert!(
        out.stderr.contains("[Tier-4]") || out.stderr.contains("[CPU]"),
        "{cmd} --cpu={requested}: a one-line stderr warning is printed: {}",
        out.stderr
    );
}

#[cfg(not(feature = "native-jit"))]
#[test]
fn tier4_without_native_jit_is_refused() {
    for (cmd, out) in run_both_with_cpu("t4", "tier4") {
        assert_eq!(out.status, 2, "{cmd}: {}", out.stderr);
        assert!(out.report.is_none(), "{cmd}: a refused request writes no report");
        assert!(
            out.stderr.contains("--features native-jit"),
            "{cmd}: names the rebuild command: {}",
            out.stderr
        );
    }
}

#[cfg(feature = "native-jit")]
#[test]
fn tier4_report_matches_what_ran() {
    for (cmd, out) in run_both_with_cpu("t4", "tier4") {
        let report = out.report.as_ref().expect("report");
        let ran = report["tier"].as_str().unwrap();
        assert_eq!(report["silent_fallback"], ran != "tier4", "{cmd}");
        if ran != "tier4" {
            assert_visible_fallback(cmd, &out, "tier4", ran);
        }
    }
}

#[test]
fn run_without_cpu_flag_executes_on_tier3() {
    // The "[run-elf] engine=<name>" line names the engine that executes the guest; the report's `tier` must agree.
    let dir = scratch("default_tier3");
    let (file, report) = (dir.join("p.elf"), dir.join("r.json"));
    std::fs::write(&file, elf(&ELF_EXIT_0)).unwrap();
    let out = command(&[
        "run-elf",
        file.to_str().unwrap(),
        &format!("--report-json={}", report.display()),
    ]);
    assert_eq!(code(&out), 0, "{}", String::from_utf8_lossy(&out.stderr));
    let text = String::from_utf8_lossy(&out.stderr);
    assert!(
        text.contains("[run-elf] engine=Tier-3"),
        "run-elf with no --cpu must run Tier-3: {text}"
    );
    let doc: Value = serde_json::from_slice(&std::fs::read(&report).unwrap()).unwrap();
    assert_eq!(
        (doc["tier"].as_str(), doc["silent_fallback"].as_bool()),
        (Some("tier3"), Some(false))
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn block_engine_unimplemented_instruction_stop_matches_the_interpreter() {
    // `ZERO {ZA}` is a valid encoding ounce-core does not decode. Every engine must stop the same way: `unimplemented_insn`,
    // exit code 10, the opcode and the faulting pc filled in.
    let stops: Vec<_> = ["interpreter", "tier3", "tier4"]
        .into_iter()
        .filter(|cpu| *cpu != "tier4" || cfg!(feature = "native-jit"))
        .map(|cpu| {
            let flag = format!("--cpu={cpu}");
            let out = run_bytes(
                "rmif_engines",
                "run-elf",
                &elf(&[SME_ZERO]),
                &["--deterministic", &flag],
                &[],
            );
            let report = out.report.clone().expect("report");
            (cpu, out.status, report)
        })
        .collect();
    for (cpu, status, report) in &stops {
        assert_eq!(report["stop_kind"], "unimplemented_insn", "--cpu={cpu}: {report}");
        assert_eq!(report["exit_code"], 10, "--cpu={cpu}");
        assert_eq!(
            *status, stops[0].1,
            "--cpu={cpu}: same process status as the interpreter"
        );
        assert_eq!(report["opcode"], SME_ZERO, "--cpu={cpu}: opcode is filled in");
        assert_eq!(
            report["pc"], stops[0].2["pc"],
            "--cpu={cpu}: same faulting pc as the interpreter"
        );
        assert_eq!(report["insns_executed"], stops[0].2["insns_executed"], "--cpu={cpu}");
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Stage 2: core run-elf CLI flags & --report-json spellings (#481)

#[test]
fn stage2_run_elf_report_json_spellings_are_accepted() {
    let dir = scratch("stage2_report_spellings");
    let elf_path = dir.join("exit0.elf");
    std::fs::write(&elf_path, elf(&ELF_EXIT_0)).unwrap();

    // 1. --report-json=<path>
    let r1 = dir.join("r1.json");
    let flag1 = format!("--report-json={}", r1.display());
    let out1 = command(&["run-elf", elf_path.to_str().unwrap(), &flag1]);
    assert_eq!(code(&out1), 0, "{}", String::from_utf8_lossy(&out1.stderr));
    let d1: Value = serde_json::from_slice(&std::fs::read(&r1).unwrap()).unwrap();
    assert_eq!(
        (d1["schema"].as_str(), d1["stop_kind"].as_str()),
        (Some("ounce.run.v1"), Some("clean_exit"))
    );

    // 2. --report-json <path>
    let r2 = dir.join("r2.json");
    let out2 = command(&[
        "run-elf",
        elf_path.to_str().unwrap(),
        "--report-json",
        r2.to_str().unwrap(),
    ]);
    assert_eq!(code(&out2), 0, "{}", String::from_utf8_lossy(&out2.stderr));
    let d2: Value = serde_json::from_slice(&std::fs::read(&r2).unwrap()).unwrap();
    assert_eq!(
        (d2["schema"].as_str(), d2["stop_kind"].as_str()),
        (Some("ounce.run.v1"), Some("clean_exit"))
    );

    // 3. OUNCE_REPORT_JSON=<path>
    let r3 = dir.join("r3.json");
    let out3 = Command::new(BIN)
        .args(["run-elf", elf_path.to_str().unwrap()])
        .env("OUNCE_REPORT_JSON", &r3)
        .output()
        .unwrap();
    assert_eq!(code(&out3), 0, "{}", String::from_utf8_lossy(&out3.stderr));
    let d3: Value = serde_json::from_slice(&std::fs::read(&r3).unwrap()).unwrap();
    assert_eq!(
        (d3["schema"].as_str(), d3["stop_kind"].as_str()),
        (Some("ounce.run.v1"), Some("clean_exit"))
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stage2_run_elf_core_cli_flags_behave_as_specified() {
    let dir = scratch("stage2_core_flags");
    let root_dir = dir.join("root");
    std::fs::create_dir_all(&root_dir).unwrap();
    let stdin_file = dir.join("stdin.txt");
    std::fs::write(&stdin_file, b"hello\n").unwrap();

    // --cpu=interpreter / --cpu=tier3 + --deterministic + --root=<dir> + --stdin=<file>
    for (cpu, expected_tier) in [("interpreter", "interpreter"), ("tier3", "tier3")] {
        let out = run_bytes(
            "stage2_flags",
            "run-elf",
            &elf(&ELF_EXIT_0),
            &[
                &format!("--cpu={cpu}"),
                "--deterministic",
                &format!("--root={}", root_dir.display()),
                &format!("--stdin={}", stdin_file.display()),
            ],
            &[],
        );
        assert_eq!(out.status, 0);
        let report = out.report.expect("report");
        assert_eq!(report["tier"], expected_tier);
        assert_eq!(report["stop_kind"], "clean_exit");
    }

    // --stdin (reads host stdin / empty when closed)
    let out_stdin = run_bytes("stage2_stdin_flag", "run-elf", &elf(&ELF_EXIT_0), &["--stdin"], &[]);
    assert_eq!(out_stdin.status, 0);
    assert_eq!(out_stdin.report.unwrap()["stop_kind"], "clean_exit");

    // --max-insns=<N> on an infinite loop (`b .` = 0x1400_0000) stops with budget_exhausted (exit_code 16, status 73)
    let out_budget = run_bytes(
        "stage2_max_insns",
        "run-elf",
        &elf(&[0x1400_0000]),
        &["--max-insns=5"],
        &[],
    );
    assert_eq!(out_budget.status, 73);
    let budget_report = out_budget.report.expect("report");
    assert_eq!(budget_report["stop_kind"], "budget_exhausted");
    assert_eq!(budget_report["exit_code"], 16);
    assert!(budget_report["insns_executed"].as_u64().unwrap() <= 5);

    // Bad --max-insns or missing --stdin file is usage status 2
    let bad_insns = command(&["run-elf", "--max-insns=nope", "unused.elf"]);
    assert_eq!(code(&bad_insns), 2);
    let elf_path = dir.join("exit0.elf");
    std::fs::write(&elf_path, elf(&ELF_EXIT_0)).unwrap();
    let bad_stdin = command(&[
        "run-elf",
        &format!("--stdin={}", dir.join("does_not_exist.txt").display()),
        elf_path.to_str().unwrap(),
    ]);
    assert_eq!(code(&bad_stdin), 2);

    let _ = std::fs::remove_dir_all(&dir);
}
