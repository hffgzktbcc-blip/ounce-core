//! One sequence wrapped in a static AArch64 Linux ELF that writes an 8-byte
//! state digest to stdout and exits 0. Layout and final digest fold follow
//! `fuzz/fuzz_targets/exec_a64_sequence.rs`.

use crate::r#gen::SplitMix64;

/// Passes over the words. Tier-4 compiles a block after 64, so most passes come later.
pub const ITERATIONS: u32 = 400;

/// Longest sequence that keeps headers and code within 4 KiB (`stateful`: 8 KiB).
pub const MAX_LEN: usize = 614;

const BASE: u64 = 0x0040_0000;
const DATA_BASE: u64 = 0x0050_0000;
/// 64 KiB alignment, so hosts with 64K pages can load the file.
const ALIGN: u64 = 0x1_0000;
const DATA_FILE_OFF: usize = 0x1_0000;
const SCRATCH_LEN: usize = 256;
/// Offsets into the data segment.
const COUNTER_OFF: u32 = 256;
const DIGEST_OFF: u32 = 264;
const OUTPUT_OFF: u32 = 272;
const DATA_LEN: usize = 280;
const HDR_LEN: usize = 64 + 2 * 56; // Elf64_Ehdr + 2 Elf64_Phdr
const TEXT_LIMIT: usize = 4096;
/// `stateful` also handles `FPCR` and `FPSR` in every pass.
const STATEFUL_TEXT_LIMIT: usize = 8192;

/// Odd, so multiplying the running digest by it loses no bits.
const DIGEST_MUL: u64 = 0xd134_2543_de82_ef95;

/// XORed into the seed, so register values are not drawn from the words' PRNG stream.
const BUILDER_STREAM: u64 = 0xa076_1d64_78bd_642f;

/// Values some `x` and `d` registers hold instead of seeded bits.
const X_EDGES: [u64; 4] = [0, 1, u64::MAX, 1 << 63];
/// +0.0, -0.0, infinity, quiet NaN.
const D_EDGES: [u64; 4] = [0, 1 << 63, 0x7ff0 << 48, 0x7ff8 << 48];
/// What `stateful` puts in `d` registers: `D_EDGES`, then for `D` and for `S`
/// (in the low half) the smallest and largest subnormal and normal, 1.0, a
/// signalling NaN and a quiet NaN with a payload; then the `S` infinity.
const STATEFUL_D_EDGES: [u64; 19] = [
    0,
    1 << 63,
    0x7ff0 << 48,
    0x7ff8 << 48,
    1,
    0x000f_ffff_ffff_ffff,
    0x0010_0000_0000_0000,
    0x7fef_ffff_ffff_ffff,
    0x3ff0_0000_0000_0000,
    0x7ff0_0000_0000_0001,
    0x7ff8_0000_dead_beef,
    // `S`; bit 0 of the first is also the smallest `D` subnormal above.
    0x8000_0001,
    0x007f_ffff,
    0x0080_0000,
    0x7f7f_ffff,
    0x3f80_0000,
    0x7f80_0001,
    0x7fc0_beef,
    0x7f80_0000,
];
/// The `FPSR` bits odd `stateful` seeds fold each pass: QC, IDC, IXC, UFC,
/// OFC, DZC, IOC.
const FPSR_FLAGS: u64 = 0x0800_009f;

/// The ELF for `words`, fully determined by `seed` and `words`.
///
/// # Panics
///
/// If `words` is longer than `MAX_LEN`.
pub fn build(seed: u64, words: &[u32]) -> Vec<u8> {
    wrap(seed, words, false)
}

/// The same for the `stateful` profile: each pass starts at `FPCR` 0 and folds
/// the `FPCR` it ends with, and odd seeds also fold the `FPSR` flags.
pub(crate) fn build_stateful(seed: u64, words: &[u32]) -> Vec<u8> {
    wrap(seed, words, true)
}

fn wrap(seed: u64, words: &[u32], stateful: bool) -> Vec<u8> {
    assert!(words.len() <= MAX_LEN, "sequence longer than MAX_LEN");
    let code = program(seed, words, stateful);
    let text_len = HDR_LEN + 4 * code.len();
    assert!(text_len <= if stateful { STATEFUL_TEXT_LIMIT } else { TEXT_LIMIT });
    let mut elf = vec![0u8; DATA_FILE_OFF + DATA_LEN];

    // Elf64_Ehdr
    elf[0..4].copy_from_slice(b"\x7fELF");
    elf[4] = 2; // ELFCLASS64
    elf[5] = 1; // ELFDATA2LSB
    elf[6] = 1; // EV_CURRENT
    elf[16..18].copy_from_slice(&2u16.to_le_bytes()); // ET_EXEC
    elf[18..20].copy_from_slice(&183u16.to_le_bytes()); // EM_AARCH64
    elf[20..24].copy_from_slice(&1u32.to_le_bytes()); // EV_CURRENT
    elf[24..32].copy_from_slice(&(BASE + HDR_LEN as u64).to_le_bytes()); // e_entry
    elf[32..40].copy_from_slice(&64u64.to_le_bytes()); // e_phoff
    elf[52..54].copy_from_slice(&64u16.to_le_bytes()); // e_ehsize
    elf[54..56].copy_from_slice(&56u16.to_le_bytes()); // e_phentsize
    elf[56..58].copy_from_slice(&2u16.to_le_bytes()); // e_phnum

    // Two PT_LOAD headers: code (PF_R | PF_X) and data (PF_R | PF_W).
    let segments = [
        (64, 5u32, 0u64, BASE, text_len as u64),
        (120, 6, DATA_FILE_OFF as u64, DATA_BASE, DATA_LEN as u64),
    ];
    for (ph, flags, offset, vaddr, len) in segments {
        elf[ph..ph + 4].copy_from_slice(&1u32.to_le_bytes()); // PT_LOAD
        elf[ph + 4..ph + 8].copy_from_slice(&flags.to_le_bytes());
        // p_offset, p_vaddr, p_paddr, p_filesz, p_memsz, p_align
        for (i, v) in [offset, vaddr, vaddr, len, len, ALIGN].iter().enumerate() {
            elf[ph + 8 + 8 * i..ph + 16 + 8 * i].copy_from_slice(&v.to_le_bytes());
        }
    }

    for (i, insn) in code.iter().enumerate() {
        let at = HDR_LEN + 4 * i;
        elf[at..at + 4].copy_from_slice(&insn.to_le_bytes());
    }
    for (i, byte) in elf[DATA_FILE_OFF..][..SCRATCH_LEN].iter_mut().enumerate() {
        *byte = (i as u8).wrapping_mul(37).wrapping_add(11);
    }
    elf
}

/// `movz`, then three `movk`: `value` in `x<rd>`.
fn mov(code: &mut Vec<u32>, rd: u32, value: u64) {
    for hw in 0..4u32 {
        let opcode = if hw == 0 { 0xd280_0000 } else { 0xf280_0000 };
        let imm16 = (value >> (16 * hw)) as u32 & 0xffff;
        code.push(opcode | (hw << 21) | (imm16 << 5) | rd);
    }
}

/// `ldr x<rt>, [x17, #off]`
fn ldr(rt: u32, off: u32) -> u32 {
    0xf940_0000 | ((off / 8) << 10) | (17 << 5) | rt
}

/// `str x<rt>, [x17, #off]`
fn str(rt: u32, off: u32) -> u32 {
    0xf900_0000 | ((off / 8) << 10) | (17 << 5) | rt
}

/// `eor x30, x<rn>, x30, ror #59`: folds one register into the digest held in x30.
fn fold(rn: u32) -> u32 {
    0xcac0_0000 | (30 << 16) | (59 << 10) | (rn << 5) | 30
}

const _: () = assert!(DATA_BASE & !0xffff_0000 == 0, "one movz cannot load DATA_BASE");

/// `movz x<rd>, #(DATA_BASE >> 16), lsl #16`
const fn movz_data(rd: u32) -> u32 {
    0xd2a0_0000 | ((DATA_BASE >> 16) as u32) << 5 | rd
}

const MOVZ_X17_DATA: u32 = movz_data(17);

fn program(seed: u64, words: &[u32], stateful: bool) -> Vec<u32> {
    // Odd `stateful` seeds compare the exception flags. Touching FPSR sends
    // Tier-4's FP to the interpreter, so even seeds leave it alone.
    let flags = stateful && seed % 2 == 1;
    let mut rng = SplitMix64(seed ^ BUILDER_STREAM);
    // A quarter of the registers get an edge value; the rest get seeded bits.
    let mut pick = |edges: &[u64]| {
        let r = rng.next();
        if r.is_multiple_of(4) {
            (edges[(r >> 2) as usize % edges.len()], false)
        } else {
            (rng.next(), true)
        }
    };

    let mut code = vec![MOVZ_X17_DATA];
    mov(&mut code, 16, u64::from(ITERATIONS));
    // The words never touch x29.
    mov(&mut code, 29, DIGEST_MUL);
    code.push(str(16, COUNTER_OFF));

    let top = code.len();
    // x16 = seed ^ (pass number * golden ratio)
    code.extend([MOVZ_X17_DATA, ldr(16, COUNTER_OFF)]);
    mov(&mut code, 3, u64::from(ITERATIONS));
    code.push(0xcb10_0070); // sub x16, x3, x16
    mov(&mut code, 3, 0x9e37_79b9_7f4a_7c15);
    code.push(0x9b03_7e10); // mul x16, x16, x3
    mov(&mut code, 3, seed);
    code.push(0xca03_0210); // eor x16, x16, x3
    for d in 0..8 {
        let edges: &[u64] = if stateful { &STATEFUL_D_EDGES } else { &D_EDGES };
        let (value, mixed) = pick(edges);
        mov(&mut code, 17, value);
        if mixed {
            code.push(0xca10_0231); // eor x17, x17, x16
        }
        code.push(0x9e67_0220 | d); // fmov d<d>, x17
    }
    for x in 3..16 {
        let (value, mixed) = pick(&X_EDGES);
        mov(&mut code, x, value);
        if mixed {
            code.push(0xca10_0000 | (x << 5) | x); // eor x<x>, x<x>, x16
        }
    }
    code.extend([
        MOVZ_X17_DATA,
        ldr(30, DIGEST_OFF),
        0xd51b_421f, // msr nzcv, xzr
        movz_data(0),
        0x9101_0001, // add x1, x0, #0x40
        0x9102_0002, // add x2, x0, #0x80
    ]);
    if flags {
        code.push(0xd51b_443f); // msr fpsr, xzr
    }
    code.extend_from_slice(words);

    // NZCV is read before anything else can set it.
    code.extend([0xd53b_4210, fold(16)]); // mrs x16, nzcv
    if stateful {
        // mrs x16, fpcr; fold; msr fpcr, xzr, so setup and the next pass start at 0.
        code.extend([0xd53b_4410, fold(16), 0xd51b_441f]);
    }
    if flags {
        code.push(0xd53b_4430); // mrs x16, fpsr
        mov(&mut code, 17, FPSR_FLAGS);
        code.extend([0x8a11_0210, fold(16)]); // and x16, x16, x17
    }
    code.extend((3..16).map(fold));
    for d in 0..8u32 {
        code.extend([0x9e66_0010 | (d << 5), fold(16)]); // fmov x16, d<d>
    }
    // Without this, XOR and rotate let equal differences 32 passes apart cancel.
    code.push(0x9b1d_7fde); // mul x30, x30, x29
    code.extend([
        MOVZ_X17_DATA,
        str(30, DIGEST_OFF),
        ldr(16, COUNTER_OFF),
        0xd100_0610, // sub x16, x16, #1
        str(16, COUNTER_OFF),
    ]);
    let back = (code.len() - top) as u32;
    code.push(0xb500_0010 | ((back.wrapping_neg() & 0x7_ffff) << 5)); // cbnz x16, top

    epilogue(&mut code);
    code
}

/// Folds x0..x29, NZCV, FPSR.QC, v0..v31, the scratch bytes and the running
/// digest into x30, writes those 8 bytes to stdout and exits 0.
fn epilogue(code: &mut Vec<u32>) {
    // Start from zero: the running digest is in x30 here, and must be folded only once.
    code.push(0xaa1f_03fe); // mov x30, xzr
    code.extend((0..30).map(fold));
    code.extend([0xd53b_4200, fold(0)]); // mrs x0, nzcv
    // Only QC: Tier-4's compiled FP does not accumulate the exception flags
    // until the guest first accesses FPSR.
    code.extend([0xd53b_4420, 0x9265_0000, fold(0)]); // mrs x0, fpsr; and x0, x0, #0x08000000
    for v in 0..32u32 {
        code.extend([0x9e66_0000 | (v << 5), fold(0)]); // fmov x0, d<v>
        code.extend([0x9eae_0000 | (v << 5), fold(0)]); // fmov x0, v<v>.d[1]
    }
    code.extend([
        movz_data(0),
        0xd280_0001 | ((SCRATCH_LEN as u32 / 8) << 5), // movz x1, #words
        0xf840_8402,                                   // loop: ldr x2, [x0], #8
        fold(2),
        0xd100_0421, // sub x1, x1, #1
        0xb5ff_ffa1, // cbnz x1, loop
        MOVZ_X17_DATA,
        ldr(2, DIGEST_OFF),
        fold(2),
        str(30, OUTPUT_OFF),
        0xd280_0020,                      // mov x0, #1
        0x9100_0221 | (OUTPUT_OFF << 10), // add x1, x17, #OUTPUT_OFF
        0xd280_0102,                      // mov x2, #8
        0xd280_0808,                      // mov x8, #64 (write)
        0xd400_0001,                      // svc #0
        0xd280_0000,                      // mov x0, #0
        0xd280_0ba8,                      // mov x8, #93 (exit)
        0xd400_0001,                      // svc #0
    ]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elf_header_and_determinism() {
        let words = crate::generate(3, 48);
        let elf = build(3, &words);
        assert_eq!(&elf[0..4], b"\x7fELF");
        assert_eq!(u16::from_le_bytes([elf[18], elf[19]]), 183);
        assert_eq!(elf, build(3, &words));
        assert_eq!(elf.len(), 0x10000 + 280);
    }

    #[test]
    fn empty_and_longest_sequences_fit() {
        build(0, &[]);
        let longest = (0..10_000)
            .map(|seed| HDR_LEN + 4 * program(seed, &[0; MAX_LEN], false).len())
            .max();
        // Exactly full when all 21 registers hold seeded bits.
        assert_eq!(longest, Some(TEXT_LIMIT));
    }

    #[test]
    fn register_constants_are_not_generator_draws() {
        for seed in 0..50 {
            let mut generator = SplitMix64(seed);
            let draws: Vec<u64> = (0..100).map(|_| generator.next()).collect();
            let code = program(seed, &[], false);
            // movz x17, then three movk: a `d` register constant.
            for quad in code.windows(4) {
                let is_mov = |w: u32, op: u32, hw: u32| w & 0xffe0_001f == op | (hw << 21) | 17;
                if is_mov(quad[0], 0xd280_0000, 0) && (1..4).all(|hw| is_mov(quad[hw as usize], 0xf280_0000, hw)) {
                    let value = (0..4).fold(0u64, |v, hw| v | u64::from((quad[hw] >> 5) & 0xffff) << (16 * hw));
                    assert!(!draws.contains(&value), "seed {seed}: {value:#x}");
                }
            }
        }
    }

    /// Equal differences 32 passes apart must not cancel. Evaluates the
    /// emitted per-pass fold for all `ITERATIONS` passes.
    #[test]
    fn equal_differences_32_passes_apart_do_not_cancel() {
        let code = program(1, &[], false);
        let setup = code.iter().position(|&w| w == str(16, COUNTER_OFF)).unwrap();
        let start = code.iter().position(|&w| w == 0xd53b_4210).unwrap();
        let end = code.iter().position(|&w| w == str(30, DIGEST_OFF)).unwrap();
        let digest = |flipped: &[u32]| {
            let mut x = [0u64; 32];
            // movz/movk: the constants loaded before the loop.
            for &w in &code[..setup] {
                let (rd, hw) = ((w & 31) as usize, (w >> 21) & 3);
                let imm = u64::from((w >> 5) & 0xffff) << (16 * hw);
                match w & 0xff80_0000 {
                    0xd280_0000 => x[rd] = imm,
                    0xf280_0000 => x[rd] = x[rd] & !(0xffff << (16 * hw)) | imm,
                    _ => panic!("{w:#010x}"),
                }
            }
            for pass in 0..ITERATIONS {
                for &w in &code[start..end] {
                    let (rd, rn, rm) = (w & 31, (w >> 5) & 31, (w >> 16) & 31);
                    let (rd, rn, rm) = (rd as usize, rn as usize, rm as usize);
                    if w & 0xffe0_fc00 == 0xcac0_ec00 {
                        x[rd] = x[rn] ^ x[rm].rotate_right(59);
                    } else if w & 0xffe0_fc00 == 0x9b00_7c00 {
                        x[rd] = x[rn].wrapping_mul(x[rm]);
                    } else if w != MOVZ_X17_DATA {
                        // mrs or fmov: a register value the words left behind.
                        x[rd] = u64::from(rd == 16 && flipped.contains(&pass));
                    }
                }
            }
            x[30]
        };
        assert_ne!(digest(&[]), digest(&[5, 37]));
    }
}
