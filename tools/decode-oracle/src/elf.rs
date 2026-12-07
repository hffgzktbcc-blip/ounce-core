//! Minimal ELF64 little-endian reader: the 32-bit words of every executable PT_LOAD segment.

fn u16le(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?))
}
fn u32le(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}
fn u64le(b: &[u8], o: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(o..o + 8)?.try_into().ok()?))
}

/// Words are taken from file bytes of PF_X segments, so literal pools inside code are included.
pub fn exec_words(b: &[u8]) -> Result<Vec<u32>, String> {
    let bad = || "truncated or malformed ELF".to_string();
    if b.get(0..4) != Some(b"\x7fELF") || b.get(4) != Some(&2) || b.get(5) != Some(&1) {
        return Err("not an ELF64 little-endian file".into());
    }
    if u16le(b, 18).ok_or_else(bad)? != 183 {
        return Err("not an AArch64 ELF (e_machine != 183)".into());
    }
    let phoff = u64le(b, 32).ok_or_else(bad)? as usize;
    let phentsize = u16le(b, 54).ok_or_else(bad)? as usize;
    let phnum = u16le(b, 56).ok_or_else(bad)? as usize;
    let mut words = Vec::new();
    for i in 0..phnum {
        let ph = phoff + i * phentsize;
        let (ptype, flags) = (u32le(b, ph).ok_or_else(bad)?, u32le(b, ph + 4).ok_or_else(bad)?);
        if ptype != 1 || flags & 1 == 0 {
            continue;
        }
        let off = u64le(b, ph + 8).ok_or_else(bad)? as usize;
        let filesz = u64le(b, ph + 32).ok_or_else(bad)? as usize;
        let seg = b.get(off..off.checked_add(filesz).ok_or_else(bad)?).ok_or_else(bad)?;
        words.extend(seg.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)));
    }
    Ok(words)
}
