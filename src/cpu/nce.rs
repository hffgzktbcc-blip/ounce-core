//! Native execution engine (`--cpu=native`): guest AArch64 code runs directly on an AArch64 Linux
//! host CPU. `ounce-nce` holds the `unsafe` parts (the host window, entering guest code, fault
//! signals) and the rewriter ported from nxnative; this side keeps it in step with the guest:
//!
//! - Guest memory is a [`Memory`] backed by an `ounce_nce::Arena` that the loader reserves at the
//!   guest's own addresses (`linux::elf::load_native`), so guest pointers are host pointers.
//! - Before each entry, executable pages mapped since the last one are rewritten (`svc`, thread
//!   registers, timers, `x18`) and sealed read+execute. The stubs live in a patch area the caller
//!   places just below the image (`Layout::native`), plus satellite areas next to code beyond branch
//!   range of it.
//! - A trampoline exit hands the guest registers back as a [`Cpu`]: an `svc` comes back as
//!   [`NceExit::Svc`] for the run-elf syscall layer, timer reads are answered here.
//! - Host pages can be larger than 4 KiB. Code that shares a host page with writable guest data
//!   cannot be sealed read+execute, so it stays unrewritten and runs on the interpreter: native code
//!   that branches there faults on instruction fetch, the interpreter takes over until control leaves
//!   those pages, then native execution resumes.

use super::interpreter::Cpu;
use crate::mmu::{Memory, Permission};
use ounce_nce::patch::{CONTEXT_AREA, Patcher, SYSREG_CNTFRQ_EL0, SiteKind, Stats};
use ounce_nce::{Exit, NceError};
use std::collections::HashSet;

/// Signal numbers of an instruction fetch from a non-executable page (they differ per host).
fn libc_sigsegv() -> i32 {
    11
}
fn libc_sigbus() -> i32 {
    if cfg!(target_os = "macos") { 10 } else { 7 }
}

/// Bytes of stubs in the main patch area.
const STUB_CAPACITY: u64 = 0x10_0000;
const SATELLITE_CAPACITY: u64 = 0x1_0000;
/// Alignment and clearance of patch areas, so they never share a host page with guest data.
const HOST_PAGE_MAX: u64 = 0x1_0000;
/// Time slice before a guest thread that makes no SVC is preempted.
const SLICE: std::time::Duration = std::time::Duration::from_millis(1);

#[cfg(test)]
mod budget_tests {
    use super::*;
    #[cfg(all(target_arch = "aarch64", any(target_os = "macos", target_os = "linux")))]
    #[test]
    fn rewritten_code_replacement_is_rejected_before_reentry() {
        for change in 0..4 {
            let arena = ounce_nce::Arena::reserve(1 << 32).unwrap();
            let base = arena.base();
            let code = base + 0x8000_0000;
            let mut memory = Memory::with_arena(arena);
            memory.map_range(code, 0x1_0000, Permission::READ_WRITE_EXECUTE);
            memory.write_u32(code, 0xD400_00E1).unwrap();
            let mut engine = NceEngine::new(&mut memory, base + 0x7C00_0000, vec![]).unwrap();
            engine.sync_code(&mut memory).unwrap();
            match change {
                0 => memory.map_range(code, 0x1000, Permission::READ_WRITE_EXECUTE),
                1 => {
                    memory.unmap_range(code, 0x1000);
                    memory.map_range(code, 0x1000, Permission::READ_WRITE_EXECUTE);
                }
                2 => memory.move_range(code, code + 0x20_0000, 0x1000),
                _ => memory.write_u32(code, 0xD400_0141).unwrap(),
            }
            let result = engine.sync_code(&mut memory);
            assert!(
                result.unwrap_err().contains("native rewritten code changed"),
                "code lifecycle change {change}"
            );
        }
    }

    /// The page bytes live in the host window here, so moving and discarding pages has to reach it.
    #[cfg(all(target_arch = "aarch64", any(target_os = "macos", target_os = "linux")))]
    #[test]
    fn moved_and_discarded_pages_change_in_the_host_window() {
        let arena = ounce_nce::Arena::reserve(1 << 32).unwrap();
        let old = arena.base() + 0x10_0000;
        let new = old + 0x10_0000;
        let mut memory = Memory::with_arena(arena);
        memory.map_untouched(old, 0x2_0000, Permission::READ_WRITE);
        memory.write_u64(old + 0x1008, 7).unwrap();
        memory.map_untouched(new, 0x4_0000, Permission::READ_WRITE);
        memory.move_bytes(old, new, 0x2_0000);
        assert_eq!(memory.read_u64(new + 0x1008).unwrap(), 7);
        assert_eq!(memory.read_u64(new + 0x3_0008).unwrap(), 0);
        assert!(memory.read_u64(old + 0x1008).is_err());
        memory.write_u64(new + 0x2008, 8).unwrap();
        memory.discard_range(new + 0x1000, 0x1000);
        assert_eq!(memory.read_u64(new + 0x1008).unwrap(), 0);
        assert_eq!(memory.read_u64(new + 0x2008).unwrap(), 8);
    }

    #[test]
    fn rewritten_page_metadata_changes_are_rejected_on_every_host() {
        for change in 0..4 {
            let mut memory = Memory::new();
            memory.map_range(0x8000, 4096, Permission::READ_WRITE_EXECUTE);
            memory.mark_code_range(0x8000, 0x9000);
            let mut engine = NceEngine {
                patcher: Patcher::new(0x1000, STUB_CAPACITY).unwrap(),
                areas: vec![],
                written: vec![],
                patched: HashSet::from([8]),
                interpreted: HashSet::new(),
                interpreted_steps: 0,
                exec_gen: memory.exec_map_gen(),
                code_gen: memory.code_write_gen(),
                skip: vec![],
                stats: Stats::default(),
                entries: 0,
            };
            match change {
                0 => memory.map_range(0x8000, 4096, Permission::READ_WRITE_EXECUTE),
                1 => {
                    memory.unmap_range(0x8000, 4096);
                    memory.map_range(0x8000, 4096, Permission::READ_WRITE_EXECUTE);
                }
                2 => memory.move_range(0x8000, 0xa000, 4096),
                _ => memory.write_u32(0x8000, 0xD400_0141).unwrap(),
            }
            assert!(
                engine
                    .sync_code(&mut memory)
                    .unwrap_err()
                    .contains("native rewritten code changed")
            );
        }
    }

    #[test]
    fn interpreted_backward_branch_returns_to_scheduler() {
        let mut memory = Memory::new();
        memory.map_range(0x8000, 4096, Permission::READ_WRITE_EXECUTE);
        memory.write_u32(0x8000, 0x1400_0000).unwrap();
        let mut cpu = Cpu::new();
        cpu.regs.pc = 0x8000;
        let mut engine = NceEngine {
            patcher: Patcher::new(0x1000, STUB_CAPACITY).unwrap(),
            areas: vec![],
            written: vec![],
            patched: HashSet::new(),
            interpreted: HashSet::from([8]),
            interpreted_steps: 0,
            exec_gen: 0,
            code_gen: 0,
            skip: vec![],
            stats: Stats::default(),
            entries: 0,
        };
        assert_eq!(
            engine.interpret(&mut cpu, &mut memory, std::time::Instant::now() + SLICE),
            Some(NceExit::Preempted)
        );
        assert_eq!(cpu.regs.pc, 0x8000);
    }
}

/// Why [`NceEngine::run`] returned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NceExit {
    /// The guest called `svc #id`; `cpu.regs.pc` is past the `svc`.
    Svc(u16),
    /// The time slice ran out; the scheduler may switch threads. `cpu` holds the full state.
    Preempted,
    /// The guest faulted (signal number, faulting pc, fault address).
    Fault { pc: u64, signal: i32, addr: u64 },
    /// The engine could not rewrite, map or enter guest code.
    Error(String),
}

pub struct NceEngine {
    patcher: Patcher,
    /// Stub areas `(start, end)` in guest memory: mapped executable, never rewritten themselves.
    areas: Vec<(u64, u64)>,
    /// Words of each area already in guest memory.
    written: Vec<usize>,
    /// 4 KiB guest pages already rewritten (or, for `interpreted` ones, examined).
    patched: HashSet<u64>,
    /// Executable 4 KiB pages in host pages shared with writable data: run on the interpreter.
    interpreted: HashSet<u64>,
    pub interpreted_steps: u64,
    exec_gen: u64,
    code_gen: u64,
    /// Ranges never rewritten (data).
    skip: Vec<(u64, u64)>,
    pub stats: Stats,
    pub entries: u64,
}

fn err(e: NceError) -> String {
    e.to_string()
}

impl NceEngine {
    /// Sets up the patch area with its context page at `ctx` (inside the arena, 64 KiB aligned,
    /// within branch range below or above the code: see `Layout::native`). `skip` lists ranges that
    /// are data and never rewritten. `mmu` must be arena-backed.
    pub fn new(mmu: &mut Memory, ctx: u64, skip: Vec<(u64, u64)>) -> Result<Self, String> {
        if mmu.arena().is_none() {
            return Err("native execution needs arena-backed guest memory".into());
        }
        let patcher = Patcher::new(ctx, STUB_CAPACITY).map_err(err)?;
        mmu.map_range(ctx, CONTEXT_AREA as usize, Permission::READ_WRITE);
        let code = patcher.code_base();
        mmu.map_range(code, STUB_CAPACITY as usize, Permission::READ_EXECUTE);
        Ok(Self {
            patcher,
            areas: vec![(code, code + STUB_CAPACITY)],
            written: vec![0],
            patched: HashSet::new(),
            interpreted: HashSet::new(),
            interpreted_steps: 0,
            exec_gen: u64::MAX,
            code_gen: mmu.code_write_gen(),
            skip,
            stats: Stats::default(),
            entries: 0,
        })
    }

    /// A free, unmapped spot for a satellite area near `at`, or `None`.
    fn satellite_spot(mmu: &Memory, at: u64) -> Option<u64> {
        let need = SATELLITE_CAPACITY + 2 * HOST_PAGE_MAX;
        let step = 0x10_0000u64;
        (1..64u64)
            .flat_map(|i| [at.checked_sub(i * step), at.checked_add(i * step)])
            .flatten()
            .find_map(|c| {
                let c = c & !(HOST_PAGE_MAX - 1);
                let (lo, hi, mapped) = mmu.region_at(c - HOST_PAGE_MAX);
                (!mapped && lo <= c - HOST_PAGE_MAX && hi >= c - HOST_PAGE_MAX + need).then_some(c)
            })
    }

    /// Rewrites and seals executable pages mapped since the last call, and writes new stubs.
    fn sync_code(&mut self, mmu: &mut Memory) -> Result<(), String> {
        if mmu.code_write_gen() != self.code_gen {
            for &page in self.patched.difference(&self.interpreted) {
                let start = page << 12;
                if mmu.code_written_since(start, start + 0x1000, self.code_gen) {
                    return Err(format!(
                        "native rewritten code changed at {start:#x}; reload the guest image in a fresh native engine"
                    ));
                }
            }
            self.code_gen = mmu.code_write_gen();
        }
        if mmu.exec_map_gen() == self.exec_gen {
            return Ok(());
        }
        let regions = mmu.regions();
        let host_page = mmu.arena().ok_or("no arena")?.host_page_size();
        let mut sealed = Vec::new();
        for &(start, end, perm) in &regions {
            if !perm.execute || self.areas.iter().any(|&(a, b)| start >= a && end <= b) {
                continue;
            }
            let mut page = start;
            while page < end {
                if self.patched.contains(&(page >> 12)) {
                    page += 0x1000;
                    continue;
                }
                if Self::shares_host_page(&regions, page, host_page) {
                    self.patched.insert(page >> 12);
                    self.interpreted.insert(page >> 12);
                    page += 0x1000;
                    continue;
                }
                let run_start = page;
                while page < end
                    && !self.patched.contains(&(page >> 12))
                    && !Self::shares_host_page(&regions, page, host_page)
                {
                    page += 0x1000;
                }
                self.rewrite_run(mmu, run_start, page)?;
                sealed.push((run_start, page));
            }
        }
        // New stub code, then seal everything that executes.
        let arena = mmu.arena_mut().ok_or("no arena")?;
        for (i, area) in self.patcher.areas().iter().enumerate() {
            let words = &area.code[self.written[i]..];
            if !words.is_empty() {
                let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
                arena
                    .write(area.base + self.written[i] as u64 * 4, &bytes)
                    .map_err(err)?;
                self.written[i] = area.code.len();
            }
        }
        for &(a, b) in &self.areas {
            arena.seal_exec(a, b - a).map_err(err)?;
        }
        for (start, end) in sealed {
            arena.seal_exec(start, end - start).map_err(err)?;
        }
        self.exec_gen = mmu.exec_map_gen();
        Ok(())
    }

    /// True if the host page holding guest `page` also holds writable, non-executable guest pages,
    /// which sealing would make read-only.
    fn shares_host_page(regions: &[(u64, u64, Permission)], page: u64, host_page: u64) -> bool {
        let lo = page & !(host_page - 1);
        let hi = lo + host_page;
        regions
            .iter()
            .any(|&(s, e, perm)| s < hi && e > lo && perm.write && !perm.execute)
    }

    fn rewrite_run(&mut self, mmu: &mut Memory, start: u64, end: u64) -> Result<(), String> {
        if !self.patcher.reaches(start) || !self.patcher.reaches(end - 4) {
            let spot = Self::satellite_spot(mmu, start).ok_or_else(|| format!("no room for stubs near {start:#x}"))?;
            mmu.map_range(spot, SATELLITE_CAPACITY as usize, Permission::READ_EXECUTE);
            self.patcher.add_area(spot, SATELLITE_CAPACITY);
            self.areas.push((spot, spot + SATELLITE_CAPACITY));
            self.written.push(0);
        }
        let mut bytes = vec![0u8; (end - start) as usize];
        mmu.fetch_bytes(start, &mut bytes).map_err(|e| e.to_string())?;
        let mut words: Vec<u32> = bytes
            .chunks_exact(4)
            .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
            .collect();
        // Rewrite each stretch between skipped ranges.
        let mut cuts: Vec<(u64, u64)> = self
            .skip
            .iter()
            .copied()
            .filter(|&(a, b)| a < end && b > start)
            .collect();
        cuts.sort_unstable();
        let mut at = start;
        for (a, b) in cuts.into_iter().chain([(end, end)]) {
            let (seg_end, next) = (a.max(at).min(end), b.max(at).min(end));
            if seg_end > at {
                let (i, j) = (((at - start) / 4) as usize, ((seg_end - start) / 4) as usize);
                let s = self.patcher.rewrite(at, &mut words[i..j]).map_err(err)?;
                self.stats.svc += s.svc;
                self.stats.timer += s.timer;
                self.stats.tpidr += s.tpidr;
                self.stats.x18 += s.x18;
                self.stats.constant += s.constant;
            }
            at = next;
        }
        let out: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        mmu.arena_mut().ok_or("no arena")?.write(start, &out).map_err(err)?;
        // Rewriting destroys the original words. Reusing or moving these bytes needs a fresh
        // engine/image, not a second patch pass over already generated branches.
        mmu.mark_code_range(start, end);
        for p in (start >> 12)..(end >> 12) {
            self.patched.insert(p);
        }
        Ok(())
    }

    /// Original unrewritten instruction word at `guest_pc` if it was replaced by an `x18` stub.
    pub fn original_word(&self, guest_pc: u64) -> Option<u32> {
        self.patcher.original_word(guest_pc)
    }

    /// True if `va` falls inside the engine's context page or any patch-stub area.
    pub fn is_engine_addr(&self, va: u64) -> bool {
        let ctx_va = self.patcher.context();
        (va >= ctx_va && va < ctx_va + CONTEXT_AREA) || self.areas.iter().any(|&(a, b)| va >= a && va < b)
    }

    /// Runs the current guest thread natively until it calls an SVC or faults. Timer reads are
    /// answered here without leaving this call: `CNTFRQ_EL0` with `cpu.counter_hz`, the counters
    /// with `tick()`.
    pub fn run(&mut self, cpu: &mut Cpu, mmu: &mut Memory, tick: &dyn Fn() -> u64) -> NceExit {
        match self.run_inner(cpu, mmu, tick) {
            Ok(exit) => exit,
            Err(error) => NceExit::Error(error),
        }
    }

    fn run_inner(&mut self, cpu: &mut Cpu, mmu: &mut Memory, tick: &dyn Fn() -> u64) -> Result<NceExit, String> {
        self.sync_code(mmu)?;
        let deadline = std::time::Instant::now() + SLICE;
        loop {
            if std::time::Instant::now() >= deadline {
                return Ok(NceExit::Preempted);
            }
            if self.interpreted.contains(&(cpu.regs.pc >> 12)) {
                if let Some(exit) = self.interpret(cpu, mmu, deadline) {
                    return Ok(exit);
                }
                continue;
            }
            match self.native(cpu, mmu, tick, deadline)? {
                // Native code branched into an interpreted page: carry on there.
                NceExit::Fault { pc, signal, addr }
                    if addr == pc
                        && self.interpreted.contains(&(pc >> 12))
                        && (signal == libc_sigsegv() || signal == libc_sigbus()) =>
                {
                    continue;
                }
                exit => return Ok(exit),
            }
        }
    }

    /// Steps the interpreter while the pc stays in interpreted pages. `None` = left them.
    fn interpret(&mut self, cpu: &mut Cpu, mmu: &mut Memory, deadline: std::time::Instant) -> Option<NceExit> {
        use super::interpreter::StepResult;
        while self.interpreted.contains(&(cpu.regs.pc >> 12)) {
            if std::time::Instant::now() >= deadline {
                return Some(NceExit::Preempted);
            }
            let pc = cpu.regs.pc;
            self.interpreted_steps += 1;
            match cpu.step(mmu) {
                Ok(StepResult::Continue) => {}
                Ok(StepResult::Svc(id)) => return Some(NceExit::Svc(id)),
                Ok(StepResult::Halt(message)) => {
                    return Some(NceExit::Error(format!("interpreter halt at {pc:#x}: {message}")));
                }
                Err(error) => {
                    return Some(NceExit::Fault { pc, signal: 0, addr: 0 }).inspect(|_| {
                        eprintln!("[NCE] interpreted page fault at {pc:#x}: {error}");
                    });
                }
            }
        }
        None
    }

    fn native(
        &mut self,
        cpu: &mut Cpu,
        mmu: &mut Memory,
        tick: &dyn Fn() -> u64,
        deadline: std::time::Instant,
    ) -> Result<NceExit, String> {
        let ctx_va = self.patcher.context();
        let mut no_preempt = vec![(ctx_va, ctx_va + ounce_nce::patch::CONTEXT_AREA)];
        no_preempt.extend(self.areas.iter().copied());
        if no_preempt.len() > ounce_nce::MAX_NO_PREEMPT {
            return Err("too many patch areas".into());
        }
        ounce_nce::set_preemption(Some(SLICE), &no_preempt);
        let arena = mmu.arena_mut().ok_or("no arena")?;
        {
            let ctx = arena.context_mut(ctx_va).map_err(err)?;
            let r = &cpu.regs;
            ctx.x = r.x;
            ctx.sp = r.sp;
            ctx.nzcv = r.pstate.to_bits() as u64;
            ctx.v = r.v;
            ctx.tpidr = r.tpidr_el0;
            ctx.tpidrro = r.tpidrro_el0;
            ctx.fpcr = r.fpcr as u64;
            ctx.fpsr = r.fpsr as u64;
        }
        let pc = cpu.regs.pc;
        let mut target = match self.patcher.resume_for(pc) {
            Some(resume) => resume,
            None => {
                let slot = self
                    .patcher
                    .launch_slot(pc)
                    .ok_or_else(|| format!("no launch slot reaches {pc:#x}"))?;
                let words = Patcher::launch_words(slot, pc).map_err(err)?;
                let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
                arena.write(slot, &bytes).map_err(err)?;
                slot
            }
        };
        loop {
            self.entries += 1;
            let exit = ounce_nce::enter(arena, ctx_va, target).map_err(err)?;
            let ctx = arena.context_mut(ctx_va).map_err(err)?;
            let result = match exit {
                Exit::Trampoline(id) => {
                    let site = *self
                        .patcher
                        .sites()
                        .get(id as usize)
                        .ok_or_else(|| format!("unknown exit id {id}"))?;
                    match site.kind {
                        SiteKind::ReadTimer { rt, sysreg } => {
                            if rt != 31 {
                                ctx.x[rt as usize] = if sysreg == SYSREG_CNTFRQ_EL0 {
                                    cpu.counter_hz
                                } else {
                                    tick()
                                };
                            }
                            if std::time::Instant::now() >= deadline {
                                ctx.pc = site.at + 4;
                                NceExit::Preempted
                            } else {
                                target = site.resume;
                                continue;
                            }
                        }
                        SiteKind::Svc(id) => {
                            ctx.pc = site.at + 4;
                            NceExit::Svc(id)
                        }
                    }
                }
                Exit::Fault { signal, pc, addr } => NceExit::Fault { pc, signal, addr },
                Exit::Preempted { .. } => NceExit::Preempted,
            };
            let r = &mut cpu.regs;
            r.x = ctx.x;
            r.sp = ctx.sp;
            r.pc = ctx.pc;
            r.pstate.set_bits(ctx.nzcv as u32);
            r.v = ctx.v;
            r.tpidr_el0 = ctx.tpidr;
            r.tpidrro_el0 = ctx.tpidrro;
            r.fpcr = ctx.fpcr as u32;
            r.fpsr = ctx.fpsr as u32 & super::registers::FPSR_MASK;
            if let NceExit::Fault { pc, signal, addr } = result
                && let Some(f) = self.patcher.x18_fault(pc)
            {
                let base = r.sp.wrapping_add_signed(f.save as i64);
                if let Ok(saved_s) = mmu.read_u64(base) {
                    r.write_x(f.s, saved_s);
                }
                if let Ok(saved_t) = mmu.read_u64(base.wrapping_add(8)) {
                    r.write_x(f.t, saved_t);
                }
                r.pc = f.guest_pc;
                return Ok(NceExit::Fault {
                    pc: f.guest_pc,
                    signal,
                    addr,
                });
            }
            return Ok(result);
        }
    }
}
