//! `run-elf --cpu=native` (stage 4 of the ounce-nce port). The refusals run on every host. The tests that run guest
//! code on the host CPU need the `nce` feature on an AArch64 Linux machine; the arm CI job is the only place they run.
//! Their reference is the interpreter on the same program, not hardware.

use serde_json::Value;
use std::io::Write;
use std::process::{Command, Output, Stdio};

fn bin(name: &str) -> String {
    format!("{}/tests/linux-elf/bin/{name}.elf", env!("CARGO_MANIFEST_DIR"))
}

fn tmp(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("ounce_native_cli_{}_{name}", std::process::id()))
}

fn run_with(args: &[&str], env: &[(&str, &str)], stdin: &[u8]) -> (Output, Option<Value>) {
    static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let report = tmp(&format!(
        "report{}.json",
        CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_file(&report);
    let mut child = Command::new(env!("CARGO_BIN_EXE_ounce-core"))
        .arg("run-elf")
        .arg(format!("--report-json={}", report.display()))
        .args(args)
        .envs(env.iter().copied())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(stdin).unwrap();
    let out = child.wait_with_output().unwrap();
    let json = std::fs::read(&report).ok().map(|b| serde_json::from_slice(&b).unwrap());
    let _ = std::fs::remove_file(&report);
    (out, json)
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn native_with_an_option_it_does_not_support_is_a_usage_error_naming_the_option() {
    let hello = bin("hello");
    type Case<'a> = (&'a [&'a str], &'a [(&'a str, &'a str)], &'a str);
    let cases: [Case; 8] = [
        (&["--cpu=native", "--root=/tmp"], &[], "--root"),
        (&["--cpu=native", "--deterministic"], &[], "--deterministic"),
        (&["--cpu=native", "--max-insns=100"], &[], "--max-insns"),
        (&["--cpu=native", "--trace-syscalls"], &[], "--trace-syscalls"),
        (&["--cpu=native", "--dump-regs"], &[], "--dump-regs"),
        (&["--cpu=native", "--seed=1"], &[], "--seed"),
        (
            &["--cpu=native"],
            &[("OUNCE_TRACE_SUMMARY", "/tmp/never-written.json")],
            "OUNCE_TRACE_SUMMARY",
        ),
        (&["--deterministic"], &[("OUNCE_CPU", "native")], "--deterministic"),
    ];
    for (args, env, flag) in cases {
        let mut all = vec![hello.as_str()];
        all.extend_from_slice(args);
        let (out, _) = run_with(&all, env, b"");
        let err = stderr(&out);
        assert_eq!(out.status.code(), Some(2), "{args:?} {env:?}: {err}");
        assert!(
            err.contains(&format!("--cpu=native does not support {flag}")),
            "{args:?} {env:?}: {err}"
        );
        assert!(out.stdout.is_empty(), "{args:?}: nothing ran");
    }
}

/// Without the `nce` feature, or off AArch64 Linux, a native request stops with exit 72. It does not run on the
/// interpreter: stdout stays empty and the report says tier `nce`, `loader_error`, no fallback.
#[cfg(not(all(
    feature = "nce",
    target_arch = "aarch64",
    any(target_os = "linux", target_os = "macos")
)))]
#[test]
fn native_that_cannot_run_here_exits_72_and_never_runs_another_engine() {
    let hello = bin("hello");
    for (args, env) in [
        (vec![hello.as_str(), "--cpu=native"], vec![]),
        (vec![hello.as_str()], vec![("OUNCE_CPU", "native")]),
    ] {
        let (out, json) = run_with(&args, &env, b"");
        let err = stderr(&out);
        assert_eq!(out.status.code(), Some(72), "{err}");
        assert!(out.stdout.is_empty(), "the guest must not have run");
        let expected = if cfg!(feature = "nce") {
            "--cpu=native runs only on AArch64 Linux and macOS hosts (this host: "
        } else {
            "--cpu=native needs a build with --features nce"
        };
        assert!(err.contains(expected), "{err}");
        let json = json.expect("a report is written");
        assert_eq!(json["tier"], "nce");
        assert_eq!(json["stop_kind"], "loader_error");
        assert_eq!(json["silent_fallback"], false);
        assert_eq!(json["insns_counted"], false);
        assert_eq!(json["guest_exit_status"], Value::Null);
    }
}

/// `read(0, sp, 4)` then `write(1, sp, n)` then `exit(5)`, as one executable segment.
fn echo_stdin_elf() -> Vec<u8> {
    echo_stdin_elf_with_type(2, 0x40_0000)
}

#[cfg(all(
    feature = "nce",
    target_arch = "aarch64",
    any(target_os = "linux", target_os = "macos")
))]
fn pie_echo_stdin_elf() -> Vec<u8> {
    echo_stdin_elf_with_type(3, 0)
}

fn echo_stdin_elf_with_type(e_type: u16, base: u64) -> Vec<u8> {
    let code: [u32; 14] = [
        0xD10043FF, // sub sp, sp, #16
        0xD2800000, // mov x0, #0
        0x910003E1, // mov x1, sp
        0xD2800082, // mov x2, #4
        0xD28007E8, // mov x8, #63 (read)
        0xD4000001, // svc #0
        0xAA0003E2, // mov x2, x0
        0xD2800020, // mov x0, #1
        0x910003E1, // mov x1, sp
        0xD2800808, // mov x8, #64 (write)
        0xD4000001, // svc #0
        0xD28000A0, // mov x0, #5
        0xD2800BA8, // mov x8, #93 (exit)
        0xD4000001, // svc #0
    ];
    let text: Vec<u8> = code.iter().flat_map(|w| w.to_le_bytes()).collect();
    let total = (0x78 + text.len()) as u64;
    let mut b = vec![0x7f, b'E', b'L', b'F', 2, 1, 1, 0];
    b.extend_from_slice(&[0u8; 8]);
    b.extend_from_slice(&e_type.to_le_bytes());
    b.extend_from_slice(&183u16.to_le_bytes()); // EM_AARCH64
    b.extend_from_slice(&1u32.to_le_bytes());
    b.extend_from_slice(&(base + 0x78).to_le_bytes()); // entry
    b.extend_from_slice(&64u64.to_le_bytes()); // phoff
    b.extend_from_slice(&0u64.to_le_bytes()); // shoff
    b.extend_from_slice(&0u32.to_le_bytes()); // flags
    for v in [64u16, 56, 1, 0, 0, 0] {
        b.extend_from_slice(&v.to_le_bytes()); // ehsize, phentsize, phnum, shentsize, shnum, shstrndx
    }
    b.extend_from_slice(&1u32.to_le_bytes()); // PT_LOAD
    b.extend_from_slice(&5u32.to_le_bytes()); // R+X
    for v in [0u64, base, base, total, total, 0x1000] {
        b.extend_from_slice(&v.to_le_bytes()); // offset, vaddr, paddr, filesz, memsz, align
    }
    b.extend_from_slice(&text);
    b
}

/// Runs on every host: the probe program itself does what the native test below expects of it.
#[test]
fn the_stdin_probe_echoes_stdin_on_the_interpreter() {
    let elf = tmp("echo_interp.elf");
    std::fs::write(&elf, echo_stdin_elf()).unwrap();
    let (out, _) = run_with(&[elf.to_str().unwrap(), "--cpu=interpreter", "--stdin"], &[], b"ping!");
    std::fs::remove_file(&elf).unwrap();
    assert_eq!(out.stdout, b"ping", "{}", stderr(&out));
    assert_eq!(out.status.code(), Some(5));
}

#[cfg(all(feature = "nce", target_arch = "aarch64", target_os = "linux"))]
mod on_the_host_cpu {
    use super::*;

    fn pair(program: &str, extra: &[&str], stdin: &[u8]) -> ((Output, Value), (Output, Value)) {
        let mut native_args = vec![program, "--cpu=native"];
        native_args.extend_from_slice(extra);
        let mut interp_args = vec![program, "--cpu=interpreter"];
        interp_args.extend_from_slice(extra);
        let (n, nj) = run_with(&native_args, &[], stdin);
        let (i, ij) = run_with(&interp_args, &[], stdin);
        ((n, nj.expect("native report")), (i, ij.expect("interpreter report")))
    }

    fn assert_same_result(program: &str, extra: &[&str], stdin: &[u8]) -> (Output, Value) {
        let ((n, nj), (i, ij)) = pair(program, extra, stdin);
        let err = stderr(&n);
        assert_eq!(n.stdout, i.stdout, "stdout differs from the interpreter: {err}");
        assert_eq!(n.status.code(), i.status.code(), "exit status differs: {err}");
        assert_eq!(nj["tier"], "nce", "{nj}");
        assert_eq!(ij["tier"], "interpreter", "{ij}");
        assert_eq!(nj["silent_fallback"], false, "{nj}");
        assert_eq!(nj["stop_kind"], ij["stop_kind"], "{nj} / {ij}");
        assert_eq!(nj["guest_exit_status"], ij["guest_exit_status"], "{nj} / {ij}");
        assert_eq!(
            (nj["insns_counted"].clone(), ij["insns_counted"].clone()),
            (false.into(), true.into())
        );
        assert_eq!(nj["insns_executed"], 0);
        assert!(err.contains("engine=Native instructions=n/a syscalls="), "{err}");
        (n, nj)
    }

    #[test]
    fn hello_matches_the_interpreter() {
        let (out, _) = assert_same_result(&bin("hello"), &[], b"");
        assert!(!out.stdout.is_empty());
    }

    #[test]
    fn exitcode_matches_the_interpreter() {
        let (out, json) = assert_same_result(&bin("exitcode"), &[], b"");
        assert_eq!(out.status.code(), Some(42));
        assert_eq!(json["guest_exit_status"], 42);
    }

    #[test]
    fn guest_arguments_match_the_interpreter() {
        let (out, _) = assert_same_result(&bin("args"), &["--", "one", "two"], b"");
        assert!(String::from_utf8_lossy(&out.stdout).contains("argv: two"));
    }

    #[test]
    fn stdin_reaches_the_guest() {
        let elf = tmp("echo_native.elf");
        std::fs::write(&elf, echo_stdin_elf()).unwrap();
        let (out, _) = assert_same_result(elf.to_str().unwrap(), &["--stdin"], b"ping!");
        std::fs::remove_file(&elf).unwrap();
        assert_eq!(out.stdout, b"ping");
        assert_eq!(out.status.code(), Some(5));
    }

    #[test]
    fn unsupported_getrusage_who_matches_linux_on_native_arm64() {
        let program = bin("getrusage_invalid_who");
        let host = Command::new(&program).output().unwrap();
        assert_eq!(host.status.code(), Some(0), "{}", stderr(&host));
        assert_eq!(host.stdout, b"getrusage(who=-3): errno=22\n");

        let (emulated, _) = run_with(&[&program, "--cpu=interpreter"], &[], b"");
        assert_eq!(emulated.status.code(), Some(0), "{}", stderr(&emulated));
        assert_eq!(emulated.stdout, host.stdout);

        let (native, _) = run_with(&[&program, "--cpu=native"], &[], b"");
        assert_eq!(native.status.code(), Some(0), "{}", stderr(&native));
        assert_eq!(native.stdout, host.stdout);
    }
}

#[cfg(all(
    feature = "nce",
    target_arch = "aarch64",
    any(target_os = "linux", target_os = "macos")
))]
mod on_the_host_cpu_pie {
    use super::*;

    #[test]
    fn pie_stdin_reaches_the_guest() {
        let elf = tmp("echo_pie_native.elf");
        std::fs::write(&elf, pie_echo_stdin_elf()).unwrap();
        let (n, nj) = run_with(&[elf.to_str().unwrap(), "--cpu=native", "--stdin"], &[], b"ping!");
        let (i, ij) = run_with(&[elf.to_str().unwrap(), "--cpu=interpreter", "--stdin"], &[], b"ping!");
        std::fs::remove_file(&elf).unwrap();
        let nj = nj.expect("native report");
        let ij = ij.expect("interpreter report");
        assert_eq!(n.stdout, i.stdout);
        assert_eq!(n.stdout, b"ping");
        assert_eq!(n.status.code(), i.status.code());
        assert_eq!(n.status.code(), Some(5));
        assert_eq!(nj["tier"], "nce");
        assert_eq!(nj["stop_kind"], ij["stop_kind"]);
        assert_eq!(nj["insns_counted"], false);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn low_address_exec_refused_with_pagezero_hint_on_macos() {
        let hello = bin("hello");
        let (out, json) = run_with(&[hello.as_str(), "--cpu=native"], &[], b"");
        let err = stderr(&out);
        assert_eq!(out.status.code(), Some(72), "{err}");
        assert!(out.stdout.is_empty(), "nothing ran");
        assert!(err.contains("__PAGEZERO") && err.contains("-static-pie"), "{err}");
        let json = json.expect("report written");
        assert_eq!(json["tier"], "nce");
        assert_eq!(json["stop_kind"], "loader_error");
        assert_eq!(json["silent_fallback"], false);
    }
}
