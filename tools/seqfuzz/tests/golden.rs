//! Pins what one seed means. A generator or builder edit that changes it makes
//! earlier failing seeds replay differently, so it has to fail here.

use seqfuzz::{build, generate};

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
    assert_eq!(fnv1a(&build(7, &words)), 0x961f_5988_6f86_3ecf, "build(7, ..)");
}
