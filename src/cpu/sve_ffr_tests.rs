//! FFR, first-fault and non-fault loads (#1090 M2), and the predicate counts and decrementing `WHILE` forms that Arm's
//! SVE string functions use with them. Expected values follow the Arm Architecture Reference Manual; the words are
//! GNU `as` output. An access that a first-fault or non-fault load does not make leaves zero, which the manual permits.

use super::sve;
use super::*;
use crate::mmu::{Memory, Permission};

const PAGE_END: u64 = 0x3000;
const SETFFR: u32 = 0x252C_9000;
const RDFFR_P0: u32 = 0x2519_F000;
const RDFFRS_P0_P1: u32 = 0x2558_F020;
const WRFFR_P3: u32 = 0x2528_9060;
const LDFF1B_Z0_P1_X0_XZR: u32 = 0xA41F_6400;
const LDNF1B_Z0_P0_X0: u32 = 0xA410_A000;

/// One mapped page ending at [`PAGE_END`] with the bytes 1..=16 last; nothing is mapped above it.
fn machine(vl_bytes: u16) -> (Cpu, Memory) {
    let mut mem = Memory::new();
    mem.map_range(0x2000, 0x1000, Permission::READ_WRITE);
    for i in 0..16 {
        mem.write_u8(PAGE_END - 16 + i, i as u8 + 1).unwrap();
    }
    let mut cpu = Cpu::new();
    cpu.regs.set_vl_bytes(vl_bytes);
    (cpu, mem)
}

fn exec(cpu: &mut Cpu, mem: &mut Memory, word: u32) -> Result<(), CpuError> {
    let op = sve::decode(word).unwrap_or_else(|| panic!("{word:#010x} does not decode"));
    sve::exec(cpu, mem, op)
}

fn nzcv(cpu: &Cpu) -> [bool; 4] {
    let p = &cpu.regs.pstate;
    [p.n, p.z, p.c, p.v]
}

#[test]
fn ffr_is_set_written_and_read() {
    for (vl, all) in [(16, 0xFFFF_u32), (32, 0xFFFF_FFFF)] {
        let (mut cpu, mut mem) = machine(vl);
        exec(&mut cpu, &mut mem, SETFFR).unwrap();
        exec(&mut cpu, &mut mem, RDFFR_P0).unwrap();
        assert_eq!(cpu.regs.read_p(0), all, "vl {vl}");
        cpu.regs.write_p(3, 0x00FF);
        exec(&mut cpu, &mut mem, WRFFR_P3).unwrap();
        // rdffrs p0.b, p1/z: FFR and P1. Lane 0 is the first active lane and is set, lane 11 is the last and is not.
        cpu.regs.write_p(1, 0x0F0F);
        exec(&mut cpu, &mut mem, RDFFRS_P0_P1).unwrap();
        assert_eq!(cpu.regs.read_p(0), 0x000F, "vl {vl}");
        assert_eq!(nzcv(&cpu), [true, false, true, false], "vl {vl}");
    }
}

#[test]
fn first_fault_load_stops_where_memory_ends() {
    for (vl, all) in [(16, 0xFFFF_u32), (32, 0xFFFF_FFFF)] {
        let (mut cpu, mut mem) = machine(vl);
        exec(&mut cpu, &mut mem, SETFFR).unwrap();
        cpu.regs.write_p(1, all);
        cpu.regs.write_x(0, PAGE_END - 5);
        cpu.regs.write_z(0, [u128::MAX; 2]);
        exec(&mut cpu, &mut mem, LDFF1B_Z0_P1_X0_XZR).unwrap();
        exec(&mut cpu, &mut mem, RDFFR_P0).unwrap();
        assert_eq!(cpu.regs.read_p(0), 0x001F, "vl {vl}");
        assert_eq!(cpu.regs.read_z(0), [0x10_0F0E_0D0C, 0], "vl {vl}");
        // A later load that does not fault does not set FFR bits again.
        cpu.regs.write_x(0, PAGE_END - 16);
        cpu.regs.write_p(1, 0xFFFF);
        exec(&mut cpu, &mut mem, LDFF1B_Z0_P1_X0_XZR).unwrap();
        exec(&mut cpu, &mut mem, RDFFR_P0).unwrap();
        assert_eq!(cpu.regs.read_p(0), 0x001F, "vl {vl}");
    }
}

#[test]
fn first_fault_load_faults_on_its_first_active_element_only() {
    let (mut cpu, mut mem) = machine(16);
    exec(&mut cpu, &mut mem, SETFFR).unwrap();
    cpu.regs.write_p(1, 0xFFFF);
    cpu.regs.write_x(0, PAGE_END);
    cpu.regs.write_z(0, [7; 2]);
    let before = cpu.regs.read_z(0);
    assert!(exec(&mut cpu, &mut mem, LDFF1B_Z0_P1_X0_XZR).is_err());
    assert_eq!(cpu.regs.read_z(0), before, "a faulting load writes nothing");
    // Lanes 0 and 1 are below the mapping and inactive; lane 2 is the first active one.
    cpu.regs.write_p(1, 0b100);
    cpu.regs.write_x(0, 0x2000 - 2);
    exec(&mut cpu, &mut mem, LDFF1B_Z0_P1_X0_XZR).unwrap();
}

#[test]
fn non_fault_load_never_faults() {
    let (mut cpu, mut mem) = machine(16);
    exec(&mut cpu, &mut mem, SETFFR).unwrap();
    cpu.regs.write_p(0, 0xFFFF);
    cpu.regs.write_x(0, PAGE_END);
    cpu.regs.write_z(0, [u128::MAX; 2]);
    exec(&mut cpu, &mut mem, LDNF1B_Z0_P0_X0).unwrap();
    assert_eq!(cpu.regs.read_z(0), [0, 0]);
    exec(&mut cpu, &mut mem, RDFFR_P0).unwrap();
    assert_eq!(cpu.regs.read_p(0), 0);
}

#[test]
fn a_wide_element_that_straddles_the_end_is_not_loaded() {
    let (mut cpu, mut mem) = machine(16);
    exec(&mut cpu, &mut mem, SETFFR).unwrap();
    cpu.regs.write_p(0, 0xFFFF);
    // ldff1d {z0.d}, p0/z, [x0, x2, lsl #3]: element 0 is inside the page, element 1 has 4 bytes above it.
    cpu.regs.write_x(0, PAGE_END - 12);
    cpu.regs.write_x(2, 0);
    exec(&mut cpu, &mut mem, 0xA5E2_6000).unwrap();
    assert_eq!(cpu.regs.read_z(0), [0x0C0B_0A09_0807_0605, 0]);
    exec(&mut cpu, &mut mem, RDFFR_P0).unwrap();
    assert_eq!(cpu.regs.read_p(0), 0x00FF);
}

#[test]
fn first_fault_gather_clears_ffr_from_the_bad_lane() {
    let (mut cpu, mut mem) = machine(16);
    exec(&mut cpu, &mut mem, SETFFR).unwrap();
    cpu.regs.write_p(0, 0xFFFF);
    // ldff1b {z0.d}, p0/z, [x0, z1.d]: lane 0 reads the last mapped byte, lane 1 the first unmapped one.
    cpu.regs.write_x(0, PAGE_END - 1);
    cpu.regs.write_z(1, [1 << 64, 0]);
    exec(&mut cpu, &mut mem, 0xC441_E000).unwrap();
    assert_eq!(cpu.regs.read_z(0), [16, 0]);
    exec(&mut cpu, &mut mem, RDFFR_P0).unwrap();
    assert_eq!(cpu.regs.read_p(0), 0x00FF);
}

#[test]
fn counts_of_active_lanes_add_to_a_register_or_a_vector() {
    let (mut cpu, mut mem) = machine(16);
    cpu.regs.write_p(0, 0b1011);
    let run = |cpu: &mut Cpu, mem: &mut Memory, word: u32, x0: u64| {
        cpu.regs.write_x(0, x0);
        exec(cpu, mem, word).unwrap();
        cpu.regs.read_x(0)
    };
    assert_eq!(run(&mut cpu, &mut mem, 0x252C_8800, 10), 13, "incp x0, p0.b");
    assert_eq!(
        run(&mut cpu, &mut mem, 0x252D_8800, 1),
        u64::MAX - 1,
        "decp x0, p0.b wraps"
    );
    assert_eq!(run(&mut cpu, &mut mem, 0x2529_8C00, u64::MAX), u64::MAX, "uqincp x0");
    assert_eq!(run(&mut cpu, &mut mem, 0x252B_8C00, 2), 0, "uqdecp x0");
    assert_eq!(
        run(&mut cpu, &mut mem, 0x2528_8800, 0x7FFF_FFFF),
        0x7FFF_FFFF,
        "sqincp x0, p0.b, w0"
    );
    assert_eq!(
        run(&mut cpu, &mut mem, 0x252A_8800, 0x8000_0000),
        0xFFFF_FFFF_8000_0000,
        "sqdecp x0, p0.b, w0"
    );
    assert_eq!(
        run(&mut cpu, &mut mem, 0x2529_8800, 0xFFFF_FFFF),
        0xFFFF_FFFF,
        "uqincp w0"
    );
    // incp z0.h, p0.h: `.H` looks at predicate bits 0, 2, 4, ..., so two lanes are active.
    cpu.regs.write_p(0, 0b0101);
    cpu.regs.write_z(0, [0x0000_FFFF_0001, 0]);
    exec(&mut cpu, &mut mem, 0x256C_8000).unwrap();
    assert_eq!(cpu.regs.read_z(0)[0], 0x0002_0002_0002_0002_0002_0002_0001_0003);
}

#[test]
fn decrementing_while_fills_from_the_top_lane() {
    let (mut cpu, mut mem) = machine(16);
    let mut run = |word: u32, a: u64, b: u64| {
        cpu.regs.write_x(0, a);
        cpu.regs.write_x(1, b);
        exec(&mut cpu, &mut mem, word).unwrap();
        (cpu.regs.read_p(0), nzcv(&cpu))
    };
    // whilehi p0.b, x0, x1 with 5 > 2: three lanes, the top three. N is lane 0, C is "the last lane is not set".
    assert_eq!(run(0x2521_1810, 5, 2), (0xE000, [false, false, false, false]));
    // whilehs: 5 >= 2 is four lanes.
    assert_eq!(run(0x2521_1800, 5, 2), (0xF000, [false, false, false, false]));
    // whilegt and whilege are signed: -1 > 2 never holds.
    assert_eq!(run(0x2521_1010, u64::MAX, 2), (0, [false, true, true, false]));
    assert_eq!(
        run(0x2521_1000, 100, -100_i64 as u64),
        (0xFFFF, [true, false, false, false])
    );
}
