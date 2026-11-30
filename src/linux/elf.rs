//! ELF64 little-endian AArch64 `ET_EXEC` loader and initial process stack.

use crate::mmu::{Memory, Permission};
use std::collections::BTreeMap;

pub const PAGE: u64 = 4096;
/// Top of the user stack (exclusive). Stack grows down from here.
pub const STACK_TOP: u64 = 0x0000_7fff_0000_0000;
pub const STACK_SIZE: u64 = 2 * 1024 * 1024;
/// Anonymous `mmap` allocations are carved upward from here; ELF segments must end below it.
pub const MMAP_BASE: u64 = 0x0000_4000_0000_0000;
/// Where a position-independent main program (ET_DYN) is placed.
pub const PIE_BASE: u64 = 0x0000_0055_5555_0000;
/// Where its program interpreter (`PT_INTERP`, e.g. `ld-musl-aarch64.so.1`) is placed: below the mmap area.
pub const INTERP_BASE: u64 = 0x0000_3f00_0000_0000;
const MAX_LOAD_BYTES: u64 = 1 << 30;

const EM_AARCH64: u16 = 183;
const ET_EXEC: u16 = 2;
const ET_DYN: u16 = 3;
const PT_LOAD: u32 = 1;
const PT_DYNAMIC: u32 = 2;
const PT_INTERP: u32 = 3;
const PF_X: u32 = 1;

const AT_NULL: u64 = 0;
const AT_PHDR: u64 = 3;
const AT_BASE: u64 = 7;
const AT_PHENT: u64 = 4;
const AT_PHNUM: u64 = 5;
const AT_PAGESZ: u64 = 6;
const AT_ENTRY: u64 = 9;
const AT_UID: u64 = 11;
const AT_EUID: u64 = 12;
const AT_GID: u64 = 13;
const AT_EGID: u64 = 14;
const AT_PLATFORM: u64 = 15;
const AT_HWCAP: u64 = 16;
const AT_CLKTCK: u64 = 17;
const AT_SECURE: u64 = 23;
const AT_RANDOM: u64 = 25;
const AT_HWCAP2: u64 = 26;
const AT_EXECFN: u64 = 31;

pub const HWCAP_FP: u64 = 1 << 0;
pub const HWCAP_ASIMD: u64 = 1 << 1;
pub const HWCAP_AES: u64 = 1 << 3;
pub const HWCAP_PMULL: u64 = 1 << 4;
pub const HWCAP_SHA1: u64 = 1 << 5;
pub const HWCAP_SHA2: u64 = 1 << 6;
pub const HWCAP_CRC32: u64 = 1 << 7;
pub const HWCAP_ATOMICS: u64 = 1 << 8;
pub const HWCAP_FPHP: u64 = 1 << 9;
pub const HWCAP_ASIMDHP: u64 = 1 << 10;
/// EL0 reads of `MIDR_EL1`, `MPIDR_EL1`, `REVIDR_EL1` and the ID_AA64* space are emulated.
pub const HWCAP_CPUID: u64 = 1 << 11;
pub const HWCAP_ASIMDRDM: u64 = 1 << 12;
pub const HWCAP_FCMA: u64 = 1 << 14;
pub const HWCAP_SHA3: u64 = 1 << 17;
pub const HWCAP_SM3: u64 = 1 << 18;
pub const HWCAP_SM4: u64 = 1 << 19;
pub const HWCAP_SHA512: u64 = 1 << 21;
pub const HWCAP_VALUE: u64 = HWCAP_FP
    | HWCAP_ASIMD
    | HWCAP_AES
    | HWCAP_PMULL
    | HWCAP_SHA1
    | HWCAP_SHA2
    | HWCAP_CRC32
    | HWCAP_ATOMICS
    | HWCAP_FPHP
    | HWCAP_ASIMDHP
    | HWCAP_CPUID
    | HWCAP_ASIMDRDM
    | HWCAP_FCMA
    | HWCAP_SHA3
    | HWCAP_SM3
    | HWCAP_SM4
    | HWCAP_SHA512;

/// `AT_HWCAP2`: FEAT_I8MM (`USDOT`, `SUDOT`, `SMMLA`, `UMMLA`, `USMMLA`) and FEAT_BF16 (`BFCVT`, `BFCVTN{2}`,
/// `BFDOT`, `BFMLALB/T`, `BFMMLA`), every AdvSIMD form of both.
pub const HWCAP2_I8MM: u64 = 1 << 13;
pub const HWCAP2_BF16: u64 = 1 << 14;
pub const HWCAP2_VALUE: u64 = HWCAP2_I8MM | HWCAP2_BF16;

#[derive(Debug, thiserror::Error)]
pub enum ElfError {
    #[error("not an ELF file (bad magic or file too short)")]
    NotElf,
    #[error("unsupported ELF: {0}")]
    Unsupported(String),
    #[error("malformed ELF: {0}")]
    Malformed(String),
}

#[derive(Debug, Clone)]
pub struct Symbol {
    pub addr: u64,
    pub size: u64,
    pub name: String,
}

/// Zero-dependency pure safe Rust ELF64 `.symtab`/`.strtab` symbol table (#475).
#[derive(Debug, Clone, Default)]
pub struct SymbolTable {
    symbols: Vec<Symbol>,
}

impl SymbolTable {
    /// Parses `SHT_SYMTAB` and its linked `SHT_STRTAB` from an ELF64 little-endian image.
    /// Returns an empty table for stripped binaries or malformed section tables (never fails loading).
    pub fn parse(bytes: &[u8]) -> Self {
        let Ok(shoff) = rd64(bytes, 40) else {
            return Self::default();
        };
        let Ok(shentsize) = rd16(bytes, 58) else {
            return Self::default();
        };
        let Ok(shnum) = rd16(bytes, 60) else {
            return Self::default();
        };
        if shoff == 0 || shentsize != 64 || shnum == 0 {
            return Self::default();
        }
        let sh_table_end = match shoff.checked_add(u64::from(shnum) * 64) {
            Some(end) if end <= bytes.len() as u64 => end,
            _ => return Self::default(),
        };
        let _ = sh_table_end;

        const SHT_SYMTAB: u32 = 2;
        const SHT_STRTAB: u32 = 3;
        const STT_NOTYPE: u8 = 0;
        const STT_FUNC: u8 = 2;

        let mut symbols = Vec::new();
        for i in 0..u64::from(shnum) {
            let sh = (shoff + i * 64) as usize;
            let Ok(sh_type) = rd32(bytes, sh + 4) else { continue };
            if sh_type != SHT_SYMTAB {
                continue;
            }
            let (Ok(sym_off), Ok(sym_size), Ok(sh_link), Ok(sym_entsize)) = (
                rd64(bytes, sh + 24),
                rd64(bytes, sh + 32),
                rd32(bytes, sh + 40),
                rd64(bytes, sh + 56),
            ) else {
                continue;
            };
            if sym_entsize != 24 || sh_link >= u32::from(shnum) {
                continue;
            }
            let str_sh = (shoff + u64::from(sh_link) * 64) as usize;
            let (Ok(str_type), Ok(str_off), Ok(str_size)) = (
                rd32(bytes, str_sh + 4),
                rd64(bytes, str_sh + 24),
                rd64(bytes, str_sh + 32),
            ) else {
                continue;
            };
            if str_type != SHT_STRTAB {
                continue;
            }
            let Some(strtab) = str_off
                .checked_add(str_size)
                .and_then(|end| bytes.get(str_off as usize..end as usize))
            else {
                continue;
            };
            let Some(symtab) = sym_off
                .checked_add(sym_size)
                .and_then(|end| bytes.get(sym_off as usize..end as usize))
            else {
                continue;
            };
            for entry in symtab.chunks_exact(24) {
                let st_name = u32::from_le_bytes(entry[0..4].try_into().unwrap()) as usize;
                let st_type = entry[4] & 0x0F;
                let st_shndx = u16::from_le_bytes(entry[6..8].try_into().unwrap());
                let st_value = u64::from_le_bytes(entry[8..16].try_into().unwrap());
                let st_size = u64::from_le_bytes(entry[16..24].try_into().unwrap());
                if st_shndx == 0 || st_value == 0 || (st_type != STT_FUNC && st_type != STT_NOTYPE) {
                    continue;
                }
                let Some(tail) = strtab.get(st_name..) else { continue };
                let end = tail.iter().position(|&b| b == 0).unwrap_or(tail.len());
                let Ok(name) = std::str::from_utf8(&tail[..end]) else {
                    continue;
                };
                // Skip empty names and AArch64 mapping symbols ($x, $d, $x.0, ...).
                if name.is_empty() || name.starts_with("$x") || name.starts_with("$d") {
                    continue;
                }
                symbols.push(Symbol {
                    addr: st_value,
                    size: st_size,
                    name: name.to_string(),
                });
            }
        }
        symbols.sort_by(|a, b| a.addr.cmp(&b.addr).then_with(|| b.size.cmp(&a.size)));
        Self { symbols }
    }

    /// Resolves `addr` to `name` or `name+0xoffset` if it falls inside a known symbol.
    pub fn resolve(&self, addr: u64) -> Option<String> {
        if self.symbols.is_empty() {
            return None;
        }
        let idx = self.symbols.partition_point(|s| s.addr <= addr);
        if idx == 0 {
            return None;
        }
        // Scan backwards over any symbols sharing the same start address (preferring one whose size covers addr).
        let mut fallback: Option<&Symbol> = None;
        for sym in self.symbols[..idx].iter().rev() {
            let offset = addr - sym.addr;
            if sym.size > 0 {
                if offset < sym.size {
                    return Some(Self::format_sym(&sym.name, offset));
                }
            } else if offset < 0x10000 && fallback.is_none() {
                fallback = Some(sym);
            }
            if offset >= 0x10000 {
                break;
            }
        }
        fallback.map(|sym| Self::format_sym(&sym.name, addr - sym.addr))
    }

    fn format_sym(name: &str, offset: u64) -> String {
        if offset == 0 {
            name.to_string()
        } else {
            format!("{name}+{offset:#x}")
        }
    }
}

#[derive(Debug, Clone)]
pub struct Image {
    pub entry: u64,
    /// First page-aligned address after the highest loaded segment (initial program break).
    pub brk_start: u64,
    pub phdr_addr: u64,
    pub phnum: u64,
    /// Load bias: 0 for ET_EXEC, the base address for ET_DYN (all addresses above include it)
    pub base: u64,
    /// `PT_INTERP`: the program interpreter's path, if the program is dynamically linked
    pub interp: Option<String>,
    /// `AT_BASE` for the stack: the interpreter's load base (0 without one); set by the runner
    pub at_base: u64,
    pub phentsize: u64,
    #[allow(dead_code)] // retained for diagnostics and the loader limit report
    pub loaded_bytes: u64,
    /// Parsed `.symtab`/`.strtab` symbols for fault symbolication (#475).
    pub symbols: SymbolTable,
}

fn rd16(b: &[u8], o: usize) -> Result<u16, ElfError> {
    o.checked_add(2)
        .and_then(|end| b.get(o..end))
        .map(|s| u16::from_le_bytes([s[0], s[1]]))
        .ok_or_else(|| ElfError::Malformed("header past end of file".into()))
}
fn rd32(b: &[u8], o: usize) -> Result<u32, ElfError> {
    o.checked_add(4)
        .and_then(|end| b.get(o..end))
        .map(|s| u32::from_le_bytes(s.try_into().unwrap()))
        .ok_or_else(|| ElfError::Malformed("header past end of file".into()))
}
fn rd64(b: &[u8], o: usize) -> Result<u64, ElfError> {
    o.checked_add(8)
        .and_then(|end| b.get(o..end))
        .map(|s| u64::from_le_bytes(s.try_into().unwrap()))
        .ok_or_else(|| ElfError::Malformed("header past end of file".into()))
}

pub fn align_up(v: u64) -> u64 {
    (v + PAGE - 1) & !(PAGE - 1)
}

/// Parses `bytes` and maps its `PT_LOAD` segments into `mmu`.
///
/// Mapping limit: the memory model has no per-page permission change, so segment pages are mapped RW,
/// or RWX when any segment touching the page is executable. Read-only data is not write-protected.
pub fn load(bytes: &[u8], mmu: &mut Memory) -> Result<Image, ElfError> {
    load_at(bytes, mmu, PIE_BASE)
}

/// `load`, with an ET_DYN image placed at `dyn_base` (ET_EXEC images keep their own addresses).
pub fn load_at(bytes: &[u8], mmu: &mut Memory, dyn_base: u64) -> Result<Image, ElfError> {
    if bytes.len() < 64 || &bytes[0..4] != b"\x7fELF" {
        return Err(ElfError::NotElf);
    }
    if bytes[4] != 2 {
        return Err(ElfError::Unsupported("32-bit ELF (EI_CLASS != ELFCLASS64)".into()));
    }
    if bytes[5] != 1 {
        return Err(ElfError::Unsupported("big-endian ELF".into()));
    }
    let e_type = rd16(bytes, 16)?;
    let e_machine = rd16(bytes, 18)?;
    if e_machine != EM_AARCH64 {
        return Err(ElfError::Unsupported(format!(
            "e_machine {e_machine} is not AArch64 (183)"
        )));
    }
    let base = match e_type {
        ET_EXEC => 0,
        ET_DYN => dyn_base,
        t => return Err(ElfError::Unsupported(format!("e_type {t} is not ET_EXEC or ET_DYN"))),
    };
    let mut interp = None;
    let entry = rd64(bytes, 24)?.wrapping_add(base);
    let phoff = rd64(bytes, 32)?;
    let phentsize = rd16(bytes, 54)? as u64;
    let phnum = rd16(bytes, 56)? as u64;
    if phentsize != 56 {
        return Err(ElfError::Malformed(format!("e_phentsize {phentsize}, expected 56")));
    }
    if phnum == 0 || phnum > 128 {
        return Err(ElfError::Malformed(format!("e_phnum {phnum} out of range 1..=128")));
    }
    struct Seg {
        offset: u64,
        vaddr: u64,
        filesz: u64,
        memsz: u64,
        exec: bool,
    }
    let mut segs = Vec::new();
    for i in 0..phnum {
        let o = phoff
            .checked_add(i * 56)
            .and_then(|v| {
                v.checked_add(56)
                    .and_then(|end| usize::try_from(end).ok().map(|_| v as usize))
            })
            .ok_or_else(|| ElfError::Malformed("program header offset overflow".into()))?;
        let p_type = rd32(bytes, o)?;
        let flags = rd32(bytes, o + 4)?;
        let offset = rd64(bytes, o + 8)?;
        let vaddr = rd64(bytes, o + 16)?;
        let filesz = rd64(bytes, o + 32)?;
        let memsz = rd64(bytes, o + 40)?;
        match p_type {
            PT_INTERP => {
                let end = offset
                    .checked_add(filesz)
                    .filter(|&e| e <= bytes.len() as u64 && filesz <= 4096)
                    .ok_or_else(|| ElfError::Malformed("PT_INTERP outside the file".into()))?;
                let raw = &bytes[offset as usize..end as usize];
                let path = raw.split(|&b| b == 0).next().unwrap_or_default();
                interp = Some(String::from_utf8_lossy(path).into_owned());
            }
            // relocation is the interpreter's job (or a static PIE's own startup code)
            PT_DYNAMIC => {}
            PT_LOAD => {
                if filesz > memsz {
                    return Err(ElfError::Malformed("PT_LOAD p_filesz > p_memsz".into()));
                }
                let end_file = offset
                    .checked_add(filesz)
                    .ok_or_else(|| ElfError::Malformed("p_offset+p_filesz overflow".into()))?;
                if end_file > bytes.len() as u64 {
                    return Err(ElfError::Malformed("PT_LOAD file range past end of file".into()));
                }
                let vaddr = vaddr
                    .checked_add(base)
                    .ok_or_else(|| ElfError::Malformed("p_vaddr+base overflow".into()))?;
                let end = vaddr
                    .checked_add(memsz)
                    .ok_or_else(|| ElfError::Malformed("p_vaddr+p_memsz overflow".into()))?;
                if memsz == 0 {
                    continue;
                }
                if vaddr < PAGE || end > MMAP_BASE {
                    return Err(ElfError::Unsupported(format!(
                        "segment {vaddr:#x}..{end:#x} outside the loadable window {PAGE:#x}..{MMAP_BASE:#x}"
                    )));
                }
                segs.push(Seg {
                    offset,
                    vaddr,
                    filesz,
                    memsz,
                    exec: flags & PF_X != 0,
                });
            }
            _ => {}
        }
    }
    if segs.is_empty() {
        return Err(ElfError::Malformed("no PT_LOAD segments".into()));
    }
    let mut pages: BTreeMap<u64, bool> = BTreeMap::new();
    let max_pages = (MAX_LOAD_BYTES / PAGE) as usize;
    for s in &segs {
        let first = s.vaddr & !(PAGE - 1);
        let last = align_up(s.vaddr + s.memsz);
        let seg_bytes = last - first;
        if seg_bytes > MAX_LOAD_BYTES {
            return Err(ElfError::Unsupported(format!(
                "{seg_bytes} bytes to map exceeds the {MAX_LOAD_BYTES} byte limit"
            )));
        }
        let mut p = first;
        while p < last {
            if !pages.contains_key(&p) && pages.len() >= max_pages {
                let loaded_bytes = (pages.len() as u64 + 1) * PAGE;
                return Err(ElfError::Unsupported(format!(
                    "{loaded_bytes} bytes to map exceeds the {MAX_LOAD_BYTES} byte limit"
                )));
            }
            let e = pages.entry(p).or_insert(false);
            *e |= s.exec;
            p += PAGE;
        }
    }
    let loaded_bytes = pages.len() as u64 * PAGE;
    if loaded_bytes > MAX_LOAD_BYTES {
        return Err(ElfError::Unsupported(format!(
            "{loaded_bytes} bytes to map exceeds the {MAX_LOAD_BYTES} byte limit"
        )));
    }
    if !segs
        .iter()
        .any(|s| s.exec && entry >= s.vaddr && entry < s.vaddr + s.memsz)
    {
        return Err(ElfError::Malformed(format!(
            "entry point {entry:#x} is not inside an executable segment"
        )));
    }
    for (&p, &exec) in &pages {
        mmu.map_range(
            p,
            PAGE as usize,
            if exec {
                Permission::READ_WRITE_EXECUTE
            } else {
                Permission::READ_WRITE
            },
        );
    }
    for s in &segs {
        let data = &bytes[s.offset as usize..(s.offset + s.filesz) as usize];
        mmu.write_bytes(s.vaddr, data)
            .map_err(|e| ElfError::Malformed(format!("mapping segment: {e}")))?;
    }
    let brk_start = pages.keys().next_back().map(|p| p + PAGE).unwrap();
    // AT_PHDR: address where the program headers are visible in memory, if a segment covers them.
    let phdr_addr = phoff
        .checked_add(phnum * 56)
        .and_then(|ph_end| {
            segs.iter()
                .find(|s| phoff >= s.offset && ph_end <= s.offset + s.filesz)
                .map(|s| s.vaddr + (phoff - s.offset))
        })
        .unwrap_or(0);
    Ok(Image {
        entry,
        brk_start,
        phdr_addr,
        phnum,
        base,
        interp,
        at_base: 0,
        phentsize,
        loaded_bytes,
        symbols: SymbolTable::parse(bytes),
    })
}

/// Maps the stack and builds argc/argv/envp/auxv. Returns the initial `sp` (16-byte aligned).
#[allow(dead_code)]
pub fn build_stack(
    mmu: &mut Memory,
    image: &Image,
    argv: &[String],
    envp: &[String],
    execfn: &str,
) -> Result<u64, ElfError> {
    build_stack_with_auxv(mmu, image, argv, envp, execfn).map(|(sp, _)| sp)
}

/// Maps the stack and builds argc/argv/envp/auxv. Returns the initial `sp` and serialized `auxv` bytes.
pub fn build_stack_with_auxv(
    mmu: &mut Memory,
    image: &Image,
    argv: &[String],
    envp: &[String],
    execfn: &str,
) -> Result<(u64, Vec<u8>), ElfError> {
    mmu.map_range(STACK_TOP - STACK_SIZE, STACK_SIZE as usize, Permission::READ_WRITE);
    let mut sp = STACK_TOP - 16;
    let push_bytes = |mmu: &mut Memory, sp: &mut u64, data: &[u8]| -> Result<u64, ElfError> {
        *sp -= data.len() as u64;
        mmu.write_bytes(*sp, data)
            .map_err(|e| ElfError::Malformed(format!("stack write: {e}")))?;
        Ok(*sp)
    };
    let strings_size: usize = argv.iter().chain(envp).map(|s| s.len() + 1).sum::<usize>() + execfn.len() + 1 + 64;
    if strings_size > (STACK_SIZE / 2) as usize {
        return Err(ElfError::Unsupported("argv/envp too large for the 2 MiB stack".into()));
    }
    let execfn_p = push_bytes(mmu, &mut sp, &[execfn.as_bytes(), b"\0"].concat())?;
    let platform_p = push_bytes(mmu, &mut sp, b"aarch64\0")?;
    // Fixed bytes: runs are deterministic, so AT_RANDOM is not random.
    let random_p = push_bytes(mmu, &mut sp, &[0x5au8; 16])?;
    let mut env_ptrs = Vec::new();
    for s in envp.iter().rev() {
        env_ptrs.push(push_bytes(mmu, &mut sp, &[s.as_bytes(), b"\0"].concat())?);
    }
    env_ptrs.reverse();
    let mut arg_ptrs = Vec::new();
    for s in argv.iter().rev() {
        arg_ptrs.push(push_bytes(mmu, &mut sp, &[s.as_bytes(), b"\0"].concat())?);
    }
    arg_ptrs.reverse();
    sp &= !15;
    let auxv: Vec<(u64, u64)> = vec![
        (AT_PHDR, image.phdr_addr),
        (AT_BASE, image.at_base),
        (AT_PHENT, image.phentsize),
        (AT_PHNUM, image.phnum),
        (AT_PAGESZ, PAGE),
        (AT_ENTRY, image.entry),
        (AT_UID, 1000),
        (AT_EUID, 1000),
        (AT_GID, 1000),
        (AT_EGID, 1000),
        (AT_HWCAP, HWCAP_VALUE),
        (AT_HWCAP2, HWCAP2_VALUE),
        (AT_CLKTCK, 100),
        (AT_SECURE, 0),
        (AT_RANDOM, random_p),
        (AT_PLATFORM, platform_p),
        (AT_EXECFN, execfn_p),
        (AT_NULL, 0),
    ];
    let mut auxv_bytes = Vec::with_capacity(auxv.len() * 16);
    for (k, v) in &auxv {
        auxv_bytes.extend_from_slice(&k.to_le_bytes());
        auxv_bytes.extend_from_slice(&v.to_le_bytes());
    }
    let mut words: Vec<u64> = vec![argv.len() as u64];
    words.extend(&arg_ptrs);
    words.push(0);
    words.extend(&env_ptrs);
    words.push(0);
    for (k, v) in auxv {
        words.push(k);
        words.push(v);
    }
    let total = words.len() as u64 * 8;
    let new_sp = (sp - total) & !15;
    for (i, w) in words.iter().enumerate() {
        mmu.write_u64(new_sp + i as u64 * 8, *w)
            .map_err(|e| ElfError::Malformed(format!("stack write: {e}")))?;
    }
    Ok((new_sp, auxv_bytes))
}
