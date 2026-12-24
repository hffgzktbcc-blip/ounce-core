//! One child process, reduced to what a comparison needs.

use std::io::Read;
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

/// How a child ended, and what it wrote.
pub struct Outcome {
    /// `exit N`, `signal N`, `timeout` or `spawn failed`.
    pub status: String,
    /// The child's stdout.
    pub digest: Vec<u8>,
    pub stderr: String,
}

/// Runs `cmd` with no stdin, killing it after `timeout`.
pub fn execute(mut cmd: Command, timeout: Duration) -> Outcome {
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(e) => {
            return Outcome {
                status: "spawn failed".into(),
                digest: Vec::new(),
                stderr: e.to_string(),
            };
        }
    };
    // Drained while waiting, so a child that fills a pipe cannot stall.
    let stdout = drain(child.stdout.take());
    let stderr = drain(child.stderr.take());
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                break match status.signal() {
                    Some(signal) => format!("signal {signal}"),
                    None => format!("exit {}", status.code().unwrap_or(-1)),
                };
            }
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(2)),
            // Past the deadline, or the child cannot be waited for.
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break "timeout".into();
            }
        }
    };
    // Bounded, in case a grandchild still holds a pipe open.
    let collect = |pipe: mpsc::Receiver<Vec<u8>>| pipe.recv_timeout(Duration::from_secs(1)).unwrap_or_default();
    Outcome {
        status,
        digest: collect(stdout),
        stderr: String::from_utf8_lossy(&collect(stderr)).into_owned(),
    }
}

fn drain(pipe: Option<impl Read + Send + 'static>) -> mpsc::Receiver<Vec<u8>> {
    let (send, receive) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = pipe.read_to_end(&mut bytes);
        }
        let _ = send.send(bytes);
    });
    receive
}

/// The `native=` count of Tier-4's fallback histogram, if `stderr` has one.
pub fn native_insns(stderr: &str) -> Option<u64> {
    let (_, rest) = stderr.split_once("tier4-fallback-histogram (native=")?;
    rest.split_once(' ')?.0.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_native_count() {
        let e = "[run-elf] tier4-fallback-histogram (native=12 fallback=17):\n";
        assert_eq!(native_insns(e), Some(12));
        assert_eq!(native_insns("[run-elf] engine=Tier-3"), None);
    }

    #[test]
    fn signal_and_timeout_are_outcomes() {
        let mut kill = std::process::Command::new("sh");
        kill.args(["-c", "kill -SEGV $$"]);
        assert_eq!(execute(kill, Duration::from_secs(5)).status, "signal 11");
        let mut hang = std::process::Command::new("sleep");
        hang.arg("5");
        assert_eq!(execute(hang, Duration::from_millis(100)).status, "timeout");
    }
}
