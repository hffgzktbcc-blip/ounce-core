//! One sequence wrapped in a static AArch64 Linux ELF that writes an 8-byte
//! state digest to stdout and exits 0. Layout and final digest fold follow
//! `fuzz/fuzz_targets/exec_a64_sequence.rs`.

use crate::r#gen::SplitMix64;
use crate::structured::logical_imm;
use crate::vector_fp::register_half;

/// Passes over the words. Tier-4 compiles a block after 64, so most passes come later.
pub const ITERATIONS: u32 = 400;

/// Longest sequence that keeps headers and code within 4 KiB (the other profiles: 8 KiB).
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
/// `vector` and `vector-fp` set and digest `v0..v31` in every pass.
const VECTOR_TEXT_LIMIT: usize = 8192;
/// `atomic` sets and digests the scratch bytes in every pass.
const ATOMIC_TEXT_LIMIT: usize = 8192;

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
/// What `vector` puts in register halves: lanes at the signed and unsigned
/// limits, where saturation and rounding differ, and small positive and negative
/// bytes, which are register shift amounts in range.
const V_EDGES: [u64; 14] = [
    0,
    u64::MAX,
    0x8080_8080_8080_8080,
    0x7f7f_7f7f_7f7f_7f7f,
    0x8000_8000_8000_8000,
    0x7fff_7fff_7fff_7fff,
    0x8000_0000_8000_0000,
    0x7fff_ffff_7fff_ffff,
    0x8000_0000_0000_0000,
    0x7fff_ffff_ffff_ffff,
    0x0101_0101_0101_0101,
    0x0303_0303_0303_0303,
    0xfdfd_fdfd_fdfd_fdfd,
    0xf9f9_f9f9_f9f9_f9f9,
];
/// What `atomic` puts in `x3..x15` and the scratch words: elements at the signed
/// and unsigned limits of every size, where the minimum and maximum operations
/// differ, and 0 and 1.
const ATOMIC_EDGES: [u64; 11] = [
    0,
    1,
    u64::MAX,
    0x8080_8080_8080_8080,
    0x7f7f_7f7f_7f7f_7f7f,
    0x8000_8000_8000_8000,
    0x7fff_7fff_7fff_7fff,
    0x8000_0000_8000_0000,
    0x7fff_ffff_7fff_ffff,
    0x8000_0000_0000_0000,
    0x7fff_ffff_ffff_ffff,
];
/// The `FPSR` bits odd `stateful`, `vector` and `vector-fp` seeds fold each
/// pass: QC, IDC, IXC, UFC, OFC, DZC, IOC.
const FPSR_FLAGS: u64 = 0x0800_009f;

/// The ELF for `words`, fully determined by `seed` and `words`.
///
/// # Panics
///
/// If `words` is longer than `MAX_LEN`.
pub fn build(seed: u64, words: &[u32]) -> Vec<u8> {
    wrap(seed, words, Kind::Scalar)
}

/// The same for the `stateful` profile: each pass starts at `FPCR` 0 and folds
/// the `FPCR` it ends with, and odd seeds also fold the `FPSR` flags.
pub(crate) fn build_stateful(seed: u64, words: &[u32]) -> Vec<u8> {
    wrap(seed, words, Kind::Stateful)
}

/// The same for the `vector` profile: each pass sets all of `v0..v31`, and its
/// digest covers them and the scratch bytes. Odd seeds also fold the `FPSR`
/// flags.
pub(crate) fn build_vector(seed: u64, words: &[u32]) -> Vec<u8> {
    wrap(seed, words, Kind::Vector)
}

/// The same for the `atomic` profile: each pass sets every scratch word, and its
/// digest covers them.
pub(crate) fn build_atomic(seed: u64, words: &[u32]) -> Vec<u8> {
    wrap(seed, words, Kind::Atomic)
}

/// The same for the `vector-fp` profile, in the `vector` frame: the register
/// halves it sets each pass are floating-point lanes.
pub(crate) fn build_vector_fp(seed: u64, words: &[u32]) -> Vec<u8> {
    wrap(seed, words, Kind::VectorFp)
}

/// Which program wraps the words.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// `basic` and `structured`.
    Scalar,
    Stateful,
    Vector,
    Atomic,
    VectorFp,
}

impl Kind {
    /// Whether each pass digests the scratch bytes, not only the last one. These
    /// kinds digest many values a pass, so they also multiply after each.
    fn digests_scratch(self) -> bool {
        matches!(self, Kind::Vector | Kind::Atomic | Kind::VectorFp)
    }

    /// Whether each pass sets and digests both halves of `v0..v31`.
    fn vectors(self) -> bool {
        matches!(self, Kind::Vector | Kind::VectorFp)
    }
}

fn wrap(seed: u64, words: &[u32], kind: Kind) -> Vec<u8> {
    assert!(words.len() <= MAX_LEN, "sequence longer than MAX_LEN");
    let code = program(seed, words, kind);
    let text_len = HDR_LEN + 4 * code.len();
    let limit = match kind {
        Kind::Scalar => TEXT_LIMIT,
        Kind::Stateful => STATEFUL_TEXT_LIMIT,
        Kind::Vector | Kind::VectorFp => VECTOR_TEXT_LIMIT,
        Kind::Atomic => ATOMIC_TEXT_LIMIT,
    };
    assert!(text_len <= limit);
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

/// `mul x30, x30, x29`
const MUL_DIGEST: u32 = 0x9b1d_7fde;

/// Folds `x<rn>` into the digest held in x30. `vector` and `vector-fp` digest
/// about 110 values a pass and `atomic` about 50, so they also multiply: with
/// `fold` alone, equal differences 64 folds apart, or all-ones differences
/// anywhere, cancel.
fn mix(code: &mut Vec<u32>, kind: Kind, rn: u32) {
    code.push(fold(rn));
    if kind.digests_scratch() {
        code.push(MUL_DIGEST);
    }
}

/// Sets `x17` to one half of a `vector-fp` register. `x16` differs in every
/// pass; `x3` is free until the integer registers are set.
fn fp_half(code: &mut Vec<u32>, rng: &mut SplitMix64) {
    let (value, vary) = register_half(rng);
    mov(code, 17, value);
    // Rotated by a seeded amount, so that halves do not all flip alike.
    let ror = rng.below(64);
    match vary {
        0 => {}
        u64::MAX => code.push(0xcad0_0231 | (ror << 10)), // eor x17, x17, x16, ror #n
        _ => code.extend([
            0xaad0_03e3 | (ror << 10), // orr x3, xzr, x16, ror #n
            and_mask(3, vary),
            0xca03_0231, // eor x17, x17, x3
        ]),
    }
}

/// `and x<r>, x<r>, #mask`, for the two masks `register_half` returns.
fn and_mask(r: u32, mask: u64) -> u32 {
    // The `N`, `immr` and `imms` of each.
    let (n, immr, imms) = match mask {
        0x807f_ffff_807f_ffff => (0, 1, 23),
        0x800f_ffff_ffff_ffff => (1, 1, 52),
        _ => panic!("{mask:#018x}: no encoding here"),
    };
    logical_imm(1, 0, n, immr, imms, r, r)
}

fn program(seed: u64, words: &[u32], kind: Kind) -> Vec<u32> {
    let vector = kind.vectors();
    // Odd `stateful`, `vector` and `vector-fp` seeds compare the exception flags.
    // Touching FPSR sends Tier-4's FP to the interpreter, so even seeds leave it
    // alone.
    let flags = (kind == Kind::Stateful || vector) && seed % 2 == 1;
    let mut rng = SplitMix64(seed ^ BUILDER_STREAM);
    // A quarter of the registers get an edge value; the rest get seeded bits.
    let pick = |rng: &mut SplitMix64, edges: &[u64]| {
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
    if kind == Kind::VectorFp {
        for v in 0..32 {
            // fmov d<v>, x17; fmov v<v>.d[1], x17
            for fmov in [0x9e67_0220, 0x9eaf_0220] {
                fp_half(&mut code, &mut rng);
                code.push(fmov | v);
            }
        }
    } else if vector {
        for v in 0..32 {
            // eor x17, x17, x16; fmov d<v>, x17
            // eor x17, x17, x16, ror #32; fmov v<v>.d[1], x17
            for (eor, fmov) in [(0xca10_0231, 0x9e67_0220), (0xcad0_8231, 0x9eaf_0220)] {
                let (value, mixed) = pick(&mut rng, &V_EDGES);
                mov(&mut code, 17, value);
                if mixed {
                    code.push(eor);
                }
                code.push(fmov | v);
            }
        }
    } else {
        let edges: &[u64] = if kind == Kind::Stateful {
            &STATEFUL_D_EDGES
        } else {
            &D_EDGES
        };
        for d in 0..8 {
            let (value, mixed) = pick(&mut rng, edges);
            mov(&mut code, 17, value);
            if mixed {
                code.push(0xca10_0231); // eor x17, x17, x16
            }
            code.push(0x9e67_0220 | d); // fmov d<d>, x17
        }
    }
    let x_edges: &[u64] = if kind == Kind::Atomic { &ATOMIC_EDGES } else { &X_EDGES };
    for x in 3..16 {
        let (value, mixed) = pick(&mut rng, x_edges);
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
    if kind == Kind::Atomic {
        // Every word afresh, or LDSET, LDSMAX and the like would settle on one
        // value within a few passes, before Tier-4 compiles the block.
        for i in 0..SCRATCH_LEN as u32 / 8 {
            let (value, mixed) = pick(&mut rng, &ATOMIC_EDGES);
            mov(&mut code, 17, value);
            if mixed {
                code.push(0xca10_0231); // eor x17, x17, x16
            }
            code.push(0xf900_0011 | (i << 10)); // str x17, [x0, #8 * i]
        }
    }
    if flags {
        code.push(0xd51b_443f); // msr fpsr, xzr
    }
    code.extend_from_slice(words);

    // NZCV is read before anything else can set it.
    code.push(0xd53b_4210); // mrs x16, nzcv
    mix(&mut code, kind, 16);
    if kind == Kind::Stateful {
        // mrs x16, fpcr; fold; msr fpcr, xzr, so setup and the next pass start at 0.
        code.extend([0xd53b_4410, fold(16), 0xd51b_441f]);
    }
    if flags {
        code.push(0xd53b_4430); // mrs x16, fpsr
        mov(&mut code, 17, FPSR_FLAGS);
        code.push(0x8a11_0210); // and x16, x16, x17
        mix(&mut code, kind, 16);
    }
    for x in 3..16 {
        mix(&mut code, kind, x);
    }
    for v in 0..if vector { 32 } else { 8 } {
        code.push(0x9e66_0010 | (v << 5)); // fmov x16, d<v>
        mix(&mut code, kind, 16);
        if vector {
            code.push(0x9eae_0010 | (v << 5)); // fmov x16, v<v>.d[1]
            mix(&mut code, kind, 16);
        }
    }
    if kind.digests_scratch() {
        // Every pass, so that a wrong store counts before a later one hides it.
        code.push(MOVZ_X17_DATA);
        for i in 0..SCRATCH_LEN as u32 / 8 {
            code.push(ldr(16, 8 * i));
            mix(&mut code, kind, 16);
        }
    }
    // Without this, XOR and rotate let equal differences 32 passes apart cancel.
    code.push(MUL_DIGEST);
    code.extend([
        MOVZ_X17_DATA,
        str(30, DIGEST_OFF),
        ldr(16, COUNTER_OFF),
        0xd100_0610, // sub x16, x16, #1
        str(16, COUNTER_OFF),
    ]);
    let back = (code.len() - top) as u32;
    code.push(0xb500_0010 | ((back.wrapping_neg() & 0x7_ffff) << 5)); // cbnz x16, top

    epilogue(&mut code, kind);
    code
}

/// Folds x0..x29, NZCV, FPSR.QC, v0..v31, the scratch bytes and the running
/// digest into x30, writes those 8 bytes to stdout and exits 0.
fn epilogue(code: &mut Vec<u32>, kind: Kind) {
    // Start from zero: the running digest is in x30 here, and must be folded only once.
    code.push(0xaa1f_03fe); // mov x30, xzr
    for x in 0..30 {
        mix(code, kind, x);
    }
    code.push(0xd53b_4200); // mrs x0, nzcv
    mix(code, kind, 0);
    // Only QC: Tier-4's compiled FP does not accumulate the exception flags
    // until the guest first accesses FPSR.
    code.extend([0xd53b_4420, 0x9265_0000]); // mrs x0, fpsr; and x0, x0, #0x08000000
    mix(code, kind, 0);
    for v in 0..32u32 {
        code.push(0x9e66_0000 | (v << 5)); // fmov x0, d<v>
        mix(code, kind, 0);
        code.push(0x9eae_0000 | (v << 5)); // fmov x0, v<v>.d[1]
        mix(code, kind, 0);
    }
    code.extend([
        movz_data(0),
        0xd280_0001 | ((SCRATCH_LEN as u32 / 8) << 5), // movz x1, #words
    ]);
    let top = code.len();
    code.push(0xf840_8402); // loop: ldr x2, [x0], #8
    mix(code, kind, 2);
    code.push(0xd100_0421); // sub x1, x1, #1
    let back = (code.len() - top) as u32;
    code.push(0xb500_0001 | ((back.wrapping_neg() & 0x7_ffff) << 5)); // cbnz x1, loop
    code.extend([MOVZ_X17_DATA, ldr(2, DIGEST_OFF)]);
    mix(code, kind, 2);
    code.extend([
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
            .map(|seed| HDR_LEN + 4 * program(seed, &[0; MAX_LEN], Kind::Scalar).len())
            .max();
        // Exactly full when all 21 registers hold seeded bits.
        assert_eq!(longest, Some(TEXT_LIMIT));
    }

    #[test]
    fn register_constants_are_not_generator_draws() {
        for seed in 0..50 {
            let mut generator = SplitMix64(seed);
            let draws: Vec<u64> = (0..100).map(|_| generator.next()).collect();
            let code = program(seed, &[], Kind::Scalar);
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

    /// Registers and scratch memory, for the few words that set up state and
    /// digest it.
    #[derive(Clone)]
    struct State {
        x: [u64; 32],
        v: [u128; 32],
        mem: std::collections::BTreeMap<u64, u64>,
        nzcv: u64,
    }

    impl State {
        /// Distinct values everywhere, and the constants a pass relies on.
        fn filled() -> Self {
            let mut rng = SplitMix64(99);
            let mut x = [0; 32];
            x.iter_mut().for_each(|r| *r = rng.next());
            x[29] = DIGEST_MUL;
            let mut v = [0; 32];
            v.iter_mut()
                .for_each(|r| *r = u128::from(rng.next()) << 64 | u128::from(rng.next()));
            let mem = (0..DATA_LEN as u64 / 8)
                .map(|i| (DATA_BASE + 8 * i, rng.next()))
                .collect();
            State {
                x,
                v,
                mem,
                nzcv: 5 << 28,
            }
        }

        /// Runs from `code[from]` until the first word `stop`.
        fn run(&mut self, code: &[u32], from: usize, stop: u32) {
            let mut pc = from;
            while code[pc] != stop {
                let w = code[pc];
                let (rd, rn, rm) = ((w & 31) as usize, ((w >> 5) & 31) as usize, ((w >> 16) & 31) as usize);
                let imm12 = u64::from((w >> 10) & 0xfff);
                let x = |s: &Self, r: usize| if r == 31 { 0 } else { s.x[r] };
                let mut next = pc + 1;
                if w & 0x7f80_0000 == 0x5280_0000 {
                    self.x[rd] = u64::from((w >> 5) & 0xffff) << (16 * ((w >> 21) & 3));
                } else if w & 0xff80_0000 == 0xf280_0000 {
                    let hw = 16 * ((w >> 21) & 3);
                    self.x[rd] = self.x[rd] & !(0xffff << hw) | u64::from((w >> 5) & 0xffff) << hw;
                } else if w & 0xff80_0000 == 0x9200_0000 {
                    self.x[rd] = x(self, rn) & logical_mask(w);
                } else if w & 0xff20_0000 == 0xca00_0000 || w & 0xff20_0000 == 0xaa00_0000 {
                    let amount = (w >> 10) & 63;
                    let b = x(self, rm);
                    let b = match (w >> 22) & 3 {
                        0 => b << amount,
                        3 => b.rotate_right(amount),
                        shift => panic!("{w:#010x}: shift {shift}"),
                    };
                    let a = x(self, rn);
                    self.x[rd] = if w & (1 << 30) == 0 { a | b } else { a ^ b };
                } else if w & 0xffe0_fc00 == 0x9b00_7c00 {
                    self.x[rd] = x(self, rn).wrapping_mul(x(self, rm));
                } else if w & 0xffe0_fc00 == 0xcb00_0000 {
                    self.x[rd] = x(self, rn).wrapping_sub(x(self, rm));
                } else if w & 0xffe0_fc00 == 0x8a00_0000 {
                    self.x[rd] = x(self, rn) & x(self, rm);
                } else if w & 0xffff_ffe0 == 0xd53b_4200 {
                    self.x[rd] = self.nzcv;
                } else if w & 0xffff_ffe0 == 0xd53b_4420 {
                    self.x[rd] = 0x0800_0000; // fpsr
                } else if w == 0xd51b_421f || w == 0xd51b_443f {
                    // msr nzcv or fpsr, xzr
                } else if w & 0xffff_fc00 == 0x9e67_0000 {
                    self.v[rd] = u128::from(x(self, rn));
                } else if w & 0xffff_fc00 == 0x9eaf_0000 {
                    self.v[rd] = self.v[rd] & u128::from(u64::MAX) | u128::from(x(self, rn)) << 64;
                } else if w & 0xffff_fc00 == 0x9e66_0000 {
                    self.x[rd] = self.v[rn] as u64;
                } else if w & 0xffff_fc00 == 0x9eae_0000 {
                    self.x[rd] = (self.v[rn] >> 64) as u64;
                } else if w & 0xffc0_0000 == 0xf940_0000 {
                    self.x[rd] = self.mem[&(self.x[rn] + 8 * imm12)];
                } else if w & 0xffc0_0000 == 0xf900_0000 {
                    self.mem.insert(self.x[rn] + 8 * imm12, x(self, rd));
                } else if w == 0xf840_8402 {
                    self.x[2] = self.mem[&self.x[0]];
                    self.x[0] += 8;
                } else if w & 0xffc0_0000 == 0x9100_0000 {
                    self.x[rd] = self.x[rn] + imm12;
                } else if w & 0xffc0_0000 == 0xd100_0000 {
                    self.x[rd] = self.x[rn] - imm12;
                } else if w & 0xff00_0000 == 0xb500_0000 {
                    if self.x[rd] != 0 {
                        let back = (((w >> 5) & 0x7_ffff) as i64) << 45 >> 45;
                        next = (pc as i64 + back) as usize;
                    }
                } else {
                    panic!("{w:#010x}: word the evaluator does not know");
                }
                pc = next;
            }
        }
    }

    /// The mask of a 64-bit logical (immediate) word.
    fn logical_mask(w: u32) -> u64 {
        let (n, immr, imms) = ((w >> 22) & 1, (w >> 16) & 63, (w >> 10) & 63);
        let esize = 1 << (n << 6 | (!imms & 63)).ilog2();
        let ones = u64::MAX >> (63 - (imms & (esize - 1)));
        let r = immr & (esize - 1);
        let element = u64::MAX >> (64 - esize);
        let rotated = if r == 0 {
            ones
        } else {
            (ones >> r | ones << (esize - r)) & element
        };
        (0..64 / esize).fold(0, |mask, i| mask | rotated << (i * esize))
    }

    /// One 64-bit piece of state.
    #[derive(Clone, Copy, Debug)]
    enum Piece {
        X(usize),
        /// Vector register and half.
        V(usize, u32),
        Scratch(u64),
        Nzcv,
    }

    fn flip(state: &mut State, piece: Piece, delta: u64) {
        match piece {
            Piece::X(r) => state.x[r] ^= delta,
            Piece::V(r, half) => state.v[r] ^= u128::from(delta) << (64 * half),
            Piece::Scratch(i) => *state.mem.get_mut(&(DATA_BASE + 8 * i)).unwrap() ^= delta,
            Piece::Nzcv => state.nzcv ^= delta,
        }
    }

    /// Any one difference, and the same difference in any two places, changes `x30`.
    fn assert_all_reach_the_digest(code: &[u32], from: usize, stop: u32, pieces: &[Piece]) {
        let digest = |flips: &[(Piece, u64)]| {
            let mut state = State::filled();
            flips.iter().for_each(|&(piece, delta)| flip(&mut state, piece, delta));
            state.run(code, from, stop);
            state.x[30]
        };
        let base = digest(&[]);
        for delta in [1, 1 << 63, u64::MAX, 0x8000_0000_8000_0000] {
            for (i, &a) in pieces.iter().enumerate() {
                assert_ne!(digest(&[(a, delta)]), base, "{a:?} {delta:#x}");
                for &b in &pieces[i + 1..] {
                    assert_ne!(digest(&[(a, delta), (b, delta)]), base, "{a:?} and {b:?} {delta:#x}");
                }
            }
        }
    }

    fn vector_pieces(x: std::ops::Range<usize>) -> Vec<Piece> {
        let halves = (0..32).flat_map(|v| [Piece::V(v, 0), Piece::V(v, 1)]);
        let scratch = (0..SCRATCH_LEN as u64 / 8).map(Piece::Scratch);
        x.map(Piece::X)
            .chain(halves)
            .chain(scratch)
            .chain([Piece::Nzcv])
            .collect()
    }

    #[test]
    fn vector_pass_digest_covers_registers_and_scratch() {
        for (seed, kind) in [(1, Kind::Vector), (2, Kind::Vector), (1, Kind::VectorFp)] {
            let code = program(seed, &[], kind);
            let from = code.iter().position(|&w| w == 0xd53b_4210).unwrap(); // mrs x16, nzcv
            let stop = str(30, DIGEST_OFF);
            assert_all_reach_the_digest(&code, from, stop, &vector_pieces(3..16));
        }
    }

    #[test]
    fn vector_final_digest_covers_registers_and_scratch() {
        let code = program(1, &[], Kind::Vector);
        let from = code.iter().position(|&w| w == 0xaa1f_03fe).unwrap(); // mov x30, xzr
        let stop = str(30, OUTPUT_OFF);
        // x29 is the multiplier; x30 is rebuilt from the stored digest.
        let mut pieces = vector_pieces(0..29);
        pieces.push(Piece::Scratch(u64::from(DIGEST_OFF) / 8));
        assert_all_reach_the_digest(&code, from, stop, &pieces);
    }

    #[test]
    fn vector_pass_starts_with_every_vector_half_defined_by_seed_and_pass() {
        let mut edges = std::collections::BTreeSet::new();
        for seed in 0..50 {
            let code = program(seed, &[], Kind::Vector);
            let top = code.iter().position(|&w| w == str(16, COUNTER_OFF)).unwrap() + 1;
            let words_at = code.iter().position(|&w| w == add_x2()).unwrap() + 1;
            let start = |counter: u64| {
                let mut state = State::filled();
                state.v = [u128::MAX / 3; 32];
                state.mem.insert(DATA_BASE + u64::from(COUNTER_OFF), counter);
                state.run(&code[..=words_at], top, code[words_at]);
                state.v
            };
            let (first, second) = (start(400), start(399));
            let halves = |v: [u128; 32]| v.into_iter().flat_map(|r| [r as u64, (r >> 64) as u64]);
            for (i, (a, b)) in halves(first).zip(halves(second)).enumerate() {
                assert_ne!(a, 0x5555_5555_5555_5555, "seed {seed}: half {i} not written");
                if a == b {
                    assert!(V_EDGES.contains(&a), "seed {seed}: half {i} does not vary: {a:#x}");
                    edges.insert(a);
                }
            }
        }
        assert_eq!(edges.len(), V_EDGES.len(), "{edges:x?}");
    }

    /// `add x2, x0, #0x80`, the last word before the sequence on even seeds.
    fn add_x2() -> u32 {
        0x9102_0002
    }

    #[test]
    fn vector_longest_sequence_fits_and_odd_seeds_compare_fpsr() {
        for seed in 0..100 {
            let code = program(seed, &[0; MAX_LEN], Kind::Vector);
            assert!(HDR_LEN + 4 * code.len() <= VECTOR_TEXT_LIMIT, "seed {seed}");
            assert_eq!(code.contains(&0xd51b_443f), seed % 2 == 1, "seed {seed}: msr fpsr, xzr");
            build_vector(seed, &[0; MAX_LEN]);
        }
    }

    #[test]
    fn vector_fp_pass_flips_in_each_half_only_what_its_value_allows() {
        for seed in 0..50 {
            let code = program(seed, &[], Kind::VectorFp);
            let top = code.iter().position(|&w| w == str(16, COUNTER_OFF)).unwrap() + 1;
            let words_at = code.iter().position(|&w| w == add_x2()).unwrap() + 1;
            let start = |counter: u64| {
                let mut state = State::filled();
                state.v = [u128::MAX / 3; 32];
                state.mem.insert(DATA_BASE + u64::from(COUNTER_OFF), counter);
                state.run(&code[..=words_at], top, code[words_at]);
                state.v
            };
            for counter in [u64::from(ITERATIONS), 399, 1] {
                // x16 in this pass.
                let x16 = seed ^ (u64::from(ITERATIONS) - counter).wrapping_mul(0x9e37_79b9_7f4a_7c15);
                let halves = start(counter).into_iter().flat_map(|r| [r as u64, (r >> 64) as u64]);
                let mut rng = SplitMix64(seed ^ BUILDER_STREAM);
                for (i, half) in halves.enumerate() {
                    let (value, vary) = register_half(&mut rng);
                    let ror = rng.below(64);
                    assert_eq!(
                        half,
                        value ^ (x16.rotate_right(ror) & vary),
                        "seed {seed} pass {counter}: half {i}"
                    );
                }
            }
        }
    }

    #[test]
    fn vector_fp_longest_sequence_fits_and_odd_seeds_compare_fpsr() {
        for seed in 0..1000 {
            let code = program(seed, &[0; MAX_LEN], Kind::VectorFp);
            assert!(HDR_LEN + 4 * code.len() <= VECTOR_TEXT_LIMIT, "seed {seed}");
            assert_eq!(code.contains(&0xd51b_443f), seed % 2 == 1, "seed {seed}: msr fpsr, xzr");
        }
        build_vector_fp(1, &[0; MAX_LEN]);
    }

    /// Words recorded from GNU `as`.
    #[test]
    fn templates_match_gas() {
        assert_eq!(and_mask(3, 0x807f_ffff_807f_ffff), 0x9201_5c63); // and x3, x3, #0x807fffff807fffff
        assert_eq!(and_mask(3, 0x800f_ffff_ffff_ffff), 0x9241_d063); // and x3, x3, #0x800fffffffffffff
        assert_eq!(logical_mask(and_mask(3, 0x807f_ffff_807f_ffff)), 0x807f_ffff_807f_ffff);
        assert_eq!(logical_mask(and_mask(3, 0x800f_ffff_ffff_ffff)), 0x800f_ffff_ffff_ffff);
        let mut seen = std::collections::BTreeSet::new();
        for seed in 0..100 {
            let code = program(seed, &[], Kind::VectorFp);
            seen.extend(code.into_iter().map(|w| w & !(63 << 10)));
        }
        // orr x3, xzr, x16, ror #0; eor x17, x17, x16, ror #0; eor x17, x17, x3
        for w in [0xaad0_03e3, 0xcad0_0231, 0xca03_0231 & !(63 << 10)] {
            assert!(seen.contains(&w), "{w:#010x}");
        }
    }

    fn scratch_pieces() -> impl Iterator<Item = Piece> {
        (0..SCRATCH_LEN as u64 / 8).map(Piece::Scratch)
    }

    #[test]
    fn atomic_pass_digest_covers_registers_and_scratch() {
        for seed in [1, 2] {
            let code = program(seed, &[], Kind::Atomic);
            let from = code.iter().position(|&w| w == 0xd53b_4210).unwrap(); // mrs x16, nzcv
            let stop = str(30, DIGEST_OFF);
            let pieces: Vec<Piece> = (3..16)
                .map(Piece::X)
                .chain((0..8).map(|d| Piece::V(d, 0)))
                .chain(scratch_pieces())
                .chain([Piece::Nzcv])
                .collect();
            assert_all_reach_the_digest(&code, from, stop, &pieces);
        }
    }

    #[test]
    fn atomic_final_digest_covers_registers_and_scratch() {
        let code = program(1, &[], Kind::Atomic);
        let from = code.iter().position(|&w| w == 0xaa1f_03fe).unwrap(); // mov x30, xzr
        let stop = str(30, OUTPUT_OFF);
        let mut pieces = vector_pieces(0..29);
        pieces.push(Piece::Scratch(u64::from(DIGEST_OFF) / 8));
        assert_all_reach_the_digest(&code, from, stop, &pieces);
    }

    /// Without this, `LDSET`, `LDSMAX` and the like would settle on one value
    /// within a few passes, before Tier-4 compiles the block.
    #[test]
    fn atomic_pass_starts_with_registers_and_scratch_defined_by_seed_and_pass() {
        const NOP: u32 = 0xd503_201f;
        const UNWRITTEN: u64 = 0x5555_5555_5555_5555;
        let mut edges = std::collections::BTreeSet::new();
        for seed in 0..50 {
            let code = program(seed, &[NOP], Kind::Atomic);
            let top = code.iter().position(|&w| w == str(16, COUNTER_OFF)).unwrap() + 1;
            let start = |counter: u64| {
                let mut state = State::filled();
                state.x = [UNWRITTEN; 32];
                state.mem.values_mut().for_each(|v| *v = UNWRITTEN);
                state.mem.insert(DATA_BASE + u64::from(COUNTER_OFF), counter);
                state.run(&code, top, NOP);
                let scratch = (0..SCRATCH_LEN as u64 / 8).map(|i| state.mem[&(DATA_BASE + 8 * i)]);
                state.x[3..16].iter().copied().chain(scratch).collect::<Vec<u64>>()
            };
            for (i, (a, b)) in start(400).into_iter().zip(start(399)).enumerate() {
                assert_ne!(a, UNWRITTEN, "seed {seed}: value {i} not written");
                if a == b {
                    assert!(
                        ATOMIC_EDGES.contains(&a),
                        "seed {seed}: value {i} does not vary: {a:#x}"
                    );
                    edges.insert(a);
                }
            }
        }
        assert_eq!(edges.len(), ATOMIC_EDGES.len(), "{edges:x?}");
    }

    #[test]
    fn atomic_longest_sequence_fits_and_leaves_fpsr_alone() {
        for seed in 0..100 {
            let code = program(seed, &[0; MAX_LEN], Kind::Atomic);
            assert!(HDR_LEN + 4 * code.len() <= ATOMIC_TEXT_LIMIT, "seed {seed}");
            assert!(!code.contains(&0xd51b_443f), "seed {seed}: msr fpsr, xzr");
            build_atomic(seed, &[0; MAX_LEN]);
        }
    }

    /// Equal differences 32 passes apart must not cancel. Evaluates the
    /// emitted per-pass fold for all `ITERATIONS` passes.
    #[test]
    fn equal_differences_32_passes_apart_do_not_cancel() {
        let code = program(1, &[], Kind::Scalar);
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
