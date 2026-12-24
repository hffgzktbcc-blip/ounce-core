//! `run-elf --gdb=PORT`: a minimal RSP client drives the real binary over loopback.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, ChildStderr, Command, Stdio};
use std::time::Duration;

const HELLO: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/linux-elf/bin/hello.elf");

struct Session {
    child: Child,
    stderr: BufReader<ChildStderr>,
    stream: TcpStream,
}

impl Session {
    fn start() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_ounce-core"))
            .args(["run-elf", "--gdb=0", HELLO])
            .env_remove("OUNCE_CPU")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stderr = BufReader::new(child.stderr.take().unwrap());
        let mut line = String::new();
        stderr.read_line(&mut line).unwrap();
        let address = line.trim().rsplit(' ').next().unwrap().to_string();
        assert!(address.starts_with("127.0.0.1:"), "{line}");
        let stream = TcpStream::connect(address).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        Self { child, stderr, stream }
    }

    fn send(&mut self, data: &str) {
        let sum = data.bytes().fold(0u8, u8::wrapping_add);
        write!(self.stream, "${data}#{sum:02x}").unwrap();
    }

    fn reply(&mut self) -> String {
        let mut byte = [0u8];
        let mut next = |stream: &mut TcpStream| {
            stream.read_exact(&mut byte).unwrap();
            byte[0]
        };
        while next(&mut self.stream) != b'$' {}
        let mut body = Vec::new();
        loop {
            match next(&mut self.stream) {
                b'#' => break,
                b => body.push(b),
            }
        }
        next(&mut self.stream);
        next(&mut self.stream);
        self.stream.write_all(b"+").unwrap();
        String::from_utf8(body).unwrap()
    }

    fn ask(&mut self, data: &str) -> String {
        self.send(data);
        self.reply()
    }

    /// Waits for the process and returns (status, stdout, stderr).
    fn finish(mut self) -> (Option<i32>, String, String) {
        let mut stderr = String::new();
        self.stderr.read_to_string(&mut stderr).unwrap();
        let output = self.child.wait_with_output().unwrap();
        (
            output.status.code(),
            String::from_utf8_lossy(&output.stdout).into(),
            stderr,
        )
    }
}

/// A register value as `p` sends it: little-endian hex.
fn value(hex: &str) -> u64 {
    u64::from_str_radix(hex, 16).unwrap().swap_bytes()
}

#[test]
fn break_step_inspect_and_continue_to_exit() {
    let mut s = Session::start();
    assert_eq!(s.ask("?"), "S05");
    let entry = value(&s.ask("p20"));
    let all = s.ask("g");
    assert_eq!(
        all.len(),
        2 * (33 * 8 + 4 + 32 * 16 + 4 + 4),
        "core, then v0..v31, fpsr, fpcr"
    );
    assert_eq!(s.ask(&format!("G{all}")), "OK");
    assert_eq!(value(&all[32 * 16..33 * 16]), entry);
    let word = s.ask(&format!("m{entry:x},4"));
    assert_eq!(word.len(), 8);

    assert_eq!(s.ask("s"), "S05");
    assert_eq!(value(&s.ask("p20")), entry + 4);

    assert_eq!(s.ask(&format!("Z0,{:x},4", entry + 8)), "OK");
    assert_eq!(s.ask("vCont;c"), "S05");
    assert_eq!(value(&s.ask("p20")), entry + 8);
    assert_eq!(
        s.ask(&format!("m{entry:x},4")),
        word,
        "the breakpoint does not patch memory"
    );

    let x0 = s.ask("p0");
    assert_eq!(s.ask("P0=8877665544332211"), "OK");
    assert_eq!(s.ask("p0"), "8877665544332211");
    assert_eq!(s.ask(&format!("P0={x0}")), "OK");
    assert_eq!(s.ask("m0,4"), "E01");

    assert_eq!(s.ask(&format!("z0,{:x},4", entry + 8)), "OK");
    assert_eq!(s.ask("c"), "W00");
    let (status, stdout, stderr) = s.finish();
    assert_eq!(status, Some(0), "{stderr}");
    assert!(stderr.contains("engine=Interpreter"), "{stderr}");
    assert!(!stdout.is_empty());
}

#[test]
fn kill_ends_the_run_with_sigkill_status() {
    let mut s = Session::start();
    s.send("k");
    assert_eq!(s.finish().0, Some(137));
}

#[test]
fn another_engine_is_refused() {
    let output = Command::new(env!("CARGO_BIN_EXE_ounce-core"))
        .args(["run-elf", "--cpu=tier3", "--gdb=0", HELLO])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("--gdb"));
}
