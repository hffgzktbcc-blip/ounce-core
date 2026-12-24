//! GDB Remote Serial Protocol stub (#1093). Packets are `$<data>#<checksum>`.
//!
//! Breakpoints are PC checks made before each instruction; guest memory is never patched.

use std::collections::HashSet;
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};

/// Longest packet body accepted from the debugger.
const MAX_PACKET: usize = 0x4000;
/// Longest memory read answered in one reply.
const MAX_READ: u64 = 0x800;
/// Registers in a `g` packet, in the order of [`target_xml`].
const G_REGISTERS: usize = 68;
/// Instructions between looks for a Ctrl-C while the guest runs.
const INTERRUPT_POLL: u32 = 4096;
const SIGINT: u8 = 2;
const SIGTRAP: u8 = 5;

/// One thing read from the debugger.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Event {
    /// A packet body with run-length encoding and escapes removed.
    Packet(Vec<u8>),
    /// A bare `0x03` (Ctrl-C).
    Interrupt,
    Closed,
}

/// What the stub debugs. Registers are numbered as GDB numbers them for AArch64: `x0..x30`, `sp`, `pc`,
/// `cpsr`, `v0..v31`, `fpsr`, `fpcr`. Values are little-endian bytes.
pub(crate) trait Target {
    fn pc(&self) -> u64;
    fn read_register(&self, number: usize) -> Option<Vec<u8>>;
    /// Returns false for an unknown number or a value of the wrong length.
    fn write_register(&mut self, number: usize, value: &[u8]) -> bool;
    fn read_memory(&self, address: u64, len: usize) -> Option<Vec<u8>>;
    fn write_memory(&mut self, address: u64, data: &[u8]) -> bool;
}

/// How the debugger let the guest go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Resume {
    Continue,
    Step,
    Detach,
    /// `k`, `vKill`, or the connection closing.
    Kill,
}

pub(crate) struct Connection<S> {
    stream: S,
    no_ack: bool,
    /// Last frame sent, kept for retransmission on `-`.
    last: Vec<u8>,
}

impl<S: Read + Write> Connection<S> {
    pub(crate) fn new(stream: S) -> Self {
        Self {
            stream,
            no_ack: false,
            last: Vec::new(),
        }
    }

    /// Reads up to the next event, acknowledging packets unless no-ack mode is on.
    pub(crate) fn recv(&mut self) -> io::Result<Event> {
        loop {
            match self.byte()? {
                None => return Ok(Event::Closed),
                Some(0x03) => return Ok(Event::Interrupt),
                Some(b'-') if !self.no_ack => self.stream.write_all(&self.last)?,
                Some(b'$') => {
                    let mut body = Vec::new();
                    loop {
                        match self.byte()? {
                            None => return Ok(Event::Closed),
                            Some(b'#') => break,
                            Some(b) => body.push(b),
                        }
                        if body.len() > MAX_PACKET {
                            break;
                        }
                    }
                    // The rest of an oversized packet is skipped as noise before the next `$`.
                    if body.len() > MAX_PACKET {
                        continue;
                    }
                    let (Some(high), Some(low)) = (self.byte()?, self.byte()?) else {
                        return Ok(Event::Closed);
                    };
                    let hex = |b: u8| char::from(b).to_digit(16);
                    let sent = hex(high).zip(hex(low)).map(|(h, l)| (h * 16 + l) as u8);
                    let good = self.no_ack || sent == Some(checksum(&body));
                    let data = if good { decode(&body) } else { None };
                    if !self.no_ack {
                        self.stream.write_all(if data.is_some() { b"+" } else { b"-" })?;
                        self.stream.flush()?;
                    }
                    if let Some(data) = data {
                        return Ok(Event::Packet(data));
                    }
                }
                // `+` and anything else between packets.
                Some(_) => {}
            }
        }
    }

    /// Sends one packet, without run-length encoding.
    pub(crate) fn send(&mut self, data: &[u8]) -> io::Result<()> {
        let mut body = Vec::with_capacity(data.len());
        for &b in data {
            if matches!(b, b'#' | b'$' | b'}' | b'*') {
                body.extend_from_slice(&[b'}', b ^ 0x20]);
            } else {
                body.push(b);
            }
        }
        let sum = checksum(&body);
        self.last.clear();
        self.last.push(b'$');
        self.last.append(&mut body);
        write!(self.last, "#{sum:02x}")?;
        self.stream.write_all(&self.last)?;
        self.stream.flush()
    }

    /// Answers packets until the debugger resumes the guest. `signal` is why it is stopped. Unsupported
    /// packets get the empty reply.
    pub(crate) fn serve(
        &mut self,
        target: &mut impl Target,
        breakpoints: &mut HashSet<u64>,
        signal: u8,
    ) -> io::Result<Resume> {
        loop {
            let data = match self.recv()? {
                Event::Closed => return Ok(Resume::Kill),
                // Already stopped, so there is nothing to interrupt.
                Event::Interrupt => continue,
                Event::Packet(data) => data,
            };
            let text = String::from_utf8_lossy(&data);
            let reply = match text.as_ref() {
                "?" => format!("S{signal:02x}"),
                "QStartNoAckMode" => {
                    self.send(b"OK")?;
                    self.no_ack = true;
                    continue;
                }
                "k" => return Ok(Resume::Kill),
                "D" => {
                    self.send(b"OK")?;
                    return Ok(Resume::Detach);
                }
                "vCont?" => "vCont;c;C;s;S".into(),
                t if t.starts_with("qSupported") => {
                    format!("PacketSize={MAX_PACKET:x};QStartNoAckMode+;vContSupported+;qXfer:features:read+")
                }
                t if t.starts_with("qXfer:features:read:target.xml:") => {
                    let range = &t["qXfer:features:read:target.xml:".len()..];
                    xml_chunk(&target_xml(), range).unwrap_or_else(|| "E01".into())
                }
                "g" => (0..G_REGISTERS)
                    .filter_map(|n| target.read_register(n))
                    .map(|v| hex(&v))
                    .collect(),
                t => {
                    if let Some(resume) = resume(t, target) {
                        return Ok(resume);
                    }
                    if t.starts_with("vKill;") {
                        self.send(b"OK")?;
                        return Ok(Resume::Kill);
                    }
                    answer(t, target, breakpoints)
                }
            };
            self.send(reply.as_bytes())?;
        }
    }

    fn byte(&mut self) -> io::Result<Option<u8>> {
        let mut b = [0u8];
        loop {
            match self.stream.read(&mut b) {
                Ok(0) => return Ok(None),
                Ok(_) => return Ok(Some(b[0])),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
    }
}

/// `c`, `s`, `C`, `S` and `vCont`; `c addr` and `s addr` move the PC first. The stub runs one thread, so
/// only the first `vCont` action counts.
fn resume(packet: &str, target: &mut impl Target) -> Option<Resume> {
    let (action, address) = match packet.strip_prefix("vCont;") {
        Some(actions) => (actions, ""),
        None => (packet, packet.get(1..)?),
    };
    let resume = match action.as_bytes().first()? {
        b'c' => Resume::Continue,
        b's' => Resume::Step,
        // A signal to deliver is ignored.
        b'C' => return Some(Resume::Continue),
        b'S' => return Some(Resume::Step),
        _ => return None,
    };
    if !address.is_empty() {
        let pc = u64::from_str_radix(address, 16).ok()?;
        target.write_register(32, &pc.to_le_bytes());
    }
    Some(resume)
}

/// Packets that leave the guest stopped.
fn answer(packet: &str, target: &mut impl Target, breakpoints: &mut HashSet<u64>) -> String {
    let number = |s: &str| u64::from_str_radix(s, 16).ok();
    let ok = |done: bool| if done { "OK".to_string() } else { "E01".to_string() };
    let (Some(kind), Some(rest)) = (packet.get(..1), packet.get(1..)) else {
        return String::new();
    };
    match kind {
        "H" | "T" => ok(true),
        "p" => number(rest)
            .and_then(|n| target.read_register(n as usize))
            .map_or_else(|| "E01".into(), |v| hex(&v)),
        "P" => ok(rest.split_once('=').is_some_and(|(n, v)| {
            number(n)
                .zip(unhex(v))
                .is_some_and(|(n, v)| target.write_register(n as usize, &v))
        })),
        // A debugger that did not read the target description sends the core registers only.
        "G" => ok(unhex(rest).is_some_and(|mut bytes| {
            for n in 0..G_REGISTERS {
                if n >= 34 && bytes.is_empty() {
                    break;
                }
                let len = register_len(n);
                if bytes.len() < len {
                    return false;
                }
                let value: Vec<u8> = bytes.drain(..len).collect();
                if !target.write_register(n, &value) {
                    return false;
                }
            }
            true
        })),
        "m" => rest
            .split_once(',')
            .and_then(|(a, l)| number(a).zip(number(l)))
            .and_then(|(a, l)| target.read_memory(a, l.min(MAX_READ) as usize))
            .map_or_else(|| "E01".into(), |v| hex(&v)),
        "M" => ok(rest.split_once(':').is_some_and(|(at, data)| {
            at.split_once(',')
                .and_then(|(a, l)| number(a).zip(number(l)))
                .zip(unhex(data))
                .is_some_and(|((a, l), data)| data.len() as u64 == l && target.write_memory(a, &data))
        })),
        // Software breakpoints only; hardware breakpoints and watchpoints are unsupported.
        "Z" | "z" => {
            let Some(at) = rest
                .strip_prefix("0,")
                .and_then(|r| r.split(',').next())
                .and_then(number)
            else {
                return String::new();
            };
            if kind == "Z" {
                breakpoints.insert(at);
            } else {
                breakpoints.remove(&at);
            }
            ok(true)
        }
        _ => String::new(),
    }
}

/// Width in bytes of register `n`.
fn register_len(n: usize) -> usize {
    match n {
        34..=65 => 16,
        33 | 66 | 67 => 4,
        _ => 8,
    }
}

/// The AArch64 core and FPU features GDB knows, so it shows `v0..v31`, `fpsr` and `fpcr`.
fn target_xml() -> String {
    let reg =
        |name: &str, bits: usize, kind: &str| format!("<reg name=\"{name}\" bitsize=\"{bits}\" type=\"{kind}\"/>");
    let core: String = (0..31)
        .map(|n| reg(&format!("x{n}"), 64, "int"))
        .chain([
            reg("sp", 64, "data_ptr"),
            reg("pc", 64, "code_ptr"),
            reg("cpsr", 32, "int"),
        ])
        .collect();
    let fpu: String = (0..32)
        .map(|n| reg(&format!("v{n}"), 128, "uint128"))
        .chain([reg("fpsr", 32, "int"), reg("fpcr", 32, "int")])
        .collect();
    format!(
        "<?xml version=\"1.0\"?><!DOCTYPE target SYSTEM \"gdb-target.dtd\"><target><architecture>aarch64</architecture>\
         <feature name=\"org.gnu.gdb.aarch64.core\">{core}</feature>\
         <feature name=\"org.gnu.gdb.aarch64.fpu\">{fpu}</feature></target>"
    )
}

/// Answers `qXfer` `offset,length`: `m` with more to come, `l` for the last chunk.
fn xml_chunk(document: &str, range: &str) -> Option<String> {
    let (offset, length) = range.split_once(',')?;
    let offset = usize::from_str_radix(offset, 16).ok()?.min(document.len());
    let length = usize::from_str_radix(length, 16).ok()?.min(MAX_READ as usize);
    let end = offset.saturating_add(length).min(document.len());
    let more = if end < document.len() { "m" } else { "l" };
    Some(format!("{more}{}", &document[offset..end]))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok())
        .collect()
}

#[derive(Debug, Clone, Copy)]
enum Mode {
    /// Stopped before the first instruction; the debugger has not been told of any stop.
    Start,
    Continue,
    Step,
    Detached,
}

/// One debugger connection and what it asked for.
pub(crate) struct Debugger {
    connection: Connection<TcpStream>,
    breakpoints: HashSet<u64>,
    mode: Mode,
    until_poll: u32,
    /// The fatal signal already reported, so the end of the run is reported as `X`.
    fault: Option<u8>,
}

impl Debugger {
    /// Listens on loopback only and waits for one debugger. Port 0 picks a free port.
    pub(crate) fn accept(port: u16) -> io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", port))?;
        eprintln!("[run-elf] gdb: waiting for a debugger on {}", listener.local_addr()?);
        let (stream, _) = listener.accept()?;
        stream.set_nodelay(true)?;
        Ok(Self {
            connection: Connection::new(stream),
            breakpoints: HashSet::new(),
            mode: Mode::Start,
            until_poll: INTERRUPT_POLL,
            fault: None,
        })
    }

    /// Call before each instruction. Returns false when the debugger ended the run.
    pub(crate) fn before_instruction(&mut self, target: &mut impl Target) -> bool {
        let signal = match self.mode {
            Mode::Detached => return true,
            Mode::Start => SIGTRAP,
            Mode::Step => SIGTRAP,
            Mode::Continue if self.breakpoints.contains(&target.pc()) => SIGTRAP,
            Mode::Continue => {
                if !self.interrupted() {
                    return true;
                }
                SIGINT
            }
        };
        if !matches!(self.mode, Mode::Start) && self.connection.send(format!("S{signal:02x}").as_bytes()).is_err() {
            return false;
        }
        self.wait(target, signal)
    }

    /// Stops on a fault that will end the run, so registers and memory can be read.
    pub(crate) fn fault(&mut self, target: &mut impl Target, signal: u8) {
        if matches!(self.mode, Mode::Detached) {
            return;
        }
        self.fault = Some(signal);
        if self.connection.send(format!("S{signal:02x}").as_bytes()).is_ok() {
            self.wait(target, signal);
        }
    }

    /// Reports the end of the run.
    pub(crate) fn finished(&mut self, status: u8) {
        if matches!(self.mode, Mode::Continue | Mode::Step) {
            let reply = match self.fault {
                Some(signal) => format!("X{signal:02x}"),
                None => format!("W{status:02x}"),
            };
            // The run is over either way, so a debugger that has gone is not an error.
            let _ = self.connection.send(reply.as_bytes());
        }
    }

    fn wait(&mut self, target: &mut impl Target, signal: u8) -> bool {
        self.mode = match self.connection.serve(target, &mut self.breakpoints, signal) {
            Ok(Resume::Continue) => Mode::Continue,
            Ok(Resume::Step) => Mode::Step,
            Ok(Resume::Detach) => Mode::Detached,
            Ok(Resume::Kill) | Err(_) => {
                self.mode = Mode::Detached;
                return false;
            }
        };
        true
    }

    fn interrupted(&mut self) -> bool {
        self.until_poll -= 1;
        if self.until_poll > 0 {
            return false;
        }
        self.until_poll = INTERRUPT_POLL;
        let stream = &mut self.connection.stream;
        if stream.set_nonblocking(true).is_err() {
            return false;
        }
        let mut byte = [0u8];
        let read = stream.read(&mut byte);
        // Blocking mode is what every other read expects.
        let restored = stream.set_nonblocking(false).is_ok();
        restored && matches!(read, Ok(1) if byte[0] == 0x03)
    }
}

fn checksum(body: &[u8]) -> u8 {
    body.iter().fold(0, |sum, &b| sum.wrapping_add(b))
}

/// Expands `x*n` run-length encoding and `}` escapes. `None` if the body is malformed or too long.
fn decode(body: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(body.len());
    let mut bytes = body.iter().copied();
    while let Some(b) = bytes.next() {
        match b {
            b'}' => out.push(bytes.next()? ^ 0x20),
            b'*' => {
                // The count byte is printable and holds the number of extra copies plus 29.
                let count = bytes.next()?.checked_sub(29)?;
                let previous = *out.last()?;
                out.resize(out.len() + usize::from(count), previous);
            }
            _ => out.push(b),
        }
        if out.len() > MAX_PACKET {
            return None;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Pipe {
        input: io::Cursor<Vec<u8>>,
        output: Vec<u8>,
    }

    impl Read for Pipe {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.input.read(buf)
        }
    }

    impl Write for Pipe {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.output.write(buf)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[derive(Default)]
    struct Fake {
        pc: u64,
        memory: Vec<u8>,
    }

    impl Target for Fake {
        fn pc(&self) -> u64 {
            self.pc
        }
        fn read_register(&self, number: usize) -> Option<Vec<u8>> {
            (number == 32).then(|| self.pc.to_le_bytes().to_vec())
        }
        fn write_register(&mut self, number: usize, value: &[u8]) -> bool {
            let Ok(value) = value.try_into() else { return false };
            if number == 32 {
                self.pc = u64::from_le_bytes(value);
            }
            number == 32
        }
        fn read_memory(&self, address: u64, len: usize) -> Option<Vec<u8>> {
            self.memory
                .get(address as usize..address as usize + len)
                .map(<[u8]>::to_vec)
        }
        fn write_memory(&mut self, address: u64, data: &[u8]) -> bool {
            let at = address as usize;
            self.memory
                .get_mut(at..at + data.len())
                .map(|m| m.copy_from_slice(data))
                .is_some()
        }
    }

    fn connection(input: &[u8]) -> Connection<Pipe> {
        Connection::new(Pipe {
            input: io::Cursor::new(input.to_vec()),
            output: Vec::new(),
        })
    }

    fn packet(data: &[u8]) -> Event {
        Event::Packet(data.to_vec())
    }

    #[test]
    fn good_packet_is_acked_and_bad_checksum_is_nacked() {
        let mut c = connection(b"$g#00$g#67");
        assert_eq!(c.recv().unwrap(), packet(b"g"));
        assert_eq!(c.stream.output, b"-+");
        assert_eq!(c.recv().unwrap(), Event::Closed);
    }

    #[test]
    fn interrupt_and_noise_between_packets() {
        let mut c = connection(b"+junk\x03$?#3f");
        assert_eq!(c.recv().unwrap(), Event::Interrupt);
        assert_eq!(c.recv().unwrap(), packet(b"?"));
    }

    #[test]
    fn run_length_and_escapes_are_decoded() {
        // `0* ` is '0' plus 3 more (' ' is 32, 32 - 29 = 3); `}\x04` is an escaped '$'.
        let body: &[u8] = b"0* }\x04";
        let sum = body.iter().fold(0u8, |a, &b| a.wrapping_add(b));
        let mut frame = b"$".to_vec();
        frame.extend_from_slice(body);
        frame.extend_from_slice(format!("#{sum:02x}").as_bytes());
        assert_eq!(connection(&frame).recv().unwrap(), packet(b"0000$"));
    }

    #[test]
    fn malformed_run_length_is_nacked() {
        // Nothing to repeat.
        let mut c = connection(b"$* #4a");
        assert_eq!(c.recv().unwrap(), Event::Closed);
        assert_eq!(c.stream.output, b"-");
    }

    #[test]
    fn oversized_packet_is_dropped() {
        let mut input = b"$".to_vec();
        input.resize(MAX_PACKET + 8, b'a');
        input.extend_from_slice(b"#00$?#3f");
        assert_eq!(connection(&input).recv().unwrap(), packet(b"?"));
    }

    #[test]
    fn send_frames_and_escapes_and_nack_retransmits() {
        let mut c = connection(b"-");
        c.send(b"a#").unwrap();
        let frame = c.stream.output.clone();
        assert_eq!(frame, b"$a}\x03#e1");
        assert_eq!(c.recv().unwrap(), Event::Closed);
        assert_eq!(c.stream.output, [frame.clone(), frame].concat());
    }

    fn frame(data: &str) -> Vec<u8> {
        format!("${data}#{:02x}", checksum(data.as_bytes())).into_bytes()
    }

    /// Serves `packets` in no-ack mode and returns how it resumed and the reply bodies.
    fn exchange(target: &mut Fake, breakpoints: &mut HashSet<u64>, packets: &[&str]) -> (Resume, Vec<String>) {
        let input: Vec<u8> = packets.iter().flat_map(|p| frame(p)).collect();
        let mut c = connection(&input);
        c.no_ack = true;
        let resume = c.serve(target, breakpoints, SIGTRAP).unwrap();
        let replies = String::from_utf8(c.stream.output).unwrap();
        let bodies = replies
            .split('$')
            .skip(1)
            .map(|f| f.split('#').next().unwrap().to_string());
        (resume, bodies.collect())
    }

    #[test]
    fn serve_stops_acking_after_no_ack_mode() {
        let mut c = connection(b"$QStartNoAckMode#b0+$?#3f\x03$zz#f4$?#00");
        let resume = c.serve(&mut Fake::default(), &mut HashSet::new(), SIGTRAP).unwrap();
        assert_eq!(resume, Resume::Kill, "the input ends");
        // The last `?` has a wrong checksum, which no-ack mode does not check.
        assert_eq!(c.stream.output, b"+$OK#9a$S05#b8$#00$S05#b8");
    }

    #[test]
    fn registers_memory_and_breakpoints() {
        let mut target = Fake {
            pc: 0x10,
            memory: vec![1, 2, 3, 4],
        };
        let mut breakpoints = HashSet::new();
        let packets = [
            "p20",
            "p99",
            "P20=2000000000000000",
            "m1,2",
            "m9,1",
            "M0,2:aabb",
            "M0,3:aabb",
            "m0,4",
            "Z0,40,4",
            "Z0,44,4",
            "z0,44,4",
            "Z2,40,4",
            "vCont?",
            "g",
            "c",
        ];
        let (resume, replies) = exchange(&mut target, &mut breakpoints, &packets);
        assert_eq!(resume, Resume::Continue);
        let expected = [
            "1000000000000000",
            "E01",
            "OK",
            "0203",
            "E01",
            "OK",
            "E01",
            "aabb0304",
            "OK",
            "OK",
            "OK",
            "",
            "vCont;c;C;s;S",
            "2000000000000000",
        ];
        assert_eq!(replies, expected);
        assert_eq!(breakpoints, HashSet::from([0x40]));
    }

    #[test]
    fn target_description_is_offered_and_read_in_chunks() {
        let (_, replies) = exchange(
            &mut Fake::default(),
            &mut HashSet::new(),
            &[
                "qSupported:multiprocess+",
                "qXfer:features:read:target.xml:0,40",
                "qXfer:features:read:target.xml:40,800",
                "qXfer:features:read:target.xml:840,800",
                "qXfer:features:read:target.xml:ffff,10",
            ],
        );
        assert!(replies[0].contains("qXfer:features:read+"), "{}", replies[0]);
        assert!(replies[1].starts_with("m<?xml"), "{}", replies[1]);
        assert!(
            replies[2].starts_with('m') && replies[3].starts_with('l'),
            "{replies:?}"
        );
        assert_eq!(replies[4], "l");
        let document: String = replies[1..4].iter().map(|r| &r[1..]).collect();
        assert_eq!(document, target_xml());
        assert_eq!(document.matches("<reg ").count(), G_REGISTERS);
        assert!(document.contains("org.gnu.gdb.aarch64.fpu") && document.ends_with("</target>"));
    }

    #[test]
    fn every_way_of_resuming() {
        let cases = [
            ("c", Resume::Continue),
            ("s", Resume::Step),
            ("C0b", Resume::Continue),
            ("S05", Resume::Step),
            ("vCont;s:1;c", Resume::Step),
            ("vCont;c", Resume::Continue),
            ("D", Resume::Detach),
            ("k", Resume::Kill),
            ("vKill;1", Resume::Kill),
        ];
        for (packet, expected) in cases {
            let (resume, _) = exchange(&mut Fake::default(), &mut HashSet::new(), &[packet]);
            assert_eq!(resume, expected, "{packet}");
        }
        let mut target = Fake::default();
        exchange(&mut target, &mut HashSet::new(), &["c1234"]);
        assert_eq!(target.pc, 0x1234);
    }
}
