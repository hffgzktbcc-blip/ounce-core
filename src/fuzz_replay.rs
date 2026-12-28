//! `ounce-core fuzz-replay <trace|->`: replays a single-instruction trace made by
//! `docs/verify/insn-fuzzer/fuzz_host.c` (real Apple Silicon results) in the Tier-3 interpreter
//! (`Cpu::step`) and compares every X register, V register, NZCV and FPSR.
//!
//! Trace lines (hex): `F missing=<features>` (optional host-missing ISA extensions, e.g. `bf16,i8mm`),
//! `U <word>` (host raised SIGILL), or
//! `T <word> <nzcv_in> <31 x> <32 v> => <nzcv_out> <fpsr_out> <31 x> <32 v>`.
//! `TF <fpcr> <word> ...` is the same case run under that FPCR value (`T` means FPCR 0).
//!
//! Additive record types (older traces never contain them, and still parse unchanged):
//! - `T`/`TF` lines may carry optional sections: `M <addr> <hex bytes>` after the V inputs and `M <hex bytes>` after the
//!   V outputs (the data window the host ran the load/store in, before and after), and `P <16 x 4-hex-digit>` after
//!   the V inputs / outputs (SVE predicates P0-P15 at a 128-bit vector length, before and after).
//! - `S <segv|bus> <word> <nzcv_in> <31 x> <32 v> [M <addr> <hex>] [P ...]`: the host faulted on this word (an access to
//!   an unmapped guard page). The emulator must fault too.
//! - `K <reason> <word>`: the host did not run the word (out of scope for the memory/SVE setup); only counted.
//! - `H sve_vl=<bytes> [skip=<reason>]`: host SVE vector length in bytes (0 = no SVE). With `skip=` and no cases the
//!   run is reported as skipped (exit 0) instead of as an empty trace.
//!
//! `--engine interp|tier3|tier4` picks the engine that runs the word. Every engine runs the same
//! two-word block `[word, svc #0]` (see [`exec`]); `tier3` is the Tier-3 super-block engine and
//! `tier4` the native recompiler (`--features native-jit`). `--engine-vs-engine` needs no host
//! trace: it generates random words and inputs and compares interpreter, Tier-3 and Tier-4
//! against each other (see [`run_engines`]). `--strict-unimplemented` makes any emulator-
//! unimplemented word fail the run (exit 1) instead of summary-only.

use crate::cpu::decoder::decode;
use crate::cpu::tier3_jit::Tier3JitEngine;
use crate::cpu::{BlockExit, Cpu, Instruction, StepResult};
use crate::mmu::{Memory, Permission};
use std::collections::BTreeMap;
use std::io::BufRead;

const CODE: u64 = 0x1000;
/// FPSR.QC (bit 27): saturation, modelled.
const QC: u32 = 1 << 27;
/// FPSR exception flags (IOC, DZC, OFC, UFC, IXC, IDC): compared against the reference.
const EXC: u32 = 0x9F;

/// Lowercase hex of a SHA-256 digest. sha2 0.11 returns a byte array that does not implement `LowerHex`.
fn sha256_hex(bytes: impl AsRef<[u8]>) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Case {
    /// Data window the host ran a load/store against (None for the register-only cases).
    pub mem: Option<MemBlock>,
    /// SVE predicate registers before and after the word (None when the host did not set them).
    pub pred: Option<PredBlock>,
    /// Branch words (`--family branch`): whether the host took the branch (`B 1`) or fell through (`B 0`).
    pub taken: Option<bool>,
    pub fpcr: u32,
    /// A word that ran just before `word` (`TX` lines: the load-exclusive before its store-exclusive).
    pub first: Option<u32>,
    pub word: u32,
    pub nzcv_in: u32,
    pub x_in: [u64; 31],
    pub v_in: [u128; 32],
    pub nzcv_out: u32,
    pub fpsr_out: u32,
    pub x_out: [u64; 31],
    pub v_out: [u128; 32],
}

/// The host data window of a load/store case: where it was and what it held before and after the word.
/// For a faulting case (`S` line) `after` is empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemBlock {
    pub addr: u64,
    pub before: Vec<u8>,
    pub after: Vec<u8>,
}

/// SVE predicates P0-P15 at a 128-bit vector length (16 bits each: one per byte of a Z register).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PredBlock {
    pub before: [u16; 16],
    pub after: [u16; 16],
}

/// Largest data window a trace may carry (a malformed line must not make the replay allocate without bound).
const MAX_WINDOW: usize = 4096;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct HostMissing {
    pub bf16: bool,
    pub i8mm: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Line {
    HostMissing(HostMissing),
    Undefined(u32),
    Test(Box<Case>),
    /// The host faulted (`S` line): signal name and the inputs; `mem.after` and the outputs are empty.
    Fault(Box<Case>, String),
    /// The host did not run the word (`K` line): reason and word.
    Skipped(String, u32),
    /// Host header (`H` line).
    Host(HostInfo),
}

/// Host facts from an `H` line.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct HostInfo {
    /// SVE vector length in bytes (0 = the host has no SVE).
    pub sve_vl: u32,
    /// Set when the host produced no cases on purpose, with the reason.
    pub skip: Option<String>,
}

/// Whitespace-separated tokens of one trace line with one token of lookahead.
struct Tok<'a> {
    v: Vec<&'a str>,
    i: usize,
}

impl<'a> Tok<'a> {
    fn new(line: &'a str) -> Self {
        Tok {
            v: line.split_whitespace().collect(),
            i: 0,
        }
    }

    fn next(&mut self) -> Option<&'a str> {
        let t = self.v.get(self.i).copied();
        self.i += usize::from(t.is_some());
        t
    }

    fn peek(&self) -> Option<&'a str> {
        self.v.get(self.i).copied()
    }
}

fn hex(t: &mut Tok) -> Result<u128, String> {
    u128::from_str_radix(t.next().ok_or("short line")?, 16).map_err(|e| e.to_string())
}

fn bounded_hex(t: &mut Tok, bits: u32) -> Result<u128, String> {
    let value = hex(t)?;
    if bits < 128 && value >> bits != 0 {
        return Err(format!("value exceeds {bits}-bit field"));
    }
    Ok(value)
}

fn hex_bytes(t: &mut Tok) -> Result<Vec<u8>, String> {
    let s = t.next().ok_or("short data window")?;
    if s.len() % 2 != 0 || s.len() > 2 * MAX_WINDOW || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("bad data window (need an even number of hex digits, at most 4096 bytes)".into());
    }
    Ok((0..s.len() / 2)
        .map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).expect("checked hex digits"))
        .collect())
}

fn pred_regs(t: &mut Tok) -> Result<[u16; 16], String> {
    let mut p = [0u16; 16];
    for r in p.iter_mut() {
        *r = bounded_hex(t, 16)? as u16;
    }
    Ok(p)
}

/// The optional `M`/`P` sections of one side of a `T`/`S` line (`M` first, then `P`). `with_addr` is true on the
/// input side, where `M` carries the window address. Stops at the first token that is not a section tag.
#[derive(Default)]
struct Sections {
    mem: Option<(u64, Vec<u8>)>,
    pred: Option<[u16; 16]>,
}

fn sections(t: &mut Tok, with_addr: bool) -> Result<Sections, String> {
    let mut out = Sections::default();
    if t.peek() == Some("M") {
        t.next();
        let addr = if with_addr { bounded_hex(t, 64)? as u64 } else { 0 };
        out.mem = Some((addr, hex_bytes(t)?));
    }
    if t.peek() == Some("P") {
        t.next();
        out.pred = Some(pred_regs(t)?);
    }
    Ok(out)
}

/// Parses the `<nzcv_in> <31 x> <32 v> [M ...] [P ...]` part shared by `T`, `TF` and `S` lines.
fn parse_inputs(t: &mut Tok, fpcr: u32, word: u32) -> Result<(Case, Sections), String> {
    let nzcv_in = bounded_hex(t, 4)? as u32;
    let mut x_in = [0u64; 31];
    let mut v_in = [0u128; 32];
    for x in x_in.iter_mut() {
        *x = bounded_hex(t, 64)? as u64;
    }
    for v in v_in.iter_mut() {
        *v = hex(t)?;
    }
    let sec = sections(t, true)?;
    let case = Case {
        mem: None,
        pred: None,
        taken: None,
        fpcr,
        first: None,
        word,
        nzcv_in,
        x_in,
        v_in,
        nzcv_out: 0,
        fpsr_out: 0,
        x_out: [0; 31],
        v_out: [0; 32],
    };
    Ok((case, sec))
}

pub fn parse_line(line: &str) -> Result<Line, String> {
    let mut t = Tok::new(line);
    match t.next() {
        Some("F") => {
            let Some(spec) = t.next() else {
                return Err("missing feature list after F".into());
            };
            if t.next().is_some() {
                return Err("extra fields after F line".into());
            }
            let Some(list) = spec.strip_prefix("missing=") else {
                return Err(format!("bad F spec: {spec}"));
            };
            if list.is_empty() {
                return Err("empty F missing= list".into());
            }
            let mut missing = HostMissing::default();
            for feat in list.split(',') {
                match feat {
                    "bf16" => missing.bf16 = true,
                    "i8mm" => missing.i8mm = true,
                    _ => return Err(format!("unknown host feature in F line: {feat}")),
                }
            }
            Ok(Line::HostMissing(missing))
        }
        Some("U") => {
            let word = bounded_hex(&mut t, 32)? as u32;
            if t.next().is_some() {
                return Err("extra fields after U case".into());
            }
            Ok(Line::Undefined(word))
        }
        Some("H") => {
            let mut info = HostInfo::default();
            let mut seen_vl = false;
            for field in std::iter::from_fn(|| t.next()) {
                if let Some(v) = field.strip_prefix("sve_vl=") {
                    info.sve_vl = v.parse().map_err(|_| format!("bad sve_vl in H line: {v}"))?;
                    seen_vl = true;
                } else if let Some(r) = field.strip_prefix("skip=") {
                    if r.is_empty() {
                        return Err("empty skip= in H line".into());
                    }
                    info.skip = Some(r.to_string());
                } else {
                    return Err(format!("unknown field in H line: {field}"));
                }
            }
            if !seen_vl {
                return Err("H line needs sve_vl=".into());
            }
            Ok(Line::Host(info))
        }
        Some("K") => {
            let reason = t.next().ok_or("missing reason after K")?.to_string();
            let word = bounded_hex(&mut t, 32)? as u32;
            if t.next().is_some() {
                return Err("extra fields after K case".into());
            }
            Ok(Line::Skipped(reason, word))
        }
        Some("S") => {
            let sig = t.next().ok_or("missing signal after S")?;
            if !matches!(sig, "segv" | "bus") {
                return Err(format!("unknown signal in S line: {sig}"));
            }
            let word = bounded_hex(&mut t, 32)? as u32;
            let (mut case, sec) = parse_inputs(&mut t, 0, word)?;
            if t.next().is_some() {
                return Err("extra fields after S case".into());
            }
            if let Some((addr, before)) = sec.mem {
                case.mem = Some(MemBlock {
                    addr,
                    before,
                    after: Vec::new(),
                });
            }
            if let Some(p) = sec.pred {
                case.pred = Some(PredBlock {
                    before: p,
                    after: [0; 16],
                });
            }
            Ok(Line::Fault(Box::new(case), sig.to_string()))
        }
        Some(tag @ ("T" | "TF" | "TX")) => {
            let fpcr = if tag == "TF" {
                bounded_hex(&mut t, 32)? as u32
            } else {
                0
            };
            let first = if tag == "TX" {
                Some(bounded_hex(&mut t, 32)? as u32)
            } else {
                None
            };
            let word = bounded_hex(&mut t, 32)? as u32;
            let (mut case, sec_in) = parse_inputs(&mut t, fpcr, word)?;
            case.first = first;
            if t.next() != Some("=>") {
                return Err("missing =>".into());
            }
            case.nzcv_out = bounded_hex(&mut t, 4)? as u32;
            case.fpsr_out = bounded_hex(&mut t, 32)? as u32;
            for x in case.x_out.iter_mut() {
                *x = bounded_hex(&mut t, 64)? as u64;
            }
            for v in case.v_out.iter_mut() {
                *v = hex(&mut t)?;
            }
            let sec_out = sections(&mut t, false)?;
            if t.peek() == Some("B") {
                t.next();
                case.taken = Some(match t.next() {
                    Some("0") => false,
                    Some("1") => true,
                    _ => return Err("B section needs 0 or 1".into()),
                });
            }
            if t.next().is_some() {
                return Err("extra fields after T case".into());
            }
            match (sec_in.mem, sec_out.mem) {
                (None, None) => {}
                (Some((addr, before)), Some((_, after))) => {
                    if before.len() != after.len() {
                        return Err("data window changes size between input and output".into());
                    }
                    case.mem = Some(MemBlock { addr, before, after });
                }
                _ => return Err("M section must be present on both sides of =>".into()),
            }
            match (sec_in.pred, sec_out.pred) {
                (None, None) => {}
                (Some(before), Some(after)) => case.pred = Some(PredBlock { before, after }),
                _ => return Err("P section must be present on both sides of =>".into()),
            }
            Ok(Line::Test(Box::new(case)))
        }
        _ => Err(format!("bad line: {line:.40}")),
    }
}

/// What the interpreter did with one word.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Executed; first differences against the host (empty = match).
    Ran(Vec<String>, u32),
    /// The host faulted on the word and so did the emulator (both refuse the access).
    Faulted,
    Unimplemented,
    OtherError(String),
}

/// Which engine runs the word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    Interp,
    Tier3,
    Tier4,
}

impl Engine {
    /// Same names and aliases as `--cpu=` ([`crate::cpu::CpuTier::parse_arg`]); `native` runs whole programs, not a
    /// two-word block, so it is refused here.
    fn parse_arg(s: &str) -> Result<Self, String> {
        match crate::cpu::CpuTier::parse_arg(s)? {
            crate::cpu::CpuTier::Interpreter => Ok(Self::Interp),
            crate::cpu::CpuTier::Tier3 => Ok(Self::Tier3),
            crate::cpu::CpuTier::Tier4 => Ok(Self::Tier4),
            crate::cpu::CpuTier::Native => Err(
                "fuzz-replay runs single words on a block engine; native is not one (use interpreter, tier3 or tier4)"
                    .into(),
            ),
        }
    }

    fn parse(s: &str) -> Option<Self> {
        Self::parse_arg(s).ok()
    }
}

/// Where the word sits. The rest of the page is `svc #0` so a stray branch lands on a terminator.
const WORD_PC: u64 = CODE + 0x800;
const SVC0: u32 = 0xD400_0001;
/// The data page of engine-vs-engine mode. Host traces carry their own window address (`M` section).
const DATA: u64 = 0x2_0000;
const DATA_LEN: usize = 0x2000;
/// Instruction budget for one case (the wrapped block is 2 instructions; the rest covers branches
/// that land on the `svc` filler).
const LIMIT: usize = 16;

/// Everything the engines are compared on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct State {
    x: [u64; 31],
    sp: u64,
    pc: u64,
    nzcv: u32,
    fpsr: u32,
    fpcr: u32,
    v: [u128; 32],
    p: [u16; 16],
    /// `svc <imm>`, `fault <pc>` or `budget`.
    exit: String,
    data: Vec<u8>,
}

/// Input registers of one case.
#[derive(Clone)]
struct Init {
    nzcv: u32,
    x: [u64; 31],
    sp: u64,
    v: [u128; 32],
    fpcr: u32,
    /// Initial contents of the data page (empty = no data page).
    data: Vec<u8>,
    /// Where the data page is mapped ([`DATA`] unless a host trace says otherwise).
    data_addr: u64,
    /// SVE predicates to set before the word (None = leave them zero).
    pred: Option<[u16; 16]>,
    /// A word to run just before the test word (see [`Case::first`]).
    first: Option<u32>,
}

/// Where a case starts: at the test word, or one word before it.
fn start_pc(i: &Init) -> u64 {
    if i.first.is_some() { WORD_PC - 4 } else { WORD_PC }
}

fn setup(word: u32, i: &Init) -> (Cpu, Memory) {
    let mut mmu = Memory::new();
    mmu.map_range(CODE, 0x1000, Permission::READ_WRITE_EXECUTE);
    for k in 0..0x1000 / 4 {
        mmu.write_u32(CODE + 4 * k, SVC0).expect("code page mapped");
    }
    mmu.write_u32(WORD_PC, word).expect("code page mapped");
    if let Some(first) = i.first {
        mmu.write_u32(WORD_PC - 4, first).expect("code page mapped");
    }
    if !i.data.is_empty() {
        mmu.map_range(i.data_addr, i.data.len(), Permission::READ_WRITE);
        mmu.write_bytes(i.data_addr, &i.data).expect("data page mapped");
    }
    let mut cpu = Cpu::new();
    cpu.regs.pc = start_pc(i);
    cpu.regs.x = i.x;
    cpu.regs.sp = i.sp;
    cpu.regs.v = i.v;
    if let Some(p) = i.pred {
        cpu.regs.p = p;
    }
    cpu.regs.fpcr = i.fpcr;
    // Tier-4 compiled FP does not accumulate FPSR flags; replay needs them, so keep FP arithmetic out of compiled code
    cpu.fp_flags_tracked = true;
    cpu.regs.pstate.set_bits(i.nzcv << 28);
    (cpu, mmu)
}

fn capture(cpu: &Cpu, mmu: &Memory, exit: String, init: &Init) -> State {
    let mut data = vec![0u8; init.data.len()];
    if !data.is_empty() {
        mmu.read_bytes(init.data_addr, &mut data).expect("data page mapped");
    }
    State {
        x: cpu.regs.x,
        sp: cpu.regs.sp,
        pc: cpu.regs.pc,
        nzcv: cpu.regs.pstate.to_bits() >> 28,
        fpsr: cpu.regs.fpsr,
        fpcr: cpu.regs.fpcr,
        v: cpu.regs.v,
        p: cpu.regs.p,
        exit,
        data,
    }
}

fn exit_name(e: &BlockExit) -> String {
    match e {
        BlockExit::Svc { svc_id } => format!("svc {svc_id}"),
        BlockExit::Fault { pc } => format!("fault {pc:#x}"),
        _ => "budget".to_string(),
    }
}

/// Result of running one word on one engine.
#[derive(Debug)]
enum Exec {
    Done(Box<State>),
    /// The interpreter reports the word as `UnimplementedInstruction`.
    Unimplemented,
    /// Tier-4 is not available on this host / build.
    Unavailable,
    /// Tier-4 ran nothing natively (extra info only).
    Other(String),
}

/// Runs `[word, svc #0]` from fresh state on `engine`. For Tier-3 the block is made hot first
/// (counter at threshold - 1) so it runs as a super-block, not as interpreted steps; Tier-4 uses
/// threshold 1 so the block is translated on first entry if the lowerer supports it. Returns the
/// state and, for Tier-4, the number of guest instructions that ran natively.
fn exec(engine: Engine, word: u32, init: &Init) -> (Exec, u64) {
    let (mut cpu, mut mmu) = setup(word, init);
    #[cfg_attr(not(feature = "native-jit"), allow(unused_mut))]
    let mut native = 0u64;
    let exit = match engine {
        Engine::Interp => {
            let mut exit = "budget".to_string();
            for _ in 0..LIMIT {
                let pc = cpu.regs.pc;
                match cpu.step(&mut mmu) {
                    Ok(StepResult::Continue) => {}
                    Ok(StepResult::Svc(imm)) => {
                        exit = format!("svc {imm}");
                        break;
                    }
                    Err(
                        crate::cpu::CpuError::UnimplementedInstruction { .. } | crate::cpu::CpuError::Undefined { .. },
                    ) if pc <= WORD_PC => {
                        return (Exec::Unimplemented, 0);
                    }
                    Ok(other) if pc <= WORD_PC => return (Exec::Other(format!("{other:?}")), 0),
                    Ok(_) | Err(_) => {
                        exit = format!("fault {pc:#x}");
                        break;
                    }
                }
            }
            exit
        }
        Engine::Tier3 => {
            let mut e = Tier3JitEngine::new();
            e.hot_pc_counters
                .insert(start_pc(init), Tier3JitEngine::HOT_THRESHOLD - 1);
            drive(|c, m, n| e.run_slice(c, m, n), &mut cpu, &mut mmu)
        }
        #[cfg(feature = "native-jit")]
        Engine::Tier4 => {
            let mut e = crate::cpu::tier4::Tier4JitEngine::with_threshold(1);
            if e.unavailable.is_some() {
                return (Exec::Unavailable, 0);
            }
            e.tier3
                .hot_pc_counters
                .insert(start_pc(init), Tier3JitEngine::HOT_THRESHOLD - 1);
            let exit = drive(|c, m, n| e.run_slice(c, m, n), &mut cpu, &mut mmu);
            native = e.native_insns;
            exit
        }
        #[cfg(not(feature = "native-jit"))]
        Engine::Tier4 => return (Exec::Unavailable, 0),
    };
    (Exec::Done(Box::new(capture(&cpu, &mmu, exit, init))), native)
}

/// Runs engine slices until `svc`, a fault or [`LIMIT`] instructions; `ret` exits are stepped over.
fn drive(
    mut slice: impl FnMut(&mut Cpu, &mut Memory, usize) -> (usize, BlockExit),
    cpu: &mut Cpu,
    mmu: &mut Memory,
) -> String {
    let mut total = 0;
    while total < LIMIT {
        let (n, exit) = slice(cpu, mmu, LIMIT - total);
        total += n;
        match exit {
            BlockExit::Svc { .. } | BlockExit::Fault { .. } => return exit_name(&exit),
            _ if n == 0 => return "stuck".to_string(),
            _ => {}
        }
    }
    "budget".to_string()
}

fn diff_states(a: &State, b: &State, an: &str, bn: &str) -> Vec<String> {
    let mut d = Vec::new();
    if a.exit != b.exit {
        d.push(format!("exit: {an} {} {bn} {}", a.exit, b.exit));
    }
    if a.pc != b.pc {
        d.push(format!("pc: {an} {:#x} {bn} {:#x}", a.pc, b.pc));
    }
    for i in 0..31 {
        if a.x[i] != b.x[i] {
            d.push(format!("x{i}: {an} {:#018x} {bn} {:#018x}", a.x[i], b.x[i]));
        }
    }
    if a.sp != b.sp {
        d.push(format!("sp: {an} {:#x} {bn} {:#x}", a.sp, b.sp));
    }
    for i in 0..32 {
        if a.v[i] != b.v[i] {
            d.push(format!("v{i}: {an} {:#034x} {bn} {:#034x}", a.v[i], b.v[i]));
        }
    }
    if a.nzcv != b.nzcv {
        d.push(format!("nzcv: {an} {:#x} {bn} {:#x}", a.nzcv, b.nzcv));
    }
    if a.fpsr != b.fpsr {
        d.push(format!("fpsr: {an} {:#x} {bn} {:#x}", a.fpsr, b.fpsr));
    }
    if a.fpcr != b.fpcr {
        d.push(format!("fpcr: {an} {:#x} {bn} {:#x}", a.fpcr, b.fpcr));
    }
    if a.data != b.data {
        let at = a.data.iter().zip(&b.data).position(|(p, q)| p != q).unwrap_or(0);
        d.push(format!("data page differs, first at +{at:#x}"));
    }
    d
}

/// Replays one case in the interpreter. The second `Ran` field is the FPSR the interpreter produced.
#[cfg(test)]
pub fn replay(c: &Case) -> Outcome {
    replay_on(c, Engine::Interp).0
}

/// Replays one case on `engine`; the second value is the number of instructions Tier-4 ran natively.
/// Words the interpreter does not implement are classified from an interpreter run first so the
/// counts are comparable across engines.
#[cfg(test)]
fn replay_on(c: &Case, engine: Engine) -> (Outcome, u64) {
    let (outcome, native, _) = replay_details(c, engine);
    (outcome, native)
}

fn case_init(c: &Case) -> Init {
    Init {
        nzcv: c.nzcv_in,
        x: c.x_in,
        sp: DATA,
        v: c.v_in,
        fpcr: c.fpcr,
        data: c.mem.as_ref().map(|m| m.before.clone()).unwrap_or_default(),
        data_addr: c.mem.as_ref().map_or(DATA, |m| m.addr),
        pred: c.pred.map(|p| p.before),
        first: c.first,
    }
}

/// Replays an `S` case: the host faulted, so the emulator must refuse the access too. `Faulted` means it did;
/// a `Ran` result lists the disagreement (the emulator completed the word).
fn replay_fault(c: &Case, engine: Engine) -> Outcome {
    let init = case_init(c);
    if engine != Engine::Interp && matches!(exec(Engine::Interp, c.word, &init).0, Exec::Unimplemented) {
        return Outcome::Unimplemented;
    }
    match exec(engine, c.word, &init).0 {
        Exec::Unimplemented => Outcome::Unimplemented,
        Exec::Unavailable => Outcome::OtherError("engine unavailable".into()),
        Exec::Other(e) => Outcome::OtherError(e),
        Exec::Done(st) if st.exit.starts_with("fault") => Outcome::Faulted,
        Exec::Done(st) => Outcome::Ran(
            vec![format!("host faulted, emulator did not (exit {})", st.exit)],
            st.fpsr,
        ),
    }
}

fn replay_details(c: &Case, engine: Engine) -> (Outcome, u64, Option<Box<State>>) {
    let init = case_init(c);
    if engine != Engine::Interp {
        match exec(Engine::Interp, c.word, &init).0 {
            Exec::Unimplemented => return (Outcome::Unimplemented, 0, None),
            Exec::Other(e) => return (Outcome::OtherError(e), 0, None),
            _ => {}
        }
    }
    let (r, native) = exec(engine, c.word, &init);
    let st = match r {
        Exec::Done(st) => st,
        Exec::Unimplemented => return (Outcome::Unimplemented, 0, None),
        Exec::Unavailable => return (Outcome::OtherError("engine unavailable".into()), 0, None),
        Exec::Other(e) => return (Outcome::OtherError(e), 0, None),
    };
    if st.exit != "svc 0" {
        return (
            Outcome::OtherError(format!("exit {} pc {:#x}", st.exit, st.pc)),
            native,
            Some(st),
        );
    }
    let mut diffs = Vec::new();
    for i in 0..31 {
        // x18 is reserved by macOS and cleared by the kernel at will, so the host value is meaningless
        if i != 18 && st.x[i] != c.x_out[i] {
            diffs.push(format!("x{i}: host {:#018x} emu {:#018x}", c.x_out[i], st.x[i]));
        }
    }
    for i in 0..32 {
        if st.v[i] != c.v_out[i] {
            diffs.push(format!("v{i}: host {:#034x} emu {:#034x}", c.v_out[i], st.v[i]));
        }
    }
    if st.nzcv != c.nzcv_out {
        diffs.push(format!("nzcv: host {:#x} emu {:#x}", c.nzcv_out, st.nzcv));
    }
    if st.fpsr & QC != c.fpsr_out & QC {
        diffs.push(format!(
            "fpsr.QC: host {} emu {}",
            (c.fpsr_out & QC) >> 27,
            (st.fpsr & QC) >> 27
        ));
    }
    if let Some(m) = &c.mem
        && let Some(at) = st.data.iter().zip(&m.after).position(|(a, b)| a != b)
    {
        diffs.push(format!(
            "mem {:#x}: host {:#04x} emu {:#04x} (window +{at:#x}, first of {} differing bytes)",
            m.addr + at as u64,
            m.after[at],
            st.data[at],
            st.data.iter().zip(&m.after).filter(|(a, b)| a != b).count()
        ));
    }
    // The word sits at WORD_PC with `svc` fillers around it: a branch that falls through runs the svc at WORD_PC+4
    // (pc ends at WORD_PC+8); one that jumps the fixed 4 instructions the host harness uses ends at WORD_PC+20.
    if let Some(host_taken) = c.taken {
        let emu_taken = st.pc != WORD_PC + 8;
        if emu_taken != host_taken {
            let said = |t: bool| if t { "taken" } else { "not taken" };
            diffs.push(format!("branch: host {} emu {}", said(host_taken), said(emu_taken)));
        } else if emu_taken && st.pc != WORD_PC + 20 {
            diffs.push(format!("branch target: host +16 emu pc {:#x}", st.pc));
        }
    }
    if let Some(p) = &c.pred {
        for i in 0..16 {
            if st.p[i] != p.after[i] {
                diffs.push(format!("p{i}: host {:#06x} emu {:#06x}", p.after[i], st.p[i]));
            }
        }
    }
    (Outcome::Ran(diffs, st.fpsr), native, Some(st))
}

fn register_json(x: &[u64], v: &[u128], nzcv: u32, fpsr: u32) -> serde_json::Value {
    serde_json::json!({
        "x": x.iter().map(|v| format!("{v:#018x}")).collect::<Vec<_>>(),
        "v": v.iter().map(|v| format!("{v:#034x}")).collect::<Vec<_>>(),
        "nzcv": nzcv, "fpsr": fpsr
    })
}

/// Retain a single compared instruction, not a trace of an arbitrary program.
#[allow(clippy::too_many_arguments)]
fn save_difference(
    dir: &std::path::Path,
    line: &str,
    line_number: usize,
    c: &Case,
    st: &State,
    engine: Engine,
    native: u64,
    differences: &[String],
) -> Result<(), String> {
    let mut input = register_json(&c.x_in, &c.v_in, c.nzcv_in, 0);
    input["fpcr"] = c.fpcr.into();
    let trace = format!("{line}\n");
    let engine_name = match engine {
        Engine::Interp => "interp",
        Engine::Tier3 => "tier3",
        Engine::Tier4 => "tier4",
    };
    let runtime = std::env::current_exe()
        .and_then(std::fs::read)
        .map_err(|e| e.to_string())?;
    let doc = serde_json::json!({
        "schema": "ounce-core/instruction-difference-v1",
        "scope": "first differing compared case in an independent-instruction trace; not an arbitrary program's first divergence",
        "reference_provenance": "supplied trace; hardware origin must be established separately",
        "line_number": line_number,
        "word": format!("{:#010x}", c.word),
        "first_word": c.first.map(|w| format!("{w:#010x}")),
        "harness_pc": format!("{WORD_PC:#x}"),
        "engine": engine_name,
        "tier4_native_instructions_including_wrapper": native,
        "host": {"os": std::env::consts::OS, "arch": std::env::consts::ARCH},
        "runtime_sha256": sha256_hex(&runtime),
        "case_sha256": sha256_hex(trace.as_bytes()),
        "input": input,
        "reference": register_json(&c.x_out, &c.v_out, c.nzcv_out, c.fpsr_out),
        "actual": register_json(&st.x, &st.v, st.nzcv, st.fpsr),
        "comparison": {"excluded_x": [18], "fpsr_mask": format!("{QC:#x}"), "fpcr": c.fpcr,
                       "wrapper": "test word followed by SVC #0; PC/SP are not hardware-reference comparisons"},
        "differences": differences,
        "replay_argv": ["ounce-core", "fuzz-replay", "--engine", engine_name, "case.trace"],
        "replay_cwd": "this bundle directory"
    });
    let bytes = serde_json::to_vec_pretty(&doc).map_err(|e| e.to_string())?;
    std::fs::create_dir(dir).map_err(|e| format!("cannot create new dossier {}: {e}", dir.display()))?;
    std::fs::write(dir.join("case.trace"), trace).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("diagnosis.json"), bytes).map_err(|e| e.to_string())?;
    Ok(())
}

/// Re-execute retained instruction bytes. Success means reproduction, not correctness.
pub fn replay_bundle(args: &[String]) -> i32 {
    match replay_bundle_inner(args) {
        Ok((report, reproduced)) => {
            println!("{report}");
            if reproduced { 0 } else { 1 }
        }
        Err(e) => {
            eprintln!("replay-instruction: {e}");
            2
        }
    }
}

fn replay_bundle_inner(args: &[String]) -> Result<(serde_json::Value, bool), String> {
    if args.len() != 1 && !(args.len() == 3 && args[1] == "--engine") {
        return Err("usage: replay-instruction BUNDLE [--engine interpreter|tier3|tier4]".into());
    }
    let dir = std::path::Path::new(&args[0]);
    let read = |name: &str| -> Result<Vec<u8>, String> {
        let path = dir.join(name);
        if std::fs::metadata(&path).map_err(|e| format!("{name}: {e}"))?.len() > 65536 {
            return Err(format!("{name} exceeds the 64 KiB dossier limit"));
        }
        std::fs::read(path).map_err(|e| format!("{name}: {e}"))
    };
    let manifest = read("diagnosis.json")?;
    let doc: serde_json::Value =
        serde_json::from_slice(&manifest).map_err(|e| format!("invalid diagnosis.json: {e}"))?;
    if doc["schema"] != "ounce-core/instruction-difference-v1" {
        return Err("unsupported dossier schema".into());
    }
    let trace = read("case.trace")?;
    let trace_hash = sha256_hex(&trace);
    if doc["case_sha256"].as_str() != Some(trace_hash.as_str()) {
        return Err("case.trace hash mismatch; no execution performed".into());
    }
    let text = std::str::from_utf8(&trace).map_err(|e| e.to_string())?;
    let lines = text.lines().collect::<Vec<_>>();
    if lines.len() != 1 {
        return Err("dossier must contain exactly one case".into());
    }
    let Line::Test(c) = parse_line(lines[0])? else {
        return Err("dossier must contain a compared T case".into());
    };
    let mut input = register_json(&c.x_in, &c.v_in, c.nzcv_in, 0);
    input["fpcr"] = c.fpcr.into();
    if doc["word"] != format!("{:#010x}", c.word)
        || doc["first_word"] != serde_json::json!(c.first.map(|w| format!("{w:#010x}")))
        || doc["input"] != input
        || doc["reference"] != register_json(&c.x_out, &c.v_out, c.nzcv_out, c.fpsr_out)
    {
        return Err("diagnosis state disagrees with retained case.trace".into());
    }
    if doc["comparison"]["excluded_x"] != serde_json::json!([18])
        || doc["comparison"]["fpsr_mask"] != format!("{QC:#x}")
        || doc["comparison"]["fpcr"] != c.fpcr
    {
        return Err("unsupported comparison scope".into());
    }
    let actual = &doc["actual"];
    let valid_regs = |name: &str, count: usize, width: usize| {
        actual[name].as_array().is_some_and(|values| {
            values.len() == count
                && values.iter().all(|v| {
                    v.as_str().is_some_and(|s| {
                        s.len() == width
                            && s.strip_prefix("0x")
                                .is_some_and(|n| u128::from_str_radix(n, 16).is_ok())
                    })
                })
        })
    };
    if !actual.as_object().is_some_and(|o| o.len() == 4)
        || !valid_regs("x", 31, 18)
        || !valid_regs("v", 32, 34)
        || !actual["nzcv"].as_u64().is_some_and(|n| n <= 15)
        || !actual["fpsr"].as_u64().is_some_and(|n| n <= u32::MAX as u64)
    {
        return Err("malformed recorded actual state".into());
    }
    let recorded_engine = doc["engine"]
        .as_str()
        .and_then(Engine::parse)
        .ok_or("invalid recorded engine")?;
    let engine = if args.len() == 3 {
        Engine::parse_arg(&args[2])?
    } else {
        recorded_engine
    };
    if engine == Engine::Tier4 && !tier4_available() {
        return Err("Tier-4 unavailable; native-jit and a supported host are required".into());
    }
    let (outcome, native, state) = replay_details(&c, engine);
    let actual = state.as_deref().map(|st| register_json(&st.x, &st.v, st.nzcv, st.fpsr));
    let (differences, reference_verdict, execution_outcome) = match outcome {
        Outcome::Ran(differences, _) => {
            if actual.is_none() {
                return Err("missing replay execution state".into());
            }
            let verdict = if differences.is_empty() { "match" } else { "mismatch" };
            (differences, verdict, "completed".to_string())
        }
        Outcome::Unimplemented => (Vec::new(), "not-compared", "unimplemented".to_string()),
        Outcome::Faulted => (Vec::new(), "not-compared", "faulted".to_string()),
        Outcome::OtherError(error) => (Vec::new(), "not-compared", format!("execution-error: {error}")),
    };
    let reproduced = execution_outcome == "completed" && actual.as_ref() == Some(&doc["actual"]);
    let runtime = std::env::current_exe()
        .and_then(std::fs::read)
        .map_err(|e| e.to_string())?;
    Ok((
        serde_json::json!({
            "schema": "ounce-core/instruction-replay-v1",
            "replay_verdict": if reproduced { "reproduced" } else { "changed" },
            "reference_verdict": reference_verdict,
            "execution_outcome": execution_outcome,
            "scope": "retained single-instruction state only; hash checks do not establish reference provenance",
            "case_sha256": trace_hash,
            "diagnosis_sha256": sha256_hex(&manifest),
            "runtime_sha256": sha256_hex(&runtime),
            "recorded_runtime_sha256": doc["runtime_sha256"],
            "engine": format!("{engine:?}"),
            "tier4_native_instructions_including_wrapper": native,
            "host": {"os": std::env::consts::OS, "arch": std::env::consts::ARCH},
            "actual": actual, "differences": differences
        }),
        reproduced,
    ))
}

/// Does the interpreter run a word the host calls UNDEFINED?
fn runs_undefined(word: u32) -> bool {
    let init = Init {
        nzcv: 0,
        x: [0; 31],
        sp: DATA,
        v: [0; 32],
        fpcr: 0,
        data: Vec::new(),
        data_addr: DATA,
        pred: None,
        first: None,
    };
    // A load/store the host calls UNDEFINED that the interpreter decodes would fault here (nothing is mapped), so for
    // that group "the interpreter ran past the decoder" also counts as accepting the word.
    let ldst = (word >> 27) & 1 == 1 && (word >> 25) & 1 == 0;
    matches!(exec(Engine::Interp, word, &init).0, Exec::Done(st) if st.exit == "svc 0" || (ldst && st.exit.starts_with("fault")))
}

/// Returns the optional ISA feature required to execute `word` on hardware, if it belongs to an
/// extension that older ARM64 hosts (e.g. Apple M1) lack while `ounce-core` implements it.
fn word_optional_feature(word: u32) -> Option<&'static str> {
    match decode(word) {
        Instruction::Bfcvt { .. }
        | Instruction::Bfcvtn { .. }
        | Instruction::Bfmlal { .. }
        | Instruction::Bfdot { .. }
        | Instruction::Bfmmla { .. } => Some("bf16"),
        Instruction::SimdMmla { .. } => Some("i8mm"),
        Instruction::SimdByElement {
            op: crate::cpu::instructions::SimdElemOp::Dot { n_signed, m_signed },
            ..
        } if n_signed != m_signed => Some("i8mm"),
        _ => None,
    }
}

#[derive(Default)]
struct Tally {
    host_undefined: u64,
    host_lacks_feature: u64,
    emu_runs_undefined: u64,
    executed: u64,
    matched: u64,
    unimplemented: u64,
    other_errors: u64,
    value_mismatch: u64,
    fpsr_exc_only: u64,
    qc_mismatch: u64,
    /// Executed cases that carried a data window / predicates, and how many of those differed in them.
    mem_cases: u64,
    mem_mismatch: u64,
    pred_cases: u64,
    pred_mismatch: u64,
    /// `S` lines: the host faulted; the emulator faulted too / did not.
    host_faulted: u64,
    fault_agree: u64,
    fault_disagree: u64,
    host_skipped: BTreeMap<String, u64>,
}

fn class(word: u32) -> u32 {
    word & 0xFFE0_FC00
}

pub fn run(args: &[String]) -> i32 {
    let mut show = 20usize;
    let mut dossier: Option<std::path::PathBuf> = None;
    let mut dossier_saved = false;
    let mut top = 60usize;
    let mut list_unimpl = false;
    let mut strict_unimpl = false;
    // `--filter MASK:VALUE` (hex): also count executed/matching words with `word & MASK == VALUE`, for per-class evidence
    let mut filter: Vec<(u32, u32)> = Vec::new();
    let (mut f_exec, mut f_match) = (0u64, 0u64);
    let mut input = None;
    let mut results_path: Option<std::path::PathBuf> = None;
    // `--cpu=` / `OUNCE_CPU` pick the engine too (`--engine` overrides them).
    let mut engine = match crate::cpu::CpuTier::explicit() {
        None => Engine::Interp,
        Some(tier) => match Engine::parse_arg(tier.report_label()) {
            Ok(e) => e,
            Err(e) => {
                eprintln!("fuzz-replay --cpu: {e}");
                return 2;
            }
        },
    };
    let mut ee = false;
    let mut seed = 1u64;
    let mut count = 20_000u64;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--show" => show = it.next().and_then(|v| v.parse().ok()).unwrap_or(20),
            "--filter" => {
                let spec = it.next().cloned().unwrap_or_default();
                let p = |x: Option<&str>| x.and_then(|v| u32::from_str_radix(v.trim_start_matches("0x"), 16).ok());
                let mut parts = spec.split(':');
                match (p(parts.next()), p(parts.next())) {
                    (Some(m), Some(v)) => filter.push((m, v)),
                    _ => {
                        eprintln!("--filter MASK:VALUE (hex)");
                        return 2;
                    }
                }
            }
            "--first-difference" => match it.next() {
                Some(path) => dossier = Some(path.into()),
                None => {
                    eprintln!("--first-difference requires a new directory");
                    return 2;
                }
            },
            "--results" => match it.next() {
                Some(path) => results_path = Some(path.into()),
                None => {
                    eprintln!("--results requires a new file name");
                    return 2;
                }
            },
            "--list-unimplemented" => list_unimpl = true,
            "--strict-unimplemented" => strict_unimpl = true,
            "--top" => top = it.next().and_then(|v| v.parse().ok()).unwrap_or(60),
            "--engine" => match Engine::parse_arg(it.next().map(String::as_str).unwrap_or("")) {
                Ok(e) => engine = e,
                Err(e) => {
                    eprintln!("fuzz-replay --engine: {e}");
                    return 2;
                }
            },
            "--engine-vs-engine" => ee = true,
            "--seed" => seed = it.next().and_then(|v| v.parse().ok()).unwrap_or(1),
            "--count" => count = it.next().and_then(|v| v.parse().ok()).unwrap_or(20_000),
            _ => input = Some(a.clone()),
        }
    }
    if dossier.as_ref().is_some_and(|p| p.exists()) {
        eprintln!("--first-difference requires a new directory; existing evidence is never overwritten");
        return 2;
    }
    if results_path.as_ref().is_some_and(|p| p.exists()) {
        eprintln!("--results requires a new file; existing evidence is never overwritten");
        return 2;
    }
    if results_path.is_some() && ee {
        eprintln!("--results needs a reference trace, not --engine-vs-engine");
        return 2;
    }
    if ee {
        if dossier.is_some() {
            eprintln!("--first-difference currently requires a reference trace, not --engine-vs-engine");
            return 2;
        }
        if count == 0 {
            eprintln!("--count must be positive; no cases would be compared");
            return 2;
        }
        return run_engines(seed, count, show);
    }
    let Some(input) = input else {
        eprintln!(
            "usage: fuzz-replay [--show N] [--top N] [--filter MASK:VALUE]... [--list-unimplemented] [--strict-unimplemented] [--engine interp|tier3|tier4] [--first-difference NEW-DIR] [--results NEW-FILE] <trace-file|->"
        );
        eprintln!("       fuzz-replay --engine-vs-engine [--seed N] [--count N] [--show N]");
        return 2;
    };
    if engine == Engine::Tier4 && !tier4_available() {
        eprintln!("tier4 is not available (build with --features native-jit on a supported host)");
        return 2;
    }
    let reader: Box<dyn BufRead> = if input == "-" {
        Box::new(std::io::BufReader::new(std::io::stdin()))
    } else {
        match std::fs::File::open(&input) {
            Ok(f) => Box::new(std::io::BufReader::new(f)),
            Err(e) => {
                eprintln!("{input}: {e}");
                return 2;
            }
        }
    };
    // One TSV row per reference case: line, fpcr, word, status, fpsr-exception-flags-differ, detail.
    let mut results = match results_path.as_ref().map(std::fs::File::create_new) {
        Some(Ok(f)) => Some(std::io::BufWriter::new(f)),
        Some(Err(e)) => {
            eprintln!("--results: {e}");
            return 2;
        }
        None => None,
    };
    let mut record = |n: usize, fpcr: u32, word: u32, status: &str, exc: bool, detail: &str| {
        if let Some(w) = results.as_mut() {
            use std::io::Write;
            let _ = writeln!(w, "{n}\t{fpcr:#x}\t{word:08x}\t{status}\t{}\t{detail}", u8::from(exc));
        }
    };
    let mut t = Tally::default();
    let mut host_missing = HostMissing::default();
    let mut host_info: Option<HostInfo> = None;
    let mut native_cases = 0u64;
    let mut mism_classes: BTreeMap<u32, (u64, u32)> = BTreeMap::new();
    let mut unimpl_classes: BTreeMap<u32, (u64, u32)> = BTreeMap::new();
    let mut accepts: BTreeMap<u32, (u64, u32)> = BTreeMap::new();
    let mut exc_classes: BTreeMap<u32, (u64, u32)> = BTreeMap::new();
    let mut shown = 0;
    // per FPCR value: (executed, value mismatches, matching results whose exception flags differ)
    let mut by_fpcr: BTreeMap<u32, (u64, u64, u64)> = BTreeMap::new();
    let mut ran_classes = std::collections::BTreeSet::new();
    for (n, line) in reader.lines().enumerate() {
        let line = match line {
            Ok(line) => line,
            Err(e) => {
                eprintln!("line {}: trace read error: {e}", n + 1);
                return 2;
            }
        };
        let parsed = match parse_line(&line) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("line {}: {e}", n + 1);
                return 2;
            }
        };
        match parsed {
            Line::HostMissing(m) => {
                host_missing.bf16 |= m.bf16;
                host_missing.i8mm |= m.i8mm;
            }
            Line::Undefined(w) => {
                t.host_undefined += 1;
                if runs_undefined(w) {
                    let host_lacks = match word_optional_feature(w) {
                        Some("bf16") => host_missing.bf16,
                        Some("i8mm") => host_missing.i8mm,
                        _ => false,
                    };
                    if host_lacks {
                        record(n + 1, 0, w, "host-lacks-feature", false, "");
                        t.host_lacks_feature += 1;
                    } else {
                        record(n + 1, 0, w, "host-undefined", false, "");
                        t.emu_runs_undefined += 1;
                        accepts.entry(class(w)).or_insert((0, w)).0 += 1;
                    }
                } else {
                    record(n + 1, 0, w, "host-undefined", false, "");
                }
            }
            Line::Host(info) => host_info = Some(info),
            Line::Skipped(reason, w) => {
                *t.host_skipped.entry(reason.clone()).or_default() += 1;
                record(n + 1, 0, w, "host-skipped", false, &reason);
            }
            Line::Fault(c, sig) => {
                t.host_faulted += 1;
                match replay_fault(&c, engine) {
                    Outcome::Faulted => {
                        t.fault_agree += 1;
                        record(n + 1, 0, c.word, "fault-agree", false, &sig);
                    }
                    Outcome::Unimplemented => {
                        t.unimplemented += 1;
                        record(n + 1, 0, c.word, "unsupported", false, &sig);
                        unimpl_classes.entry(class(c.word)).or_insert((0, c.word)).0 += 1;
                    }
                    Outcome::OtherError(e) => {
                        t.other_errors += 1;
                        record(n + 1, 0, c.word, "error", false, &e);
                        if shown < show {
                            shown += 1;
                            println!("ERROR {:08x}: {e}", c.word);
                        }
                    }
                    Outcome::Ran(diffs, _) => {
                        t.fault_disagree += 1;
                        t.value_mismatch += 1;
                        mism_classes.entry(class(c.word)).or_insert((0, c.word)).0 += 1;
                        record(n + 1, 0, c.word, "mismatch", false, &diffs.join(" | "));
                        if shown < show {
                            shown += 1;
                            println!("MISMATCH {:08x} host {sig} (guard page access)", c.word);
                            for d in &diffs {
                                println!("    {d}");
                            }
                        }
                    }
                }
            }
            Line::Test(c) => {
                let (outcome, native, state) = replay_details(&c, engine);
                native_cases += u64::from(native > 0);
                match outcome {
                    Outcome::Unimplemented => {
                        record(n + 1, c.fpcr, c.word, "unsupported", false, "");
                        t.unimplemented += 1;
                        if list_unimpl {
                            println!("UNIMPL {:08x}", c.word);
                        }
                        unimpl_classes.entry(class(c.word)).or_insert((0, c.word)).0 += 1;
                    }
                    Outcome::OtherError(e) => {
                        record(n + 1, c.fpcr, c.word, "error", false, &e);
                        t.other_errors += 1;
                        if shown < show {
                            shown += 1;
                            println!("ERROR {:08x}: {e}", c.word);
                        }
                    }
                    Outcome::Faulted => unreachable!("replay_details never reports a host fault"),
                    Outcome::Ran(diffs, fpsr) => {
                        t.executed += 1;
                        if c.mem.is_some() {
                            t.mem_cases += 1;
                            t.mem_mismatch += u64::from(diffs.iter().any(|d| d.starts_with("mem ")));
                        }
                        if c.pred.is_some() {
                            t.pred_cases += 1;
                            t.pred_mismatch += u64::from(
                                diffs
                                    .iter()
                                    .any(|d| d.starts_with('p') && d[1..].starts_with(|ch: char| ch.is_ascii_digit())),
                            );
                        }
                        {
                            let e = by_fpcr.entry(c.fpcr).or_insert((0, 0, 0));
                            e.0 += 1;
                            e.1 += !diffs.is_empty() as u64;
                            e.2 += (diffs.is_empty() && fpsr & EXC != c.fpsr_out & EXC) as u64;
                        }
                        if filter.iter().any(|&(m, v)| c.word & m == v) {
                            f_exec += 1;
                            f_match += diffs.is_empty() as u64;
                        }
                        ran_classes.insert(class(c.word));
                        let exc_differs = fpsr & EXC != c.fpsr_out & EXC;
                        let detail = if diffs.is_empty() && exc_differs {
                            format!("fpsr flags: host {:#x} emu {:#x}", c.fpsr_out & EXC, fpsr & EXC)
                        } else {
                            diffs.iter().take(4).cloned().collect::<Vec<_>>().join(" | ")
                        };
                        record(
                            n + 1,
                            c.fpcr,
                            c.word,
                            if diffs.is_empty() { "match" } else { "mismatch" },
                            exc_differs,
                            &detail,
                        );
                        if diffs.is_empty() {
                            t.matched += 1;
                            if exc_differs {
                                t.fpsr_exc_only += 1;
                                exc_classes.entry(class(c.word)).or_insert((0, c.word)).0 += 1;
                            }
                        } else {
                            t.value_mismatch += 1;
                            if let Some(dir) = dossier.as_ref().filter(|_| !dossier_saved) {
                                let Some(st) = state.as_deref() else {
                                    eprintln!("dossier: missing execution state");
                                    return 2;
                                };
                                if let Err(e) = save_difference(dir, &line, n + 1, &c, st, engine, native, &diffs) {
                                    eprintln!("dossier: {e}");
                                    return 2;
                                }
                                dossier_saved = true;
                            }
                            if diffs.iter().any(|d| d.starts_with("fpsr.QC")) {
                                t.qc_mismatch += 1;
                            }
                            mism_classes.entry(class(c.word)).or_insert((0, c.word)).0 += 1;
                            if shown < show {
                                shown += 1;
                                println!("MISMATCH {:08x} nzcv_in={:x} fpcr={:#x}", c.word, c.nzcv_in, c.fpcr);
                                for d in diffs.iter().take(6) {
                                    println!("    {d}");
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    if t.host_undefined + t.executed + t.unimplemented + t.other_errors + t.host_faulted == 0 {
        if let Some(HostInfo {
            sve_vl,
            skip: Some(reason),
        }) = &host_info
        {
            println!("SKIPPED (host): {reason} (host SVE vector length {sve_vl} bytes); nothing was compared");
            return 0;
        }
        eprintln!("trace contains no cases; nothing was compared");
        return 2;
    }
    println!("--- fuzz-replay summary ---");
    println!("engine:                         {engine:?}");
    if engine == Engine::Tier4 {
        println!("host replay: words where Tier-4 ran >=1 native insn (the svc wrapper counts): {native_cases}");
    }
    println!(
        "host executed (not SIGILL):     {}",
        t.executed + t.unimplemented + t.other_errors + t.fault_agree + t.fault_disagree
    );
    println!("host UNDEFINED (SIGILL):        {}", t.host_undefined);
    println!(
        "emulator unimplemented:         {} ({} classes)",
        t.unimplemented,
        unimpl_classes.len()
    );
    println!("emulator other errors:          {}", t.other_errors);
    println!("emulator executed:              {}", t.executed);
    println!("  distinct classes executed:    {}", ran_classes.len());
    println!("  exact match (X,V,NZCV,QC):    {}", t.matched);
    println!(
        "  MISMATCH:                     {} ({} with QC wrong)",
        t.value_mismatch, t.qc_mismatch
    );
    println!(
        "  FPSR exception flags (IOC DZC OFC UFC IXC IDC) differ on matching results: {}",
        t.fpsr_exc_only
    );
    if t.host_lacks_feature > 0 {
        println!("host lacks optional feature (skipped): {}", t.host_lacks_feature);
    }
    if let Some(info) = &host_info {
        println!("host SVE vector length (bytes): {}", info.sve_vl);
    }
    if t.mem_cases > 0 {
        println!(
            "memory cases compared (X, V, NZCV, data window): {}, with the data window or registers differing: {}",
            t.mem_cases, t.mem_mismatch
        );
    }
    if t.pred_cases > 0 {
        println!(
            "predicate cases compared (P0-P15 as well): {}, with a predicate differing: {}",
            t.pred_cases, t.pred_mismatch
        );
    }
    if t.host_faulted > 0 {
        println!(
            "host faulted (SIGSEGV/SIGBUS on a guard page): {} (emulator also faulted {}, emulator ran the word {}, rest unimplemented or errors)",
            t.host_faulted, t.fault_agree, t.fault_disagree
        );
    }
    if !t.host_skipped.is_empty() {
        let list: Vec<String> = t.host_skipped.iter().map(|(k, v)| format!("{k}: {v}")).collect();
        println!(
            "host skipped, not run ({}): {}",
            list.join(", "),
            t.host_skipped.values().sum::<u64>()
        );
    }
    println!(
        "emulator runs a word the host calls UNDEFINED: {}",
        t.emu_runs_undefined
    );
    if by_fpcr.len() > 1 {
        println!("by FPCR (value: executed, value mismatches, exception-flag-only differences):");
        for (k, (e, m, x)) in &by_fpcr {
            println!("  fpcr {k:#010x}: {e}, {m}, {x}");
        }
    }
    if !filter.is_empty() {
        println!(
            "filter (any of {} masks): executed {f_exec}, exact match {f_match}, mismatch {}",
            filter.len(),
            f_exec - f_match
        );
    }
    let dump = |title: &str, m: &BTreeMap<u32, (u64, u32)>| {
        if m.is_empty() {
            return;
        }
        println!("{title} (class = word & 0xFFE0FC00: count, example):");
        let mut v: Vec<_> = m.iter().collect();
        v.sort_by_key(|&(_, &(count, _))| std::cmp::Reverse(count));
        for (k, (cnt, ex)) in v.iter().take(top) {
            println!("  {k:#010x} {cnt:>6} {ex:#010x}");
        }
    };
    dump("mismatching classes", &mism_classes);
    dump(
        "classes whose matching results differ only in FPSR exception flags",
        &exc_classes,
    );
    dump("unimplemented classes", &unimpl_classes);
    dump("classes the emulator runs but the host rejects", &accepts);
    if strict_unimpl && t.unimplemented > 0 {
        println!(
            "--strict-unimplemented: emulator unimplemented {} counts as a failure",
            t.unimplemented
        );
    }
    if t.value_mismatch + t.other_errors + t.emu_runs_undefined > 0 || (strict_unimpl && t.unimplemented > 0) {
        1
    } else {
        0
    }
}

fn tier4_available() -> bool {
    #[cfg(feature = "native-jit")]
    {
        crate::cpu::tier4::Tier4JitEngine::new().unavailable.is_none()
    }
    #[cfg(not(feature = "native-jit"))]
    {
        false
    }
}

/// xoshiro256** seeded through splitmix64 (same family as the host fuzzer).
struct Rng([u64; 4]);

impl Rng {
    fn new(seed: u64) -> Self {
        let mut z = seed;
        let mut next = || {
            z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut x = z;
            x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            x ^ (x >> 31)
        };
        Rng([next(), next(), next(), next()])
    }

    fn next(&mut self) -> u64 {
        let s = &mut self.0;
        let r = s[1].wrapping_mul(5).rotate_left(7).wrapping_mul(9);
        let t = s[1] << 17;
        s[2] ^= s[0];
        s[3] ^= s[1];
        s[1] ^= s[2];
        s[0] ^= s[3];
        s[2] ^= t;
        s[3] = s[3].rotate_left(45);
        r
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

const F32_SPECIAL: [u32; 12] = [
    0,
    0x8000_0000,
    0x3f80_0000,
    0xbf80_0000,
    0x7f80_0000,
    0xff80_0000,
    0x7fc0_0000,
    0x7f80_0001,
    0x0000_0001,
    0x7f7f_ffff,
    0x0080_0000,
    0x4b00_0000,
];
const F64_SPECIAL: [u64; 12] = [
    0,
    0x8000_0000_0000_0000,
    0x3ff0_0000_0000_0000,
    0xbff0_0000_0000_0000,
    0x7ff0_0000_0000_0000,
    0xfff0_0000_0000_0000,
    0x7ff8_0000_0000_0000,
    0x7ff0_0000_0000_0001,
    1,
    0x7fef_ffff_ffff_ffff,
    0x0010_0000_0000_0000,
    0x4330_0000_0000_0000,
];

fn rand_x(r: &mut Rng) -> u64 {
    match r.below(10) {
        0 => 0,
        1 => 1,
        2 => u64::MAX,
        3 => r.below(0x100),
        4 | 5 => (DATA + 0x400 + r.below(0x1000)) & if r.below(2) == 0 { !7 } else { !0 },
        6 => [
            0x8000_0000,
            0x7fff_ffff,
            0xffff_ffff,
            0x8000_0000_0000_0000,
            0x7fff_ffff_ffff_ffff,
        ][r.below(5) as usize],
        _ => r.next(),
    }
}

fn rand_v(r: &mut Rng) -> u128 {
    let lane = |r: &mut Rng, w: u32| -> u64 {
        match w {
            0 => F32_SPECIAL[r.below(12) as usize] as u64,
            1 => F64_SPECIAL[r.below(12) as usize],
            _ => r.next(),
        }
    };
    match r.below(6) {
        0 => 0,
        1 => {
            let l = lane(r, 0);
            (0..4).fold(0u128, |a, i| {
                a | ((if r.below(2) == 0 { l } else { lane(r, 0) }) as u128) << (32 * i)
            })
        }
        2 => (lane(r, 1) as u128) | (lane(r, 1) as u128) << 64,
        3 => {
            let b = r.next() as u8;
            u128::from_ne_bytes([b; 16])
        }
        _ => (r.next() as u128) | (r.next() as u128) << 64,
    }
}

fn rand_init(r: &mut Rng) -> Init {
    let mut x = [0u64; 31];
    for v in x.iter_mut() {
        *v = rand_x(r);
    }
    let mut v = [0u128; 32];
    for q in v.iter_mut() {
        *q = rand_v(r);
    }
    // Aliased registers make rd == rn/rm cases likely.
    if r.below(4) == 0 {
        v[1] = v[0];
    }
    if r.below(4) == 0 {
        v[2] = v[0];
    }
    let mut data = vec![0u8; DATA_LEN];
    for ch in data.chunks_mut(8) {
        ch.copy_from_slice(&r.next().to_le_bytes());
    }
    let sp = if r.below(2) == 0 {
        DATA + 0x1000
    } else {
        (DATA + 0x400 + r.below(0x1000)) & !0xF
    };
    let fpcr = [0, 0, 0, 0x0040_0000, 0x0080_0000, 0x0100_0000, 0x0200_0000, 0x0300_0000][r.below(8) as usize];
    Init {
        nzcv: r.below(16) as u32,
        x,
        sp,
        v,
        fpcr,
        data,
        data_addr: DATA,
        pred: None,
        first: None,
    }
}

/// A random word the decoder accepts (rejection sampling per top-level group, bits 28:25).
fn rand_word(r: &mut Rng) -> u32 {
    let mut w = r.next() as u32;
    for _ in 0..64 {
        w = (r.next() as u32 & !(0xF << 25)) | ((r.below(16) as u32) << 25);
        if !matches!(decode(w), Instruction::Unimplemented { .. }) {
            break;
        }
    }
    w
}

/// Engine-vs-engine mode: needs no host. Random decoder-accepted words and inputs (including a data
/// page and pointer-like registers) run through the interpreter, Tier-3 and, if built, Tier-4.
/// Compared: every X, SP, PC, V, NZCV, FPSR, FPCR, the exit, and the data page.
pub fn run_engines(seed: u64, count: u64, show: usize) -> i32 {
    let tier4 = tier4_available();
    if !tier4 {
        eprintln!("note: tier4 not available in this build/host; comparing interpreter vs Tier-3 only");
    }
    let mut r = Rng::new(seed);
    let (mut unimpl, mut compared, mut native_words, mut tier4_n) = (0u64, 0u64, 0u64, 0u64);
    let mut mism = [0u64; 2];
    let mut shown = 0;
    let mut classes = std::collections::BTreeSet::new();
    let mut exits: BTreeMap<String, u64> = BTreeMap::new();
    let mut by_class: BTreeMap<(usize, u32), (u64, u32)> = BTreeMap::new();
    for _ in 0..count {
        let word = rand_word(&mut r);
        let init = rand_init(&mut r);
        let reference = match exec(Engine::Interp, word, &init).0 {
            Exec::Done(st) => st,
            _ => {
                unimpl += 1;
                continue;
            }
        };
        compared += 1;
        classes.insert(class(word));
        *exits
            .entry(reference.exit.split(' ').next().unwrap_or("").to_string())
            .or_default() += 1;
        for (k, (eng, name)) in [(Engine::Tier3, "tier3"), (Engine::Tier4, "tier4")]
            .into_iter()
            .enumerate()
        {
            if eng == Engine::Tier4 && !tier4 {
                continue;
            }
            let (res, native) = exec(eng, word, &init);
            if eng == Engine::Tier4 {
                tier4_n += 1;
                native_words += u64::from(native > 0);
            }
            let d = match res {
                Exec::Done(st) => diff_states(&reference, &st, "interp", name),
                other => vec![format!("{name}: {other:?}")],
            };
            if !d.is_empty() {
                mism[k] += 1;
                by_class.entry((k, class(word))).or_insert((0, word)).0 += 1;
                if shown < show {
                    shown += 1;
                    println!("MISMATCH {name} {word:08x} (seed {seed})");
                    for l in d.iter().take(6) {
                        println!("    {l}");
                    }
                }
            }
        }
    }
    println!("--- fuzz-replay engine-vs-engine summary (seed {seed}) ---");
    println!("words generated:                {count}");
    println!("interpreter unimplemented/other (skipped): {unimpl}");
    println!(
        "compared:                       {compared} ({} distinct classes)",
        classes.len()
    );
    println!("  interpreter exits:            {exits:?}");
    println!("  tier3 vs interp MISMATCH:     {}", mism[0]);
    if tier4 {
        println!("  tier4 vs interp MISMATCH:     {}", mism[1]);
        println!(
            "  engine-vs-engine: words where Tier-4 ran >=1 native insn (the svc wrapper counts): {native_words} of {tier4_n} (the rest fell back to Tier-3/interpreter)"
        );
    }
    if !by_class.is_empty() {
        println!("mismatching classes (tier: 0=tier3 1=tier4; class = word & 0xFFE0FC00: count, example):");
        for ((k, c), (n, ex)) in &by_class {
            println!("  {k} {c:#010x} {n:>6} {ex:#010x}");
        }
    }
    i32::from(mism[0] + mism[1] > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(word: u32, v: &[(usize, u128)], out_v: &[(usize, u128)], nzcv_in: u32, nzcv_out: u32, fpsr: u32) -> String {
        let mut vi = [0u128; 32];
        let mut vo = [0u128; 32];
        for &(i, x) in v {
            vi[i] = x;
        }
        for &(i, x) in out_v {
            vo[i] = x;
        }
        let xs = vec!["0"; 31].join(" ");
        let f = |a: &[u128; 32]| a.iter().map(|x| format!("{x:032x}")).collect::<Vec<_>>().join(" ");
        format!(
            "T {word:08x} {nzcv_in:x} {xs} {} => {nzcv_out:x} {fpsr:x} {xs} {}",
            f(&vi),
            f(&vo)
        )
    }

    fn case(l: &str) -> Case {
        match parse_line(l).unwrap() {
            Line::Test(c) => *c,
            _ => panic!("not a test line"),
        }
    }

    #[test]
    fn parses_both_line_kinds() {
        assert_eq!(parse_line("U 0fc710c5").unwrap(), Line::Undefined(0x0fc7_10c5));
        assert!(parse_line("T 1 2").is_err());
        assert!(parse_line("garbage").is_err());
    }

    #[test]
    fn tf_line_carries_fpcr_and_t_means_zero() {
        // FMAX S3,S0,S1 of +0 and a denormal: flush-to-zero (FPCR.FZ, bit 24) reads the denormal as zero.
        let t = line(0x1e21_4803, &[(0, 0), (1, 1)], &[(0, 0), (1, 1), (3, 0)], 0, 0, 0x80);
        assert_eq!(case(&t).fpcr, 0);
        let tf = t.replacen("T ", "TF 1000000 ", 1);
        let c = case(&tf);
        assert_eq!(c.fpcr, 0x100_0000);
        assert_eq!(
            replay(&c),
            Outcome::Ran(Vec::new(), 0x80),
            "FZ run must flush the denormal to +0 and raise IDC"
        );
        assert!(
            matches!(replay(&case(&t)), Outcome::Ran(d, _) if !d.is_empty()),
            "FPCR 0 keeps the denormal, so the FZ expectation differs"
        );
        assert!(parse_line("TF 100000000 1e212803").is_err());
    }

    #[test]
    fn parser_rejects_overwide_fields_and_trailing_data() {
        assert!(parse_line("U 1d2800020").is_err());
        assert!(parse_line("U d2800020 extra").is_err());
        let good = line(0x1e22_2820, &[], &[], 0, 0, 0);
        assert!(parse_line(&good).is_ok());
        assert!(parse_line(&(good.clone() + " extra")).is_err());
        for (index, value) in [
            (1, "100000000"),
            (2, "10"),
            (3, "10000000000000000"),
            (67, "10"),
            (68, "100000000"),
        ] {
            let mut tokens = good.split_whitespace().collect::<Vec<_>>();
            tokens[index] = value;
            assert!(
                parse_line(&tokens.join(" ")).is_err(),
                "accepted overwide field {index}"
            );
        }
    }

    #[test]
    fn replay_matches_a_known_good_case() {
        // fadd s0, s1, s2 : 1.0 + 2.0 = 3.0 (upper lanes cleared)
        let l = line(
            0x1e22_2820,
            &[(1, 0x3f80_0000), (2, 0x4000_0000)],
            &[(0, 0x4040_0000), (1, 0x3f80_0000), (2, 0x4000_0000)],
            0,
            0,
            0,
        );
        assert_eq!(replay(&case(&l)), Outcome::Ran(vec![], 0));
    }

    #[test]
    fn hardware_zero_times_infinity_vector_multiply_matches_on_all_engines() {
        let trace = include_str!("../docs/verify/insn-fuzzer/default-nan-mul2d/hardware.trace");
        let c = case(trace);
        for engine in [Engine::Interp, Engine::Tier3, Engine::Tier4] {
            if engine == Engine::Tier4 && !tier4_available() {
                continue;
            }
            match replay_on(&c, engine).0 {
                Outcome::Ran(differences, _) => assert!(differences.is_empty(), "{engine:?}: {differences:?}"),
                outcome => panic!("{engine:?}: {outcome:?}"),
            }
        }
    }

    #[test]
    fn replay_reports_a_wrong_host_result() {
        let l = line(
            0x1e22_2820,
            &[(1, 0x3f80_0000), (2, 0x4000_0000)],
            &[(0, 0x4040_0001), (1, 0x3f80_0000), (2, 0x4000_0000)],
            0,
            0,
            0,
        );
        match replay(&case(&l)) {
            Outcome::Ran(d, _) => assert!(d.len() == 1 && d[0].starts_with("v0:"), "{d:?}"),
            o => panic!("{o:?}"),
        }
    }

    #[test]
    fn tiers_agree_on_a_known_good_case() {
        let l = line(
            0x1e22_2820,
            &[(1, 0x3f80_0000), (2, 0x4000_0000)],
            &[(0, 0x4040_0000), (1, 0x3f80_0000), (2, 0x4000_0000)],
            0,
            0,
            0,
        );
        for e in [Engine::Tier3, Engine::Tier4] {
            if e == Engine::Tier4 && !tier4_available() {
                continue;
            }
            assert_eq!(replay_on(&case(&l), e).0, Outcome::Ran(vec![], 0), "{e:?}");
        }
    }

    #[test]
    fn engine_vs_engine_small_run_has_no_mismatch() {
        assert_eq!(run_engines(7, 300, 5), 0);
    }

    #[test]
    fn unimplemented_words_are_reported_as_such() {
        let l = line(0x0000_0000, &[], &[], 0, 0, 0);
        assert_eq!(replay(&case(&l)), Outcome::Unimplemented);
    }

    #[test]
    fn strict_unimplemented_flag_fails_a_trace_with_unimplemented_words() {
        // 0x0000_0000 is UDF #0, unimplemented above; the fadd case is the known-good one in
        // replay_matches_a_known_good_case (1.0 + 2.0 = 3.0). Sources: those tests / Arm ARM UDF.
        let unimpl = line(0x0000_0000, &[], &[], 0, 0, 0);
        let good = line(
            0x1e22_2820,
            &[(1, 0x3f80_0000), (2, 0x4000_0000)],
            &[(0, 0x4040_0000), (1, 0x3f80_0000), (2, 0x4000_0000)],
            0,
            0,
            0,
        );
        let dir = std::env::temp_dir();
        let pid = std::process::id();
        let bad_path = dir.join(format!("ounce_fuzz_strict_unimpl_{pid}.trace"));
        std::fs::write(&bad_path, format!("{unimpl}\n")).unwrap();
        let path = bad_path.to_str().unwrap().to_string();
        assert_eq!(run(std::slice::from_ref(&path)), 0, "default stays summary-only");
        assert_eq!(run(&["--strict-unimplemented".to_string(), path.clone()]), 1);
        std::fs::remove_file(&bad_path).unwrap();
        let ok_path = dir.join(format!("ounce_fuzz_strict_ok_{pid}.trace"));
        std::fs::write(&ok_path, format!("{good}\n")).unwrap();
        assert_eq!(
            run(&[
                "--strict-unimplemented".to_string(),
                ok_path.to_str().unwrap().to_string()
            ]),
            0
        );
        std::fs::remove_file(&ok_path).unwrap();
    }

    #[test]
    fn host_missing_feature_header_skips_only_declared_optional_extensions() {
        assert_eq!(
            parse_line("F missing=bf16,i8mm").unwrap(),
            Line::HostMissing(HostMissing { bf16: true, i8mm: true })
        );
        assert_eq!(
            parse_line("F missing=bf16").unwrap(),
            Line::HostMissing(HostMissing {
                bf16: true,
                i8mm: false
            })
        );
        assert!(parse_line("F").is_err());
        assert!(parse_line("F missing=").is_err());
        assert!(parse_line("F missing=sve").is_err());
        assert!(parse_line("F missing=bf16 extra").is_err());

        // BFDOT (bf16), USDOT (i8mm), SDOT (dotprod, NOT i8mm), MOV X0,#1 (base)
        assert_eq!(word_optional_feature(0x6E47_FCCB), Some("bf16"));
        assert_eq!(word_optional_feature(0x4E87_9CCE), Some("i8mm"));
        assert_eq!(word_optional_feature(0x4E87_94CE), None);
        assert_eq!(word_optional_feature(0xD280_0020), None);

        let dir = std::env::temp_dir();
        let pid = std::process::id();
        // Declared missing bf16+i8mm: U of BFDOT + USDOT passes (exit 0)
        let ok_path = dir.join(format!("ounce_fuzz_missing_ok_{pid}.trace"));
        std::fs::write(&ok_path, "F missing=bf16,i8mm\nU 6e47fccb\nU 4e879cce\n").unwrap();
        assert_eq!(run(&[ok_path.to_str().unwrap().to_string()]), 0);
        std::fs::remove_file(&ok_path).unwrap();

        // Without F header: U of BFDOT fails as emu_runs_undefined (exit 1)
        let strict_path = dir.join(format!("ounce_fuzz_missing_strict_{pid}.trace"));
        std::fs::write(&strict_path, "U 6e47fccb\n").unwrap();
        assert_eq!(run(&[strict_path.to_str().unwrap().to_string()]), 1);
        std::fs::remove_file(&strict_path).unwrap();

        // Even with F missing=bf16,i8mm, U of SDOT or MOV must still fail (exit 1)
        let bad_path = dir.join(format!("ounce_fuzz_missing_bad_{pid}.trace"));
        std::fs::write(&bad_path, "F missing=bf16,i8mm\nU 4e8794ce\n").unwrap();
        assert_eq!(run(&[bad_path.to_str().unwrap().to_string()]), 1);
        std::fs::remove_file(&bad_path).unwrap();

        // Partial header (bf16 only) must still fail on an i8mm U word (exit 1), and an F-only trace is empty (exit 2)
        let partial_path = dir.join(format!("ounce_fuzz_missing_partial_{pid}.trace"));
        std::fs::write(&partial_path, "F missing=bf16\nU 4e879cce\n").unwrap();
        assert_eq!(run(&[partial_path.to_str().unwrap().to_string()]), 1);
        std::fs::remove_file(&partial_path).unwrap();

        let empty_f_path = dir.join(format!("ounce_fuzz_missing_empty_{pid}.trace"));
        std::fs::write(&empty_f_path, "F missing=bf16,i8mm\n").unwrap();
        assert_eq!(run(&[empty_f_path.to_str().unwrap().to_string()]), 2);
        std::fs::remove_file(&empty_f_path).unwrap();
    }
    // ---- memory (`M`), predicate (`P`), fault (`S`), skip (`K`) and host (`H`) records ----------------------------

    const WIN: u64 = 0x1_2345_6000;

    fn hexs(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    /// `T` line with a data window and optional predicates. `x` sets inputs, `xo` the expected outputs.
    #[allow(clippy::too_many_arguments)]
    fn mline(
        word: u32,
        x: &[(usize, u64)],
        xo: &[(usize, u64)],
        before: &[u8],
        after: &[u8],
        pred: Option<([u16; 16], [u16; 16])>,
        nzcv: (u32, u32),
    ) -> String {
        let (mut xi, mut xe) = ([0u64; 31], [0u64; 31]);
        for &(i, v) in x {
            xi[i] = v;
            xe[i] = v; // unchanged unless overridden below
        }
        for &(i, v) in xo {
            xe[i] = v;
        }
        let xs = |a: &[u64; 31]| a.iter().map(|v| format!("{v:x}")).collect::<Vec<_>>().join(" ");
        let vs = vec!["0".repeat(32); 32].join(" ");
        let ps = |p: &[u16; 16]| p.iter().map(|v| format!("{v:04x}")).collect::<Vec<_>>().join(" ");
        let (pin, pout) = match &pred {
            Some((a, b)) => (format!(" P {}", ps(a)), format!(" P {}", ps(b))),
            None => (String::new(), String::new()),
        };
        format!(
            "T {word:08x} {:x} {} {vs} M {WIN:x} {}{pin} => {:x} 0 {} {vs} M {}{pout}",
            nzcv.0,
            xs(&xi),
            hexs(before),
            nzcv.1,
            xs(&xe),
            hexs(after)
        )
    }

    fn assert_agrees(line: &str) {
        let c = case(line);
        for engine in [Engine::Interp, Engine::Tier3] {
            assert_eq!(replay_on(&c, engine).0, Outcome::Ran(vec![], 0), "{engine:?}: {line}");
        }
    }

    #[test]
    fn parses_memory_and_predicate_sections_and_keeps_old_lines_valid() {
        let plain = line(0x1e22_2820, &[], &[], 0, 0, 0);
        assert!(case(&plain).mem.is_none() && case(&plain).pred.is_none());
        let p0: [u16; 16] = std::array::from_fn(|i| 0x1111 * i as u16);
        let p1: [u16; 16] = std::array::from_fn(|i| 0xffff - i as u16);
        let l = mline(
            0xf900_0401,
            &[(0, WIN)],
            &[],
            &[1, 2, 3, 4],
            &[9, 8, 7, 6],
            Some((p0, p1)),
            (0, 0),
        );
        let c = case(&l);
        let m = c.mem.as_ref().unwrap();
        assert_eq!(
            (m.addr, m.before.as_slice(), m.after.as_slice()),
            (WIN, &[1u8, 2, 3, 4][..], &[9u8, 8, 7, 6][..])
        );
        assert_eq!(c.pred, Some(PredBlock { before: p0, after: p1 }));
        // a short P section, odd hex, an oversized window and a resized window are errors
        let short_p = l.rsplit_once(' ').unwrap().0;
        assert!(parse_line(short_p).is_err(), "15 predicates must be rejected");
        let odd = mline(0xf900_0401, &[], &[], &[1, 2], &[1, 2], None, (0, 0)).replace("0102 =>", "010 =>");
        assert!(parse_line(&odd).is_err());
        let big = mline(0xf900_0401, &[], &[], &[0; 4097], &[0; 4097], None, (0, 0));
        assert!(parse_line(&big).is_err());
        let resized = mline(0xf900_0401, &[], &[], &[1, 2], &[1], None, (0, 0));
        assert!(parse_line(&resized).is_err());
    }

    #[test]
    fn mem_section_must_be_on_both_sides() {
        let l = mline(0xf900_0401, &[], &[], &[1, 2], &[1, 2], None, (0, 0));
        // drop the output M section
        let cut = l.rfind(" M ").unwrap();
        assert!(parse_line(&l[..cut]).is_err());
        // drop the input M section
        let start = l.find(" M ").unwrap();
        let end = l.find(" =>").unwrap();
        let no_in = format!("{}{}", &l[..start], &l[end..]);
        assert!(parse_line(&no_in).is_err());
    }

    #[test]
    fn parses_fault_skip_and_host_records() {
        let regs = vec!["0"; 31].join(" ");
        let vs = vec!["0".repeat(32); 32].join(" ");
        let s = format!("S segv f9400001 0 {regs} {vs} M {WIN:x} {}", hexs(&[0; 8]));
        match parse_line(&s).unwrap() {
            Line::Fault(c, sig) => {
                assert_eq!(
                    (sig.as_str(), c.word, c.mem.unwrap().after.len()),
                    ("segv", 0xf940_0001, 0)
                );
            }
            other => panic!("{other:?}"),
        }
        assert!(parse_line(&s.replace("segv", "ill")).is_err());
        assert!(parse_line(&(s.clone() + " extra")).is_err());
        assert_eq!(
            parse_line("K ffr 2519f000").unwrap(),
            Line::Skipped("ffr".into(), 0x2519_f000)
        );
        assert!(parse_line("K ffr").is_err());
        assert!(parse_line("K ffr 2519f000 x").is_err());
        assert_eq!(
            parse_line("H sve_vl=16").unwrap(),
            Line::Host(HostInfo { sve_vl: 16, skip: None })
        );
        assert_eq!(
            parse_line("H sve_vl=0 skip=sve-unavailable").unwrap(),
            Line::Host(HostInfo {
                sve_vl: 0,
                skip: Some("sve-unavailable".into())
            })
        );
        assert!(parse_line("H").is_err());
        assert!(parse_line("H skip=x").is_err());
        assert!(parse_line("H sve_vl=16 junk=1").is_err());
    }

    /// Expected values are derived by hand from the instruction semantics, not copied from an emulator run.
    #[test]
    fn a_tx_line_runs_the_load_exclusive_and_then_the_store_succeeds() {
        let before: [u8; 64] = std::array::from_fn(|i| i as u8);
        let [new_lo, new_hi] = [0x1122_3344_5566_7788u64, 0x99aa_bbcc_ddee_ff00];
        // LDXR X1, [X2]; STXR W3, X4, [X2]: X1 gets the old bytes, W3 = 0 (stored), memory gets X4.
        let mut after = before;
        after[0x10..0x18].copy_from_slice(&new_lo.to_le_bytes());
        let inputs = [(2, WIN + 0x10), (3, 0x55), (4, new_lo)];
        let outputs = [(1, 0x1716_1514_1312_1110), (3, 0)];
        let single = mline(0xc803_7c44, &inputs, &outputs, &before, &after, None, (0, 0));
        let single = single.replacen("T ", "TX c85f7c41 ", 1);
        // LDXP X1, X5, [X2]; STXP W3, X4, X6, [X2]: both halves of the 16 bytes are replaced.
        let mut after_pair = after;
        after_pair[0x18..0x20].copy_from_slice(&new_hi.to_le_bytes());
        let inputs = [(2, WIN + 0x10), (3, 0x55), (4, new_lo), (6, new_hi)];
        let outputs = [(1, 0x1716_1514_1312_1110), (5, 0x1f1e_1d1c_1b1a_1918), (3, 0)];
        let pair = mline(0xc823_1844, &inputs, &outputs, &before, &after_pair, None, (0, 0));
        let pair = pair.replacen("T ", "TX c87f1441 ", 1);
        for l in [&single, &pair] {
            let c = case(l);
            assert!(c.first.is_some(), "{l}");
            for engine in [
                Engine::Interp,
                Engine::Tier3,
                #[cfg(feature = "native-jit")]
                Engine::Tier4,
            ] {
                assert_eq!(replay_on(&c, engine).0, Outcome::Ran(vec![], 0), "{engine:?}: {l}");
            }
        }
        // Without its load-exclusive the same store fails, so the line's host result must be reported as a mismatch.
        let mut alone = case(&single);
        alone.first = None;
        assert!(matches!(replay(&alone), Outcome::Ran(diffs, _) if !diffs.is_empty()));
    }

    /// Expected memory is derived by hand from the instruction semantics, not copied from an emulator run.
    #[test]
    fn store_immediate_writes_the_register_little_endian_at_base_plus_offset() {
        // STR X1, [X0, #8]: address = X0 + 8 = WIN + 0x10 + 8 = WIN + 0x18; the 8 bytes of X1 land there, LSB first.
        let before = [0xa5u8; 64];
        let mut after = before;
        after[0x18..0x20].copy_from_slice(&[0x88, 0x77, 0x66, 0x55, 0x44, 0x33, 0x22, 0x11]);
        let l = mline(
            0xf900_0401,
            &[(0, WIN + 0x10), (1, 0x1122_3344_5566_7788)],
            &[],
            &before,
            &after,
            None,
            (0, 0),
        );
        assert_agrees(&l);
        // The same case with the store one byte off must be reported as a memory difference.
        let mut wrong = after;
        wrong[0x18] = 0x77;
        wrong[0x19] = 0x88;
        let bad = mline(
            0xf900_0401,
            &[(0, WIN + 0x10), (1, 0x1122_3344_5566_7788)],
            &[],
            &before,
            &wrong,
            None,
            (0, 0),
        );
        match replay(&case(&bad)) {
            Outcome::Ran(d, _) => {
                assert_eq!(d.len(), 1, "{d:?}");
                assert!(
                    d[0].starts_with(&format!("mem {:#x}: host 0x77 emu 0x88", WIN + 0x18)),
                    "{d:?}"
                );
            }
            o => panic!("{o:?}"),
        }
    }

    #[test]
    fn load_post_index_zero_extends_and_writes_the_base_back() {
        // LDR W2, [X0], #4 with X0 = WIN + 0x10: loads the word at WIN+0x10 (de ad be ef little-endian = 0xefbeadde),
        // zero-extends it into X2, then X0 becomes WIN + 0x14. Memory is untouched.
        let mut before = [0u8; 32];
        before[0x10..0x14].copy_from_slice(&[0xde, 0xad, 0xbe, 0xef]);
        let l = mline(
            0xb840_4402,
            &[(0, WIN + 0x10), (2, u64::MAX)],
            &[(0, WIN + 0x14), (2, 0xefbe_adde)],
            &before,
            &before,
            None,
            (0, 0),
        );
        assert_agrees(&l);
    }

    #[test]
    fn store_pair_pre_index_writes_both_registers_and_the_updated_base() {
        // STP X1, X2, [X0, #16]! with X0 = WIN + 0x10: base becomes WIN + 0x20, X1 goes at +0x20 and X2 at +0x28.
        let before = [0u8; 64];
        let mut after = before;
        after[0x20..0x28].copy_from_slice(&0x0102_0304_0506_0708u64.to_le_bytes());
        after[0x28..0x30].copy_from_slice(&0xa1a2_a3a4_a5a6_a7a8u64.to_le_bytes());
        let l = mline(
            0xa981_0801,
            &[(0, WIN + 0x10), (1, 0x0102_0304_0506_0708), (2, 0xa1a2_a3a4_a5a6_a7a8)],
            &[(0, WIN + 0x20)],
            &before,
            &after,
            None,
            (0, 0),
        );
        assert_agrees(&l);
    }

    #[test]
    fn predicate_and_is_replayed_with_host_predicates() {
        // AND P0.B, P1/Z, P2.B, P3.B = Pg & Pn & Pm. P1 = 0x3c3c (bits 2-5 and 10-13), P2 = 0xff00 (bits 8-15),
        // P3 = 0x0ff0 (bits 4-11). Bits set in all three: 10 and 11 (0x0c00). All other predicates are unchanged.
        let mut pin = [0u16; 16];
        pin[0] = 0xffff; // overwritten by the zeroing AND
        pin[1] = 0x3c3c;
        pin[2] = 0xff00;
        pin[3] = 0x0ff0;
        let mut pout = pin;
        pout[0] = 0x0c00;
        let l = mline(0x2503_4440, &[], &[], &[0; 16], &[0; 16], Some((pin, pout)), (0, 0));
        assert_agrees(&l);
        let mut wrong = pout;
        wrong[0] = 0x0c01;
        let bad = mline(0x2503_4440, &[], &[], &[0; 16], &[0; 16], Some((pin, wrong)), (0, 0));
        match replay(&case(&bad)) {
            Outcome::Ran(d, _) => assert_eq!(d, vec!["p0: host 0x0c01 emu 0x0c00".to_string()]),
            o => panic!("{o:?}"),
        }
    }

    /// A branch-family T line: all registers zero except x0, flags `nzcv`, the host's branch verdict as a `B` field.
    fn bline(word: u32, x0: u64, nzcv: u32, host: &str) -> String {
        let regs = |x0: u64| {
            let mut r = vec!["0".to_string(); 31];
            r[0] = format!("{x0:x}");
            r.join(" ")
        };
        let vs = vec!["0".repeat(32); 32].join(" ");
        format!(
            "T {word:08x} {nzcv:x} {} {vs} => {nzcv:x} 0 {} {vs} B {host}",
            regs(x0),
            regs(x0)
        )
    }

    #[test]
    fn branch_taken_or_not_is_compared_with_the_host() {
        // CBZ x0,+16 / CBNZ x0,+16 / B.EQ +16 / TBZ x0,#0,+16 / B +16: all jump 4 instructions when taken.
        let (cbz, cbnz, beq, tbz, b) = (
            0xB400_0080u32,
            0xB500_0080u32,
            0x5400_0080u32,
            0x3600_0080u32,
            0x1400_0004u32,
        );
        for (word, x0, nzcv, taken) in [
            (cbz, 0, 0, "1"),
            (cbz, 5, 0, "0"),
            (cbnz, 0, 0, "0"),
            (cbnz, 5, 0, "1"),
            (beq, 0, 0x4, "1"),
            (beq, 0, 0x0, "0"),
            (tbz, 1, 0, "0"),
            (tbz, 2, 0, "1"),
            (b, 0, 0, "1"),
        ] {
            assert_agrees(&bline(word, x0, nzcv, taken));
        }
        for engine in [Engine::Interp, Engine::Tier3] {
            // the host says "not taken" for a CBZ on zero: that is a disagreement and must be reported
            match replay_on(&case(&bline(cbz, 0, 0, "0")), engine).0 {
                Outcome::Ran(d, _) => assert_eq!(d, vec!["branch: host not taken emu taken".to_string()], "{engine:?}"),
                o => panic!("{o:?}"),
            }
        }
        assert!(parse_line(&bline(cbz, 0, 0, "2")).is_err());
    }

    #[test]
    fn host_fault_requires_an_emulator_fault() {
        let regs = |x0: u64| {
            let mut r = vec!["0".to_string(); 31];
            r[0] = format!("{x0:x}");
            r.join(" ")
        };
        let vs = vec!["0".repeat(32); 32].join(" ");
        let s = |x0: u64| format!("S segv f9400001 0 {} {vs} M {WIN:x} {}", regs(x0), hexs(&[0; 64]));
        let parse = |l: String| match parse_line(&l).unwrap() {
            Line::Fault(c, _) => *c,
            o => panic!("{o:?}"),
        };
        // LDR X1, [X0]: one page past the window is unmapped in the emulator, so it faults like the host did.
        assert_eq!(replay_fault(&parse(s(WIN + 0x1000)), Engine::Interp), Outcome::Faulted);
        assert_eq!(replay_fault(&parse(s(WIN + 0x1000)), Engine::Tier3), Outcome::Faulted);
        // Inside the window the emulator completes the load: that is a disagreement with the host fault.
        match replay_fault(&parse(s(WIN + 8)), Engine::Interp) {
            Outcome::Ran(d, _) => assert!(d[0].starts_with("host faulted, emulator did not"), "{d:?}"),
            o => panic!("{o:?}"),
        }
    }

    #[test]
    fn run_reports_memory_fault_skip_and_host_header_lines() {
        let dir = std::env::temp_dir();
        let pid = std::process::id();
        let before = [0xa5u8; 64];
        let mut after = before;
        after[0x18..0x20].copy_from_slice(&[0x88, 0x77, 0x66, 0x55, 0x44, 0x33, 0x22, 0x11]);
        let good = mline(
            0xf900_0401,
            &[(0, WIN + 0x10), (1, 0x1122_3344_5566_7788)],
            &[],
            &before,
            &after,
            None,
            (0, 0),
        );
        let regs = |x0: u64| {
            let mut r = vec!["0".to_string(); 31];
            r[0] = format!("{x0:x}");
            r.join(" ")
        };
        let vs = vec!["0".repeat(32); 32].join(" ");
        let fault = format!(
            "S segv f9400001 0 {} {vs} M {WIN:x} {}",
            regs(WIN + 0x1000),
            hexs(&[0; 64])
        );
        let trace = format!("H sve_vl=0\n{good}\n{fault}\nK mem-unsupported d8000000\n");
        let ok = dir.join(format!("ounce_fuzz_mem_ok_{pid}.trace"));
        std::fs::write(&ok, &trace).unwrap();
        assert_eq!(run(&[ok.to_str().unwrap().to_string()]), 0);
        // a wrong host memory image fails the run
        let bad = dir.join(format!("ounce_fuzz_mem_bad_{pid}.trace"));
        let mut wrong = after;
        wrong[0x1f] = 0x12;
        let bad_line = mline(
            0xf900_0401,
            &[(0, WIN + 0x10), (1, 0x1122_3344_5566_7788)],
            &[],
            &before,
            &wrong,
            None,
            (0, 0),
        );
        std::fs::write(&bad, format!("{bad_line}\n")).unwrap();
        assert_eq!(run(&[bad.to_str().unwrap().to_string()]), 1);
        // a host fault the emulator does not reproduce fails the run
        let disagree = dir.join(format!("ounce_fuzz_mem_fault_{pid}.trace"));
        let inside = format!("S segv f9400001 0 {} {vs} M {WIN:x} {}", regs(WIN + 8), hexs(&[0; 64]));
        std::fs::write(&disagree, format!("{inside}\n")).unwrap();
        assert_eq!(run(&[disagree.to_str().unwrap().to_string()]), 1);
        // an explicit host skip with no cases is reported and exits 0; K lines alone are still an empty trace
        let skip = dir.join(format!("ounce_fuzz_mem_skip_{pid}.trace"));
        std::fs::write(&skip, "H sve_vl=0 skip=sve-unavailable\n").unwrap();
        assert_eq!(run(&[skip.to_str().unwrap().to_string()]), 0);
        let only_k = dir.join(format!("ounce_fuzz_mem_onlyk_{pid}.trace"));
        std::fs::write(&only_k, "H sve_vl=16\nK ffr 2519f000\n").unwrap();
        assert_eq!(run(&[only_k.to_str().unwrap().to_string()]), 2);
        for p in [ok, bad, disagree, skip, only_k] {
            std::fs::remove_file(p).unwrap();
        }
    }

    /// `cpu/sve2_qemu.trace` holds one `qemu-aarch64` result for each SVE/SVE2 data-processing form outside the
    /// auto-vectorisation subset (#648), and the floating-point ones again under a non-default FPCR. Registers,
    /// predicates, NZCV and the whole of FPSR are compared. The test lives here because `ounce-learn` compiles
    /// `src/cpu` without this module.
    #[test]
    fn sve2_data_processing_forms_match_qemu_on_all_tiers() {
        let mut engines = vec![Engine::Interp, Engine::Tier3];
        if tier4_available() {
            engines.push(Engine::Tier4);
        }
        let mut cases = 0;
        let mut wrong = Vec::new();
        for line in include_str!("cpu/sve2_qemu.trace")
            .lines()
            .filter(|l| !l.starts_with('#'))
        {
            let Ok(Line::Test(case)) = parse_line(line) else {
                panic!("not a test case: {line}");
            };
            cases += 1;
            for &engine in &engines {
                match replay_on(&case, engine).0 {
                    Outcome::Ran(diffs, fpsr) if diffs.is_empty() && fpsr == case.fpsr_out => {}
                    other => wrong.push(format!(
                        "{:08x} {engine:?}, FPSR {:#x} expected: {other:?}",
                        case.word, case.fpsr_out
                    )),
                }
            }
        }
        assert!(
            wrong.is_empty(),
            "{} differences, first: {:#?}",
            wrong.len(),
            &wrong[..wrong.len().min(8)]
        );
        assert_eq!(cases, 384);
    }
}
