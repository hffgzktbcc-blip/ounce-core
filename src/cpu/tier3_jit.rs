use super::interpreter::Cpu;
use super::page_index::PageIndex;
use super::tier2_jit::{BlockExit, Tier2Block};
use crate::mmu::Memory;
use crate::mmu::u64_map::{U64Map, give_back_room};
use std::sync::Arc;

/// A fused execution trace (Super-Block) combining multiple hot basic blocks
/// into an unbroken straight-line execution sequence to cut dispatch overhead (see Stage 20 for measured host MIPS).
#[derive(Debug, Clone)]
pub struct SuperBlock {
    pub fused_blocks: Vec<Tier2Block>,
    pub total_instructions: usize,
    pub static_exit_pc: Option<u64>,
}

impl SuperBlock {
    pub fn new() -> Self {
        Self {
            fused_blocks: Vec::with_capacity(8),
            total_instructions: 0,
            static_exit_pc: None,
        }
    }

    /// The guest code `[start, end)` of each fused block.
    fn ranges(&self) -> impl Iterator<Item = (u64, u64)> {
        self.fused_blocks.iter().map(|b| (b.start_pc, b.end_pc))
    }

    /// Forms a Super-Block trace by unrolling and fusing blocks along hot execution paths.
    pub fn form_trace(entry_pc: u64, mmu: &Memory, max_fused: usize) -> Option<Self> {
        let mut trace = Self::new();
        let mut cur_pc = entry_pc;

        while trace.fused_blocks.len() < max_fused {
            let Some(block) = Tier2Block::compile(cur_pc, mmu) else {
                break;
            };

            trace.total_instructions += block.insns.len();
            let static_target = block.static_target_pc;
            trace.fused_blocks.push(block);

            // Follow unconditional jumps or predictable targets
            if let Some(target) = static_target {
                cur_pc = target;
                trace.static_exit_pc = Some(target);
            } else {
                break;
            }
        }

        if !trace.fused_blocks.is_empty() {
            trace.fused_blocks.shrink_to_fit();
            Some(trace)
        } else {
            None
        }
    }

    /// Fast unrolled execution of all fused basic blocks within the super-block.
    #[inline(always)]
    pub fn execute(&self, cpu: &mut Cpu, mmu: &mut Memory) -> (usize, BlockExit) {
        let mut executed = 0usize;
        let code_gen = mmu.code_write_gen();

        for block in &self.fused_blocks {
            // The trace was formed along static targets; if execution left that path (e.g. `BL`
            // jumped to the callee) or a store hit cached code, hand control back to the engine.
            if cpu.regs.pc != block.start_pc || mmu.code_write_gen() != code_gen {
                return (executed, BlockExit::Branch { target: cpu.regs.pc });
            }
            let (count, exit) = block.execute(cpu, mmu);
            executed += count;

            match exit {
                BlockExit::Branch { target } => {
                    cpu.regs.pc = target;
                }
                BlockExit::BranchCondTaken { target } => {
                    cpu.regs.pc = target;
                    return (executed, exit);
                }
                BlockExit::BranchFallthrough { next_pc } => {
                    cpu.regs.pc = next_pc;
                }
                _ => return (executed, exit),
            }
        }

        (executed, BlockExit::BudgetExceeded)
    }
}

/// Tier-3 Native Host JIT & Super-Block Optimization Engine.
#[derive(Debug)]
pub struct Tier3JitEngine {
    pub super_blocks: U64Map<Arc<SuperBlock>>,
    /// Where the code of `super_blocks` lies.
    by_page: PageIndex,
    pub hot_pc_counters: U64Map<u32>,
    pub total_super_block_executions: u64,
    pub total_super_block_insns: u64,
    pub super_blocks_invalidated: u64,
    /// Super-blocks that invalidation sweeps looked at.
    pub super_blocks_swept: u64,
    /// Times every super-block was freed at once because a cache cap was reached.
    pub flushes: u64,
    /// Guest instructions held by all live super-blocks.
    cached_insns: usize,
    max_super_blocks: usize,
    max_cached_insns: usize,
    max_hot_pcs: usize,
    /// `Memory::code_write_gen` as of the last invalidation sweep.
    seen_code_gen: u64,
}

/// What [`Tier3JitEngine`] keeps for one guest address space.
#[derive(Default)]
pub struct Tier3Code {
    super_blocks: U64Map<Arc<SuperBlock>>,
    by_page: PageIndex,
    hot_pc_counters: U64Map<u32>,
    cached_insns: usize,
    seen_code_gen: u64,
}

impl Default for Tier3JitEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl Tier3JitEngine {
    pub const HOT_THRESHOLD: u32 = 4; // Number of entries before fusing into a SuperBlock

    /// Cache caps: these are the host-memory bound (13 Dec audit M1: 1M compiled blocks took about
    /// 1.7 GB). At the super-block or instruction cap every super-block is freed, and at the counter
    /// cap every hot counter restarts, as Tier-4 does at `MAX_TRANSLATIONS`. Reaching a cap costs
    /// hotness and recompilation, not correctness.
    pub const MAX_SUPER_BLOCKS: usize = 262_144;
    pub const MAX_CACHED_INSNS: usize = 4_194_304;
    pub const MAX_HOT_PCS: usize = 1_048_576;

    pub fn new() -> Self {
        Self {
            super_blocks: U64Map::with_capacity_and_hasher(512, Default::default()),
            by_page: PageIndex::default(),
            hot_pc_counters: U64Map::with_capacity_and_hasher(1024, Default::default()),
            total_super_block_executions: 0,
            total_super_block_insns: 0,
            super_blocks_invalidated: 0,
            super_blocks_swept: 0,
            flushes: 0,
            cached_insns: 0,
            max_super_blocks: Self::MAX_SUPER_BLOCKS,
            max_cached_insns: Self::MAX_CACHED_INSNS,
            max_hot_pcs: Self::MAX_HOT_PCS,
            seen_code_gen: 0,
        }
    }

    /// Drops every super-block that fused code from a guest page written since the last sweep.
    pub fn sync_code_writes(&mut self, mmu: &Memory) {
        let code_gen = mmu.code_write_gen();
        if code_gen == self.seen_code_gen {
            return;
        }
        let since = self.seen_code_gen;
        let stale: Vec<u64> = match mmu.code_pages_stored_since(since) {
            Some(pages) => {
                let stale = self.by_page.on_pages(pages);
                self.super_blocks_swept += stale.len() as u64;
                stale
            }
            None => {
                self.super_blocks_swept += self.super_blocks.len() as u64;
                self.super_blocks
                    .iter()
                    .filter(|(_, sb)| {
                        sb.ranges()
                            .any(|(start, end)| mmu.code_written_since(start, end, since))
                    })
                    .map(|(&pc, _)| pc)
                    .collect()
            }
        };
        for pc in stale {
            if let Some(sb) = self.super_blocks.remove(&pc) {
                self.by_page.remove(pc, sb.ranges());
                self.cached_insns -= sb.total_instructions;
                self.super_blocks_invalidated += 1;
            }
        }
        self.seen_code_gen = code_gen;
    }

    /// Exchanges what this engine keeps for the current address space for `code`, another one's.
    pub fn swap_code(&mut self, code: &mut Tier3Code) {
        std::mem::swap(&mut self.super_blocks, &mut code.super_blocks);
        std::mem::swap(&mut self.by_page, &mut code.by_page);
        std::mem::swap(&mut self.hot_pc_counters, &mut code.hot_pc_counters);
        std::mem::swap(&mut self.cached_insns, &mut code.cached_insns);
        std::mem::swap(&mut self.seen_code_gen, &mut code.seen_code_gen);
        // `code` is put aside now
        give_back_room(&mut code.super_blocks);
        give_back_room(&mut code.hot_pc_counters);
    }

    /// Live super-blocks, the instructions in them, and hot counters.
    pub fn usage(&self) -> [usize; 3] {
        [self.super_blocks.len(), self.cached_insns, self.hot_pc_counters.len()]
    }

    /// The caps on [`Self::usage`].
    pub fn caps(&self) -> [usize; 3] {
        [self.max_super_blocks, self.max_cached_insns, self.max_hot_pcs]
    }

    /// Evaluates if `pc` qualifies for Tier-3 Super-Block optimization.
    pub fn get_or_compile_super_block(&mut self, pc: u64, mmu: &mut Memory) -> Option<Arc<SuperBlock>> {
        self.sync_code_writes(mmu);
        if let Some(sb) = self.super_blocks.get(&pc) {
            return Some(Arc::clone(sb));
        }

        if self.hot_pc_counters.len() >= self.max_hot_pcs {
            self.hot_pc_counters.clear();
        }
        let counter = self.hot_pc_counters.entry(pc).or_insert(0);
        *counter += 1;

        if *counter >= Self::HOT_THRESHOLD
            && let Some(sb) = SuperBlock::form_trace(pc, mmu, 4)
        {
            for b in &sb.fused_blocks {
                mmu.mark_code_range(b.start_pc, b.end_pc);
            }
            // Bound host memory: free every super-block before adding one past a cap.
            if self.super_blocks.len() >= self.max_super_blocks
                || self.cached_insns + sb.total_instructions > self.max_cached_insns
            {
                self.super_blocks.clear();
                self.by_page.clear();
                self.cached_insns = 0;
                self.flushes += 1;
            }
            self.cached_insns += sb.total_instructions;
            self.by_page.insert(pc, sb.ranges());
            let arc_sb = Arc::new(sb);
            self.super_blocks.insert(pc, Arc::clone(&arc_sb));
            return Some(arc_sb);
        }

        None
    }

    /// Executes instructions using the Tier-3 JIT engine, returning instruction count and exit reason.
    pub fn run_slice(&mut self, cpu: &mut Cpu, mmu: &mut Memory, max_instructions: usize) -> (usize, BlockExit) {
        let mut executed = 0usize;

        while executed < max_instructions {
            let cur_pc = cpu.regs.pc;
            if let Some(super_block) = self.get_or_compile_super_block(cur_pc, mmu) {
                // A fused trace may execute more instructions than remain in this slice. Keep
                // the public instruction budget exact (the scheduler relies on exact quantum
                // boundaries) by interpreting the tail until it can safely end.
                if super_block.total_instructions > max_instructions - executed {
                    match cpu.step(mmu) {
                        Ok(super::interpreter::StepResult::Continue) => executed += 1,
                        Ok(super::interpreter::StepResult::Svc(imm)) => {
                            executed += 1;
                            return (executed, BlockExit::Svc { svc_id: imm });
                        }
                        _ => return (executed, BlockExit::Fault { pc: cur_pc }),
                    }
                    continue;
                }

                self.total_super_block_executions += 1;
                let (insn_count, exit) = super_block.execute(cpu, mmu);
                executed += insn_count;
                self.total_super_block_insns += insn_count as u64;

                match exit {
                    BlockExit::Branch { target } | BlockExit::BranchCondTaken { target } => {
                        cpu.regs.pc = target;
                    }
                    BlockExit::BranchFallthrough { next_pc } => {
                        cpu.regs.pc = next_pc;
                    }
                    BlockExit::BudgetExceeded => {
                        // Continue loop until max_instructions or Svc is reached
                    }
                    _ => {
                        return (executed, exit);
                    }
                }
            } else {
                // Step single instruction using interpreter until block becomes hot
                match cpu.step(mmu) {
                    Ok(super::interpreter::StepResult::Continue) => {
                        executed += 1;
                    }
                    Ok(super::interpreter::StepResult::Svc(imm)) => {
                        executed += 1;
                        return (executed, BlockExit::Svc { svc_id: imm });
                    }
                    _ => {
                        return (executed, BlockExit::Fault { pc: cur_pc });
                    }
                }
            }
        }

        (executed, BlockExit::BudgetExceeded)
    }
}

/// Test helper: runs a two-instruction program (`start` builds a fresh CPU and memory holding `word; svc #0`) on ONE
/// Tier-3 engine until the block has been compiled and run as a super-block, calling `check` after every run.
///
/// A fresh engine only interprets a pc until it has been entered [`Tier3JitEngine::HOT_THRESHOLD`] times, so a
/// single `run_slice` on `Tier3JitEngine::new()` checks the interpreter, not the compiled code. Panics if no
/// compiled block ever ran.
#[cfg(test)]
pub(super) fn check_tier3_compiled(start: &dyn Fn() -> (Cpu, Memory), check: &dyn Fn(&Cpu, &str), what: &str) {
    let mut engine = Tier3JitEngine::new();
    for round in 0..=Tier3JitEngine::HOT_THRESHOLD {
        let (mut cpu, mut mem) = start();
        let before = engine.total_super_block_executions;
        let exit = engine.run_slice(&mut cpu, &mut mem, 16).1;
        assert!(matches!(exit, BlockExit::Svc { .. }), "Tier-3 {what}: {exit:?}");
        let compiled = engine.total_super_block_executions > before;
        check(
            &cpu,
            if compiled {
                "Tier-3 (compiled)"
            } else {
                "Tier-3 (interpreting until hot)"
            },
        );
        assert!(
            compiled || round < Tier3JitEngine::HOT_THRESHOLD,
            "Tier-3 never compiled the block for {what}"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mmu::Permission;

    #[test]
    fn test_tier3_super_block_trace_formation_and_execution() {
        let mut cpu = Cpu::new();
        let mut mmu = Memory::new();
        let base_pc = 0x8000_0000;

        // Fibonacci computation loop in AArch64
        #[rustfmt::skip]
        let loop_code: Vec<u32> = vec![
            0xD2800141, // MOVZ X1, #10
            0xD2800002, // MOVZ X2, #0
            0xD2800023, // MOVZ X3, #1
            // loop:
            0xB40000C1, // CBZ X1, done (+6 insns)
            0x8B030044, // ADD X4, X2, X3
            0x91000062, // ADD X2, X3, #0
            0x91000083, // ADD X3, X4, #0
            0xF1000421, // SUBS X1, X1, #1
            0x17FFFFFB, // B loop (-5 insns)
            // done:
            0x91000040, // ADD X0, X2, #0
            0xD40000E1, // SVC #0x07 (Exit)
        ];

        let mut bytes = Vec::new();
        for inst in &loop_code {
            bytes.extend_from_slice(&inst.to_le_bytes());
        }

        mmu.map_range(base_pc, 4096, Permission::READ_WRITE_EXECUTE);
        mmu.write_bytes(base_pc, &bytes).unwrap();
        cpu.regs.pc = base_pc;

        let mut engine = Tier3JitEngine::new();
        let (executed, exit) = engine.run_slice(&mut cpu, &mut mmu, 500);

        assert!(executed >= 60);
        assert_eq!(cpu.regs.read_x(0), 55); // Fib(10) = 55
        assert_eq!(exit, BlockExit::Svc { svc_id: 7 });
        assert!(engine.total_super_block_executions > 0);
    }

    #[test]
    fn test_tier3_respects_slice_budget_at_hot_superblock() {
        let mut cpu = Cpu::new();
        let mut mmu = Memory::new();
        let base = 0x8000_0000u64;
        mmu.map_range(base, 4096, Permission::READ_WRITE_EXECUTE);
        mmu.write_u32(base, 0xd280_0020).unwrap(); // movz x0, #1
        mmu.write_u32(base + 4, 0xd400_0001).unwrap(); // svc #0

        let mut engine = Tier3JitEngine::new();
        for _ in 0..=Tier3JitEngine::HOT_THRESHOLD {
            assert_eq!(
                run_from(&mut engine, &mut cpu, &mut mmu, base),
                BlockExit::Svc { svc_id: 0 }
            );
        }
        assert!(engine.super_blocks.contains_key(&base));

        cpu.regs.pc = base;
        let (executed, exit) = engine.run_slice(&mut cpu, &mut mmu, 1);

        assert_eq!(executed, 1);
        assert_eq!(exit, BlockExit::BudgetExceeded);
        assert_eq!(cpu.regs.pc, base + 4);
    }

    /// Runs Tier-3 slices from `entry` until the guest exits with `SVC`.
    fn run_from(engine: &mut Tier3JitEngine, cpu: &mut Cpu, mmu: &mut Memory, entry: u64) -> BlockExit {
        cpu.regs.pc = entry;
        for _ in 0..16 {
            let (_, exit) = engine.run_slice(cpu, mmu, 1_000);
            if !matches!(exit, BlockExit::Return { .. }) {
                return exit;
            }
        }
        panic!("guest never reached SVC");
    }

    #[test]
    fn test_tier3_smc_invalidates_hot_super_block() {
        let mut cpu = Cpu::new();
        let mut mmu = Memory::new();
        let base = 0x8000_0000u64;
        mmu.map_range(base, 4096, Permission::READ_WRITE_EXECUTE);
        mmu.write_u32(base, 0xD2800020).unwrap(); // movz x0, #1
        mmu.write_u32(base + 4, 0xD4000001).unwrap(); // svc #0

        let mut engine = Tier3JitEngine::new();
        for _ in 0..Tier3JitEngine::HOT_THRESHOLD + 1 {
            run_from(&mut engine, &mut cpu, &mut mmu, base);
        }
        assert!(engine.super_blocks.contains_key(&base));
        assert_eq!(cpu.regs.read_x(0), 1);

        mmu.write_u32(base, 0xD2800040).unwrap(); // movz x0, #2
        assert_eq!(
            run_from(&mut engine, &mut cpu, &mut mmu, base),
            BlockExit::Svc { svc_id: 0 }
        );
        assert_eq!(cpu.regs.read_x(0), 2, "hot super-block ran stale code");
        assert_eq!(engine.super_blocks_invalidated, 1);
    }

    #[test]
    fn test_tier3_super_block_follows_bl_into_callee() {
        let mut cpu = Cpu::new();
        let mut mmu = Memory::new();
        let base = 0x8000_0000u64;
        #[rustfmt::skip]
        let code: [(u64, u32); 5] = [
            (0x00, 0x94000004), // bl   f (0x10)
            (0x04, 0xD28000E0), // movz x0, #7
            (0x08, 0xD4000001), // svc  #0
            (0x10, 0xD28000A1), // f: movz x1, #5
            (0x14, 0xD65F03C0), //    ret
        ];
        mmu.map_range(base, 4096, Permission::READ_WRITE_EXECUTE);
        for (off, w) in code {
            mmu.write_u32(base + off, w).unwrap();
        }

        let mut engine = Tier3JitEngine::new();
        for _ in 0..Tier3JitEngine::HOT_THRESHOLD + 2 {
            cpu.regs.write_x(1, 0);
            assert_eq!(
                run_from(&mut engine, &mut cpu, &mut mmu, base),
                BlockExit::Svc { svc_id: 0 }
            );
            assert_eq!(cpu.regs.read_x(1), 5, "callee skipped");
            assert_eq!(cpu.regs.read_x(0), 7);
        }
        assert!(engine.total_super_block_executions > 0);
    }

    /// `n` two-instruction blocks (`add x0, x0, #1; cbnz xzr, .+4`) run `passes` times, then `svc #0`.
    fn many_blocks(n: u32, passes: u32) -> (Cpu, Memory) {
        let base = 0x8000_0000u64;
        let mut words = Vec::new();
        for _ in 0..n {
            words.extend([0x9100_0400u32, 0xB500_003F]);
        }
        // subs x19, x19, #1; b.eq done; b base; done: svc #0
        words.extend([0xF100_0673u32, 0x5400_0040]);
        let back = -((words.len() as i64) * 4);
        words.extend([0x1400_0000 | ((back / 4) as u32 & 0x03FF_FFFF), 0xD400_0001]);
        let mut mmu = Memory::new();
        mmu.map_range(
            base,
            (words.len() * 4).next_multiple_of(4096),
            Permission::READ_WRITE_EXECUTE,
        );
        for (i, w) in words.iter().enumerate() {
            mmu.write_u32(base + i as u64 * 4, *w).unwrap();
        }
        let mut cpu = Cpu::new();
        cpu.regs.pc = base;
        cpu.regs.write_x(19, u64::from(passes));
        (cpu, mmu)
    }

    fn run_to_svc(engine: &mut Tier3JitEngine, cpu: &mut Cpu, mmu: &mut Memory) {
        while engine.run_slice(cpu, mmu, 100_000).1 != (BlockExit::Svc { svc_id: 0 }) {}
    }

    fn held_insns(engine: &Tier3JitEngine) -> usize {
        engine.super_blocks.values().map(|sb| sb.total_instructions).sum()
    }

    #[test]
    fn test_tier3_super_block_cache_is_capped() {
        // Half as many blocks again as the real cap, each run often enough to be cached.
        let n = Tier3JitEngine::MAX_SUPER_BLOCKS as u32 * 3 / 2;
        let (mut cpu, mut mmu) = many_blocks(n, 6);
        let mut engine = Tier3JitEngine::new();
        run_to_svc(&mut engine, &mut cpu, &mut mmu);

        assert_eq!(cpu.regs.read_x(0), u64::from(n) * 6);
        assert!(engine.flushes >= 1, "the cap was never reached");
        assert!(engine.super_blocks.len() <= Tier3JitEngine::MAX_SUPER_BLOCKS);
        assert!(engine.hot_pc_counters.len() <= Tier3JitEngine::MAX_HOT_PCS);
        assert_eq!(engine.cached_insns, held_insns(&engine));
    }

    #[test]
    fn test_tier3_instruction_and_counter_caps() {
        let (mut cpu, mut mmu) = many_blocks(100, 6);
        let mut engine = Tier3JitEngine::new();
        engine.max_cached_insns = 32;
        engine.max_hot_pcs = 1_000;
        run_to_svc(&mut engine, &mut cpu, &mut mmu);
        assert_eq!(cpu.regs.read_x(0), 600);
        assert!(engine.flushes >= 1);
        assert!(held_insns(&engine) <= 32, "{} instructions held", held_insns(&engine));
        assert_eq!(engine.cached_insns, held_insns(&engine));

        let (mut cpu, mut mmu) = many_blocks(100, 6);
        let mut engine = Tier3JitEngine::new();
        engine.max_hot_pcs = 8;
        run_to_svc(&mut engine, &mut cpu, &mut mmu);
        assert_eq!(cpu.regs.read_x(0), 600);
        assert!(engine.hot_pc_counters.len() <= 8);
    }

    /// Maps `pages` pages with `movz x0, #page; svc #0` on each, compiled.
    fn compiled_pages(pages: u64) -> (Tier3JitEngine, Cpu, Memory, u64) {
        let (mut engine, mut cpu, mut mmu) = (Tier3JitEngine::new(), Cpu::new(), Memory::new());
        let base = 0x8000_0000u64;
        mmu.map_range(base, pages as usize * 4096, Permission::READ_WRITE_EXECUTE);
        for page in 0..pages {
            let pc = base + page * 4096;
            mmu.write_u32(pc, 0xD280_0000 | (page as u32) << 5).unwrap();
            mmu.write_u32(pc + 4, 0xD400_0001).unwrap();
            for _ in 0..=Tier3JitEngine::HOT_THRESHOLD {
                run_from(&mut engine, &mut cpu, &mut mmu, pc);
            }
        }
        assert_eq!(engine.super_blocks.len(), pages as usize);
        (engine, cpu, mmu, base)
    }

    #[test]
    fn a_store_to_a_code_page_costs_nothing_for_code_on_other_pages() {
        let (mut engine, mut cpu, mut mmu, base) = compiled_pages(500);
        let swept = engine.super_blocks_swept;
        for i in 0..100 {
            // data on the page of block 7, then block 9 runs
            mmu.write_u32(base + 7 * 4096 + 0x800, i).unwrap();
            run_from(&mut engine, &mut cpu, &mut mmu, base + 9 * 4096);
            assert_eq!(cpu.regs.read_x(0), 9);
        }
        assert!(!engine.super_blocks.contains_key(&(base + 7 * 4096)));
        assert_eq!(engine.super_blocks.len(), 499);
        let swept = engine.super_blocks_swept - swept;
        assert!(swept <= 100, "{swept} super-blocks looked at for 100 stores");
    }

    #[test]
    fn more_stores_than_are_kept_still_drop_every_block_written() {
        let (mut engine, mut cpu, mut mmu, base) = compiled_pages(500);
        for page in 0..400 {
            mmu.write_u32(base + page * 4096, 0xD280_0000 | 0x7000 << 5).unwrap();
        }
        for page in 0..500 {
            run_from(&mut engine, &mut cpu, &mut mmu, base + page * 4096);
            assert_eq!(cpu.regs.read_x(0), if page < 400 { 0x7000 } else { page });
        }
    }

    #[test]
    fn a_store_to_a_later_page_of_a_fused_super_block_drops_it() {
        let (mut engine, mut cpu, mut mmu, base) = compiled_pages(3);
        mmu.write_u32(base, 0x1400_0400).unwrap(); // b to the next page
        for _ in 0..=Tier3JitEngine::HOT_THRESHOLD {
            run_from(&mut engine, &mut cpu, &mut mmu, base);
        }
        assert_eq!(engine.super_blocks[&base].fused_blocks.len(), 2);
        mmu.write_u32(base + 4096, 0xD280_0000 | 77 << 5).unwrap(); // movz x0, #77
        run_from(&mut engine, &mut cpu, &mut mmu, base);
        assert_eq!(cpu.regs.read_x(0), 77);
    }

    #[test]
    fn a_mapping_change_among_stores_still_drops_the_code_on_it() {
        let (mut engine, mut cpu, mut mmu, base) = compiled_pages(8);
        mmu.write_u32(base + 0x800, 1).unwrap();
        mmu.map_range(base + 3 * 4096, 4096, Permission::READ_WRITE_EXECUTE);
        mmu.write_u32(base + 4096 + 0x800, 1).unwrap();
        mmu.write_u32(base + 3 * 4096, 0xD280_0000 | 77 << 5).unwrap();
        mmu.write_u32(base + 3 * 4096 + 4, 0xD400_0001).unwrap();
        run_from(&mut engine, &mut cpu, &mut mmu, base + 3 * 4096);
        assert_eq!(cpu.regs.read_x(0), 77);
        let live = |page: u64| engine.super_blocks.contains_key(&(base + page * 4096));
        assert!(!live(0) && !live(1) && live(2) && live(4));
    }

    #[test]
    fn code_put_aside_gives_back_room_that_freed_code_left() {
        let mut engine = Tier3JitEngine::new();
        for pc in 0..100_000 {
            engine.hot_pc_counters.insert(pc, 1);
        }
        engine.hot_pc_counters.clear();
        engine.super_blocks.reserve(100_000);
        let mut code = Tier3Code::default();
        engine.swap_code(&mut code);
        assert!(code.hot_pc_counters.capacity() <= 8192);
        assert!(code.super_blocks.capacity() <= 8192);
    }
}
