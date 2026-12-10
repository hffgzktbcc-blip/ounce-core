//! FEAT_SM3: decoding, and full SM3 compressions built from the SM3 instructions on every software tier.
//!
//! Reference: the two sample messages and digests of GB/T 32905-2016 (SM3 cryptographic hash algorithm),
//! Appendix A ("abc", and "abcd" repeated 16 times). The Apple M3 used for the other crypto vectors has no
//! FEAT_SM3; the digests are the reference here, and `docs/verify/sm3-sm4-kat` compares the instructions with a chip
//! that has them. The instruction sequence
//! in `compress` was written for this test from two sources only: the compression function of GB/T 32905-2016
//! (section 5.3: message expansion, `SS1`/`SS2`/`TT1`/`TT2`, `FF`/`GG`, `P0`/`P1`) and the operand layout in
//! the Arm ARM pseudocode of each SM3 instruction. Every SM3 step (all 64 rounds and all of the message
//! expansion past `W[15]`) is done by an instruction, so a wrong lane, rotate or boolean function in any of the
//! seven instructions changes the digest.
use super::instructions::Sm3Op;
use super::simd_crypto;
use super::*;
use crate::mmu::{Memory, Permission};

const OPS: [Sm3Op; 19] = [
    Sm3Op::Ss1,
    Sm3Op::Tt1a(0),
    Sm3Op::Tt1a(1),
    Sm3Op::Tt1a(2),
    Sm3Op::Tt1a(3),
    Sm3Op::Tt1b(0),
    Sm3Op::Tt1b(1),
    Sm3Op::Tt1b(2),
    Sm3Op::Tt1b(3),
    Sm3Op::Tt2a(0),
    Sm3Op::Tt2a(1),
    Sm3Op::Tt2a(2),
    Sm3Op::Tt2a(3),
    Sm3Op::Tt2b(0),
    Sm3Op::Tt2b(1),
    Sm3Op::Tt2b(2),
    Sm3Op::Tt2b(3),
    Sm3Op::Partw1,
    Sm3Op::Partw2,
];

/// Arm ARM encodings: SM3SS1 `CE40_0000 | Rm<<16 | Ra<<10`, SM3TT* `CE40_8000 | Rm<<16 | imm2<<12 | op<<10`,
/// SM3PARTW1/2 `CE60_C000` / `CE60_C400 | Rm<<16`.
fn encode(op: Sm3Op, rd: u32, rn: u32, rm: u32, ra: u32) -> u32 {
    let regs = rd | (rn << 5) | (rm << 16);
    match op {
        Sm3Op::Ss1 => 0xce40_0000 | regs | (ra << 10),
        Sm3Op::Tt1a(i) => 0xce40_8000 | regs | (u32::from(i) << 12),
        Sm3Op::Tt1b(i) => 0xce40_8400 | regs | (u32::from(i) << 12),
        Sm3Op::Tt2a(i) => 0xce40_8800 | regs | (u32::from(i) << 12),
        Sm3Op::Tt2b(i) => 0xce40_8c00 | regs | (u32::from(i) << 12),
        Sm3Op::Partw1 => 0xce60_c000 | regs,
        Sm3Op::Partw2 => 0xce60_c400 | regs,
        Sm3Op::Sm4e | Sm3Op::Sm4ekey => unreachable!("SM4 is in sm4_tests.rs"),
    }
}

#[test]
fn sm3_decode() {
    for op in OPS {
        for (rd, rn, rm, ra) in [(0, 0, 0, 0), (31, 30, 29, 28), (1, 2, 3, 4)] {
            let want = Instruction::Sm3 {
                rd: rd as u8,
                rn: rn as u8,
                rm: rm as u8,
                ra: if op == Sm3Op::Ss1 { ra as u8 } else { 0 },
                op,
            };
            assert_eq!(decoder::decode(encode(op, rd, rn, rm, ra)), want, "{op:?}");
        }
    }
    // Words from the Apple clang 21 assembler (`-march=armv8.4-a+sm4`).
    for (op, rd, rn, rm, ra, raw) in [
        (Sm3Op::Ss1, 0, 1, 2, 3, 0xce420c20),     // sm3ss1 v0.4s, v1.4s, v2.4s, v3.4s
        (Sm3Op::Tt1a(2), 1, 2, 3, 0, 0xce43a041), // sm3tt1a v1.4s, v2.4s, v3.s[2]
        (Sm3Op::Tt1b(1), 1, 2, 3, 0, 0xce439441),
        (Sm3Op::Tt2a(3), 1, 2, 3, 0, 0xce43b841),
        (Sm3Op::Tt2b(0), 1, 2, 3, 0, 0xce438c41),
        (Sm3Op::Partw1, 0, 1, 2, 0, 0xce62c020),
        (Sm3Op::Partw2, 0, 1, 2, 0, 0xce62c420),
    ] {
        assert_eq!(encode(op, rd, rn, rm, ra), raw, "{op:?}");
    }
    // SM4 decodes as SM4 (see `sm4_tests.rs`), not as an SM3 form; the unallocated neighbours stay unimplemented.
    for raw in [0xcec08420u32, 0xce62c820] {
        assert!(matches!(
            decoder::decode(raw),
            Instruction::Sm3 {
                op: Sm3Op::Sm4e | Sm3Op::Sm4ekey,
                ..
            }
        ));
    }
    for raw in [
        0xce60cc00u32, // unallocated (opcode 0b11 of the SM3PARTW group)
        0xce40c000,    // SM3TT with bit 14 set
    ] {
        assert!(
            !matches!(
                decoder::decode(raw),
                Instruction::Sm3 { .. } | Instruction::Crypto { .. }
            ),
            "{raw:08x} must not decode as SM3"
        );
    }
}

/// Runs one SM3 instruction with `Vd`=v0, `Vn`=v1, `Vm`=v2, `Va`=v3 on one tier. Each encoding has its own
/// code slot, so the slots get hot and Tier-3 super blocks and Tier-4 fallback are exercised.
struct Harness {
    tier: u8,
    cpu: Cpu,
    mem: Memory,
    t3: Tier3JitEngine,
    #[cfg(feature = "native-jit")]
    t4: Tier4JitEngine,
}

impl Harness {
    fn new(tier: u8) -> Self {
        let mut mem = Memory::new();
        mem.map_range(0x1000, 0x1000, Permission::READ_WRITE_EXECUTE);
        for (slot, op) in OPS.iter().enumerate() {
            let pc = 0x1000 + 8 * slot as u64;
            mem.write_u32(pc, encode(*op, 0, 1, 2, 3)).unwrap();
            mem.write_u32(pc + 4, 0xd4000001).unwrap();
        }
        Self {
            tier,
            cpu: Cpu::new(),
            mem,
            t3: Tier3JitEngine::new(),
            #[cfg(feature = "native-jit")]
            t4: Tier4JitEngine::with_threshold(1),
        }
    }

    fn exec(&mut self, op: Sm3Op, d: u128, n: u128, m: u128, a: u128) -> u128 {
        let slot = OPS.iter().position(|&o| o == op).unwrap() as u64;
        self.cpu.regs.pc = 0x1000 + 8 * slot;
        self.cpu.regs.v[..4].copy_from_slice(&[d, n, m, a]);
        match self.tier {
            1 => {
                assert!(matches!(self.cpu.step(&mut self.mem), Ok(StepResult::Continue)));
                assert!(matches!(self.cpu.step(&mut self.mem), Ok(StepResult::Svc(0))));
            }
            3 => assert_eq!(
                self.t3.run_slice(&mut self.cpu, &mut self.mem, 8),
                (2, BlockExit::Svc { svc_id: 0 })
            ),
            #[cfg(feature = "native-jit")]
            4 => assert_eq!(
                self.t4.run_slice(&mut self.cpu, &mut self.mem, 8),
                (2, BlockExit::Svc { svc_id: 0 })
            ),
            _ => unreachable!(),
        }
        assert_eq!(self.cpu.regs.v[1..4], [n, m, a], "{op:?}: only Vd may change");
        assert_eq!(
            self.cpu.regs.v[0],
            simd_crypto::sm3(op, d, n, m, a),
            "{op:?}: tier {}",
            self.tier
        );
        self.cpu.regs.v[0]
    }
}

fn lanes(x: u128) -> [u32; 4] {
    std::array::from_fn(|i| (x >> (32 * i)) as u32)
}

fn from_lanes(w: [u32; 4]) -> u128 {
    w.iter().rev().fold(0, |acc, &x| (acc << 32) | u128::from(x))
}

/// One SM3 compression (GB/T 32905-2016 section 5.3) using only the SM3 instructions for the arithmetic. The
/// host side only moves words into and out of vector lanes.
///
/// Arm ARM operand layout: SM3SS1 reads `A`, `E` and `T_j <<< j` from lane 3 of `Vn`, `Vm` and `Va`. SM3TT1x
/// works on `Vd = {D, C, B, A}` (lane 0 first), takes `SS1` from lane 3 of `Vn` and `W'_j` from `Vm.S[imm2]`;
/// SM3TT2x works on `Vd = {H, G, F, E}` and takes `W_j` from `Vm.S[imm2]`. SM3PARTW1 with
/// `Vd = W[j-16..j-13]`, `Vn = W[j-9..j-6]`, `Vm = W[j-4..j-1]`, then SM3PARTW2 with `Vn = W[j-6..j-3]` and
/// `Vm = W[j-13..j-10]`, gives `W[j..j+3]`.
fn compress(h: &mut Harness, state: &mut [u32; 8], block: &[u8; 64]) {
    let mut w = [0u32; 68];
    for (j, wj) in w.iter_mut().take(16).enumerate() {
        *wj = u32::from_be_bytes(block[4 * j..4 * j + 4].try_into().unwrap());
    }
    let vec4 = |w: &[u32; 68], j: usize| from_lanes([w[j], w[j + 1], w[j + 2], w[j + 3]]);
    for j in (16..68).step_by(4) {
        let p = h.exec(Sm3Op::Partw1, vec4(&w, j - 16), vec4(&w, j - 9), vec4(&w, j - 4), 0);
        let r = h.exec(Sm3Op::Partw2, p, vec4(&w, j - 6), vec4(&w, j - 13), 0);
        w[j..j + 4].copy_from_slice(&lanes(r));
    }
    let [a, b, c, d, e, f, g, hh] = *state;
    let mut abcd = from_lanes([d, c, b, a]);
    let mut efgh = from_lanes([hh, g, f, e]);
    for j in 0..64 {
        let t = if j < 16 { 0x79cc4519u32 } else { 0x7a879d8a };
        let tj = from_lanes([0, 0, 0, t.rotate_left(j as u32 % 32)]);
        let ss1 = h.exec(Sm3Op::Ss1, 0, abcd, efgh, tj);
        let q = j & !3;
        let wv = from_lanes(std::array::from_fn(|i| w[q + i]));
        let wpv = from_lanes(std::array::from_fn(|i| w[q + i] ^ w[q + i + 4]));
        let i = (j % 4) as u8;
        let (tt1, tt2) = if j < 16 {
            (Sm3Op::Tt1a(i), Sm3Op::Tt2a(i))
        } else {
            (Sm3Op::Tt1b(i), Sm3Op::Tt2b(i))
        };
        let new_abcd = h.exec(tt1, abcd, ss1, wpv, 0);
        efgh = h.exec(tt2, efgh, ss1, wv, 0);
        abcd = new_abcd;
    }
    let (x, y) = (lanes(abcd), lanes(efgh));
    let out = [x[3], x[2], x[1], x[0], y[3], y[2], y[1], y[0]];
    for (s, o) in state.iter_mut().zip(out) {
        *s ^= o;
    }
}

fn sm3_digest(h: &mut Harness, msg: &[u8]) -> [u32; 8] {
    let mut state = [
        0x7380166f, 0x4914b2b9, 0x172442d7, 0xda8a0600, 0xa96f30bc, 0x163138aa, 0xe38dee4d, 0xb0fb0e4e,
    ];
    let mut padded = msg.to_vec();
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&(8 * msg.len() as u64).to_be_bytes());
    for block in padded.chunks_exact(64) {
        compress(h, &mut state, block.try_into().unwrap());
    }
    state
}

#[test]
fn sm3_gbt32905_sample_digests_all_tiers() {
    let tiers: &[u8] = if cfg!(feature = "native-jit") {
        &[1, 3, 4]
    } else {
        &[1, 3]
    };
    for &tier in tiers {
        let mut h = Harness::new(tier);
        assert_eq!(
            sm3_digest(&mut h, b"abc"),
            [
                0x66c7f0f4, 0x62eeedd9, 0xd1f2d46b, 0xdc10e4e2, 0x4167c487, 0x5cf2f7a2, 0x297da02b, 0x8f4ba8e0
            ],
            "tier {tier}"
        );
        assert_eq!(
            sm3_digest(&mut h, &b"abcd".repeat(16)),
            [
                0xdebe9ff9, 0x2275b8a1, 0x38604889, 0xc18e5a4d, 0x6fdb70e5, 0x387e5765, 0x293dcba3, 0x9c0c5732
            ],
            "tier {tier}"
        );
        if tier == 3 {
            assert!(h.t3.total_super_block_executions > 0);
        }
        #[cfg(feature = "native-jit")]
        if tier == 4 {
            assert!(h.t4.fallback_insns > 0);
        }
    }
}

#[test]
fn sm3_register_aliases_all_tiers() {
    let (d, n, m, a) = (
        0x0123456789abcdeffedcba9876543210u128,
        0x0f1e2d3c4b5a69788796a5b4c3d2e1f0u128,
        0x8899aabbccddeeff0011223344556677u128,
        0xdeadbeefcafef00d1234567890abcdefu128,
    );
    let tiers: &[u8] = if cfg!(feature = "native-jit") {
        &[1, 3, 4]
    } else {
        &[1, 3]
    };
    for &tier in tiers {
        for op in OPS {
            // Vd = Vn = Vm = Va = v7: every operand reads the same value.
            let mut cpu = Cpu::new();
            let mut mem = Memory::new();
            mem.map_range(0x1000, 0x1000, Permission::READ_WRITE_EXECUTE);
            mem.write_u32(0x1000, encode(op, 7, 7, 7, 7)).unwrap();
            mem.write_u32(0x1004, 0xd4000001).unwrap();
            cpu.regs.pc = 0x1000;
            cpu.regs.v[7] = d ^ n ^ m ^ a;
            let v = cpu.regs.v[7];
            match tier {
                1 => {
                    cpu.step(&mut mem).unwrap();
                }
                3 => {
                    Tier3JitEngine::new().run_slice(&mut cpu, &mut mem, 8);
                }
                #[cfg(feature = "native-jit")]
                4 => {
                    Tier4JitEngine::with_threshold(1).run_slice(&mut cpu, &mut mem, 8);
                }
                _ => unreachable!(),
            }
            assert_eq!(cpu.regs.v[7], simd_crypto::sm3(op, v, v, v, v), "{op:?} tier {tier}");
        }
    }
}
