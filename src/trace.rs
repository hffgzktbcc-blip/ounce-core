//! Register snapshots for `ounce.trace.v1` (`trace_summary.rs`) and the hardware check for the CPU engines: a test steps instructions on the interpreter, writes each
//! register state before and after as a record, and `tools/hwcheck` replays the records on the host CPU and reports
//! the first one where the host and the emulator disagree. It runs on AArch64 hosts with a C compiler.
//!
//! Record layout (little endian, 1584 bytes): `u32 opcode, u32 0, u64 pc, State pre, State post`;
//! `State` is `u64 x[31], u64 sp, u64 v[64] (lo, hi per register), u32 nzcv, fpsr, fpcr, 0` (784 bytes).

use crate::cpu::Cpu;
#[cfg(test)]
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::process::{Command, Stdio};

pub const STATE_BYTES: usize = 784;

/// A snapshot of the registers an instruction in the checked set can read or write.
pub struct State(pub [u8; STATE_BYTES]);

impl State {
    pub fn capture(cpu: &Cpu) -> State {
        let r = &cpu.regs;
        let mut b = [0u8; STATE_BYTES];
        for (i, x) in r.x.iter().enumerate() {
            b[i * 8..i * 8 + 8].copy_from_slice(&x.to_le_bytes());
        }
        b[248..256].copy_from_slice(&r.sp.to_le_bytes());
        for (i, v) in r.v.iter().enumerate() {
            b[256 + i * 16..256 + i * 16 + 16].copy_from_slice(&v.to_le_bytes());
        }
        b[768..772].copy_from_slice(&r.pstate.to_bits().to_le_bytes());
        b[772..776].copy_from_slice(&r.fpsr.to_le_bytes());
        b[776..780].copy_from_slice(&r.fpcr.to_le_bytes());
        State(b)
    }
}

/// Whether `raw` is a register-only data-processing instruction the host can replay in isolation:
/// no memory, branches, system registers, PC-relative addressing, stack pointer operands or
/// pointer authentication (whose keys differ per process).
#[cfg(test)]
pub fn eligible(raw: u32) -> bool {
    let op0 = (raw >> 25) & 0xF;
    let data_proc = matches!(op0, 0b1000 | 0b1001 | 0b0101 | 0b1101 | 0b0111 | 0b1111);
    if !data_proc {
        return false;
    }
    let (rd, rn, rm) = (raw & 0x1F, (raw >> 5) & 0x1F, (raw >> 16) & 0x1F);
    if rd == 18 || rn == 18 || rm == 18 {
        return false; // x18 is reserved by the host platform, so the replay cannot set it
    }
    let sp_class = (raw & 0x1F80_0000) == 0x1100_0000 // add/sub immediate
        || (raw & 0x1F80_0000) == 0x1200_0000 // logical immediate
        || (raw & 0x1FE0_0000) == 0x0B20_0000; // add/sub extended register
    if sp_class && (rd == 31 || rn == 31) {
        return false;
    }
    if (raw & 0x1F00_0000) == 0x1000_0000 {
        return false; // ADR / ADRP
    }
    if (raw & 0x5FE0_0000) == 0x5AC0_0000 && (raw >> 16) & 0x1F == 1 {
        return false; // PAC*/AUT*/XPAC*
    }
    true
}

#[cfg(test)]
const HWCHECK_SOURCE: &str = include_str!("../tools/hwcheck/hwcheck.c");

#[cfg(test)]
/// The C compiler for the replay helper. On Windows it is clang, which has the helper's inline assembler; `cc` there
/// is a GCC that cannot build it.
fn compiler() -> Command {
    if cfg!(windows) {
        let mut clang = Command::new("clang");
        clang.arg("--target=aarch64-pc-windows-msvc");
        clang
    } else {
        Command::new("cc")
    }
}

#[cfg(test)]
/// Builds the replay helper in `dir` with the host C compiler.
pub fn build_helper(dir: &Path) -> Result<PathBuf, String> {
    let source = dir.join("hwcheck.c");
    let binary = dir.join(format!("hwcheck{}", std::env::consts::EXE_SUFFIX));
    std::fs::write(&source, HWCHECK_SOURCE).map_err(|e| format!("could not write the helper source: {e}"))?;
    let status = compiler()
        .arg("-O1")
        .arg("-o")
        .arg(&binary)
        .arg(&source)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .status()
        .map_err(|e| format!("no C compiler found to build the replay helper ({e})"))?;
    if status.success() {
        Ok(binary)
    } else {
        Err("the replay helper did not compile".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// FMAX/FMIN/FMAXNM/FMINNM (scalar and vector) over zeros, infinities, quiet and signalling NaNs and
    /// denormals, under default, flush-to-zero, default-NaN and both FPCR modes: replayed on the host CPU.
    #[test]
    fn float_min_max_edge_cases_match_this_cpu() {
        use crate::mmu::{Memory, Permission};
        if !cfg!(target_arch = "aarch64") || compiler().arg("--version").output().is_err() {
            eprintln!("skipped: needs an AArch64 host and a C compiler");
            return;
        }
        const CODE: u64 = 0x8000_0000;
        let ops: [u32; 12] = [
            0x1E20_4820,
            0x1E20_5820,
            0x1E20_6820,
            0x1E20_7820, // FMAX FMIN FMAXNM FMINNM (S): v0 = op(v1, v0)
            0x1E60_4820,
            0x1E60_5820,
            0x1E60_6820,
            0x1E60_7820, // (D)
            0x4E20_F420,
            0x4EA0_F420,
            0x4E20_C420,
            0x4EA0_C420, // vector .4S
        ];
        let f32s: [u32; 10] = [
            0,
            0x8000_0000,
            0x3F80_0000,
            0xBF80_0000,
            0x7F80_0000,
            0xFF80_0000,
            0x7FC0_0000,
            0x7FA0_0000,
            0xFFC0_0001,
            1,
        ];
        let dir = std::env::temp_dir().join(format!("ounce-minmax-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut file = Vec::new();
        let mut count = 0;
        for &op in &ops {
            let double = op >> 24 == 0x1E && (op & 0x0040_0000) != 0;
            for fpcr in [0u32, 1 << 24, 1 << 25, 3 << 24] {
                for &a in &f32s {
                    for &b in &f32s {
                        let (lo_a, lo_b) = if double {
                            ((a as u64) << 32 | b as u64, (b as u64) << 32 | a as u64)
                        } else {
                            (a as u64 | (b as u64) << 32, b as u64 | (a as u64) << 32)
                        };
                        let wide = |lo: u64| lo as u128 | ((lo ^ 0x0000_0001_0000_0000) as u128) << 64;
                        let mut memory = Memory::new();
                        memory.map_range(CODE, 4096, Permission::READ_WRITE_EXECUTE);
                        memory.write_u32(CODE, op).unwrap();
                        let mut cpu = Cpu::new();
                        cpu.regs.v[1] = wide(lo_a);
                        cpu.regs.v[0] = wide(lo_b);
                        cpu.regs.fpcr = fpcr;
                        cpu.regs.pc = CODE;
                        let pre = State::capture(&cpu);
                        assert!(matches!(cpu.step(&mut memory), Ok(crate::cpu::StepResult::Continue)));
                        let post = State::capture(&cpu);
                        let mut head = [0u8; 16];
                        head[..4].copy_from_slice(&op.to_le_bytes());
                        head[8..].copy_from_slice(&CODE.to_le_bytes());
                        file.extend_from_slice(&head);
                        file.extend_from_slice(&pre.0);
                        file.extend_from_slice(&post.0);
                        count += 1;
                    }
                }
            }
        }
        let trace = dir.join("t.bin");
        std::fs::write(&trace, &file).unwrap();
        let helper = build_helper(&dir).unwrap();
        let report = dir.join("r.json");
        std::process::Command::new(helper)
            .arg(&trace)
            .arg("--json")
            .arg(&report)
            .status()
            .unwrap();
        let json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&report).unwrap()).unwrap();
        let first = json["mismatches"].get(0).map(|m| m.to_string());
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(json["checked"].as_u64(), Some(count), "{json}");
        assert_eq!(json["mismatched"].as_u64(), Some(0), "first disagreement: {first:?}");
    }

    #[test]
    fn eligibility_keeps_alu_and_simd_and_drops_risky_classes() {
        assert!(eligible(0x8B02_0020)); // add x0, x1, x2
        assert!(eligible(0x1E22_0820)); // fmul s0, s1, s2
        assert!(eligible(0x4E22_0C20)); // sqadd v0.16b, v1.16b, v2.16b
        assert!(!eligible(0xF940_0020)); // ldr x0, [x1]
        assert!(!eligible(0xD503_201F)); // nop (system)
        assert!(!eligible(0x9100_03FF)); // add sp, sp, #0
        assert!(!eligible(0x9000_0000)); // adrp x0, ...
        assert!(!eligible(0xDAC1_0020)); // pacia x0, x1
        assert!(!eligible(0x2A12_03FE)); // orr w30, wzr, w18
    }
}
