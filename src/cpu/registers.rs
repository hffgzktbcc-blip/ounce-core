/// ARMv8.2-A AArch64 Processor Registers.
///
/// Models the 31 general-purpose registers (X0..X30), the Stack Pointer (SP),
/// the Program Counter (PC), the PSTATE flags (NZCV), and the 32 SIMD/FP registers.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Pstate {
    /// Negative condition flag (bit 31)
    pub n: bool,
    /// Zero condition flag (bit 30)
    pub z: bool,
    /// Carry condition flag (bit 29)
    pub c: bool,
    /// Overflow condition flag (bit 28)
    pub v: bool,
    /// `PSTATE.BTYPE` (FEAT_BTI). Not part of NZCV; `to_bits`/`from_bits` leave it alone.
    pub btype: u8,
}

impl Pstate {
    pub const fn new() -> Self {
        Self {
            n: false,
            z: false,
            c: false,
            v: false,
            btype: 0,
        }
    }

    /// Read raw NZCV bit representation
    pub fn to_bits(self) -> u32 {
        ((self.n as u32) << 31) | ((self.z as u32) << 30) | ((self.c as u32) << 29) | ((self.v as u32) << 28)
    }

    /// Set from raw NZCV bit representation
    pub fn set_bits(&mut self, val: u32) {
        self.n = (val & (1 << 31)) != 0;
        self.z = (val & (1 << 30)) != 0;
        self.c = (val & (1 << 29)) != 0;
        self.v = (val & (1 << 28)) != 0;
    }
}

#[derive(Debug, Clone)]
pub struct CpuRegisters {
    /// 31 General Purpose 64-bit registers (X0 to X30).
    /// Note: Register 31 represents XZR (Zero Register) in most contexts,
    /// or SP (Stack Pointer) in certain instructions.
    pub x: [u64; 31],
    /// Dedicated Stack Pointer (SP)
    pub sp: u64,
    /// Program Counter (PC)
    pub pc: u64,
    /// Processor state flags
    pub pstate: Pstate,
    /// Thread Pointer / ID (EL0) - for Thread-Local Storage (TLS)
    pub tpidr_el0: u64,
    /// Read-Only Thread Pointer (EL0) - Horizon OS TLS / IPC command buffer pointer
    pub tpidrro_el0: u64,
    /// 32 128-bit SIMD / Floating-Point registers (V0 to V31)
    pub v: [u128; 32],
    /// 16 SVE predicate registers (P0 to P15), 16 bits each for a 128-bit vector length (1 bit per byte).
    pub p: [u16; 16],
    /// SVE vector length in bytes: [`VL_BYTES_128`], or [`VL_BYTES_256`] under `run-elf --sve-vl=256`.
    vl_bytes: u16,
    /// Bits 128..255 of `Z0..Z31` at a 256-bit vector length. A write to `V` clears them, and at 128 bits they
    /// stay zero.
    pub(crate) v_hi: [u128; 32],
    /// Bits 16..31 of `P0..P15` at a 256-bit vector length.
    pub(crate) p_hi: [u16; 16],
    /// SVE first-fault register: one bit per byte of the vector, like a predicate.
    ffr: u32,
    /// FPSR: the cumulative `QC` bit (27, see [`FPSR_QC`]) and the floating-point exception flags IOC DZC OFC UFC
    /// IXC IDC, which the interpreter and Tier-3 set as the Arm pseudocode does (`softfp`). Tier-4 compiled FP
    /// does not set them until the program touches FPSR (`Cpu::fp_flags_tracked`).
    pub fpsr: u32,
    /// FPCR. Rounding mode, flush-to-zero and default-NaN are honoured for single and double arithmetic
    /// (`softfp`); the trap enables (IOE..IDE) are stored but never trap.
    pub fpcr: u32,
}

/// The default SVE vector length: 16 bytes (128 bits).
pub const VL_BYTES_128: u16 = 16;
/// The other vector length implemented: 32 bytes (256 bits), on the interpreter only.
pub const VL_BYTES_256: u16 = 32;

/// `FPSR.QC`: cumulative saturation, sticky until software clears it.
pub const FPSR_QC: u32 = 1 << 27;
/// FPSR bits that exist (QC, IDC, IXC UFC OFC DZC IOC); the rest read as zero.
pub const FPSR_MASK: u32 = 0x0800_009F;

impl Default for CpuRegisters {
    fn default() -> Self {
        Self::new()
    }
}

impl CpuRegisters {
    pub fn new() -> Self {
        Self {
            x: [0; 31],
            sp: 0,
            pc: 0,
            pstate: Pstate::new(),
            tpidr_el0: 0,
            tpidrro_el0: 0,
            v: [0; 32],
            p: [0; 16],
            vl_bytes: VL_BYTES_128,
            v_hi: [0; 32],
            p_hi: [0; 16],
            ffr: 0,
            fpsr: 0,
            fpcr: 0,
        }
    }

    /// The SVE vector length in bytes.
    #[inline(always)]
    pub fn vl_bytes(&self) -> u64 {
        u64::from(self.vl_bytes)
    }

    /// Sets the vector length to [`VL_BYTES_128`] or [`VL_BYTES_256`].
    pub(crate) fn set_vl_bytes(&mut self, bytes: u16) {
        debug_assert!(bytes == VL_BYTES_128 || bytes == VL_BYTES_256);
        self.vl_bytes = bytes;
    }

    /// Whether any SVE state is set that the `V` registers do not hold: a predicate or FFR bit, or a `Z` bit above 128.
    pub(crate) fn has_sve_state(&self) -> bool {
        self.p != [0; 16] || self.p_hi != [0; 16] || self.v_hi != [0; 32] || self.ffr != 0
    }

    /// The whole of `Z<reg>`: the low 128 bits (`V<reg>`) and the bits above them.
    #[inline(always)]
    pub(crate) fn read_z(&self, reg: u8) -> [u128; 2] {
        let r = (reg & 0x1F) as usize;
        [self.v[r], self.v_hi[r]]
    }

    /// Writes the whole of `Z<reg>`. At 128 bits the upper half of `val` is zero.
    #[inline(always)]
    pub(crate) fn write_z(&mut self, reg: u8, val: [u128; 2]) {
        let r = (reg & 0x1F) as usize;
        [self.v[r], self.v_hi[r]] = val;
    }

    /// The whole of predicate `P<reg>`, one bit per vector byte.
    #[inline(always)]
    pub(crate) fn read_p(&self, reg: u8) -> u32 {
        let r = (reg & 0x0F) as usize;
        u32::from(self.p[r]) | u32::from(self.p_hi[r]) << 16
    }

    #[inline(always)]
    pub(crate) fn write_p(&mut self, reg: u8, val: u32) {
        let r = (reg & 0x0F) as usize;
        self.p[r] = val as u16;
        self.p_hi[r] = (val >> 16) as u16;
    }

    #[inline(always)]
    pub(crate) fn ffr(&self) -> u32 {
        self.ffr
    }

    #[inline(always)]
    pub(crate) fn set_ffr(&mut self, val: u32) {
        self.ffr = val;
    }

    /// Read a 64-bit general-purpose register.
    /// Index 31 is the zero register (XZR), which returns 0.
    #[inline(always)]
    pub fn read_x(&self, reg: u8) -> u64 {
        if reg < 31 { self.x[reg as usize] } else { 0 }
    }

    /// Write a 64-bit general-purpose register.
    /// Writes to register 31 (XZR) are discarded.
    #[inline(always)]
    pub fn write_x(&mut self, reg: u8, val: u64) {
        if reg < 31 {
            self.x[reg as usize] = val;
        }
    }

    /// Read a 32-bit register (W0..W30, or WZR).
    #[inline(always)]
    pub fn read_w(&self, reg: u8) -> u32 {
        self.read_x(reg) as u32
    }

    /// Write a 32-bit register (zero-extends the upper 32 bits into the 64-bit register).
    #[inline(always)]
    pub fn write_w(&mut self, reg: u8, val: u32) {
        self.write_x(reg, val as u64);
    }

    /// Read register with SP support (if reg == 31, returns SP; otherwise returns X[reg]).
    #[inline(always)]
    pub fn read_x_or_sp(&self, reg: u8) -> u64 {
        if reg == 31 { self.sp } else { self.x[reg as usize] }
    }

    /// Write register with SP support (if reg == 31, updates SP; otherwise updates X[reg]).
    #[inline(always)]
    pub fn write_x_or_sp(&mut self, reg: u8, val: u64) {
        if reg == 31 {
            self.sp = val;
        } else {
            self.x[reg as usize] = val;
        }
    }

    /// Read 64-bit double precision float from V register (D0..D31).
    #[inline(always)]
    pub fn read_d(&self, reg: u8) -> f64 {
        let raw = (self.v[(reg & 0x1F) as usize] & 0xFFFFFFFFFFFFFFFF) as u64;
        f64::from_bits(raw)
    }

    /// Write 64-bit double precision float into V register (clears upper 64 bits).
    #[inline(always)]
    pub fn write_d(&mut self, reg: u8, val: f64) {
        self.write_q(reg, u128::from(val.to_bits()));
    }

    /// Read 32-bit single precision float from V register (S0..S31).
    #[inline(always)]
    pub fn read_s(&self, reg: u8) -> f32 {
        let raw = (self.v[(reg & 0x1F) as usize] & 0xFFFFFFFF) as u32;
        f32::from_bits(raw)
    }

    /// Write 32-bit single precision float into V register (clears upper 96 bits).
    #[inline(always)]
    pub fn write_s(&mut self, reg: u8, val: f32) {
        self.write_q(reg, u128::from(val.to_bits()));
    }

    /// Read full 128-bit NEON Q register (`Q0..Q31`).
    #[inline(always)]
    pub fn read_q(&self, reg: u8) -> u128 {
        self.v[(reg & 0x1F) as usize]
    }

    /// Write full 128-bit NEON Q register (`Q0..Q31`).
    #[inline(always)]
    pub fn write_q(&mut self, reg: u8, val: u128) {
        // an Advanced SIMD or FP write also clears the rest of the Z register
        self.write_z(reg, [val, 0]);
    }

    /// Read 128-bit NEON register as 4 lanes of 32-bit floats (`Vd.4S`).
    #[inline(always)]
    pub fn read_v4s(&self, reg: u8) -> [f32; 4] {
        let raw = self.v[(reg & 0x1F) as usize];
        [
            f32::from_bits((raw & 0xFFFF_FFFF) as u32),
            f32::from_bits(((raw >> 32) & 0xFFFF_FFFF) as u32),
            f32::from_bits(((raw >> 64) & 0xFFFF_FFFF) as u32),
            f32::from_bits(((raw >> 96) & 0xFFFF_FFFF) as u32),
        ]
    }

    /// Write 4 lanes of 32-bit floats into a 128-bit NEON register (`Vd.4S`).
    #[inline(always)]
    pub fn write_v4s(&mut self, reg: u8, lanes: [f32; 4]) {
        let l0 = lanes[0].to_bits() as u128;
        let l1 = (lanes[1].to_bits() as u128) << 32;
        let l2 = (lanes[2].to_bits() as u128) << 64;
        let l3 = (lanes[3].to_bits() as u128) << 96;
        self.write_q(reg, l0 | l1 | l2 | l3);
    }

    /// Advance program counter by 4 bytes (standard 32-bit ARM instruction size).
    #[inline(always)]
    pub fn advance_pc(&mut self) {
        self.pc = self.pc.wrapping_add(4);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn register_31_is_the_zero_register() {
        let mut regs = CpuRegisters::new();
        regs.write_x(5, 0xABCD);
        regs.write_x(31, 5);
        assert_eq!(regs.read_x(31), 0);
        assert_eq!(regs.read_x(5), 0xABCD);
        assert_eq!(regs.x.len(), 31);
    }

    #[test]
    fn register_31_is_the_stack_pointer_when_sp_is_allowed() {
        let mut regs = CpuRegisters::new();
        regs.sp = 0x7FFF_0000;
        regs.write_x_or_sp(31, 0x7FFF_1000);
        assert_eq!(regs.sp, 0x7FFF_1000);
        assert_eq!(regs.read_x_or_sp(31), 0x7FFF_1000);
        regs.write_x_or_sp(0, 0x1234);
        assert_eq!(regs.read_x_or_sp(0), 0x1234);
        assert_eq!(regs.sp, 0x7FFF_1000);
    }

    #[test]
    fn write_w_zero_extends_into_the_x_view() {
        let mut regs = CpuRegisters::new();
        regs.write_x(4, u64::MAX);
        regs.write_w(4, 0xFFFF_FFFF);
        assert_eq!(regs.read_x(4), 0x0000_0000_FFFF_FFFF);
        assert_eq!(regs.read_w(4), 0xFFFF_FFFF);
        regs.write_x(6, 0xFFFF_FFFF_0000_0001);
        assert_eq!(regs.read_w(6), 1);
        assert_eq!(regs.read_w(31), 0);
    }

    #[test]
    fn pstate_set_bits_sets_nzcv_and_leaves_btype_alone() {
        let mut pstate = Pstate {
            btype: 3,
            ..Pstate::new()
        };
        pstate.set_bits(0xF000_0000);
        assert!(pstate.n && pstate.z && pstate.c && pstate.v);
        assert_eq!(pstate.btype, 3);
        assert_eq!(pstate.to_bits(), 0xF000_0000);
    }

    #[test]
    fn pstate_round_trips_every_flag_combination() {
        for n in [false, true] {
            for z in [false, true] {
                for c in [false, true] {
                    for v in [false, true] {
                        let pstate = Pstate { n, z, c, v, btype: 0 };
                        let bits = pstate.to_bits();
                        let mut restored = Pstate::new();
                        restored.set_bits(bits);
                        assert_eq!((restored.n, restored.z, restored.c, restored.v), (n, z, c, v));
                        assert_eq!(restored.to_bits(), bits);
                    }
                }
            }
        }
    }

    #[test]
    fn pstate_to_bits_ignores_btype() {
        let pstate = Pstate {
            n: true,
            z: false,
            c: true,
            v: false,
            btype: 0xFF,
        };
        assert_eq!(pstate.to_bits(), 0xA000_0000);
    }

    #[test]
    fn write_s_and_write_d_clear_the_rest_of_the_v_register() {
        let mut regs = CpuRegisters::new();
        regs.write_q(2, u128::MAX);
        regs.write_s(2, 1.0);
        assert_eq!(regs.v[2], 0x0000_0000_3F80_0000);
        assert_eq!(regs.read_s(2), 1.0);

        regs.write_q(3, u128::MAX);
        regs.write_d(3, 1.0);
        assert_eq!(regs.v[3], 0x0000_0000_0000_0000_3FF0_0000_0000_0000);
        assert_eq!(regs.read_d(3), 1.0);
    }

    #[test]
    fn write_v4s_and_read_v4s_round_trip_four_lanes() {
        let mut regs = CpuRegisters::new();
        let lanes = [f32::from_bits(0x7FC0_0001), -1.5, 0.0, f32::from_bits(0x7FC0_0002)];
        regs.write_v4s(7, lanes);
        let got = regs.read_v4s(7);
        for (want, have) in lanes.iter().zip(got.iter()) {
            assert_eq!(have.to_bits(), want.to_bits());
        }
    }

    #[test]
    fn advance_pc_adds_four_and_wraps_at_the_top() {
        let mut regs = CpuRegisters::new();
        regs.pc = 0x8000_0000;
        regs.advance_pc();
        assert_eq!(regs.pc, 0x8000_0004);
        regs.pc = u64::MAX;
        regs.advance_pc();
        assert_eq!(regs.pc, 3);
    }

    #[test]
    fn fpsr_constants_cover_the_documented_bits() {
        assert_eq!(FPSR_QC, 1 << 27);
        for bit in [0u32, 1, 2, 3, 4, 7, 27] {
            assert_eq!(FPSR_MASK & (1 << bit), 1 << bit, "bit {bit} missing");
        }
        for bit in [5u32, 6, 8, 26, 28, 31] {
            assert_eq!(FPSR_MASK & (1 << bit), 0, "bit {bit} should not be in FPSR_MASK");
        }
    }
}
