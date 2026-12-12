//! ELF64 little-endian AArch64 `ET_EXEC` loader and initial process stack.

use super::layout::Layout;
use crate::mmu::{Memory, Permission};
use std::collections::BTreeMap;

pub const PAGE: u64 = 4096;
const MAX_LOAD_BYTES: u64 = 1 << 30;

const EM_AARCH64: u16 = 183;
const ET_EXEC: u16 = 2;
const ET_DYN: u16 = 3;
const PT_LOAD: u32 = 1;
const PT_DYNAMIC: u32 = 2;
const PT_INTERP: u32 = 3;
const PT_GNU_STACK: u32 = 0x6474_e551;
const PF_X: u32 = 1;
const PF_W: u32 = 2;
const PF_R: u32 = 4;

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
/// FEAT_SVE: the Scalable Vector Extension (SVE), verified on Neoverse-N2 (ubuntu-24.04-arm runner).
pub const HWCAP_SVE: u64 = 1 << 22;
/// FEAT_FHM: every `FMLAL`/`FMLSL`/`FMLAL2`/`FMLSL2` form (vector and by element), with the `FPCR.FZ16` flush
/// checked against the Apple M3.
pub const HWCAP_ASIMDFHM: u64 = 1 << 23;
pub const HWCAP_FLAGM: u64 = 1 << 27;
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
    | HWCAP_SHA512
    | HWCAP_SVE
    | HWCAP_ASIMDFHM
    | HWCAP_FLAGM;

/// `AT_HWCAP2`: FEAT_FlagM2 (`AXFLAG`, `XAFLAG`), FEAT_I8MM (`USDOT`, `SUDOT`, `SMMLA`, `UMMLA`, `USMMLA`) and FEAT_BF16 (`BFCVT`, `BFCVTN{2}`,
/// `BFDOT`, `BFMLALB/T`, `BFMMLA`), every AdvSIMD form of both.
pub const HWCAP2_FLAGM2: u64 = 1 << 7;
pub const HWCAP2_I8MM: u64 = 1 << 13;
pub const HWCAP2_BF16: u64 = 1 << 14;
pub const HWCAP2_VALUE: u64 = HWCAP2_FLAGM2 | HWCAP2_I8MM | HWCAP2_BF16;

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
/// As in the Linux loader, each segment's pages are readable and take write and execute from its
/// `p_flags`; where segments share a page, the later program header wins.
pub fn load(bytes: &[u8], mmu: &mut Memory, layout: &Layout) -> Result<Image, ElfError> {
    load_at(bytes, mmu, layout.pie_base, layout)
}

/// One `PT_LOAD` segment with its load bias already applied.
#[derive(Debug)]
struct Seg {
    offset: u64,
    vaddr: u64,
    filesz: u64,
    memsz: u64,
    read: bool,
    exec: bool,
    write: bool,
}

/// Everything `load_at` learns from the headers before it touches memory. Building it maps nothing,
/// so native loading can size its host window first.
#[derive(Debug)]
struct LoadPlan {
    segs: Vec<Seg>,
    /// 4 KiB page address -> whether any segment touching the page is executable.
    pages: BTreeMap<u64, bool>,
    entry: u64,
    base: u64,
    interp: Option<String>,
    phoff: u64,
    phnum: u64,
    phentsize: u64,
}

impl LoadPlan {
    /// The pages the image occupies as `[first, end)`.
    #[cfg_attr(not(any(test, feature = "nce")), allow(dead_code))]
    fn span(&self) -> (u64, u64) {
        let lo = *self.pages.keys().next().expect("a plan has at least one page");
        let hi = *self.pages.keys().next_back().expect("a plan has at least one page") + PAGE;
        (lo, hi)
    }
}

/// `load`, with an ET_DYN image placed at `dyn_base` (ET_EXEC images keep their own addresses).
pub fn load_at(bytes: &[u8], mmu: &mut Memory, dyn_base: u64, layout: &Layout) -> Result<Image, ElfError> {
    let plan = plan(bytes, dyn_base, layout)?;
    apply(bytes, plan, mmu)
}

/// Parses and validates the headers of `bytes`. Does not touch memory.
fn plan(bytes: &[u8], dyn_base: u64, layout: &Layout) -> Result<LoadPlan, ElfError> {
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
                if vaddr < PAGE || end > layout.mmap_base {
                    return Err(ElfError::Unsupported(format!(
                        "segment {vaddr:#x}..{end:#x} outside the loadable window {PAGE:#x}..{:#x}",
                        layout.mmap_base
                    )));
                }
                segs.push(Seg {
                    offset,
                    vaddr,
                    filesz,
                    memsz,
                    read: flags & PF_R != 0,
                    exec: flags & PF_X != 0,
                    write: flags & PF_W != 0,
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
    Ok(LoadPlan {
        segs,
        pages,
        entry,
        base,
        interp,
        phoff,
        phnum,
        phentsize,
    })
}

/// Maps the planned pages into `mmu`, copies the file bytes and builds the `Image`.
fn apply(bytes: &[u8], plan: LoadPlan, mmu: &mut Memory) -> Result<Image, ElfError> {
    let LoadPlan {
        segs,
        pages,
        entry,
        base,
        interp,
        phoff,
        phnum,
        phentsize,
    } = plan;
    let loaded_bytes = pages.len() as u64 * PAGE;
    // Writable while the file bytes are copied in; the segment permissions follow.
    for &p in pages.keys() {
        mmu.map_range(p, PAGE as usize, Permission::READ_WRITE);
    }
    for s in &segs {
        let data = &bytes[s.offset as usize..(s.offset + s.filesz) as usize];
        mmu.write_bytes(s.vaddr, data)
            .map_err(|e| ElfError::Malformed(format!("mapping segment: {e}")))?;
    }
    for s in &segs {
        let first = s.vaddr & !(PAGE - 1);
        let perm = Permission {
            read: s.read || s.write,
            write: s.write,
            execute: s.exec,
        };
        mmu.protect_range(first, (align_up(s.vaddr + s.memsz) - first) as usize, perm);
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

/// A static ELF loaded for native execution, with the host window it lives in.
#[cfg(feature = "nce")]
pub struct NativeProgram {
    /// Guest memory backed by the reserved window; only the image is mapped so far.
    pub memory: Memory,
    pub image: Image,
    /// Where the stack, `mmap` area and trampoline page go inside the window.
    pub layout: Layout,
    /// Guest address of the patch area's context page (pass it to `NceEngine::new`).
    pub ctx_va: u64,
}

/// Loads a static ELF for native execution (`--features nce`, Linux AArch64): reserves one host
/// window and places every `PT_LOAD` segment at its own address, so guest address == host address.
/// The window holds, low to high, the patch area, the image, room for `brk`, the `mmap` area and the
/// stack (see `Layout::native`); only the image is mapped here, the rest is `PROT_NONE` reservation
/// that costs nothing until pages are committed.
///
/// Refuses what cannot be placed: a dynamically linked program (`PT_INTERP`), an image the patch
/// area cannot reach, and any range the host has already taken or the kernel will not map there
/// (below `vm.mmap_min_addr`, or occupied). Off Linux AArch64 the arena is a stub and this returns
/// that same refusal.
#[cfg(feature = "nce")]
pub fn load_native(bytes: &[u8]) -> Result<NativeProgram, ElfError> {
    let emulated = Layout::emulated();
    let initial_plan = plan(bytes, emulated.pie_base, &emulated)?;
    if let Some(interp) = &initial_plan.interp {
        return Err(ElfError::Unsupported(format!(
            "native execution does not support dynamically linked programs yet (PT_INTERP {interp})"
        )));
    }
    let is_pie = initial_plan.base != 0;
    let (lo, hi) = initial_plan.span();
    let (mut layout, mut window) = Layout::native(lo, hi).map_err(ElfError::Unsupported)?;
    let window_size = window.hi - window.lo;
    let (arena, final_plan) = match ounce_nce::Arena::reserve_at(window.lo, window_size) {
        Ok(arena) => (arena, initial_plan),
        Err(e) if !is_pie => {
            let hint = if cfg!(target_os = "macos") && window.lo < 0x1_0000_0000 {
                " (macOS reserves addresses below 4 GiB for __PAGEZERO; build with -static-pie or link above 0x100000000)"
            } else {
                ""
            };
            return Err(ElfError::Unsupported(format!(
                "window {:#x}..{:#x} for segments {lo:#x}..{hi:#x} cannot be placed at its own address on this host: {e}{hint}",
                window.lo, window.hi
            )));
        }
        Err(_) => {
            let arena = ounce_nce::Arena::reserve(window_size).map_err(|e| {
                ElfError::Unsupported(format!(
                    "could not reserve {window_size:#x}-byte native window for PIE image: {e}"
                ))
            })?;
            let min_rel_vaddr = lo - emulated.pie_base;
            let raw_base = (arena.base() + super::layout::NATIVE_PATCH_BYTES)
                .checked_sub(min_rel_vaddr)
                .ok_or_else(|| ElfError::Unsupported("PIE image base underflow in native arena".into()))?;
            let align = super::layout::NATIVE_ALIGN;
            let chosen_pie_base = raw_base.next_multiple_of(align);
            let mut unbounded = emulated;
            unbounded.mmap_base = u64::MAX;
            let relocated = plan(bytes, chosen_pie_base, &unbounded)?;
            let (new_lo, new_hi) = relocated.span();
            let (new_layout, new_window) = Layout::native(new_lo, new_hi).map_err(ElfError::Unsupported)?;
            if new_window.lo < arena.base() || new_window.hi > arena.base() + arena.size() {
                return Err(ElfError::Unsupported(format!(
                    "relocated PIE window {:#x}..{:#x} exceeds reserved arena {:#x}..{:#x}",
                    new_window.lo,
                    new_window.hi,
                    arena.base(),
                    arena.base() + arena.size()
                )));
            }
            layout = new_layout;
            window = new_window;
            (arena, relocated)
        }
    };
    let mut memory = Memory::with_arena(arena);
    let image = apply(bytes, final_plan, &mut memory)?;
    Ok(NativeProgram {
        memory,
        image,
        layout,
        ctx_va: window.ctx_va,
    })
}

/// The 16 bytes of `AT_RANDOM`: fixed under `--deterministic` (runs replay), host entropy otherwise.
pub fn at_random_bytes(deterministic: bool) -> [u8; 16] {
    if deterministic {
        return [0x5a; 16];
    }
    let mut b = [0u8; 16];
    b[..8].copy_from_slice(&super::host_entropy().to_le_bytes());
    b[8..].copy_from_slice(&super::host_entropy().to_le_bytes());
    b
}

/// Maps the stack and builds argc/argv/envp/auxv. Returns the initial `sp` (16-byte aligned).
#[allow(dead_code)]
pub fn build_stack(
    mmu: &mut Memory,
    layout: &Layout,
    image: &Image,
    argv: &[String],
    envp: &[String],
    execfn: &str,
    at_random: [u8; 16],
) -> Result<u64, ElfError> {
    build_stack_with_auxv(mmu, layout, image, argv, envp, execfn, at_random).map(|(sp, _)| sp)
}

/// Whether the program asks for an executable stack: a `PT_GNU_STACK` header with `PF_X`.
pub(super) fn executable_stack(bytes: &[u8]) -> bool {
    let field = |at: usize, len: usize| -> Option<u64> {
        let mut word = [0u8; 8];
        word[..len].copy_from_slice(bytes.get(at..at.checked_add(len)?)?);
        Some(u64::from_le_bytes(word))
    };
    let (Some(phoff), Some(size), Some(count)) = (field(32, 8), field(54, 2), field(56, 2)) else {
        return false;
    };
    (0..count).any(|i| {
        let Some(at) = phoff.checked_add(i * size).and_then(|at| usize::try_from(at).ok()) else {
            return false;
        };
        field(at, 4) == Some(u64::from(PT_GNU_STACK))
            && at.checked_add(4).and_then(|a| field(a, 4)).is_some_and(|f| f & 1 != 0)
    })
}

/// Maps the stack and builds argc/argv/envp/auxv. Returns the initial `sp` and serialized `auxv` bytes.
/// `at_random` is the 16 bytes of `AT_RANDOM` (the caller decides whether they are fixed or random).
pub fn build_stack_with_auxv(
    mmu: &mut Memory,
    layout: &Layout,
    image: &Image,
    argv: &[String],
    envp: &[String],
    execfn: &str,
    at_random: [u8; 16],
) -> Result<(u64, Vec<u8>), ElfError> {
    mmu.map_range(
        layout.stack_bottom(),
        layout.stack_size as usize,
        Permission::READ_WRITE,
    );
    let mut sp = layout.stack_top - 16;
    let push_bytes = |mmu: &mut Memory, sp: &mut u64, data: &[u8]| -> Result<u64, ElfError> {
        *sp -= data.len() as u64;
        mmu.write_bytes(*sp, data)
            .map_err(|e| ElfError::Malformed(format!("stack write: {e}")))?;
        Ok(*sp)
    };
    let strings_size: usize = argv.iter().chain(envp).map(|s| s.len() + 1).sum::<usize>() + execfn.len() + 1 + 64;
    if strings_size > (layout.stack_size / 2) as usize {
        return Err(ElfError::Unsupported("argv/envp too large for the 2 MiB stack".into()));
    }
    let execfn_p = push_bytes(mmu, &mut sp, &[execfn.as_bytes(), b"\0"].concat())?;
    let platform_p = push_bytes(mmu, &mut sp, b"aarch64\0")?;
    // The caller's AT_RANDOM bytes: fixed under --deterministic, host entropy otherwise.
    let random_p = push_bytes(mmu, &mut sp, &at_random)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    const HELLO: &[u8] = include_bytes!("../../tests/linux-elf/bin/hello.elf");
    const GUARDED: &[u8] = include_bytes!("../../tests/linux-elf/bin/guarded_memory.elf");
    const PIE: &[u8] = include_bytes!("../../tests/linux-elf/bin/pie.elf");
    const DYNMAIN: &[u8] = include_bytes!("../../tests/linux-elf/bin/dynmain.elf");

    fn page_list(p: &LoadPlan) -> Vec<(u64, bool)> {
        p.pages.iter().map(|(&a, &x)| (a, x)).collect()
    }

    #[test]
    fn plan_static_exec_keeps_its_own_addresses() {
        let layout = Layout::emulated();
        let p = plan(HELLO, layout.pie_base, &layout).unwrap();
        assert_eq!(p.base, 0);
        assert_eq!(p.entry, 0x21013c);
        assert_eq!(page_list(&p), vec![(0x200000, false), (0x210000, true)]);
        assert_eq!(p.span(), (0x200000, 0x211000));
        assert!(p.interp.is_none());
    }

    #[test]
    fn plan_counts_bss_pages() {
        let layout = Layout::emulated();
        let p = plan(GUARDED, layout.pie_base, &layout).unwrap();
        // the RW segment has p_filesz 0 and p_memsz 0x4008 at 0x220610: pages 0x220000..=0x224000
        let rw: Vec<u64> = p.pages.keys().copied().filter(|&a| a >= 0x220000).collect();
        assert_eq!(rw, vec![0x220000, 0x221000, 0x222000, 0x223000, 0x224000]);
        assert_eq!(p.span().1, 0x225000);
    }

    #[test]
    fn plan_static_pie_moves_to_the_requested_base() {
        let layout = Layout::emulated();
        let p = plan(PIE, layout.pie_base, &layout).unwrap();
        assert_eq!(p.base, layout.pie_base);
        assert_eq!(p.entry, layout.pie_base + 0x10208);
        assert_eq!(p.span().0, layout.pie_base);
    }

    #[test]
    fn plan_reports_the_interpreter() {
        let layout = Layout::emulated();
        let p = plan(DYNMAIN, layout.pie_base, &layout).unwrap();
        assert!(p.interp.is_some());
    }

    #[test]
    fn plan_rejects_malformed_input() {
        let layout = Layout::emulated();
        assert!(matches!(plan(b"nope", 0, &layout), Err(ElfError::NotElf)));
        assert!(plan(&HELLO[..100], 0, &layout).is_err());
    }

    #[test]
    fn load_at_still_maps_the_planned_pages() {
        let layout = Layout::emulated();
        let mut mmu = Memory::new();
        let image = load_at(HELLO, &mut mmu, layout.pie_base, &layout).unwrap();
        assert_eq!(image.entry, 0x21013c);
        assert_eq!(image.brk_start, 0x211000);
        let mut b = [0u8; 4];
        mmu.read_bytes(0x200000, &mut b).unwrap();
        assert_eq!(&b, b"\x7fELF");
    }

    /// Every `svc` in a fixture's executable segments is rewritten and none is left: an unrewritten `svc`
    /// would be a real host syscall once the pages run natively.
    #[cfg(feature = "nce")]
    #[test]
    fn rewriting_removes_every_svc_from_the_fixtures() {
        use ounce_nce::patch::{CONTEXT_AREA, Patcher};
        let is_svc = |w: u32| w & 0xFFE0_001F == 0xD400_0001;
        let layout = Layout::emulated();
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/linux-elf/bin");
        let mut checked = 0;
        for name in ["hello", "exitcode", "threads", "syscalls", "memory", "fault_signals"] {
            let bytes = std::fs::read(dir.join(format!("{name}.elf"))).unwrap();
            let plan = plan(&bytes, layout.pie_base, &layout).unwrap();
            let (lo, _) = plan.span();
            let ctx = lo - CONTEXT_AREA - 0x10_0000;
            let mut patcher = Patcher::new(ctx, 0x10_0000).unwrap();
            let mut svcs = 0usize;
            let mut rewritten = 0usize;
            for seg in plan.segs.iter().filter(|s| s.exec) {
                let data = &bytes[seg.offset as usize..(seg.offset + seg.filesz) as usize];
                let mut words: Vec<u32> = data
                    .chunks_exact(4)
                    .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
                    .collect();
                svcs += words.iter().filter(|&&w| is_svc(w)).count();
                let stats = patcher.rewrite(seg.vaddr, &mut words).unwrap();
                rewritten += stats.svc as usize;
                assert!(!words.iter().any(|&w| is_svc(w)), "{name}: an svc survived the rewrite");
            }
            assert_eq!(svcs, rewritten, "{name}: every svc site is counted");
            checked += svcs;
        }
        assert!(checked > 0, "the fixtures contain svc instructions");
    }

    #[cfg(feature = "nce")]
    #[test]
    fn load_native_refuses_a_dynamic_program() {
        let err = load_native(DYNMAIN).err().unwrap();
        assert!(err.to_string().contains("PT_INTERP"), "{err}");
    }

    /// Only a Linux AArch64 host can reserve the image's own addresses: this proves guest address ==
    /// host address by reading the bytes back through the host pointer.
    #[cfg(all(feature = "nce", target_arch = "aarch64", target_os = "linux"))]
    #[test]
    fn load_native_places_segments_at_their_own_addresses() {
        let _guard = crate::linux::native::native_window_lock();
        let p = load_native(HELLO).unwrap();
        assert_eq!(p.image.entry, 0x21013c);
        let arena = p.memory.arena().expect("native memory has an arena");
        let mut b = [0u8; 4];
        arena.read(0x200000, &mut b).unwrap();
        assert_eq!(&b, b"\x7fELF");
        // the window covers patch area, image, brk room, mmap area and stack
        assert_eq!(arena.base(), p.ctx_va);
        assert_eq!(arena.base() + arena.size(), p.layout.stack_top);
        drop(p);
        let p = load_native(GUARDED).unwrap();
        let mut bss = [0xffu8; 16];
        p.memory.arena().unwrap().read(0x220610, &mut bss).unwrap();
        assert_eq!(bss, [0u8; 16], "bss is zero");
    }

    /// A second load of the same fixed addresses must fail cleanly while the first window is alive.
    #[cfg(all(feature = "nce", target_arch = "aarch64", target_os = "linux"))]
    #[test]
    fn load_native_refuses_an_address_that_is_taken() {
        let _guard = crate::linux::native::native_window_lock();
        let first = load_native(HELLO).unwrap();
        let err = load_native(HELLO).err().unwrap();
        assert!(err.to_string().contains("cannot be placed"), "{err}");
        drop(first);
    }
}
