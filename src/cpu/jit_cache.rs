use super::decoder::decode;
use super::instructions::Instruction;
use crate::mmu::Memory;
use crate::mmu::u64_map::{U64Map, give_back_room};

#[derive(Debug, Clone, Copy)]
pub struct CachedInsn {
    pub raw: u32,
    pub decoded: Instruction,
}

const L1_SIZE: usize = 4096;

#[derive(Debug, Clone, Copy)]
struct L1Slot {
    pc: u64,
    // Only the test-only `fetch_or_compile` reads this; `fetch_or_compile_pc` writes it.
    #[cfg_attr(not(test), allow(dead_code))]
    raw: u32,
    decoded: Instruction,
}

impl L1Slot {
    const EMPTY: Self = Self {
        pc: u64::MAX,
        raw: 0,
        decoded: Instruction::Nop,
    };
}

/// AArch64 Basic-Block JIT / Pre-Decoded Instruction Cache.
///
/// Translates guest AArch64 basic blocks (contiguous sequences of instructions ending
/// at a control-flow branch or `SVC`) into pre-decoded `CachedInsn` entries on first
/// execution, eliminating redundant bitwise decoding inside hot loops.
/// Uses a direct-mapped L1 table in front of the `U64Map` so hot-loop fetches avoid
/// hashing `pc` on every instruction.
#[derive(Debug)]
pub struct JitBlockCache {
    l1: Box<[L1Slot; L1_SIZE]>,
    entries: U64Map<CachedInsn>,
    last_code_gen: u64,
    pub blocks_compiled: u64,
    pub instructions_compiled: u64,
    pub cache_hits: u64,
    pub cache_misses: u64,
    max_entries: usize,
}

impl Default for JitBlockCache {
    fn default() -> Self {
        Self::new()
    }
}

impl JitBlockCache {
    /// Pre-decoded instructions kept before the whole map is dropped, so a guest running ever more
    /// code cannot grow host memory without bound. A dropped instruction is simply decoded again.
    pub const MAX_ENTRIES: usize = 1_048_576;

    pub fn new() -> Self {
        let l1: Box<[L1Slot; L1_SIZE]> = vec![L1Slot::EMPTY; L1_SIZE]
            .into_boxed_slice()
            .try_into()
            .expect("L1_SIZE matches");
        Self {
            l1,
            entries: U64Map::with_capacity_and_hasher(4096, Default::default()),
            last_code_gen: u64::MAX,
            blocks_compiled: 0,
            instructions_compiled: 0,
            cache_hits: 0,
            cache_misses: 0,
            max_entries: Self::MAX_ENTRIES,
        }
    }

    #[inline(always)]
    fn l1_index(pc: u64) -> usize {
        ((pc >> 2) as usize) & (L1_SIZE - 1)
    }

    /// Fast-path fetch for `Interpreter::step_inner`: skips `mmu.read_u32(pc)` on L1 hits
    /// whenever `mmu.code_write_gen()` has not changed since the last fill.
    #[inline]
    pub fn fetch_or_compile_pc(&mut self, pc: u64, mmu: &mut Memory) -> Result<Instruction, crate::mmu::MemoryError> {
        let code_gen = mmu.code_write_gen();
        let idx = Self::l1_index(pc);
        if code_gen == self.last_code_gen {
            let slot = &self.l1[idx];
            if slot.pc == pc {
                self.cache_hits += 1;
                return Ok(slot.decoded);
            }
        } else {
            self.l1.fill(L1Slot::EMPTY);
            self.last_code_gen = code_gen;
        }

        let raw_word = mmu.fetch_u32(pc)?;
        if let Some(entry) = self.entries.get(&pc)
            && entry.raw == raw_word
        {
            self.cache_hits += 1;
            let decoded = entry.decoded;
            // the page may have been mapped anew since the instruction was decoded
            mmu.mark_code_range(pc, pc.wrapping_add(4));
            self.l1[idx] = L1Slot {
                pc,
                raw: raw_word,
                decoded,
            };
            return Ok(decoded);
        }

        self.cache_misses += 1;
        let end_pc = self.compile_basic_block(pc, mmu);
        if end_pc > pc {
            mmu.mark_code_range(pc, end_pc);
            self.last_code_gen = mmu.code_write_gen();
        }

        let decoded = self
            .entries
            .get(&pc)
            .map(|e| e.decoded)
            .unwrap_or_else(|| decode(raw_word));
        self.l1[idx] = L1Slot {
            pc,
            raw: raw_word,
            decoded,
        };
        Ok(decoded)
    }

    /// Looks up the pre-decoded instruction at `pc` (verifying `raw_word` for SMC safety).
    /// On a cache miss, compiles the entire basic block starting at `pc`.
    #[cfg(test)]
    #[inline]
    pub fn fetch_or_compile(&mut self, pc: u64, raw_word: u32, mmu: &Memory) -> Instruction {
        let idx = Self::l1_index(pc);
        let slot = &self.l1[idx];
        if slot.pc == pc && slot.raw == raw_word {
            self.cache_hits += 1;
            return slot.decoded;
        }

        if let Some(entry) = self.entries.get(&pc)
            && entry.raw == raw_word
        {
            self.cache_hits += 1;
            let decoded = entry.decoded;
            self.l1[idx] = L1Slot {
                pc,
                raw: raw_word,
                decoded,
            };
            return decoded;
        }

        self.cache_misses += 1;
        self.compile_basic_block(pc, mmu);

        let decoded = self
            .entries
            .get(&pc)
            .map(|e| e.decoded)
            .unwrap_or_else(|| decode(raw_word));
        self.l1[idx] = L1Slot {
            pc,
            raw: raw_word,
            decoded,
        };
        decoded
    }

    /// Compiles a contiguous AArch64 basic block starting at `start_pc` up to the first
    /// branch (`B`, `B.cond`, `CBZ`, `RET`, `BLR`) or supervisor call (`SVC`), up to 64 instructions.
    /// Returns the exclusive end PC of the compiled range.
    pub fn compile_basic_block(&mut self, start_pc: u64, mmu: &Memory) -> u64 {
        self.blocks_compiled += 1;
        let mut cur_pc = start_pc;
        // One block adds at most 64 entries, so the map never exceeds the cap by more than that.
        if self.entries.len() >= self.max_entries {
            self.entries.clear();
        }

        for _ in 0..64 {
            let Ok(raw) = mmu.fetch_u32(cur_pc) else {
                break;
            };
            let decoded = decode(raw);
            self.entries.insert(cur_pc, CachedInsn { raw, decoded });
            self.instructions_compiled += 1;
            cur_pc = cur_pc.wrapping_add(4);

            if Self::is_block_terminator(&decoded) {
                break;
            }
        }
        cur_pc
    }

    #[inline]
    fn is_block_terminator(inst: &Instruction) -> bool {
        matches!(
            inst,
            Instruction::BranchImm { .. }
                | Instruction::BranchCond { .. }
                | Instruction::CompareBranch { .. }
                | Instruction::BranchReg { .. }
                | Instruction::BranchRegAuth { .. }
                | Instruction::Svc { .. }
                | Instruction::Unimplemented { .. }
                | Instruction::Undefined { .. }
                | Instruction::Brk { .. }
        )
    }

    /// Call when this is put aside while another address space runs: gives back the room of instructions it has dropped.
    pub fn trim(&mut self) {
        give_back_room(&mut self.entries);
    }

    /// Instructions the map has room for.
    #[cfg(test)]
    pub fn slots(&self) -> usize {
        self.entries.capacity()
    }

    /// Pre-decoded instructions held, and the cap on them.
    pub fn usage_and_cap(&self) -> (usize, usize) {
        (self.entries.len(), self.max_entries)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mmu::Permission;

    #[test]
    fn test_jit_basic_block_compilation_and_hits() {
        let mut mmu = Memory::new();
        let mut jit = JitBlockCache::new();
        let base = 0x80000000u64;
        mmu.map_range(base, 4096, Permission::READ_WRITE_EXECUTE);

        // Write a 4-instruction basic block ending with B.NE
        let block: [u32; 4] = [
            0x91000421, // ADD  X1, X1, #1
            0xF1000463, // SUBS X3, X3, #1
            0x54FFFFC1, // B.NE -2
            0xD503201F, // NOP (outside basic block)
        ];
        for (i, &w) in block.iter().enumerate() {
            mmu.write_u32(base + (i * 4) as u64, w).unwrap();
        }

        // First fetch at `base` triggers a basic-block compile of all 3 instructions up to B.NE
        let _ = jit.fetch_or_compile(base, block[0], &mmu);
        assert_eq!(jit.blocks_compiled, 1);
        assert_eq!(jit.instructions_compiled, 3);
        assert_eq!(jit.cache_misses, 1);

        // Subsequent fetches of instructions 1 and 2 in the block are immediate JIT cache hits!
        let _ = jit.fetch_or_compile(base + 4, block[1], &mmu);
        let _ = jit.fetch_or_compile(base + 8, block[2], &mmu);
        assert_eq!(jit.cache_hits, 2);
        assert_eq!(jit.cache_misses, 1);
    }

    #[test]
    fn test_decode_cache_is_capped() {
        let mut mmu = Memory::new();
        let mut jit = JitBlockCache::new();
        jit.max_entries = 128;
        let base = 0x8000_0000u64;
        mmu.map_range(base, 0x4000, Permission::READ_WRITE_EXECUTE);
        for i in 0..4096u64 {
            mmu.write_u32(base + i * 4, 0xD503_201F).unwrap(); // nop
        }
        for i in 0..4096u64 {
            let got = jit.fetch_or_compile_pc(base + i * 4, &mut mmu).unwrap();
            assert_eq!(got, decode(0xD503_201F));
            assert!(jit.entries.len() <= 128 + 64, "{} entries", jit.entries.len());
        }
    }

    #[test]
    fn test_interpreter_sees_patched_instruction() {
        use crate::cpu::interpreter::Cpu;
        let mut mmu = Memory::new();
        let mut cpu = Cpu::new();
        let base = 0x8000_0000u64;
        mmu.map_range(base, 4096, Permission::READ_WRITE_EXECUTE);
        mmu.write_u32(base, 0xD2800020).unwrap(); // movz x0, #1
        cpu.regs.pc = base;
        cpu.step(&mut mmu).unwrap();
        assert_eq!(cpu.regs.read_x(0), 1);

        // The raw-word check in `fetch_or_compile` catches the patch without any invalidation.
        mmu.write_u32(base, 0xD2800040).unwrap(); // movz x0, #2
        cpu.regs.pc = base;
        cpu.step(&mut mmu).unwrap();
        assert_eq!(cpu.regs.read_x(0), 2);
    }

    /// The page of an instruction that was decoded before may be a new one with the same bytes.
    #[test]
    fn a_patch_is_seen_after_the_same_code_was_mapped_again() {
        let mut mmu = Memory::new();
        let mut jit = JitBlockCache::new();
        let base = 0x8000_0000u64;
        let (one, two) = (0xD280_0020, 0xD280_0040); // movz x0, #1 and #2
        for _ in 0..2 {
            mmu.map_range(base, 4096, Permission::READ_WRITE_EXECUTE);
            mmu.write_u32(base, one).unwrap();
            assert_eq!(jit.fetch_or_compile_pc(base, &mut mmu).unwrap(), decode(one));
        }
        mmu.write_u32(base, two).unwrap();
        assert_eq!(jit.fetch_or_compile_pc(base, &mut mmu).unwrap(), decode(two));
    }
}
