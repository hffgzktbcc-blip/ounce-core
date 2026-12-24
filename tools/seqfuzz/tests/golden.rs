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
