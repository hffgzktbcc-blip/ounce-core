//! Pins what one seed means. A generator or builder edit that changes it makes
//! earlier failing seeds replay differently, so it has to fail here.

use seqfuzz::{Profile, build, build_profile, generate, generate_units};

/// 64-bit FNV-1a.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &b| {
        (hash ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[test]
fn seed_7_is_unchanged() {
    let words = generate(7, 48);
    let first = [
        0xb940_340a,
        0x5400_0028,
        0x9a88_f4ae,
        0xf940_1425,
        0x7a4b_0025,
        0x1e64_0846,
        0x4b88_48c9,
        0xb900_300a,
    ];
    assert_eq!(words[..8], first, "generate(7, 48)");
    assert_eq!(fnv1a(&build(7, &words)), 0x7437_6d6a_e288_9113, "build(7, ..)");
}

#[test]
fn structured_seed_7_is_unchanged() {
    let words = generate_units(Profile::Structured, 7, 48).concat();
    let first = [
        0x7940_204d,
        0xcacb_9969,
        0x9bc0_7ded,
        0xb400_01e2,
        0x290c_b82b,
        0x1aca_21e9,
        0x9240_0870,
        0xf870_7846,
    ];
    assert_eq!(words[..8], first, "generate_units(Structured, 7, 48)");
    let elf = build_profile(Profile::Structured, 7, &words);
    assert_eq!(fnv1a(&elf), 0x8c30_7b6d_ebc9_fd21, "build_profile(Structured, 7, ..)");
}

/// Seed 7 alone misses most unit kinds, so 500 seeds are pinned together.
#[test]
fn structured_seeds_0_to_499_are_unchanged() {
    let bytes: Vec<u8> = (0..500)
        .flat_map(|seed| generate_units(Profile::Structured, seed, 48).concat())
        .flat_map(u32::to_le_bytes)
        .collect();
    assert_eq!(
        fnv1a(&bytes),
        0x80c8_838d_5536_571e,
        "generate_units(Structured, 0..500, 48)"
    );
}

#[test]
fn stateful_seed_7_is_unchanged() {
    let words = generate_units(Profile::Stateful, 7, 48).concat();
    let first = [
        0x9240_0910,
        0xf870_780d,
        0x1b0f_a5c5,
        0x5280_0050,
        0x9ac2_25ce,
        0x9a87_a425,
        0x9a82_552e,
        0x7100_0610,
    ];
    assert_eq!(words[..8], first, "generate_units(Stateful, 7, 48)");
    let elf = build_profile(Profile::Stateful, 7, &words);
    assert_eq!(fnv1a(&elf), 0x88d4_fa6a_0bb5_6390, "build_profile(Stateful, 7, ..)");
}

/// Both `FPSR` modes, and every unit kind.
#[test]
fn stateful_seeds_0_to_499_are_unchanged() {
    let elves: Vec<u8> = (0..500)
        .flat_map(|seed| {
            let words = generate_units(Profile::Stateful, seed, 48).concat();
            let elf = build_profile(Profile::Stateful, seed, &words);
            fnv1a(&elf).to_le_bytes()
        })
        .collect();
    assert_eq!(
        fnv1a(&elves),
        0xb2a7_2519_8734_49f8,
        "build_profile(Stateful, 0..500, ..)"
    );
}

#[test]
fn vector_seed_7_is_unchanged() {
    let words = generate_units(Profile::Vector, 7, 48).concat();
    let first = [
        0xf900_1828,
        0x9a83_512d,
        0x0e20_5822,
        0x9b4d_7c07,
        0x9100_001f,
        0x6dc5_8ff1,
        0x9100_03f1,
        0xca11_00a5,
    ];
    assert_eq!(words[..8], first, "generate_units(Vector, 7, 48)");
    let elf = build_profile(Profile::Vector, 7, &words);
    assert_eq!(fnv1a(&elf), 0x5e16_d280_a349_e91f, "build_profile(Vector, 7, ..)");
}

/// Both `FPSR` modes, and every unit kind.
#[test]
fn vector_seeds_0_to_499_are_unchanged() {
    let elves: Vec<u8> = (0..500)
        .flat_map(|seed| {
            let words = generate_units(Profile::Vector, seed, 48).concat();
            let elf = build_profile(Profile::Vector, seed, &words);
            fnv1a(&elf).to_le_bytes()
        })
        .collect();
    assert_eq!(
        fnv1a(&elves),
        0xc0f6_93e4_7832_3d7e,
        "build_profile(Vector, 0..500, ..)"
    );
}

#[test]
fn atomic_seed_7_is_unchanged() {
    let words = generate_units(Profile::Atomic, 7, 48).concat();
    let first = [
        0x489f_7c2f,
        0x9103_c00a,
        0xc8e8_fd41,
        0xd101_005f,
        0xb864_33e5,
        0x9100_03f1,
        0xca11_01ad,
        0x78ac_804e,
    ];
    assert_eq!(words[..8], first, "generate_units(Atomic, 7, 48)");
    let elf = build_profile(Profile::Atomic, 7, &words);
    assert_eq!(fnv1a(&elf), 0x5b86_be1a_eef1_5e9a, "build_profile(Atomic, 7, ..)");
}

/// Every unit kind.
#[test]
fn atomic_seeds_0_to_499_are_unchanged() {
    let elves: Vec<u8> = (0..500)
        .flat_map(|seed| {
            let words = generate_units(Profile::Atomic, seed, 48).concat();
            let elf = build_profile(Profile::Atomic, seed, &words);
            fnv1a(&elf).to_le_bytes()
        })
        .collect();
    assert_eq!(
        fnv1a(&elves),
        0x486d_e07b_3dae_f59d,
        "build_profile(Atomic, 0..500, ..)"
    );
}

#[test]
fn vector_fp_seed_7_is_unchanged() {
    let words = generate_units(Profile::VectorFp, 7, 48).concat();
    let first = [
        0x0fa3_587a,
        0x4ea0_cf8e,
        0x5400_00e3,
        0x4fd9_1025,
        0x4fb2_5817,
        0x1a06_0165,
        0x5f8d_52a5,
        0x9b03_a14d,
    ];
    assert_eq!(words[..8], first, "generate_units(VectorFp, 7, 48)");
    let elf = build_profile(Profile::VectorFp, 7, &words);
    assert_eq!(fnv1a(&elf), 0x8742_9931_cada_c6dc, "build_profile(VectorFp, 7, ..)");
}

/// Both `FPSR` modes, and every unit kind.
#[test]
fn vector_fp_seeds_0_to_499_are_unchanged() {
    let elves: Vec<u8> = (0..500)
        .flat_map(|seed| {
            let words = generate_units(Profile::VectorFp, seed, 48).concat();
            let elf = build_profile(Profile::VectorFp, seed, &words);
            fnv1a(&elf).to_le_bytes()
        })
        .collect();
    assert_eq!(
        fnv1a(&elves),
        0x52f1_6e2f_34bd_f1d6,
        "build_profile(VectorFp, 0..500, ..)"
    );
}
