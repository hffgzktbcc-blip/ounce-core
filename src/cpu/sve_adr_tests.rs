//! SVE `ADR`, the vector address calculation clang emits in `-march=armv9-a` loops (#648). Each expected value is what
//! QEMU 8.2.2 (`qemu-aarch64 -cpu max,sve-default-vector-length=32`) gives for the same word and registers, and at 16
//! it gives the lower half. The words are GNU `as` output.

use super::sve;
use super::*;
use crate::mmu::Memory;

/// `Z0`, `Z1` and `Z2` before the instruction, as two 128-bit halves.
const Z: [[u128; 2]; 3] = [
    [0x2222222222222222_1111111111111111, 0x4444444444444444_3333333333333333],
    [0xfffffffffffffff0_0000000100000010, 0x7fffffff80000000_00000000ffffffff],
    [0x12345678ffffffff_0000000180000000, 0x0000000040000001_deadbeef00000003],
];

#[rustfmt::skip]
const CASES: &[(&str, u32, [u128; 2])] = &[
    ("adr z0.d, [z1.d, z2.d, sxtw]", 0x0422_A020, [0xffffffffffffffef_0000000080000010, 0x7fffffffc0000001_0000000100000002]),
    ("adr z0.d, [z1.d, z2.d, sxtw #3]", 0x0422_AC20, [0xffffffffffffffe8_fffffffd00000010, 0x8000000180000008_0000000100000017]),
    ("adr z0.d, [z1.d, z2.d, uxtw]", 0x0462_A020, [0x00000000ffffffef_0000000180000010, 0x7fffffffc0000001_0000000100000002]),
    ("adr z0.d, [z1.d, z2.d, uxtw #1]", 0x0462_A420, [0x00000001ffffffee_0000000200000010, 0x8000000000000002_0000000100000005]),
    ("adr z0.s, [z1.s, z2.s]", 0x04A2_A020, [0x12345677ffffffef_0000000280000010, 0x7fffffffc0000001_deadbeef00000002]),
    ("adr z0.s, [z1.s, z2.s, lsl #2]", 0x04A2_A820, [0x48d159dfffffffec_0000000500000010, 0x7fffffff80000004_7ab6fbbc0000000b]),
    ("adr z0.d, [z1.d, z2.d]", 0x04E2_A020, [0x12345678ffffffef_0000000280000010, 0x7fffffffc0000001_deadbef000000002]),
    ("adr z0.d, [z1.d, z2.d, lsl #3]", 0x04E2_AC20, [0x91a2b3c7ffffffe8_0000000d00000010, 0x8000000180000008_f56df77900000017]),
    ("adr z0.d, [z0.d, z0.d, sxtw #2]", 0x0420_A800, [0x22222222aaaaaaaa_1111111155555555, 0x4444444555555554_33333333ffffffff]),
];

#[test]
fn sve_vector_addresses_match_the_reference() {
    let mut wrong = Vec::new();
    for vl in [16_u16, 32] {
        for &(name, word, want) in CASES {
            let Some(op) = sve::decode(word) else {
                wrong.push(format!("{name}: {word:#010x} does not decode"));
                continue;
            };
            let mut cpu = Cpu::new();
            let mut mem = Memory::new();
            cpu.regs.set_vl_bytes(vl);
            let halves = |v: [u128; 2]| [v[0], if vl == 32 { v[1] } else { 0 }];
            for (i, z) in Z.iter().enumerate() {
                cpu.regs.write_z(i as u8, halves(*z));
            }
            sve::exec(&mut cpu, &mut mem, op).unwrap();
            let got = cpu.regs.read_z(0);
            if got != halves(want) {
                wrong.push(format!("{name} vl {vl}: got {got:x?}, want {:x?}", halves(want)));
            }
            assert_eq!(cpu.regs.read_z(1), halves(Z[1]), "{name}: z1 changed");
            assert_eq!(cpu.regs.read_z(2), halves(Z[2]), "{name}: z2 changed");
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
