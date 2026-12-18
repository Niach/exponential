//! #EDE-327 (review V5): what the compositor reads of an ELF file: its
//! libraries (`DT_NEEDED`), whether it is a position-independent
//! executable bound at load (PIE, full RELRO), and its read-only-after-
//! relocation range (`PT_GNU_RELRO`), whose pages must stay read-only in a
//! trusted process. 64-bit little-endian only (x86_64, aarch64); anything
//! else is an error, and an error never makes a process trusted.

/// What [`parse`] read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Elf {
    /// `DT_NEEDED`, in order.
    pub needed: Vec<String>,
    /// `ET_DYN`: position-independent, loaded at a random address (a PIE
    /// executable, or the dynamic loader itself, which the tests run).
    pub pie: bool,
    /// `DF_BIND_NOW` or `DF_1_NOW`: every symbol bound before `main`, so
    /// the whole GOT lies in the RELRO range.
    pub bind_now: bool,
    /// `PT_GNU_RELRO`: (vaddr, memsz).
    pub relro: Option<(u64, u64)>,
    /// The lowest `PT_LOAD`'s vaddr, page-aligned down (the load bias's
    /// reference: the mapping at file offset 0 starts there plus the bias).
    pub first_load: u64,
}

impl Elf {
    /// Built PIE with full RELRO (`-z relro -z now`), as Rust's release
    /// builds are by default and the CLI's release check asserts.
    pub fn hardened(&self) -> Result<(), String> {
        let mut missing = Vec::new();
        if !self.pie {
            missing.push("PIE");
        }
        if self.relro.is_none() {
            missing.push("RELRO");
        }
        if !self.bind_now {
            missing.push("BIND_NOW");
        }
        if missing.is_empty() { Ok(()) } else { Err(format!("its binary is not linked with {}", missing.join(", "))) }
    }
}

const PT_LOAD: u32 = 1;
const PT_DYNAMIC: u32 = 2;
const PT_GNU_RELRO: u32 = 0x6474_e552;
const DT_NEEDED: u64 = 1;
const DT_STRTAB: u64 = 5;
const DT_FLAGS: u64 = 30;
const DT_FLAGS_1: u64 = 0x6fff_fffb;
const DF_BIND_NOW: u64 = 0x8;
const DF_1_NOW: u64 = 0x1;

/// Reads `bytes` (the whole file for [`Elf::needed`] and the flags; the
/// first page or so is enough for [`relro_of`]).
pub fn parse(bytes: &[u8]) -> Result<Elf, String> {
    let u16_at = |o: usize| bytes.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let u64_at = |o: usize| bytes.get(o..o + 8).map(|b| u64::from_le_bytes(b.try_into().unwrap()));
    let u32_at = |o: usize| bytes.get(o..o + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()));
    if bytes.get(..6) != Some(&[0x7f, b'E', b'L', b'F', 2, 1][..]) {
        return Err("not a 64-bit little-endian ELF file".into());
    }
    let bad = || "a malformed ELF file".to_string();
    let kind = u16_at(0x10).ok_or_else(bad)?;
    let phoff = u64_at(0x20).ok_or_else(bad)? as usize;
    let phentsize = u16_at(0x36).ok_or_else(bad)? as usize;
    let phnum = u16_at(0x38).ok_or_else(bad)? as usize;
    let mut elf = Elf::default();
    let mut loads = Vec::new();
    let mut dynamic = None;
    for i in 0..phnum.min(256) {
        let at = phoff + i * phentsize;
        let ptype = u32_at(at).ok_or_else(bad)?;
        let offset = u64_at(at + 8).ok_or_else(bad)?;
        let vaddr = u64_at(at + 16).ok_or_else(bad)?;
        let filesz = u64_at(at + 32).ok_or_else(bad)?;
        let memsz = u64_at(at + 40).ok_or_else(bad)?;
        match ptype {
            PT_LOAD => loads.push((vaddr, offset, filesz)),
            PT_DYNAMIC => dynamic = Some((offset as usize, filesz as usize)),
            PT_GNU_RELRO => elf.relro = Some((vaddr, memsz)),
            _ => {}
        }
    }
    elf.first_load = loads.iter().map(|(v, _, _)| *v).min().unwrap_or(0) & !0xfff;
    elf.pie = kind == 3;
    let Some((dyn_off, dyn_size)) = dynamic else { return Ok(elf) };
    if bytes.len() < dyn_off + dyn_size {
        // Only the headers were read: what the dynamic section says is unknown.
        return Ok(elf);
    }
    let mut strtab = None;
    let mut wanted = Vec::new();
    for i in 0..dyn_size / 16 {
        let tag = u64_at(dyn_off + i * 16).ok_or_else(bad)?;
        let val = u64_at(dyn_off + i * 16 + 8).ok_or_else(bad)?;
        match tag {
            0 => break,
            DT_NEEDED => wanted.push(val as usize),
            DT_STRTAB => strtab = Some(val),
            DT_FLAGS if val & DF_BIND_NOW != 0 => elf.bind_now = true,
            DT_FLAGS_1 if val & DF_1_NOW != 0 => elf.bind_now = true,
            _ => {}
        }
    }
    if wanted.is_empty() {
        return Ok(elf);
    }
    let strtab = strtab.ok_or_else(bad)?;
    let base = loads.iter().find(|(v, _, s)| strtab >= *v && strtab < v + s).map(|(v, o, _)| (strtab - v + o) as usize).ok_or_else(bad)?;
    for off in wanted {
        let start = base + off;
        let end = bytes.get(start..).and_then(|b| b.iter().position(|c| *c == 0)).ok_or_else(bad)?;
        elf.needed.push(String::from_utf8_lossy(&bytes[start..start + end]).into_owned());
    }
    Ok(elf)
}

/// The RELRO range and first load of the file at `path`, from its first
/// 64 KiB (the program headers are near the start).
pub fn relro_of(path: &std::path::Path) -> Result<(Option<(u64, u64)>, u64), String> {
    use std::io::Read;
    let mut head = Vec::with_capacity(65536);
    std::fs::File::open(path).and_then(|f| f.take(65536).read_to_end(&mut head)).map_err(|e| format!("{}: {e}", path.display()))?;
    let elf = parse(&head)?;
    Ok((elf.relro, elf.first_load))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_test_binary_is_pie_with_full_relro() {
        let me = std::fs::read("/proc/self/exe").unwrap();
        let elf = parse(&me).unwrap();
        assert!(elf.needed.iter().any(|n| n.starts_with("libc.so")), "{:?}", elf.needed);
        assert_eq!(elf.hardened(), Ok(()), "{elf:?}");
        let (relro, first) = relro_of(std::path::Path::new("/proc/self/exe")).unwrap();
        assert_eq!((relro, first), (elf.relro, elf.first_load));
        assert!(parse(b"#!/bin/sh\n").is_err());
    }

    #[test]
    fn what_is_missing_is_named() {
        let elf = Elf { pie: false, relro: Some((0, 0)), bind_now: false, ..Elf::default() };
        assert_eq!(elf.hardened(), Err("its binary is not linked with PIE, BIND_NOW".into()));
    }
}
