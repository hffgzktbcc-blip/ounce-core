//! One child process, reduced to what a comparison needs.

use std::collections::VecDeque;
use std::io::{ErrorKind, Read};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

/// Most bytes kept of each of the child's output pipes.
const OUTPUT_LIMIT: usize = 64 * 1024;

/// How a child ended, and what it wrote.
pub struct Outcome {
    /// `exit N`, `signal N`, `timeout` or `spawn failed`.
    pub status: String,
    /// The first 64 KiB of the child's stdout.
    pub digest: Vec<u8>,
    /// The last 64 KiB of the child's stderr.
    pub stderr: String,
}

/// Runs `cmd` with no stdin, in its own process group, and kills the group after
/// `timeout`.
pub fn execute(mut cmd: Command, timeout: Duration) -> Outcome {
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    cmd.process_group(0);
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
    let stdout = drain(child.stdout.take(), Keep::First);
    let stderr = drain(child.stderr.take(), Keep::Last);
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
                kill_group(&mut child);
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

/// Kills the child and every process still in its group, then reaps the child.
fn kill_group(child: &mut Child) {
    // std can only signal one process, so `kill` signals the group.
    let _ = Command::new("kill")
        .args(["-s", "KILL", "--", &format!("-{}", child.id())])
        .status();
    let _ = child.kill();
    let _ = child.wait();
}

/// Which end of an over-long output survives.
#[derive(Clone, Copy)]
enum Keep {
    First,
    Last,
}

/// Reads `pipe` to its end, keeping at most `OUTPUT_LIMIT` bytes.
fn drain(pipe: Option<impl Read + Send + 'static>, keep: Keep) -> mpsc::Receiver<Vec<u8>> {
    let (send, receive) = mpsc::channel();
    thread::spawn(move || {
        let mut kept = VecDeque::new();
        let mut chunk = [0; 8192];
        if let Some(mut pipe) = pipe {
            loop {
                let read = match pipe.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(n) => &chunk[..n],
                    Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                    Err(_) => break,
                };
                match keep {
                    Keep::First => {
                        let room = OUTPUT_LIMIT - kept.len();
                        kept.extend(&read[..read.len().min(room)]);
                    }
                    Keep::Last => {
                        kept.extend(read);
                        kept.drain(..kept.len().saturating_sub(OUTPUT_LIMIT));
                    }
                }
            }
        }
        let _ = send.send(kept.into());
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

    #[test]
    fn output_is_bounded_and_keeps_the_end_of_stderr() {
        let mut cmd = std::process::Command::new("sh");
        cmd.args([
            "-c",
            "printf first; head -c 1000000 /dev/zero; \
             { head -c 1000000 /dev/zero; printf last; } >&2",
        ]);
        let outcome = execute(cmd, Duration::from_secs(10));
        assert_eq!(outcome.status, "exit 0");
        assert_eq!(outcome.digest.len(), 64 * 1024);
        assert!(outcome.digest.starts_with(b"first"));
        assert_eq!(outcome.stderr.len(), 64 * 1024);
        assert!(outcome.stderr.ends_with("last"));
    }

    #[test]
    fn timeout_kills_grandchildren() {
        let mut cmd = std::process::Command::new("sh");
        cmd.args(["-c", "sleep 30 >/dev/null 2>&1 & echo $!; wait"]);
        let outcome = execute(cmd, Duration::from_millis(500));
        assert_eq!(outcome.status, "timeout");
        let pid = String::from_utf8(outcome.digest).unwrap();
        let stat = format!("/proc/{}/stat", pid.trim());
        // Gone, or a zombie that its new parent has not reaped yet.
        let dead = || std::fs::read_to_string(&stat).map_or(true, |s| s.contains(") Z "));
        let deadline = Instant::now() + Duration::from_secs(2);
        while !dead() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(dead(), "grandchild {} is still running", pid.trim());
    }
}
