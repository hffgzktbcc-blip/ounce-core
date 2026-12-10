//! FEAT_SM4: decoding, and SM4 key expansion and encryption run from guest code on every software tier.
//!
//! Reference: the two examples of GB/T 32907-2016 (SM4 block cipher algorithm), Appendix A: with key =
//! plaintext = `0123456789abcdeffedcba9876543210`, one encryption gives `681edf34d206965e86b3e94f536e4246`
//! and 1,000,000 encryptions with the same key give `595298c7c6fd271f0402f804c33d3f66`. The Apple M3 used
//! for the other crypto vectors has no FEAT_SM4, so these ciphertexts are the reference here, and
//! `docs/verify/sm3-sm4-kat` compares the instructions with a chip that has it. The guest program below
//! was written for this test from the standard's key expansion
//! and round function (sections 6 and 7) and the Arm ARM pseudocode of `SM4EKEY` and `SM4E`; the encodings
//! are from the Apple clang 21 assembler (`-march=armv8.4-a+sm4`). Only `FK` and `CK` (constants of the
//! standard) are prepared on the host; every key-expansion and encryption round is an instruction.
use super::instructions::Sm3Op;
use super::*;
use crate::mmu::{Memory, Permission};

#[test]
fn sm4_decode() {
    for (raw, rd, rn, rm, op) in [
        (0xcec08420u32, 0, 1, 0, Sm3Op::Sm4e),   // sm4e v0.4s, v1.4s
        (0xcec0845f, 31, 2, 0, Sm3Op::Sm4e),     // sm4e v31.4s, v2.4s
        (0xce62c820, 0, 1, 2, Sm3Op::Sm4ekey),   // sm4ekey v0.4s, v1.4s, v2.4s
        (0xce71cbc3, 3, 30, 17, Sm3Op::Sm4ekey), // sm4ekey v3.4s, v30.4s, v17.4s
    ] {
        assert_eq!(
            decoder::decode(raw),
            Instruction::Sm3 { rd, rn, rm, ra: 0, op },
            "{raw:08x}"
        );
    }
    // SM4E has no Rm field: bits 16-20 set is not SM4E, and SM4EKEY's unallocated neighbour stays undecoded.
    for raw in [0xcec18420u32, 0xcec08020, 0xce60cc00] {
        assert!(
            !matches!(decoder::decode(raw), Instruction::Sm3 { .. }),
            "{raw:08x} must not decode as SM3/SM4"
        );
    }
}

/// `v1..v8 = SM4EKEY` chain from `v0 = MK ^ FK` and `v16..v23 = CK`; then `x0` times: eight `SM4E` on `v9`
/// with `v1..v8`, and `REV64` + `EXT #8` to put the output words in block order for the next pass.
const PROGRAM: [u32; 21] = [
    0xce70c801, 0xce71c822, 0xce72c843, 0xce73c864, 0xce74c885, 0xce75c8a6, 0xce76c8c7, 0xce77c8e8, // sm4ekey
    0xcec08429, 0xcec08449, 0xcec08469, 0xcec08489, 0xcec084a9, 0xcec084c9, 0xcec084e9, 0xcec08509, // sm4e
    0x4ea00929, // rev64 v9.4s, v9.4s
    0x6e094129, // ext v9.16b, v9.16b, v9.16b, #8
    0xf1000400, // subs x0, x0, #1
    0x54fffea1, // b.ne <first sm4e>
    0xd4000001, // svc #0
];

/// A 128-bit block as four big-endian words, word 0 in lane 0.
fn block(bytes: u128) -> u128 {
    let b = bytes.to_be_bytes();
    (0..4).fold(0, |acc, i| {
        acc | (u128::from(u32::from_be_bytes(b[4 * i..4 * i + 4].try_into().unwrap())) << (32 * i))
    })
}

fn unblock(v: u128) -> u128 {
    (0..4).fold(0, |acc, i| (acc << 32) | u128::from((v >> (32 * i)) as u32))
}

fn encrypt(tier: u8, key: u128, plain: u128, iterations: u64) -> u128 {
    const FK: [u32; 4] = [0xa3b1bac6, 0x56aa3350, 0x677d9197, 0xb27022dc];
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x1000, Permission::READ_WRITE_EXECUTE);
    for (i, w) in PROGRAM.iter().enumerate() {
        mem.write_u32(0x1000 + 4 * i as u64, *w).unwrap();
    }
    let mut cpu = Cpu::new();
    cpu.regs.pc = 0x1000;
    cpu.regs.x[0] = iterations;
    let fk = FK.iter().rev().fold(0u128, |acc, &w| (acc << 32) | u128::from(w));
    cpu.regs.v[0] = block(key) ^ fk;
    for i in 0..8 {
        // CK[j] has bytes (4j + k) * 7 mod 256, k = 0..3 (GB/T 32907-2016 section 7.3).
        cpu.regs.v[16 + i] = (0..4).fold(0u128, |acc, l| {
            let j = 4 * i + l;
            let ck = u32::from_be_bytes(std::array::from_fn(|k| ((4 * j + k) * 7 % 256) as u8));
            acc | (u128::from(ck) << (32 * l))
        });
    }
    cpu.regs.v[9] = block(plain);
    match tier {
        1 => while !matches!(cpu.step(&mut mem), Ok(StepResult::Svc(0))) {},
        3 => {
            let mut t3 = Tier3JitEngine::new();
            while t3.run_slice(&mut cpu, &mut mem, 4096).1 != (BlockExit::Svc { svc_id: 0 }) {}
        }
        #[cfg(feature = "native-jit")]
        4 => {
            let mut t4 = Tier4JitEngine::with_threshold(1);
            while t4.run_slice(&mut cpu, &mut mem, 4096).1 != (BlockExit::Svc { svc_id: 0 }) {}
            assert!(t4.fallback_insns > 0);
        }
        _ => unreachable!(),
    }
    unblock(cpu.regs.v[9])
}

fn tiers() -> &'static [u8] {
    if cfg!(feature = "native-jit") {
        &[1, 3, 4]
    } else {
        &[1, 3]
    }
}

const KEY: u128 = 0x0123456789abcdeffedcba9876543210;

#[test]
fn sm4_gbt32907_example_1_all_tiers() {
    for &tier in tiers() {
        assert_eq!(
            encrypt(tier, KEY, KEY, 1),
            0x681edf34d206965e86b3e94f536e4246,
            "tier {tier}"
        );
    }
}

#[test]
#[ignore = "slow: 1,000,000 SM4 encryptions per tier (~13 s in debug); run with --ignored"]
fn sm4_gbt32907_example_2_million_encryptions_all_tiers() {
    for &tier in tiers() {
        assert_eq!(
            encrypt(tier, KEY, KEY, 1_000_000),
            0x595298c7c6fd271f0402f804c33d3f66,
            "tier {tier}"
        );
    }
}
