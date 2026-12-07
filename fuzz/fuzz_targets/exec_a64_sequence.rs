#![no_main]

use libfuzzer_sys::fuzz_target;
use ounce_core::{run_elf, EngineKind, RunOptions, StopClass};

/// Wraps up to 64 fuzzed AArch64 instruction words (followed by `exit_group(0)`) in a minimal
/// static AArch64 ELF64 binary loaded at 0x400000 with entry at 0x400078.
fn wrap_static_aarch64_elf(words: &[u8]) -> Vec<u8> {
    const BASE: u64 = 0x0040_0000;
    const HDR_LEN: usize = 64 + 56; // Elf64_Ehdr + 1 Elf64_Phdr
                                    // Epilogue: movz x8, #94 (SYS_exit_group); movz x0, #0; svc #0
    const EPILOGUE: [u32; 3] = [0xd280_0bc8, 0xd280_0000, 0xd400_0001];

    let aligned_len = (words.len() / 4) * 4;
    let total_len = HDR_LEN + aligned_len + EPILOGUE.len() * 4;
    let mut elf = vec![0u8; total_len];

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
    elf[56..58].copy_from_slice(&1u16.to_le_bytes()); // e_phnum

    // Elf64_Phdr (PT_LOAD, PF_R | PF_X)
    let ph = 64;
    elf[ph..ph + 4].copy_from_slice(&1u32.to_le_bytes()); // PT_LOAD
    elf[ph + 4..ph + 8].copy_from_slice(&5u32.to_le_bytes()); // PF_R | PF_X
    elf[ph + 8..ph + 16].copy_from_slice(&0u64.to_le_bytes()); // p_offset
    elf[ph + 16..ph + 24].copy_from_slice(&BASE.to_le_bytes()); // p_vaddr
    elf[ph + 24..ph + 32].copy_from_slice(&BASE.to_le_bytes()); // p_paddr
    elf[ph + 32..ph + 40].copy_from_slice(&(total_len as u64).to_le_bytes()); // p_filesz
    elf[ph + 40..ph + 48].copy_from_slice(&(total_len as u64).to_le_bytes()); // p_memsz
    elf[ph + 48..ph + 56].copy_from_slice(&4096u64.to_le_bytes()); // p_align

    elf[HDR_LEN..HDR_LEN + aligned_len].copy_from_slice(&words[..aligned_len]);
    let mut off = HDR_LEN + aligned_len;
    for insn in EPILOGUE {
        elf[off..off + 4].copy_from_slice(&insn.to_le_bytes());
        off += 4;
    }
    elf
}

fuzz_target!(|data: &[u8]| {
    if data.len() < 4 {
        return;
    }
    let slice = &data[..data.len().min(256)];
    let elf = wrap_static_aarch64_elf(slice);
    let interp = run_elf(
        &elf,
        &RunOptions {
            engine: EngineKind::Interpreter,
            max_instructions: 128,
            deterministic: true,
            guest_args: Vec::new(),
        },
    );
    let tier3 = run_elf(
        &elf,
        &RunOptions {
            engine: EngineKind::Tier3,
            max_instructions: 128,
            deterministic: true,
            guest_args: Vec::new(),
        },
    );
    assert_ne!(interp.stop_class(), StopClass::LoaderError);
    assert_ne!(tier3.stop_class(), StopClass::LoaderError);
    if interp.stop_class() == StopClass::CleanExit && tier3.stop_class() == StopClass::CleanExit {
        assert_eq!(interp.guest_exit_status, tier3.guest_exit_status);
    }
});
