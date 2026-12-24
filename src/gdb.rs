//! GDB Remote Serial Protocol framing (#1093). Packets are `$<data>#<checksum>`.

use std::io::{self, Read, Write};

/// Longest packet body accepted from the debugger.
const MAX_PACKET: usize = 0x4000;

/// One thing read from the debugger.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Event {
    /// A packet body with run-length encoding and escapes removed.
    Packet(Vec<u8>),
    /// A bare `0x03` (Ctrl-C).
    Interrupt,
    Closed,
}

/// What the stub debugs.
pub(crate) trait Target {
    /// Stop reply for the current state, such as `S05`.
    fn stop_reply(&mut self) -> String;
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

    /// Answers packets until the debugger disconnects. Unsupported packets get the empty reply.
    pub(crate) fn serve(&mut self, target: &mut impl Target) -> io::Result<()> {
        loop {
            match self.recv()? {
                Event::Closed => return Ok(()),
                Event::Interrupt => self.send(target.stop_reply().as_bytes())?,
                Event::Packet(data) => match data.as_slice() {
                    b"?" => self.send(target.stop_reply().as_bytes())?,
                    b"QStartNoAckMode" => {
                        self.send(b"OK")?;
                        self.no_ack = true;
                    }
                    _ => self.send(b"")?,
                },
            }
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

    struct Fake;

    impl Target for Fake {
        fn stop_reply(&mut self) -> String {
            "S05".into()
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

    #[test]
    fn serve_answers_and_stops_acking_after_no_ack_mode() {
        let mut c = connection(b"$QStartNoAckMode#b0+$?#3f\x03$zz#f4$?#00");
        c.serve(&mut Fake).unwrap();
        // The last `?` has a wrong checksum, which no-ack mode does not check.
        assert_eq!(c.stream.output, b"+$OK#9a$S05#b8$S05#b8$#00$S05#b8");
    }
}
