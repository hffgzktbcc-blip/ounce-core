#![no_main]

use libfuzzer_sys::fuzz_target;
use ounce_core::{run_elf, EngineKind, RunOptions, StopClass, StopReport};

const BASE: u64 = 0x0040_0000;
/// Read/write scratch segment the fuzzed words can load from and store to.
const DATA_BASE: u64 = 0x0050_0000;
const DATA_FILE_OFF: usize = 0x1000;
const DATA_LEN: usize = 256;
/// Loop counter of the looped program, just past the digested scratch bytes.
const COUNTER_OFF: usize = DATA_LEN;
/// Passes over the fuzzed words in the looped program. More than Tier-4's `HOT_THRESHOLD` (64), so it compiles.
const ITERATIONS: u32 = 80;

/// Points x0, x1 and x2 into the scratch segment so fuzzed loads and stores can reach it.
const PROLOGUE: [u32; 3] = [
    0xd2a0_0a00, // movz x0, #0x50, lsl #16
    0x9101_0001, // add x1, x0, #0x40
    0x9102_0002, // add x2, x0, #0x80
];

/// `eor x30, x<rn>, x30, ror #59`: folds one register into the digest held in x30.
fn fold(rn: u32) -> u32 {
    0xcac0_0000 | (30 << 16) | (59 << 10) | (rn << 5) | 30
}

/// Folds x0..x30, NZCV, FPSR, v0..v31 and the scratch segment into x30, then stops on `udf #0`.
/// The report's `lr` is then the state digest, so it is compared along with `pc` and `sp`.
/// `qc_only` keeps just FPSR.QC: Tier-4's compiled FP does not accumulate the exception flags
/// until the guest first accesses FPSR.
fn epilogue(qc_only: bool) -> Vec<u32> {
    let mut code: Vec<u32> = (0..30).map(fold).collect();
    code.extend([0xd53b_4200, fold(0)]); // mrs x0, nzcv
    code.push(0xd53b_4420); // mrs x0, fpsr
    if qc_only {
        code.push(0x9265_0000); // and x0, x0, #0x08000000
    }
    code.push(fold(0));
    for v in 0..32u32 {
        code.extend([0x9e66_0000 | (v << 5), fold(0)]); // fmov x0, d<v>
        code.extend([0x9eae_0000 | (v << 5), fold(0)]); // fmov x0, v<v>.d[1]
    }
    code.extend([
        0xd2a0_0a00,                                // movz x0, #0x50, lsl #16
        0xd280_0001 | ((DATA_LEN as u32 / 8) << 5), // movz x1, #words
        0xf840_8402,                                // loop: ldr x2, [x0], #8
        fold(2),
        0xd100_0421, // sub x1, x1, #1
        0xb5ff_ffa1, // cbnz x1, loop
        0x0000_0000, // udf #0
    ]);
    code
}

/// Wraps up to 64 fuzzed AArch64 instruction words, between the prologue and the state-digest
/// epilogue, in a minimal static AArch64 ELF64 binary loaded at 0x400000 with entry at 0x4000b0 (the
/// first byte after the headers). With `looped`, the prologue and words run `ITERATIONS` times,
/// counted in memory because the fuzzed words may write any register.
fn wrap_static_aarch64_elf(words: &[u8], looped: bool) -> Vec<u8> {
    const HDR_LEN: usize = 64 + 2 * 56; // Elf64_Ehdr + 2 Elf64_Phdr

    let mut text = Vec::new();
    if looped {
        for insn in [
            0xd2a0_0a11,                                    // movz x17, #0x50, lsl #16
            0xd280_0010 | (ITERATIONS << 5),                // movz x16, #ITERATIONS
            0xf900_0230 | ((COUNTER_OFF as u32 / 8) << 10), // str x16, [x17, #COUNTER_OFF]
        ] {
            text.extend_from_slice(&insn.to_le_bytes());
        }
    }
    let loop_start = text.len();
    for insn in PROLOGUE {
        text.extend_from_slice(&insn.to_le_bytes());
    }
    text.extend_from_slice(&words[..(words.len() / 4) * 4]);
    if looped {
        for insn in [
            0xd2a0_0a11,                                    // movz x17, #0x50, lsl #16
            0xf940_0230 | ((COUNTER_OFF as u32 / 8) << 10), // ldr x16, [x17, #COUNTER_OFF]
            0xd100_0610,                                    // sub x16, x16, #1
            0xf900_0230 | ((COUNTER_OFF as u32 / 8) << 10), // str x16, [x17, #COUNTER_OFF]
        ] {
            text.extend_from_slice(&insn.to_le_bytes());
        }
        let back = ((text.len() - loop_start) / 4) as u32;
        let cbnz = 0xb500_0010 | ((back.wrapping_neg() & 0x7_ffff) << 5); // cbnz x16, loop_start
        text.extend_from_slice(&cbnz.to_le_bytes());
    }
    for insn in epilogue(looped) {
        text.extend_from_slice(&insn.to_le_bytes());
    }
    let text_len = HDR_LEN + text.len();
    assert!(text_len <= DATA_FILE_OFF);
    let mut elf = vec![0u8; DATA_FILE_OFF + DATA_LEN + 8];

    // Elf64_Ehdr
    elf[0..4].copy_from_slice(b"\x7fELF");
    elf[4] = 2; // ELFCLASS64
    elf[5] = 1; // ELFDATA2LSB
    elf[6] = 1; // EV_CURRENT
    elf[16..18].copy_from_slice(&2u16.to_le_bytes()); // ET_EXEC
    elf[18..20].copy_from_slice(&183u16.to_le_bytes()); // EM_AARCH64
    elf[20..24].copy_from_slice(&1u32.to_le_bytes()); // EV_CURRENT
    elf[24..32].copy_from_slice(&(BASE + HDR_LEN as u64).to_le_bytes()); // e_entry
    elf[32..40].copy_from_slice(&64u64.to_le_bytes()); // e_phoff
    elf[52..54].copy_from_slice(&64u16.to_le_bytes()); // e_ehsize
    elf[54..56].copy_from_slice(&56u16.to_le_bytes()); // e_phentsize
    elf[56..58].copy_from_slice(&2u16.to_le_bytes()); // e_phnum

    // Two PT_LOAD headers: code (PF_R | PF_X) and scratch data (PF_R | PF_W).
    let segments = [
        (64, 5u32, 0u64, BASE, text_len as u64),
        (120, 6u32, DATA_FILE_OFF as u64, DATA_BASE, DATA_LEN as u64 + 8),
    ];
    for (ph, flags, offset, vaddr, len) in segments {
        elf[ph..ph + 4].copy_from_slice(&1u32.to_le_bytes()); // PT_LOAD
        elf[ph + 4..ph + 8].copy_from_slice(&flags.to_le_bytes());
        elf[ph + 8..ph + 16].copy_from_slice(&offset.to_le_bytes()); // p_offset
        elf[ph + 16..ph + 24].copy_from_slice(&vaddr.to_le_bytes()); // p_vaddr
        elf[ph + 24..ph + 32].copy_from_slice(&vaddr.to_le_bytes()); // p_paddr
        elf[ph + 32..ph + 40].copy_from_slice(&len.to_le_bytes()); // p_filesz
        elf[ph + 40..ph + 48].copy_from_slice(&len.to_le_bytes()); // p_memsz
        elf[ph + 48..ph + 56].copy_from_slice(&4096u64.to_le_bytes()); // p_align
    }

    elf[HDR_LEN..text_len].copy_from_slice(&text);
    for (i, byte) in elf[DATA_FILE_OFF..DATA_FILE_OFF + DATA_LEN].iter_mut().enumerate() {
        *byte = (i as u8).wrapping_mul(37).wrapping_add(11);
    }
    elf
}

/// Whether a word is `MRS`/`MSR` of FPSR. Such programs skip Tier-4: flags raised by compiled FP
/// before the access are not there to read.
fn accesses_fpsr(word: &[u8]) -> bool {
    u32::from_le_bytes([word[0], word[1], word[2], word[3]]) & 0xffdf_ffe0 == 0xd51b_4420
}

/// Runs `elf` on the interpreter and on each of `engines`, and compares the final states.
fn compare(elf: &[u8], max_instructions: u64, engines: &[EngineKind]) {
    let run = |engine| {
        run_elf(
            elf,
            &RunOptions {
                engine,
                max_instructions,
                deterministic: true,
                guest_args: Vec::new(),
            },
        )
    };
    let state = |r: &StopReport| {
        (
            r.stop_kind,
            r.guest_exit_status,
            r.pc,
            r.lr,
            r.sp,
            r.opcode,
            r.fault_addr,
            r.svc_id,
        )
    };
    let interp = run(EngineKind::Interpreter);
    assert_ne!(interp.stop_class(), StopClass::LoaderError);
    for &engine in engines {
        let other = run(engine);
        assert_ne!(other.stop_class(), StopClass::LoaderError);
        // A budget stop lands wherever the engine's slice ended, and Tier-4's instruction count
        // varies between runs, so nothing more is compared when either side hits the budget.
        if [interp.stop_class(), other.stop_class()].contains(&StopClass::BudgetExhausted) {
            if engine != EngineKind::Tier4 {
                assert_eq!(interp.stop_class(), other.stop_class(), "{interp:?}\n{other:?}");
            }
            continue;
        }
        assert_eq!(
            interp.stop_class(),
            other.stop_class(),
            "{engine:?}\n{interp:?}\n{other:?}"
        );
        assert_eq!(state(&interp), state(&other), "{engine:?}\n{interp:?}\n{other:?}");
    }
}

fuzz_target!(|data: &[u8]| {
    if data.len() < 4 {
        return;
    }
    let slice = &data[..data.len().min(256)];
    compare(&wrap_static_aarch64_elf(slice, false), 1024, &[EngineKind::Tier3]);
    let looped: &[EngineKind] = if slice.chunks_exact(4).any(accesses_fpsr) {
        &[EngineKind::Tier3]
    } else {
        &[EngineKind::Tier3, EngineKind::Tier4]
    };
    compare(&wrap_static_aarch64_elf(slice, true), 16_384, looped);
});
