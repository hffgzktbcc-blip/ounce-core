//! Runs rewritten AArch64 code on the host CPU: trampoline exits, context round trips, resume
//! stubs, the launch slot and fault recovery. AArch64 macOS / Linux only.
#![cfg(all(target_arch = "aarch64", any(target_os = "macos", target_os = "linux")))]

use ounce_nce::patch::{Patcher, SiteKind};
use ounce_nce::{Arena, Exit, enter};

struct Vm {
    arena: Arena,
    patcher: Patcher,
    code: u64,
    stack_top: u64,
}

fn words_to_bytes(w: &[u32]) -> Vec<u8> {
    w.iter().flat_map(|w| w.to_le_bytes()).collect()
}

fn vm(mut program: Vec<u32>) -> Vm {
    let mut arena = Arena::reserve(1 << 32).unwrap();
    let base = arena.base();
    let (ctx, code, stack) = (base + 0x10_0000, base + 0x100_0000, base + 0x200_0000);
    let mut patcher = Patcher::new(ctx, 0x1_0000).unwrap();
    patcher.rewrite(code, &mut program).unwrap();
    arena.commit(ctx, 0x2_0000 + 0x1_0000).unwrap();
    arena.commit(code, 0x1_0000).unwrap();
    arena.commit(stack, 0x1_0000).unwrap();
    arena.write(code, &words_to_bytes(&program)).unwrap();
    arena
        .write(patcher.code_base(), &words_to_bytes(&patcher.areas()[0].code))
        .unwrap();
    arena.seal_exec(code, 0x1_0000).unwrap();
    arena.seal_exec(patcher.code_base(), 0x1_0000).unwrap();
    Vm {
        arena,
        patcher,
        code,
        stack_top: stack + 0x1_0000,
    }
}

fn launch(vm: &mut Vm, pc: u64) -> Exit {
    let slot = vm.patcher.launch_slot(pc).unwrap();
    let words = Patcher::launch_words(slot, pc).unwrap();
    vm.arena.write(slot, &words_to_bytes(&words)).unwrap();
    enter(&mut vm.arena, vm.patcher.context(), slot).unwrap()
}

#[test]
fn svc_tls_x18_resume_and_fault() {
    let mut vm = vm(vec![
        0xD28000A0, // mov x0, #5
        0xD53BD061, // mrs x1, tpidrro_el0
        0xD28000F2, // mov x18, #7
        0x8B000242, // add x2, x18, x0
        0xD2800550, // mov x16, #42
        0xD2800571, // mov x17, #43
        0x1E601000, // fmov d0, #2.0
        0xD40000E1, // svc #0x7
        0x91000400, // add x0, x0, #1
        0x8B120003, // add x3, x0, x18
        0x8B110063, // add x3, x3, x17
        0xF940001F, // ldr xzr, [x0]  (x0 = 7 after the host edit: faults)
    ]);
    {
        let ctx = vm.arena.context_mut(vm.patcher.context()).unwrap();
        ctx.sp = vm.stack_top;
        ctx.tpidrro = 0x1234_5678;
    }
    let code = vm.code;
    let exit = launch(&mut vm, code);
    let Exit::Trampoline(id) = exit else { panic!("{exit:?}") };
    let site = vm.patcher.sites()[id as usize];
    assert_eq!((site.kind, site.at), (SiteKind::Svc(7), code + 28));
    let resume = vm.patcher.resume_for(site.at + 4).unwrap();
    {
        let ctx = vm.arena.context_mut(vm.patcher.context()).unwrap();
        assert_eq!((ctx.x[0], ctx.x[1], ctx.x[2], ctx.x[18]), (5, 0x1234_5678, 12, 7));
        assert_eq!((ctx.x[16], ctx.x[17], ctx.sp), (42, 43, vm.stack_top));
        assert_eq!(ctx.v[0] as u64, 2.0f64.to_bits());
        ctx.x[0] = 6; // the host's SVC result
        ctx.x[17] = 100;
    }
    let exit = enter(&mut vm.arena, vm.patcher.context(), resume).unwrap();
    let Exit::Fault { pc, addr, .. } = exit else {
        panic!("{exit:?}")
    };
    assert_eq!((pc, addr), (code + 44, 7));
    let ctx = vm.arena.context_mut(vm.patcher.context()).unwrap();
    assert_eq!((ctx.x[0], ctx.x[3], ctx.pc), (7, 7 + 7 + 100, code + 44));
}

#[test]
fn mte_dc_words_raise_sigill_at_their_own_pc() {
    // The ten EL0 DC operations that need FEAT_MTE, Rt 0, then two non-MTE operations and an svc.
    let mte = [
        (4, 3),
        (4, 4),
        (10, 3),
        (10, 5),
        (12, 3),
        (12, 5),
        (13, 3),
        (13, 5),
        (14, 3),
        (14, 5),
    ];
    let mut program: Vec<u32> = mte
        .iter()
        .map(|&(crm, op2)| 0xD50B_7000 | crm << 8 | op2 << 5)
        .collect();
    program.extend([
        0xD50B7A20, // dc cvac, x0
        0xD50B7C20, // dc cvap, x0
        0xD40000E1, // svc #7
    ]);
    let mut vm = vm(program);
    {
        let ctx = vm.arena.context_mut(vm.patcher.context()).unwrap();
        ctx.sp = vm.stack_top;
        ctx.x[0] = vm.stack_top - 64;
    }
    let code = vm.code;
    for (i, &(crm, op2)) in mte.iter().enumerate() {
        let pc = code + i as u64 * 4;
        let exit = launch(&mut vm, pc);
        let Exit::Fault {
            pc: fault_pc, signal, ..
        } = exit
        else {
            panic!("DC CRm={crm} op2={op2}: {exit:?}")
        };
        assert_eq!((fault_pc, signal), (pc, 4), "DC CRm={crm} op2={op2}");
    }
    // The host still runs the non-MTE operations, and the program reaches its svc.
    let exit = launch(&mut vm, code + mte.len() as u64 * 4);
    let Exit::Trampoline(id) = exit else {
        panic!("dc cvac/cvap: {exit:?}")
    };
    assert_eq!(vm.patcher.sites()[id as usize].kind, SiteKind::Svc(7));
}

#[test]
fn special_system_registers_round_trip_virtual_x18() {
    let mut vm = vm(vec![
        0xD53BD052, // mrs x18, tpidr_el0
        0xAA1203E0, // mov x0, x18
        0xD51BD052, // msr tpidr_el0, x18
        0xD53BD072, // mrs x18, tpidrro_el0
        0xAA1203E1, // mov x1, x18
        0xD51BD052, // msr tpidr_el0, x18
        0xD53BD042, // mrs x2, tpidr_el0
        0xD53B0032, // mrs x18, ctr_el0
        0xAA1203E3, // mov x3, x18
        0xD40000E1, // svc #7
    ]);
    {
        let ctx = vm.arena.context_mut(vm.patcher.context()).unwrap();
        ctx.sp = vm.stack_top;
        ctx.tpidr = 0x1234_5678_ABCD_EF00;
        ctx.tpidrro = 0xCAFE_1234_5678_0000;
        ctx.x[16] = 0x1616;
        ctx.x[17] = 0x1717;
        ctx.x[18] = 0x1818;
    }
    let code = vm.code;
    assert!(matches!(launch(&mut vm, code), Exit::Trampoline(_)));
    let ctx = vm.arena.context_mut(vm.patcher.context()).unwrap();
    assert_eq!(ctx.x[0], 0x1234_5678_ABCD_EF00);
    assert_eq!(ctx.x[1], 0xCAFE_1234_5678_0000);
    assert_eq!(ctx.x[2], ctx.x[1]);
    assert_eq!(ctx.tpidr, ctx.x[1]);
    assert_eq!(ctx.x[3], ounce_nce::patch::CTR_EL0_A57);
    assert_eq!(ctx.x[18], ctx.x[3]);
    assert_eq!((ctx.x[16], ctx.x[17], ctx.sp), (0x1616, 0x1717, vm.stack_top));
}

#[test]
fn fault_keeps_simd_registers() {
    let mut vm = vm(vec![
        0x1E60100E, // fmov d14, #2.0
        0xF940001F, // ldr xzr, [x0]  (x0 = 0: faults)
    ]);
    vm.arena.context_mut(vm.patcher.context()).unwrap().sp = vm.stack_top;
    let code = vm.code;
    let exit = launch(&mut vm, code);
    let Exit::Fault { pc, .. } = exit else {
        panic!("{exit:?}")
    };
    assert_eq!(pc, code + 4);
    let ctx = vm.arena.context_mut(vm.patcher.context()).unwrap();
    assert_eq!(ctx.v[14] as u64, 2.0f64.to_bits());
}

#[test]
fn rmif_rotates_by_its_own_amount() {
    // Rotate amounts 36 and 37 put 18 in bits 20:16, where other instructions name a register.
    let mut vm = vm(vec![
        0xBA12040F, // rmif x0, #36, #15
        0xD53B4201, // mrs x1, nzcv
        0xBA12840F, // rmif x0, #37, #15
        0xD53B4202, // mrs x2, nzcv
        0xD40000E1, // svc #7
    ]);
    {
        let ctx = vm.arena.context_mut(vm.patcher.context()).unwrap();
        ctx.sp = vm.stack_top;
        ctx.x[0] = 0b1101 << 36;
    }
    let code = vm.code;
    assert!(matches!(launch(&mut vm, code), Exit::Trampoline(_)));
    let ctx = vm.arena.context_mut(vm.patcher.context()).unwrap();
    assert_eq!((ctx.x[1], ctx.x[2]), (0b1101 << 28, 0b0110 << 28));
}

#[test]
fn element_insert_reads_the_vector_register_it_names() {
    let mut vm = vm(vec![
        0x6E131E40, // mov v0.b[9], v18.b[3]
        0x6E012C32, // mov v18.b[0], v1.b[5]
        0xD40000E1, // svc #7
    ]);
    {
        let ctx = vm.arena.context_mut(vm.patcher.context()).unwrap();
        ctx.sp = vm.stack_top;
        ctx.v[18] = 0xAB << 24;
        ctx.v[1] = 0xCD << 40;
    }
    let code = vm.code;
    assert!(matches!(launch(&mut vm, code), Exit::Trampoline(_)));
    let ctx = vm.arena.context_mut(vm.patcher.context()).unwrap();
    assert_eq!((ctx.v[0], ctx.v[18]), (0xAB << 72, 0xAB00_00CD));
}

#[test]
fn acquire_release_unscaled_uses_virtual_x18() {
    let mut vm = vm(vec![
        0xD9008241, // stlur x1, [x18, #8]
        0xD9408242, // ldapur x2, [x18, #8]
        0xD9400072, // ldapur x18, [x3]
        0xAA1203E4, // mov x4, x18
        0xD40000E1, // svc #7
    ]);
    {
        let ctx = vm.arena.context_mut(vm.patcher.context()).unwrap();
        ctx.sp = vm.stack_top;
        ctx.x[1] = 0x1111;
        ctx.x[18] = vm.stack_top - 0x100;
        ctx.x[3] = vm.stack_top - 0x100 + 8;
    }
    let code = vm.code;
    assert!(matches!(launch(&mut vm, code), Exit::Trampoline(_)));
    let ctx = vm.arena.context_mut(vm.patcher.context()).unwrap();
    assert_eq!((ctx.x[2], ctx.x[4], ctx.x[18]), (0x1111, 0x1111, 0x1111));
}

#[test]
fn casp_through_x18_compares_the_guests_pair() {
    let mut vm = vm(vec![
        0x48207E42, // casp x0, x1, x2, x3, [x18]
        0xA9401644, // ldp x4, x5, [x18]
        0xD40000E1, // svc #7
    ]);
    {
        let pair = vm.stack_top - 0x100;
        vm.arena
            .write(pair, &[0xAAu64.to_le_bytes(), 0xBBu64.to_le_bytes()].concat())
            .unwrap();
        let ctx = vm.arena.context_mut(vm.patcher.context()).unwrap();
        ctx.sp = vm.stack_top;
        ctx.x[..4].copy_from_slice(&[0xAA, 0xBB, 0x11, 0x22]);
        ctx.x[18] = pair;
    }
    let code = vm.code;
    assert!(matches!(launch(&mut vm, code), Exit::Trampoline(_)));
    let ctx = vm.arena.context_mut(vm.patcher.context()).unwrap();
    assert_eq!(ctx.x[..6], [0xAA, 0xBB, 0x11, 0x22, 0x11, 0x22]);
}
