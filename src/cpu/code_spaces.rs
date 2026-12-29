//! Compiled code by address space. The engines find code by pc alone, so what they hold always belongs to one address
//! space; [`CodeSpaces`] puts it aside when another process gets the CPU and brings it back when that one returns.

use super::engine::{CpuEngine, EngineCode};
use super::interpreter::Cpu;
use super::jit_cache::JitBlockCache;
use crate::mmu::{MmuHandle, SpaceId};

/// The code of an address space that is not running.
struct Parked {
    space: SpaceId,
    decoded: JitBlockCache,
    code: EngineCode,
    /// [`usage`] of it.
    usage: [usize; 6],
}

/// Which address space the code in the engine belongs to, and the code of the others.
///
/// The key is the address space, not the process: a fork's copy and an exec's new image are new ones, `CLONE_VM`
/// processes share one, and a pid that is used again does not bring back old code. Stores and mapping changes made
/// while the code is put aside count in the address space's own [`code_write_gen`](crate::mmu::Memory::code_write_gen),
/// which the engine compares when it runs that code again.
pub struct CodeSpaces {
    running: SpaceId,
    /// The one that ran longest ago first.
    parked: Vec<Parked>,
}

impl CodeSpaces {
    /// Address spaces whose code is put aside at most. The caps bound the code of all of them together, and this bounds
    /// what each costs besides: about half a MiB of tables that are there from the start, and room for up to 8,192
    /// entries that are not in use in each table that grows. Room beyond that and twice the entries is given back when
    /// the code is put aside.
    pub const MAX_PARKED: usize = 64;

    /// `cpu` and the engine hold code of `space` only, or none.
    pub fn new(space: &MmuHandle) -> Self {
        Self {
            running: space.id(),
            parked: Vec::new(),
        }
    }

    /// Call before running anything in `space`: makes the code in `cpu` and `engine` that of `space`, and frees code
    /// that no process can run any more or that is over a cap.
    pub fn enter(&mut self, space: &MmuHandle, cpu: &mut Cpu, engine: &mut CpuEngine) {
        if !self.running.is(space) {
            let mut next = match self.parked.iter().position(|p| p.space.is(space)) {
                Some(i) => self.parked.remove(i),
                None => Parked {
                    space: space.id(),
                    decoded: JitBlockCache::new(),
                    code: engine.new_code(),
                    usage: [0; 6],
                },
            };
            next.usage = usage(cpu, engine);
            std::mem::swap(&mut cpu.jit, &mut next.decoded);
            engine.swap_code(&mut next.code);
            next.decoded.trim();
            // `next` now holds the code of the address space that ran until now
            std::mem::swap(&mut self.running, &mut next.space);
            self.parked.push(next);
        }
        self.trim(cpu, engine);
    }

    /// Frees the code of address spaces that no process has any more, then, while all code together is over a cap, that
    /// of the one that ran longest ago. The engine keeps its own code under the same caps, so all of it together is over
    /// one by at most what the process has added since the last call.
    fn trim(&mut self, cpu: &Cpu, engine: &CpuEngine) {
        if self.parked.is_empty() {
            return;
        }
        self.parked.retain(|p| p.space.is_live());
        let running = usage(cpu, engine);
        let caps = caps(cpu, engine);
        let over = |parked: &[Parked]| {
            let total = |i: usize| running[i] + parked.iter().map(|p| p.usage[i]).sum::<usize>();
            parked.len() > Self::MAX_PARKED || (0..caps.len()).any(|i| total(i) > caps[i])
        };
        let mut drop = 0;
        while drop < self.parked.len() && over(&self.parked[drop..]) {
            drop += 1;
        }
        self.parked.drain(..drop);
    }
}

/// What the engine and the decode cache hold for the running address space.
fn usage(cpu: &Cpu, engine: &CpuEngine) -> [usize; 6] {
    let [a, b, c, d, e] = engine.usage();
    [cpu.jit.usage_and_cap().0, a, b, c, d, e]
}

/// The caps on [`usage`].
fn caps(cpu: &Cpu, engine: &CpuEngine) -> [usize; 6] {
    let [a, b, c, d, e] = engine.caps();
    [cpu.jit.usage_and_cap().1, a, b, c, d, e]
}

#[cfg(test)]
mod tests {
    use super::super::engine::CpuTier;
    use super::super::tier2_jit::BlockExit;
    use super::*;
    use crate::mmu::{Memory, Permission};

    const CODE: u64 = 0x8000_0000;
    const RWX: Permission = Permission::READ_WRITE_EXECUTE;
    const TIERS: &[CpuTier] = &[
        CpuTier::Interpreter,
        CpuTier::Tier3,
        #[cfg(feature = "native-jit")]
        CpuTier::Tier4,
    ];

    /// `movz x0, #value`
    fn movz(value: u32) -> u32 {
        0xD280_0000 | value << 5
    }

    fn write_code(space: &MmuHandle, value: u32) {
        let mut mmu = space.borrow_mut();
        // movz x0, #value; svc #0
        for (i, word) in [movz(value), 0xD400_0001].into_iter().enumerate() {
            mmu.write_u32(CODE + 4 * i as u64, word).unwrap();
        }
    }

    fn space(value: u32) -> MmuHandle {
        let mut mmu = Memory::new();
        mmu.map_range(CODE, 4096, RWX);
        let space = MmuHandle::new(mmu);
        write_code(&space, value);
        space
    }

    struct Machine {
        spaces: CodeSpaces,
        cpu: Cpu,
        engine: CpuEngine,
    }

    impl Machine {
        fn new(space: &MmuHandle, tier: CpuTier) -> Self {
            Self {
                spaces: CodeSpaces::new(space),
                cpu: Cpu::new(),
                engine: CpuEngine::new(tier),
            }
        }

        fn enter(&mut self, space: &MmuHandle) {
            self.spaces.enter(space, &mut self.cpu, &mut self.engine);
        }

        /// What the code in `space` puts in `x0`.
        fn run(&mut self, space: &MmuHandle) -> u64 {
            assert_eq!(self.run_at(space, CODE), (2, BlockExit::Svc { svc_id: 0 }));
            self.cpu.regs.read_x(0)
        }

        fn run_at(&mut self, space: &MmuHandle, pc: u64) -> (usize, BlockExit) {
            self.enter(space);
            self.cpu.regs.pc = pc;
            self.cpu.regs.write_x(0, 0);
            self.engine.run_slice(&mut self.cpu, &mut space.borrow_mut(), 10)
        }

        /// Runs it often enough for every engine to compile it.
        fn heat(&mut self, space: &MmuHandle, value: u64) {
            for _ in 0..100 {
                assert_eq!(self.run(space), value, "{}", self.engine.name());
            }
            assert!(self.held()[0] != 0);
        }

        fn held(&self) -> [usize; 6] {
            usage(&self.cpu, &self.engine)
        }

        /// How often anything was decoded or compiled for the running address space.
        fn compiled(&self) -> u64 {
            let compiled = match &self.engine {
                CpuEngine::Interpreter => 0,
                CpuEngine::Tier3(e) => e.super_blocks.len() as u64,
                #[cfg(feature = "native-jit")]
                CpuEngine::Tier4(e) => e.regions_compiled,
            };
            compiled + self.cpu.jit.blocks_compiled
        }
    }

    #[test]
    fn code_survives_a_switch_and_runs_again_without_being_compiled_again() {
        for &tier in TIERS {
            let (a, b) = (space(1), space(2));
            let mut m = Machine::new(&a, tier);
            m.heat(&a, 1);
            let (held, compiled) = (m.held(), m.compiled());
            m.enter(&b);
            assert_eq!(m.held(), [0; 6], "{tier:?}: a new address space starts with none");
            m.enter(&a);
            assert_eq!(m.held(), held, "{tier:?}");
            assert_eq!(m.run(&a), 1);
            assert_eq!(m.compiled(), compiled, "{tier:?}: compiled again");
        }
    }

    #[test]
    fn a_fork_runs_its_own_code_once_the_pages_differ() {
        for &tier in TIERS {
            let parent = space(1);
            let mut m = Machine::new(&parent, tier);
            m.heat(&parent, 1);
            let child = parent.cow_copy();
            m.heat(&child, 1);
            write_code(&child, 2);
            for _ in 0..3 {
                m.heat(&child, 2);
                m.heat(&parent, 1);
            }
            // and the other way round, while the child's code is put aside
            write_code(&parent, 3);
            m.heat(&child, 2);
            m.heat(&parent, 3);
        }
    }

    #[test]
    fn dropping_code_of_one_space_does_not_hide_that_of_another_from_stores() {
        for &tier in TIERS {
            let (a, b) = (space(1), space(2));
            let mut m = Machine::new(&a, tier);
            m.heat(&a, 1);
            m.heat(&b, 2);
            write_code(&b, 3);
            // `b` drops its code at `CODE` and does not compile it again
            m.run_at(&b, CODE + 4);
            write_code(&a, 4);
            assert_eq!(m.run(&a), 4, "{tier:?}: ran stale code");
        }
    }

    #[test]
    fn processes_that_share_an_address_space_share_its_code() {
        for &tier in TIERS {
            let parent = space(1);
            let mut m = Machine::new(&parent, tier);
            m.heat(&parent, 1);
            let held = m.held();
            let child = parent.clone_vm();
            m.enter(&child);
            assert_eq!(m.held(), held, "{tier:?}");
            write_code(&child, 2);
            assert_eq!(m.run(&parent), 2, "{tier:?}");
        }
    }

    /// An `execve` or an exit frees the old address space; another process, with the same pid or not, may get one at
    /// the same host address.
    #[test]
    fn code_of_a_freed_address_space_is_freed_and_never_runs_again() {
        for &tier in TIERS {
            let main = space(1);
            let mut m = Machine::new(&main, tier);
            m.heat(&main, 1);
            for value in 2..20 {
                let next = space(value);
                m.heat(&next, u64::from(value));
                assert_eq!(m.run(&main), 1);
                assert_eq!(m.spaces.parked.len(), 1);
                drop(next);
                m.enter(&main);
                assert!(m.spaces.parked.is_empty(), "{tier:?}: kept after the process ended");
            }
            // the running one ends
            let last = space(30);
            m.heat(&last, 30);
            drop(last);
            m.enter(&main);
            assert!(m.spaces.parked.is_empty(), "{tier:?}");
            assert_eq!(m.run(&main), 1);
        }
    }

    #[test]
    fn stores_and_mapping_changes_drop_code_that_is_put_aside() {
        for &tier in TIERS {
            let (a, b) = (space(1), space(9));
            let mut m = Machine::new(&a, tier);
            m.heat(&a, 1);
            m.heat(&b, 9);
            write_code(&a, 2);
            m.heat(&a, 2);

            m.heat(&b, 9);
            a.borrow_mut().protect_range(CODE, 4096, Permission::READ_WRITE);
            let got = m.run_at(&a, CODE);
            assert_eq!(got, (0, BlockExit::Fault { pc: CODE }), "{tier:?}: not executable");
            a.borrow_mut().protect_range(CODE, 4096, RWX);
            m.heat(&a, 2);

            m.heat(&b, 9);
            a.borrow_mut().unmap_range(CODE, 4096);
            let got = m.run_at(&a, CODE);
            assert_eq!(got, (0, BlockExit::Fault { pc: CODE }), "{tier:?}: not mapped");

            m.heat(&b, 9);
            a.borrow_mut().map_range(CODE, 4096, RWX);
            write_code(&a, 3);
            m.heat(&a, 3);
            m.heat(&b, 9);
        }
    }

    /// `madvise(MADV_DONTNEED)` and a moving `mremap`, in one process while its own code and that of its fork and of an
    /// unrelated process are kept.
    #[test]
    fn discarding_or_moving_code_in_one_process_leaves_the_others_theirs() {
        const TO: u64 = CODE + 0x10_0000;
        let ran = (2, BlockExit::Svc { svc_id: 0 });
        for &tier in TIERS {
            for moved in [false, true] {
                let (a, b) = (space(1), space(9));
                // `a` has run other code where its code will be moved to
                a.borrow_mut().map_range(TO, 4096, RWX);
                for (i, word) in [movz(5), 0xD400_0001].into_iter().enumerate() {
                    a.borrow_mut().write_u32(TO + 4 * i as u64, word).unwrap();
                }
                let mut m = Machine::new(&a, tier);
                m.heat(&a, 1);
                let fork = a.cow_copy();
                for (s, value) in [(&a, 5), (&fork, 5)] {
                    for _ in 0..100 {
                        assert_eq!((m.run_at(s, TO), m.cpu.regs.read_x(0)), (ran, value));
                    }
                }
                m.heat(&fork, 1);
                m.heat(&b, 9);

                // the code of `a` is put aside now
                if moved {
                    let mut mmu = a.borrow_mut();
                    mmu.map_untouched(TO, 4096, RWX);
                    mmu.move_bytes(CODE, TO, 4096);
                } else {
                    a.borrow_mut().discard_range(CODE, 4096);
                }
                for _ in 0..3 {
                    // not the count: Tier-3 counts an undefined instruction (a word of zeros) once it is compiled
                    let (_, exit) = m.run_at(&a, CODE);
                    assert_eq!(exit, BlockExit::Fault { pc: CODE }, "{tier:?} moved={moved}");
                    let got = m.run_at(&a, TO);
                    let value = if moved { 1 } else { 5 };
                    assert_eq!((got, m.cpu.regs.read_x(0)), (ran, value), "{tier:?} moved={moved}");
                    m.heat(&fork, 1);
                    assert_eq!((m.run_at(&fork, TO), m.cpu.regs.read_x(0)), (ran, 5), "{tier:?}");
                    m.heat(&b, 9);
                }
            }
        }
    }

    /// Nothing runs the page between the two mappings, so no engine marks the first new one as code.
    #[test]
    fn code_mapped_anew_twice_before_it_runs_again_is_not_the_old_code() {
        for &tier in TIERS {
            for unmap in [false, true] {
                let (a, b) = (space(1), space(9));
                let mut m = Machine::new(&a, tier);
                m.heat(&a, 1);
                m.heat(&b, 9);
                for value in [2, 3] {
                    if unmap {
                        a.borrow_mut().unmap_range(CODE, 4096);
                    }
                    a.borrow_mut().map_range(CODE, 4096, RWX);
                    write_code(&a, value);
                }
                assert_eq!(m.run(&a), 3, "{tier:?} unmap={unmap}");
                m.heat(&a, 3);
            }
        }
    }

    /// A cache that reaches its cap is emptied; its tables must not stay that large when it is put aside.
    #[test]
    fn code_put_aside_does_not_keep_the_tables_of_code_that_was_freed() {
        const PAST_THE_CAP: u64 = JitBlockCache::MAX_ENTRIES as u64 + 0x3000;
        let mut mmu = Memory::new();
        mmu.map_range(CODE, 4 * PAST_THE_CAP as usize, RWX);
        for i in 0..PAST_THE_CAP {
            mmu.write_u32(CODE + 4 * i, 0xD503_201F).unwrap(); // nop
        }
        let a = MmuHandle::new(mmu);
        let b = a.cow_copy();
        let mut m = Machine::new(&a, CpuTier::Interpreter);
        m.cpu.regs.pc = CODE;
        let got = m
            .engine
            .run_slice(&mut m.cpu, &mut a.borrow_mut(), PAST_THE_CAP as usize);
        assert_eq!(got.0, PAST_THE_CAP as usize);
        m.enter(&b);
        let kept = &m.spaces.parked[0];
        let (held, slots) = (kept.usage[0], kept.decoded.slots());
        assert!(held < 20_000, "{held} instructions");
        assert!(slots <= 2 * held + 8192, "{slots} slots for {held} instructions");
    }

    #[test]
    fn the_code_of_all_address_spaces_together_is_capped() {
        for &tier in TIERS {
            let spaces: Vec<_> = (0..CodeSpaces::MAX_PARKED as u32 + 10).map(space).collect();
            let mut m = Machine::new(&spaces[0], tier);
            for (i, s) in spaces.iter().enumerate() {
                m.heat(s, i as u64);
                assert!(m.spaces.parked.len() <= CodeSpaces::MAX_PARKED);
            }
            // the ones that ran last are kept
            m.enter(&spaces[spaces.len() - 2]);
            assert_ne!(m.held(), [0; 6], "{tier:?}");
            m.enter(&spaces[0]);
            assert_eq!(m.held(), [0; 6], "{tier:?}");

            // over a count's cap, the code of the one that ran longest ago goes first
            let mut m = Machine::new(&spaces[0], tier);
            m.heat(&spaces[0], 0);
            let held = m.held();
            m.heat(&spaces[1], 1);
            m.heat(&spaces[2], 2);
            assert_eq!(m.spaces.parked.len(), 2);
            for i in (0..held.len()).filter(|&i| held[i] != 0) {
                m.spaces.parked[0].usage[i] = caps(&m.cpu, &m.engine)[i] - 2 * held[i];
                m.enter(&spaces[2]);
                assert_eq!(m.spaces.parked.len(), 2, "{tier:?}: count {i} is at its cap");
                m.spaces.parked[0].usage[i] += 1;
                m.enter(&spaces[2]);
                assert_eq!(m.spaces.parked.len(), 1, "{tier:?}: count {i} is over its cap");
                assert!(m.spaces.parked[0].space.is(&spaces[1]));
                m.heat(&spaces[0], 0);
                m.heat(&spaces[1], 1);
                m.heat(&spaces[2], 2);
            }
        }
    }
}
