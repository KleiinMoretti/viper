//! Generic build resolution: infer hooks, game RVAs, optional IAT slots, native command handlers,
//! struct field offsets, vtable targets, and prologue trampolines from any compatible x86-64 PE
//! executable, with a fast path for known builds and optional external TOML build profiles.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use viper_layout::{
    game as g, subsystem, Build, FieldOff, GameTable, Hook, HookKind, Image, Site, Sym, ALL_FIELD_OFFS, ALL_SYMS, GAME_TABLE_MAGIC,
    GAME_TABLE_VERSION, OPT_IMPORTS, OPT_IMPORT_COUNT, SECTION_NAME,
};

use crate::pe::{dir, fail, Error, Pe, Result};

/// Read-only `viper_layout::Image` backed by a parsed PE file.
pub struct PeImage<'a> {
    pub pe: &'a Pe,
    pub bytes: &'a [u8],
}

impl Image for PeImage<'_> {
    fn read(&self, rva: u32, len: usize) -> Option<&[u8]> {
        self.pe.bytes(self.bytes, rva, len).ok()
    }
}

// =================================================================================================
// 1. PE section & directory geometry
// =================================================================================================

/// Executable code bounds `[code_start, code_end)` from PE section headers (skipping `.viper`).
pub fn code_bounds(pe: &Pe) -> Result<(u32, u32)> {
    let mut start = u32::MAX;
    let mut end = 0u32;
    for s in &pe.sections {
        if s.name == SECTION_NAME {
            continue;
        }
        // IMAGE_SCN_MEM_EXECUTE (0x2000_0000)
        if (s.characteristics & 0x2000_0000) != 0 {
            let s_end = s.virtual_address.saturating_add(s.virtual_size.max(s.raw_size));
            start = start.min(s.virtual_address);
            end = end.max(s_end);
        }
    }
    if start >= end {
        return fail("executable has no code section");
    }
    Ok((start, end))
}

/// Exception table `(rva, entry_count)` from the PE `EXCEPTION` data directory.
pub fn pdata_bounds(pe: &Pe, exe: &[u8]) -> Result<(u32, u32)> {
    let (rva, size) = pe.dir(exe, dir::EXCEPTION)?;
    Ok((rva, size / 12))
}

// =================================================================================================
// 2. Optional import resolution by (dll, name)
// =================================================================================================

/// Resolves every [`OptImp`] by `(dll, function)` against the executable's PE import table.
/// Unimported functions stay `0` (graceful degradation).
pub fn resolve_optional_imports(pe: &Pe, exe: &[u8]) -> Result<[u32; OPT_IMPORT_COUNT]> {
    let all = pe.imports(exe)?;
    let mut out = [0u32; OPT_IMPORT_COUNT];
    for (i, &(dll, func)) in OPT_IMPORTS.iter().enumerate() {
        let mut hits = all
            .iter()
            .filter(|(d, n, _)| d.eq_ignore_ascii_case(dll) && n == func)
            .map(|(_, _, rva)| *rva);
        if let Some(first) = hits.next() {
            if hits.next().is_none() {
                out[i] = first;
            }
        }
    }
    Ok(out)
}

// =================================================================================================
// 3. Native command indexing & crossmap
// =================================================================================================

/// Optional mapping from canonical 64-bit native hashes to rotated hashes on a newer build.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NativeCrossmap {
    pub map: BTreeMap<u64, u64>,
}

impl NativeCrossmap {
    pub fn insert(&mut self, canonical: u64, build_hash: u64) {
        self.map.insert(canonical, build_hash);
    }

    /// Translates `canonical` through the crossmap, returning `canonical` unchanged if unmapped.
    pub fn translate(&self, canonical: u64) -> u64 {
        self.map.get(&canonical).copied().unwrap_or(canonical)
    }

    /// Parses a crossmap from hex `"0x..." = "0x..."` string pairs.
    pub fn from_hex_map(entries: &BTreeMap<String, String>) -> Result<Self> {
        let mut out = Self::default();
        for (k, v) in entries {
            let ck = parse_hex_u64(k)?;
            let cv = parse_hex_u64(v)?;
            out.insert(ck, cv);
        }
        Ok(out)
    }
}

fn parse_hex_u64(s: &str) -> Result<u64> {
    let trimmed = s.trim();
    let hex = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    u64::from_str_radix(hex, 16).map_err(|_| Error(format!("invalid 64-bit hex hash `{s}`")))
}

/// Indexes all native script command handlers `(hash, handler_rva)` in `exe` using the PE's own
/// `.pdata` directory and executable code bounds.
pub fn index_native_handlers(pe: &Pe, exe: &[u8]) -> Result<Vec<(u64, u32)>> {
    let (_code_start, code_end) = code_bounds(pe)?;
    let (pdata_rva, pdata_entries) = pdata_bounds(pe, exe)?;
    if pdata_rva == 0 || pdata_entries == 0 {
        return Ok(Vec::new());
    }
    let img = PeImage { pe, bytes: exe };
    Ok(viper_rt::command::index_handlers(&img, pdata_rva, pdata_entries, code_end))
}

/// Looks up `canonical_hash` in a sorted native `index`, translating via `crossmap` if present.
pub fn resolve_native_rva(canonical_hash: u64, index: &[(u64, u32)], crossmap: Option<&NativeCrossmap>) -> Option<u32> {
    let target = crossmap.map_or(canonical_hash, |cm| cm.translate(canonical_hash));
    index.binary_search_by_key(&target, |e| e.0).ok().map(|i| index[i].1)
}

// =================================================================================================
// 4. Masked byte-pattern (AOB) scanner
// =================================================================================================

/// A masked byte pattern: `Some(b)` matches exact byte `b`, `None` is a wildcard (`??`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pattern {
    pub bytes: Vec<Option<u8>>,
}

impl Pattern {
    /// Parses an IDA-style pattern string, e.g. `"48 8B 05 ?? ?? ?? ?? C3"`.
    pub fn parse(spec: &str) -> Result<Self> {
        let mut bytes = Vec::new();
        for tok in spec.split_whitespace() {
            if tok == "?" || tok == "??" {
                bytes.push(None);
            } else {
                let b = u8::from_str_radix(tok, 16).map_err(|_| Error(format!("invalid pattern token `{tok}`")))?;
                bytes.push(Some(b));
            }
        }
        if bytes.is_empty() || bytes.iter().all(Option::is_none) {
            return fail("pattern must contain at least one fixed byte");
        }
        Ok(Self { bytes })
    }

    /// Builds a pattern from exact bytes with the given `(offset, len)` ranges masked as wildcards.
    pub fn from_bytes_with_wildcards(raw: &[u8], wildcards: &[(usize, usize)]) -> Self {
        let mut bytes: Vec<Option<u8>> = raw.iter().copied().map(Some).collect();
        for &(off, len) in wildcards {
            for slot in bytes.iter_mut().skip(off).take(len) {
                *slot = None;
            }
        }
        Self { bytes }
    }

    /// Finds every match offset inside `haystack`.
    pub fn find_all_in(&self, haystack: &[u8]) -> Vec<usize> {
        let pat = &self.bytes;
        if pat.is_empty() || pat.len() > haystack.len() {
            return Vec::new();
        }
        // Anchor on the first fixed byte for fast scanning.
        let Some((anchor_idx, Some(anchor_byte))) = pat.iter().copied().enumerate().find(|(_, b)| b.is_some()) else {
            return Vec::new();
        };
        let mut hits = Vec::new();
        let max_start = haystack.len() - pat.len();
        let mut pos = 0usize;
        while pos <= max_start {
            let search = &haystack[pos + anchor_idx..=max_start + anchor_idx];
            let Some(rel) = search.iter().position(|&b| b == anchor_byte) else {
                break;
            };
            let start = pos + rel;
            let matched = pat
                .iter()
                .enumerate()
                .all(|(i, want)| want.is_none_or(|b| haystack[start + i] == b));
            if matched {
                hits.push(start);
            }
            pos = start + 1;
        }
        hits
    }
}

/// Result of scanning executable sections for a [`Pattern`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScanResult {
    Unique(u32),
    NotFound,
    Ambiguous(Vec<u32>),
}

/// Scans all executable sections of `pe` (skipping `.viper`) for `pattern`.
pub fn scan_pattern(pe: &Pe, exe: &[u8], pattern: &Pattern) -> ScanResult {
    let mut matches = Vec::new();
    for s in &pe.sections {
        if s.name == SECTION_NAME || (s.characteristics & 0x2000_0000) == 0 {
            continue;
        }
        let raw_start = s.raw_offset as usize;
        let raw_len = s.raw_size.min(s.virtual_size.max(s.raw_size)) as usize;
        let Some(slice) = exe.get(raw_start..raw_start.saturating_add(raw_len).min(exe.len())) else {
            continue;
        };
        for off in pattern.find_all_in(slice) {
            matches.push(s.virtual_address + off as u32);
        }
    }
    match matches.as_slice() {
        [] => ScanResult::NotFound,
        [one] => ScanResult::Unique(*one),
        _ => ScanResult::Ambiguous(matches),
    }
}

// =================================================================================================
// 5. RIP-relative operand, branch target, struct displacement, and vtable extraction
// =================================================================================================

/// Extracts a RIP-relative target RVA from an instruction at `match_rva + instr_off` whose signed
/// 32-bit displacement sits at `match_rva + disp_off` and whose total byte length is `instr_len`.
pub fn extract_rip_rel32(pe: &Pe, exe: &[u8], match_rva: u32, instr_off: usize, disp_off: usize, instr_len: usize) -> Result<u32> {
    let b = pe.bytes(exe, match_rva + disp_off as u32, 4)?;
    let disp = i32::from_le_bytes(b.try_into().unwrap()) as i64;
    let next_rip = match_rva as i64 + instr_off as i64 + instr_len as i64;
    u32::try_from(next_rip + disp).map_err(|_| Error(format!("RIP-relative target out of u32 range at {match_rva:#x}")))
}

/// Extracts the target RVA of a `call rel32` (`E8`) or `jmp rel32` (`E9`) at `match_rva + instr_off`.
pub fn extract_branch_target(pe: &Pe, exe: &[u8], match_rva: u32, instr_off: usize) -> Result<u32> {
    let b = pe.bytes(exe, match_rva + instr_off as u32, 5)?;
    if !matches!(b[0], 0xE8 | 0xE9) {
        return fail(format!("expected E8/E9 branch at {:#x}, found {:#04x}", match_rva + instr_off as u32, b[0]));
    }
    let disp = i32::from_le_bytes(b[1..5].try_into().unwrap()) as i64;
    let next_rip = match_rva as i64 + instr_off as i64 + 5;
    u32::try_from(next_rip + disp).map_err(|_| Error(format!("branch target out of u32 range at {match_rva:#x}")))
}

/// Extracts an unsigned 32-bit struct displacement at `match_rva + disp_off`.
pub fn extract_disp32(pe: &Pe, exe: &[u8], match_rva: u32, disp_off: usize) -> Result<u32> {
    let b = pe.bytes(exe, match_rva + disp_off as u32, 4)?;
    Ok(u32::from_le_bytes(b.try_into().unwrap()))
}

/// Extracts an unsigned 8-bit struct displacement at `match_rva + disp_off`.
pub fn extract_disp8(pe: &Pe, exe: &[u8], match_rva: u32, disp_off: usize) -> Result<u32> {
    let b = pe.bytes(exe, match_rva + disp_off as u32, 1)?;
    Ok(b[0] as u32)
}

/// Reads the target function RVA stored in `vtable_rva + slot_byte_offset`.
pub fn resolve_vtable_target(pe: &Pe, exe: &[u8], vtable_rva: u32, slot_byte_offset: u32) -> Result<u32> {
    let b = pe.bytes(exe, vtable_rva + slot_byte_offset, 8)?;
    let ptr = u64::from_le_bytes(b.try_into().unwrap());
    let rva = ptr
        .checked_sub(pe.image_base)
        .ok_or_else(|| Error(format!("vtable slot {vtable_rva:#x}+{slot_byte_offset:#x} holds {ptr:#x} below image base")))?;
    u32::try_from(rva).map_err(|_| Error(format!("vtable target RVA out of range: {rva:#x}")))
}

/// Searches `vtable_rva` (up to `max_slots` entries) for `target_rva`, returning its byte offset.
pub fn find_vtable_slot_by_target(pe: &Pe, exe: &[u8], vtable_rva: u32, max_slots: usize, target_rva: u32) -> Option<u32> {
    let want = pe.image_base.checked_add(target_rva as u64)?;
    for idx in 0..max_slots {
        let off = (idx * 8) as u32;
        let b = pe.bytes(exe, vtable_rva + off, 8).ok()?;
        if u64::from_le_bytes(b.try_into().ok()?) == want {
            return Some(off);
        }
    }
    None
}

// =================================================================================================
// 6. x86-64 prologue instruction length decoder & trampoline relocator
// =================================================================================================

/// Decoded x86-64 instruction metadata needed for safe prologue detouring & relocation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecodedInsn {
    pub len: usize,
    /// Offset of a RIP-relative `disp32` operand (ModRM `mod==0 && rm==5`) or `E8`/`E9` `rel32`,
    /// if this instruction is PC-relative and must be adjusted when copied to a trampoline.
    pub rip_disp_off: Option<usize>,
}

/// Decodes the length and optional PC-relative `disp32` offset of one x86-64 instruction at `code[0..]`.
/// Supports standard function prologue instructions: prefixes, REX, `push`/`pop`, `mov`, `lea`,
/// `sub`/`add`/`cmp`/`xor`/`and`/`or`/`test`, `nop`, `call`/`jmp rel32`, `movsxd`, `movzx`/`movsx`.
pub fn decode_insn(code: &[u8]) -> Result<DecodedInsn> {
    if code.is_empty() {
        return fail("empty instruction stream");
    }
    let mut i = 0usize;
    let mut operand_size_16 = false;
    let mut rex = 0u8;

    // Legacy prefixes
    while i < code.len() {
        match code[i] {
            0xF0 | 0xF2 | 0xF3 | 0x2E | 0x36 | 0x3E | 0x26 | 0x64 | 0x65 | 0x67 => i += 1,
            0x66 => {
                operand_size_16 = true;
                i += 1;
            }
            _ => break,
        }
    }
    // REX prefix
    if i < code.len() && (0x40..=0x4F).contains(&code[i]) {
        rex = code[i];
        i += 1;
    }
    let rex_w = (rex & 0x08) != 0;
    let op = *code.get(i).ok_or_else(|| Error("truncated opcode".into()))?;
    i += 1;

    // Helper: decode ModRM (+ optional SIB + disp8/disp32). Returns `(bytes_consumed, rip_disp_off)`.
    let decode_modrm = |at: usize| -> Result<(usize, Option<usize>)> {
        let modrm = *code.get(at).ok_or_else(|| Error("truncated ModRM".into()))?;
        let md = modrm >> 6;
        let rm = modrm & 7;
        let mut p = at + 1;
        let mut rip_off = None;
        if md != 3 && rm == 4 {
            // SIB byte
            let sib = *code.get(p).ok_or_else(|| Error("truncated SIB".into()))?;
            p += 1;
            let base = sib & 7;
            if md == 0 && base == 5 {
                p += 4;
            }
        } else if md == 0 && rm == 5 {
            rip_off = Some(p);
            p += 4;
        }
        match md {
            1 => p += 1,
            2 => p += 4,
            _ => {}
        }
        if p > code.len() {
            return fail("truncated ModRM displacement");
        }
        Ok((p - at, rip_off))
    };

    let imm32_or_16 = if operand_size_16 && !rex_w { 2 } else { 4 };
    let mut rip_disp_off = None;

    match op {
        // 1-byte register push/pop, nop, ret, int3
        0x50..=0x5F | 0x90 | 0xC3 | 0xCC => {}
        // mov r64/r32, imm64/imm32
        0xB8..=0xBF => i += if rex_w { 8 } else { imm32_or_16 },
        // mov r8, imm8
        0xB0..=0xB7 => i += 1,
        // call rel32 / jmp rel32
        0xE8 | 0xE9 => {
            rip_disp_off = Some(i);
            i += 4;
        }
        // short jmp / jcc rel8
        0xEB | 0x70..=0x7F => i += 1,
        // ALU r/m, r and r, r/m; mov r/m, r; mov r, r/m; lea; test r/m, r; movsxd
        0x00..=0x03 | 0x08..=0x0B | 0x10..=0x13 | 0x18..=0x1B | 0x20..=0x23 | 0x28..=0x2B | 0x30..=0x33 | 0x38..=0x3B | 0x63 | 0x84..=0x8B | 0x8D => {
            let (n, r) = decode_modrm(i)?;
            i += n;
            rip_disp_off = r;
        }
        // Group 1 r/m, imm8 (0x80, 0x83) or imm32 (0x81)
        0x80 | 0x83 => {
            let (n, r) = decode_modrm(i)?;
            i += n + 1;
            rip_disp_off = r;
        }
        0x81 => {
            let (n, r) = decode_modrm(i)?;
            i += n + imm32_or_16;
            rip_disp_off = r;
        }
        // mov r/m8, imm8 (C6) / mov r/m32/64, imm32 (C7)
        0xC6 => {
            let (n, r) = decode_modrm(i)?;
            i += n + 1;
            rip_disp_off = r;
        }
        0xC7 => {
            let (n, r) = decode_modrm(i)?;
            i += n + imm32_or_16;
            rip_disp_off = r;
        }
        // Group 2 shifts by imm8 (C0, C1)
        0xC0 | 0xC1 => {
            let (n, r) = decode_modrm(i)?;
            i += n + 1;
            rip_disp_off = r;
        }
        // Group 3 (F6/F7: test has imm8/imm32, others don't)
        0xF6 | 0xF7 => {
            let reg = (*code.get(i).ok_or_else(|| Error("truncated F6/F7 ModRM".into()))? >> 3) & 7;
            let (n, r) = decode_modrm(i)?;
            i += n;
            if reg <= 1 {
                i += if op == 0xF6 { 1 } else { imm32_or_16 };
            }
            rip_disp_off = r;
        }
        // Group 5 (FF: inc/dec/call/jmp/push r/m)
        0xFF => {
            let (n, r) = decode_modrm(i)?;
            i += n;
            rip_disp_off = r;
        }
        // Two-byte 0x0F opcodes
        0x0F => {
            let op2 = *code.get(i).ok_or_else(|| Error("truncated 0F opcode".into()))?;
            i += 1;
            match op2 {
                // jcc rel32
                0x80..=0x8F => {
                    rip_disp_off = Some(i);
                    i += 4;
                }
                // movzx/movsx, cmovcc, imul, nop r/m, SSE movaps/movups/movdqa/movdqu/movss/movsd
                0x10..=0x11 | 0x1F | 0x28..=0x29 | 0x40..=0x4F | 0x6F | 0x7F | 0xAF | 0xB6..=0xB7 | 0xBE..=0xBF => {
                    let (n, r) = decode_modrm(i)?;
                    i += n;
                    rip_disp_off = r;
                }
                _ => return fail(format!("unsupported 0F {op2:#04x} opcode in prologue")),
            }
        }
        _ => return fail(format!("unsupported opcode {op:#04x} in prologue")),
    }
    if i > code.len() {
        return fail("instruction extends past available bytes");
    }
    Ok(DecodedInsn { len: i, rip_disp_off })
}

/// Computes the minimum whole-instruction byte length `>= min_len` at the start of `code`.
pub fn infer_prologue_len(code: &[u8], min_len: usize) -> Result<u8> {
    let mut total = 0usize;
    while total < min_len {
        let d = decode_insn(&code[total..])?;
        total += d.len;
    }
    u8::try_from(total).map_err(|_| Error("prologue length overflow".into()))
}

/// Builds a relocated prologue trampoline at `tramp_rva` for the function at `site_rva`: copies
/// `prologue_len` bytes, adjusts any RIP-relative `disp32` / `E8`/`E9` targets for the new
/// `tramp_rva`, and appends `jmp rel32` back to `site_rva + prologue_len`.
pub fn build_trampoline(code: &[u8], site_rva: u32, prologue_len: usize, tramp_rva: u32) -> Result<Vec<u8>> {
    if code.len() < prologue_len || prologue_len < 5 {
        return fail("invalid prologue length for trampoline");
    }
    let mut tramp = code[..prologue_len].to_vec();
    let mut off = 0usize;
    while off < prologue_len {
        let d = decode_insn(&code[off..prologue_len])?;
        if let Some(disp_rel) = d.rip_disp_off {
            let abs_disp_off = off + disp_rel;
            let old_disp = i32::from_le_bytes(tramp[abs_disp_off..abs_disp_off + 4].try_into().unwrap()) as i64;
            let old_next_rip = site_rva as i64 + (off + d.len) as i64;
            let target = old_next_rip + old_disp;
            let new_next_rip = tramp_rva as i64 + (off + d.len) as i64;
            let new_disp = i32::try_from(target - new_next_rip)
                .map_err(|_| Error(format!("relocated RIP-relative operand at {site_rva:#x}+{off:#x} out of rel32 range")))?;
            tramp[abs_disp_off..abs_disp_off + 4].copy_from_slice(&new_disp.to_le_bytes());
        }
        off += d.len;
    }
    let back = (site_rva as i64 + prologue_len as i64) - (tramp_rva as i64 + prologue_len as i64 + 5);
    tramp.push(0xE9);
    tramp.extend_from_slice(
        &i32::try_from(back)
            .map_err(|_| Error("the trampoline is out of rel32 range".into()))?
            .to_le_bytes(),
    );
    Ok(tramp)
}

// =================================================================================================
// 7. External Build Profile (TOML)
// =================================================================================================

/// External per-build offset & crossmap manifest that `viper-patch` can load without recompiling.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct BuildProfile {
    pub name: String,
    pub timestamp: u32,
    pub size_of_image: u32,
    pub preferred_base: u64,
    #[serde(default)]
    pub input_dispatch_rva: Option<u32>,
    #[serde(default)]
    pub input_dispatch_prologue_len: Option<u8>,
    #[serde(default)]
    pub early_dispatch_rva: Option<u32>,
    #[serde(default)]
    pub syms: BTreeMap<String, u32>,
    #[serde(default)]
    pub field_offsets: BTreeMap<String, u32>,
    #[serde(default)]
    pub native_crossmap: BTreeMap<String, String>,
}

impl BuildProfile {
    pub fn from_toml(text: &str) -> Result<Self> {
        toml::from_str(text).map_err(|e| Error(format!("invalid build profile TOML: {e}")))
    }

    pub fn to_toml(&self) -> Result<String> {
        toml::to_string_pretty(self).map_err(|e| Error(format!("failed to serialize build profile: {e}")))
    }

    /// Creates a [`BuildProfile`] capturing all golden values of `game::SUPPORTED`.
    pub fn for_supported() -> Self {
        let mut syms = BTreeMap::new();
        for &s in ALL_SYMS {
            syms.insert(s.name().into(), s.supported_rva());
        }
        let mut field_offsets = BTreeMap::new();
        for &f in ALL_FIELD_OFFS {
            field_offsets.insert(f.name().into(), f.supported_offset());
        }
        Self {
            name: g::SUPPORTED.name.into(),
            timestamp: g::TIMESTAMP,
            size_of_image: g::SIZE_OF_IMAGE,
            preferred_base: g::PREFERRED_BASE,
            input_dispatch_rva: Some(g::INPUT_DISPATCH.site.rva),
            input_dispatch_prologue_len: match g::INPUT_DISPATCH.kind {
                HookKind::Prologue { len } => Some(len),
                HookKind::Branch => None,
            },
            early_dispatch_rva: Some(g::EARLY_DISPATCH.site.rva),
            syms,
            field_offsets,
            native_crossmap: BTreeMap::new(),
        }
    }

    /// Applies overrides from this profile onto `table`.
    pub fn apply_to_table(&self, table: &mut GameTable) -> Result<()> {
        for (name, &rva) in &self.syms {
            if let Some(sym) = Sym::from_name(name) {
                table.syms[sym as usize] = rva;
            }
        }
        for (name, &off) in &self.field_offsets {
            if let Some(field) = FieldOff::from_name(name) {
                table.field_offsets[field as usize] = off;
            }
        }
        Ok(())
    }

    pub fn crossmap(&self) -> Result<NativeCrossmap> {
        NativeCrossmap::from_hex_map(&self.native_crossmap)
    }
}

// =================================================================================================
// 8. Declarative pattern inference rules & unified resolve_build
// =================================================================================================

/// What to extract once a pattern matches uniquely at `match_rva`.
#[derive(Debug, Clone, Copy)]
pub enum Extract {
    /// Record `match_rva` itself into `Sym`.
    MatchRva(Sym),
    /// Extract RIP-relative target RVA into `Sym`.
    RipRel32 {
        sym: Sym,
        instr_off: usize,
        disp_off: usize,
        instr_len: usize,
    },
    /// Extract `E8`/`E9 rel32` branch target RVA into `Sym`.
    BranchTarget { sym: Sym, instr_off: usize },
    /// Extract `u32` struct displacement into `FieldOff`.
    Disp32 { field: FieldOff, disp_off: usize },
    /// Extract `u8` struct displacement into `FieldOff`.
    Disp8 { field: FieldOff, disp_off: usize },
    /// Follow a `call rel32` at `call_off`, add `inner_off`, and read `u32` displacement into `FieldOff`.
    CallDisp32 {
        field: FieldOff,
        call_off: usize,
        inner_off: usize,
        disp_off: usize,
    },
}

/// One masked byte-pattern rule targeting a subsystem.
#[derive(Debug, Clone)]
pub struct PatternRule {
    pub name: &'static str,
    pub subsystem: u32,
    pub pattern: Pattern,
    pub extracts: Vec<Extract>,
}

/// Default pattern rules derived from VIper's verified instruction shapes (all short <= 24-byte
/// signatures with RIP-relative displacements and immediates wildcarded).
pub fn default_pattern_rules() -> Vec<PatternRule> {
    vec![
        // Core input hook: Cheat_ProcessPadInput
        PatternRule {
            name: "CHEAT_PROCESS_PAD_INPUT",
            subsystem: subsystem::CORE,
            pattern: Pattern::from_bytes_with_wildcards(g::CHEAT_PROCESS_PAD_INPUT.bytes, &[(9, 4), (19, 4)]),
            extracts: vec![Extract::MatchRva(Sym::CHEAT_PROCESS_PAD_INPUT)],
        },
        // Early UI hook: ScaleformStore_CreateStreamedMovie -> call GFxLoaderImpl_CreateMovieByUrl
        PatternRule {
            name: "STREAMED_MOVIE_CREATE_CALL",
            subsystem: subsystem::UI,
            pattern: Pattern::from_bytes_with_wildcards(g::STREAMED_MOVIE_CREATE_CALL.bytes, &[(1, 4)]),
            extracts: vec![
                Extract::MatchRva(Sym::STREAMED_MOVIE_CREATE_CALL),
                Extract::BranchTarget {
                    sym: Sym::GFX_CREATE_MOVIE,
                    instr_off: 0,
                },
            ],
        },
        // Keyboard state & active buffer index
        PatternRule {
            name: "KEYBOARD_STATE_READ",
            subsystem: subsystem::CORE,
            pattern: Pattern::from_bytes_with_wildcards(g::KEYBOARD_STATE_READ.bytes, &[(2, 4), (9, 4)]),
            extracts: vec![
                Extract::RipRel32 {
                    sym: Sym::KEYBOARD_CURRENT,
                    instr_off: 0,
                    disp_off: 2,
                    instr_len: 6,
                },
                Extract::RipRel32 {
                    sym: Sym::KEYBOARD_STATE,
                    instr_off: 6,
                    disp_off: 9,
                    instr_len: 7,
                },
            ],
        },
        // Local player ped
        PatternRule {
            name: "FIND_PLAYER_PED",
            subsystem: subsystem::ENTITIES,
            pattern: Pattern::from_bytes_with_wildcards(g::FIND_PLAYER_PED.bytes, &[(7, 4)]),
            extracts: vec![
                Extract::MatchRva(Sym::FIND_PLAYER_PED),
                Extract::RipRel32 {
                    sym: Sym::LOCAL_PLAYER_PED,
                    instr_off: 4,
                    disp_off: 7,
                    instr_len: 7,
                },
            ],
        },
        // Ped pool
        PatternRule {
            name: "PED_FROM_ID",
            subsystem: subsystem::ENTITIES,
            pattern: Pattern::from_bytes_with_wildcards(g::PED_FROM_ID.bytes, &[(3, 4)]),
            extracts: vec![
                Extract::MatchRva(Sym::PED_FROM_ID),
                Extract::RipRel32 {
                    sym: Sym::PED_POOL,
                    instr_off: 0,
                    disp_off: 3,
                    instr_len: 7,
                },
            ],
        },
        // Vehicle pool
        PatternRule {
            name: "VEHICLE_FROM_ID",
            subsystem: subsystem::ENTITIES,
            pattern: Pattern::from_bytes_with_wildcards(g::VEHICLE_FROM_ID.bytes, &[(14, 4)]),
            extracts: vec![
                Extract::MatchRva(Sym::VEHICLE_FROM_ID),
                Extract::RipRel32 {
                    sym: Sym::VEHICLE_POOL,
                    instr_off: 11,
                    disp_off: 14,
                    instr_len: 7,
                },
            ],
        },
        // Vehicle model pool
        PatternRule {
            name: "VEHICLE_MODEL_HASH_AT",
            subsystem: subsystem::ENTITIES,
            pattern: Pattern::from_bytes_with_wildcards(g::VEHICLE_MODEL_HASH_AT.bytes, &[(5, 4)]),
            extracts: vec![
                Extract::MatchRva(Sym::VEHICLE_MODEL_HASH_AT),
                Extract::RipRel32 {
                    sym: Sym::VEHICLE_MODEL_POOL,
                    instr_off: 2,
                    disp_off: 5,
                    instr_len: 7,
                },
            ],
        },
        // Text_GetString
        PatternRule {
            name: "TEXT_GET_STRING",
            subsystem: subsystem::ENTITIES,
            pattern: Pattern::from_bytes_with_wildcards(g::TEXT_GET_STRING.bytes, &[]),
            extracts: vec![Extract::MatchRva(Sym::TEXT_GET_STRING)],
        },
        // Entity type pools
        PatternRule {
            name: "ENTITY_TYPE_POOLS_READ",
            subsystem: subsystem::ENTITIES,
            pattern: Pattern::from_bytes_with_wildcards(g::ENTITY_TYPE_POOLS_READ.bytes, &[(3, 4)]),
            extracts: vec![Extract::RipRel32 {
                sym: Sym::ENTITY_TYPE_POOLS,
                instr_off: 0,
                disp_off: 3,
                instr_len: 7,
            }],
        },
        // Script threads & count
        PatternRule {
            name: "SCRIPT_THREADS_READ",
            subsystem: subsystem::SCRIPTS,
            pattern: Pattern::from_bytes_with_wildcards(g::SCRIPT_THREADS_READ.bytes, &[(3, 4), (15, 4)]),
            extracts: vec![
                Extract::RipRel32 {
                    sym: Sym::SCRIPT_THREAD_COUNT,
                    instr_off: 0,
                    disp_off: 3,
                    instr_len: 7,
                },
                Extract::RipRel32 {
                    sym: Sym::SCRIPT_THREADS,
                    instr_off: 12,
                    disp_off: 15,
                    instr_len: 7,
                },
            ],
        },
        // Script TLS context offset
        PatternRule {
            name: "CURRENT_SCRIPT_READ",
            subsystem: subsystem::SCRIPTS,
            pattern: Pattern::from_bytes_with_wildcards(g::CURRENT_SCRIPT_READ.bytes, &[(15, 4)]),
            extracts: vec![Extract::Disp32 {
                field: FieldOff::TLS_SCRIPT_CONTEXT,
                disp_off: 15,
            }],
        },
        // Fire pool & StartFire
        PatternRule {
            name: "START_FIRE",
            subsystem: subsystem::FIRE,
            pattern: Pattern::from_bytes_with_wildcards(g::START_FIRE.bytes, &[(2, 4), (8, 4), (17, 4)]),
            extracts: vec![
                Extract::MatchRva(Sym::START_FIRE),
                Extract::RipRel32 {
                    sym: Sym::FIRE_POOL,
                    instr_off: 14,
                    disp_off: 17,
                    instr_len: 7,
                },
            ],
        },
        // Frontend audio singleton
        PatternRule {
            name: "FRONTEND_AUDIO_READ",
            subsystem: subsystem::AUDIO_OUTFIT,
            pattern: Pattern::from_bytes_with_wildcards(g::FRONTEND_AUDIO_READ.bytes, &[(3, 4)]),
            extracts: vec![Extract::RipRel32 {
                sym: Sym::FRONTEND_AUDIO,
                instr_off: 0,
                disp_off: 3,
                instr_len: 7,
            }],
        },
        // Carry limit defaults + kind-3 max via call target
        PatternRule {
            name: "INV_CARRY_DEFAULTS_READ",
            subsystem: subsystem::CARRY,
            pattern: Pattern::from_bytes_with_wildcards(g::INV_CARRY_DEFAULTS_READ.bytes, &[(2, 4), (10, 4), (16, 4)]),
            extracts: vec![
                Extract::Disp32 {
                    field: FieldOff::CARRY_DEFAULT_2,
                    disp_off: 2,
                },
                Extract::Disp32 {
                    field: FieldOff::CARRY_DEFAULT_1,
                    disp_off: 16,
                },
                Extract::CallDisp32 {
                    field: FieldOff::CARRY_MAX_3,
                    call_off: 9,
                    inner_off: 0x14,
                    disp_off: 2,
                },
            ],
        },
        // Weapon info data & carry kind struct offsets
        PatternRule {
            name: "INV_CARRY_KIND_READ",
            subsystem: subsystem::CARRY,
            pattern: Pattern::from_bytes_with_wildcards(g::INV_CARRY_KIND_READ.bytes, &[(3, 1), (11, 1)]),
            extracts: vec![
                Extract::Disp8 {
                    field: FieldOff::WEAPON_INFO_DATA,
                    disp_off: 3,
                },
                Extract::Disp8 {
                    field: FieldOff::WEAPON_DATA_CARRY_KIND,
                    disp_off: 11,
                },
            ],
        },
    ]
}

/// How the build was resolved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolutionMethod {
    /// Matched `viper_layout::game::SUPPORTED` directly (fast path).
    KnownBuild,
    /// Loaded from an external [`BuildProfile`].
    ExternalProfile,
    /// Dynamically inferred via PE headers, IAT scanning, `.pdata` indexing, and AOB pattern rules.
    Inferred,
}

/// Resolved hook ready for `viper-patch`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolvedHook {
    pub rva: u32,
    pub kind: HookKind,
}

/// Complete output of [`resolve_build`] / [`infer_build`].
#[derive(Debug, Clone)]
pub struct ResolvedBuild {
    pub method: ResolutionMethod,
    pub table: GameTable,
    pub input_dispatch: Option<ResolvedHook>,
    pub early_dispatch: Option<ResolvedHook>,
    pub native_index: Vec<(u64, u32)>,
    pub matched_rules: Vec<String>,
    pub missed_rules: Vec<String>,
}

/// Serializes `table` into its exact `#[repr(C)]` little-endian byte representation for embedding in `.viper`.
pub fn game_table_to_bytes(table: &GameTable) -> Vec<u8> {
    let mut out = Vec::with_capacity(viper_layout::GAME_TABLE_SIZE);
    out.extend_from_slice(&table.magic.to_le_bytes());
    out.extend_from_slice(&table.version.to_le_bytes());
    out.extend_from_slice(&table.capabilities.to_le_bytes());
    out.extend_from_slice(&table.timestamp.to_le_bytes());
    out.extend_from_slice(&table.size_of_image.to_le_bytes());
    out.extend_from_slice(&table.code_start.to_le_bytes());
    out.extend_from_slice(&table.code_end.to_le_bytes());
    out.extend_from_slice(&table.pdata_rva.to_le_bytes());
    out.extend_from_slice(&table.pdata_entries.to_le_bytes());
    for &s in &table.syms {
        out.extend_from_slice(&s.to_le_bytes());
    }
    for &o in &table.optional_imports {
        out.extend_from_slice(&o.to_le_bytes());
    }
    for &f in &table.field_offsets {
        out.extend_from_slice(&f.to_le_bytes());
    }
    debug_assert_eq!(out.len(), viper_layout::GAME_TABLE_SIZE);
    out
}

/// Runs pure dynamic inference (ignoring known-build fast paths) using PE headers, IAT imports,
/// `.pdata` native indexing, masked AOB pattern rules, and prologue length inference.
pub fn infer_build(pe: &Pe, exe: &[u8], rules: &[PatternRule]) -> Result<ResolvedBuild> {
    let (code_start, code_end) = code_bounds(pe)?;
    let (pdata_rva, pdata_entries) = pdata_bounds(pe, exe)?;
    let opt_imports = resolve_optional_imports(pe, exe)?;
    let native_index = index_native_handlers(pe, exe)?;

    let mut table = GameTable {
        magic: GAME_TABLE_MAGIC,
        version: GAME_TABLE_VERSION,
        capabilities: 0,
        timestamp: pe.timestamp,
        size_of_image: pe.size_of_image,
        code_start,
        code_end,
        pdata_rva,
        pdata_entries,
        syms: [0; viper_layout::SYM_COUNT],
        optional_imports: opt_imports,
        field_offsets: [0; viper_layout::FIELD_OFF_COUNT],
    };

    if !native_index.is_empty() {
        table.capabilities |= subsystem::COMMANDS;
    }

    let mut matched_rules = Vec::new();
    let mut missed_rules = Vec::new();

    for rule in rules {
        match scan_pattern(pe, exe, &rule.pattern) {
            ScanResult::Unique(match_rva) => {
                let mut ok = true;
                for &ext in &rule.extracts {
                    let res = match ext {
                        Extract::MatchRva(sym) => {
                            table.syms[sym as usize] = match_rva;
                            Ok(())
                        }
                        Extract::RipRel32 {
                            sym,
                            instr_off,
                            disp_off,
                            instr_len,
                        } => extract_rip_rel32(pe, exe, match_rva, instr_off, disp_off, instr_len).map(|rva| {
                            table.syms[sym as usize] = rva;
                        }),
                        Extract::BranchTarget { sym, instr_off } => extract_branch_target(pe, exe, match_rva, instr_off).map(|rva| {
                            table.syms[sym as usize] = rva;
                        }),
                        Extract::Disp32 { field, disp_off } => extract_disp32(pe, exe, match_rva, disp_off).map(|off| {
                            table.field_offsets[field as usize] = off;
                        }),
                        Extract::Disp8 { field, disp_off } => extract_disp8(pe, exe, match_rva, disp_off).map(|off| {
                            table.field_offsets[field as usize] = off;
                        }),
                        Extract::CallDisp32 {
                            field,
                            call_off,
                            inner_off,
                            disp_off,
                        } => extract_branch_target(pe, exe, match_rva, call_off)
                            .and_then(|callee| extract_disp32(pe, exe, callee + inner_off as u32, disp_off))
                            .map(|off| {
                                table.field_offsets[field as usize] = off;
                            }),
                    };
                    if res.is_err() {
                        ok = false;
                        break;
                    }
                }
                if ok {
                    table.capabilities |= rule.subsystem;
                    matched_rules.push(rule.name.to_string());
                } else {
                    missed_rules.push(rule.name.to_string());
                }
            }
            ScanResult::NotFound | ScanResult::Ambiguous(_) => {
                missed_rules.push(rule.name.to_string());
            }
        }
    }

    let input_dispatch = table.sym(Sym::CHEAT_PROCESS_PAD_INPUT).and_then(|rva| {
        let bytes = pe.bytes(exe, rva, 32).ok()?;
        let len = infer_prologue_len(bytes, 5).ok()?;
        Some(ResolvedHook {
            rva,
            kind: HookKind::Prologue { len },
        })
    });

    let early_dispatch = table.sym(Sym::STREAMED_MOVIE_CREATE_CALL).and_then(|rva| {
        let bytes = pe.bytes(exe, rva, 5).ok()?;
        matches!(bytes[0], 0xE8 | 0xE9).then_some(ResolvedHook {
            rva,
            kind: HookKind::Branch,
        })
    });

    Ok(ResolvedBuild {
        method: ResolutionMethod::Inferred,
        table,
        input_dispatch,
        early_dispatch,
        native_index,
        matched_rules,
        missed_rules,
    })
}

/// Resolves a game executable using:
/// 1. Fast path if `exe` matches `known_build` (headers + `Build::verify`),
/// 2. External `profile` if provided and its headers match,
/// 3. Dynamic inference via [`infer_build`] with [`default_pattern_rules`].
pub fn resolve_build(exe: &[u8], known_build: Option<&Build>, profile: Option<&BuildProfile>) -> Result<(Pe, ResolvedBuild)> {
    let pe = Pe::parse(exe)?;
    if pe.machine != crate::pe::MACHINE_AMD64 {
        return fail("not an x86-64 executable");
    }
    if pe.sections.iter().any(|s| s.name == SECTION_NAME) {
        return fail("this executable is already patched (it has a .viper section); patch your original copy instead");
    }
    let img = PeImage { pe: &pe, bytes: exe };

    // 1. Known-build fast path
    if let Some(build) = known_build {
        if build.check_headers(pe.timestamp, pe.size_of_image, pe.image_base).is_ok() && build.verify(&img).is_ok() {
            let mut table = if build.timestamp == g::TIMESTAMP && build.size_of_image == g::SIZE_OF_IMAGE {
                GameTable::for_supported()
            } else {
                let mut t = GameTable::empty();
                t.timestamp = pe.timestamp;
                t.size_of_image = pe.size_of_image;
                if let Ok((cs, ce)) = code_bounds(&pe) {
                    t.code_start = cs;
                    t.code_end = ce;
                }
                if let Ok((pr, pn)) = pdata_bounds(&pe, exe) {
                    t.pdata_rva = pr;
                    t.pdata_entries = pn;
                }
                t.capabilities = subsystem::CORE;
                t
            };
            if let Ok(opt) = resolve_optional_imports(&pe, exe) {
                // Keep known table entries if present, or fill resolved ones.
                for (dst, src) in table.optional_imports.iter_mut().zip(opt) {
                    if *dst == 0 {
                        *dst = src;
                    }
                }
            }
            let resolved = ResolvedBuild {
                method: ResolutionMethod::KnownBuild,
                table,
                input_dispatch: build.input_dispatch.is_known().then_some(ResolvedHook {
                    rva: build.input_dispatch.site.rva,
                    kind: build.input_dispatch.kind,
                }),
                early_dispatch: build.early_dispatch.is_known().then_some(ResolvedHook {
                    rva: build.early_dispatch.site.rva,
                    kind: build.early_dispatch.kind,
                }),
                native_index: Vec::new(),
                matched_rules: Vec::new(),
                missed_rules: Vec::new(),
            };
            return Ok((pe, resolved));
        }
    }

    // 2. External build profile
    if let Some(prof) = profile {
        if prof.timestamp == pe.timestamp && prof.size_of_image == pe.size_of_image && prof.preferred_base == pe.image_base {
            let (code_start, code_end) = code_bounds(&pe)?;
            let (pdata_rva, pdata_entries) = pdata_bounds(&pe, exe)?;
            let opt_imports = resolve_optional_imports(&pe, exe)?;
            let native_index = index_native_handlers(&pe, exe)?;
            let mut table = GameTable {
                magic: GAME_TABLE_MAGIC,
                version: GAME_TABLE_VERSION,
                capabilities: subsystem::CORE | if native_index.is_empty() { 0 } else { subsystem::COMMANDS },
                timestamp: pe.timestamp,
                size_of_image: pe.size_of_image,
                code_start,
                code_end,
                pdata_rva,
                pdata_entries,
                syms: [0; viper_layout::SYM_COUNT],
                optional_imports: opt_imports,
                field_offsets: [0; viper_layout::FIELD_OFF_COUNT],
            };
            prof.apply_to_table(&mut table)?;
            let input_dispatch = prof.input_dispatch_rva.map(|rva| ResolvedHook {
                rva,
                kind: match prof.input_dispatch_prologue_len {
                    Some(len) => HookKind::Prologue { len },
                    None => HookKind::Branch,
                },
            });
            let early_dispatch = prof.early_dispatch_rva.map(|rva| ResolvedHook {
                rva,
                kind: HookKind::Branch,
            });
            return Ok((
                pe,
                ResolvedBuild {
                    method: ResolutionMethod::ExternalProfile,
                    table,
                    input_dispatch,
                    early_dispatch,
                    native_index,
                    matched_rules: Vec::new(),
                    missed_rules: Vec::new(),
                },
            ));
        }
    }

    // 3. Generic dynamic inference
    let rules = default_pattern_rules();
    let resolved = infer_build(&pe, exe, &rules)?;
    Ok((pe, resolved))
}

/// Converts a [`ResolvedHook`] into a `viper_layout::Hook` with a synthetic empty `Site` (for
/// diagnostics and patching).
pub fn hook_from_resolved(name: &'static str, h: ResolvedHook) -> Hook {
    Hook {
        site: Site {
            name,
            rva: h.rva,
            bytes: &[],
        },
        kind: h.kind,
    }
}
