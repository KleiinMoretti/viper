//! Golden-image offset inference tests: given a game build image and its golden offsets, verify
//! every build-generic inference method in `viper_patch::resolve` and end-to-end generic patching.

use viper_layout::{
    game as g, link_offsets as lo, subsystem, FieldOff, GameTable, Link, OptImp, Sym, GAME_TABLE_EXPORT, GAME_TABLE_MAGIC, GAME_TABLE_VERSION,
    IMPORTS, OPT_IMPORTS,
};
use viper_patch::pe::{self, dir, u32_at, u64_at, Pe};
use viper_patch::resolve::{
    build_trampoline, code_bounds, default_pattern_rules, find_vtable_slot_by_target, index_native_handlers, infer_build, infer_prologue_len,
    pdata_bounds, resolve_native_rva, resolve_optional_imports, resolve_vtable_target, BuildProfile, NativeCrossmap, ResolutionMethod,
};
use viper_patch::{patch_mods_generic, ModInput};

const GAME_BASE: u64 = 0x1_4000_0000;
const MOD_BASE: u64 = 0x1_8000_0000;
const CODE_FLAGS: u32 = 0x6000_0020;
const RDATA_FLAGS: u32 = 0x4000_0040;
const DATA_FLAGS: u32 = 0xC000_0040;

struct Sec {
    name: &'static str,
    rva: u32,
    data: Vec<u8>,
    flags: u32,
}

fn build_pe(base: u64, timestamp: u32, dll: bool, entry: u32, size_of_image: u32, secs: &[Sec], dirs: &[(usize, u32, u32)]) -> Vec<u8> {
    let mut b = vec![0u8; 0x400];
    b[0..2].copy_from_slice(b"MZ");
    pe::put_u32(&mut b, 0x3C, 0x80);
    let nt = 0x80;
    b[nt..nt + 4].copy_from_slice(b"PE\0\0");
    pe::put_u16(&mut b, nt + 4, pe::MACHINE_AMD64);
    pe::put_u16(&mut b, nt + 6, secs.len() as u16);
    pe::put_u32(&mut b, nt + 8, timestamp);
    pe::put_u16(&mut b, nt + 20, 240);
    pe::put_u16(&mut b, nt + 22, if dll { 0x2022 } else { 0x0022 });
    let opt = nt + 24;
    pe::put_u16(&mut b, opt, 0x20B);
    pe::put_u32(&mut b, opt + 16, entry);
    pe::put_u64(&mut b, opt + 24, base);
    pe::put_u32(&mut b, opt + 32, 0x1000);
    pe::put_u32(&mut b, opt + 36, 0x200);
    pe::put_u32(&mut b, opt + 56, size_of_image);
    pe::put_u32(&mut b, opt + 60, 0x400);
    pe::put_u16(&mut b, opt + 68, 3);
    pe::put_u16(&mut b, opt + 70, 0x0160);
    pe::put_u32(&mut b, opt + 108, 16);
    for &(i, rva, size) in dirs {
        pe::put_u32(&mut b, opt + 112 + 8 * i, rva);
        pe::put_u32(&mut b, opt + 112 + 8 * i + 4, size);
    }
    let table = opt + 240;
    for (i, s) in secs.iter().enumerate() {
        let raw = b.len() as u32;
        let raw_size = pe::align_up(s.data.len() as u32, 0x200);
        let h = table + 40 * i;
        b[h..h + s.name.len()].copy_from_slice(s.name.as_bytes());
        pe::put_u32(&mut b, h + 8, s.data.len() as u32);
        pe::put_u32(&mut b, h + 12, s.rva);
        pe::put_u32(&mut b, h + 16, raw_size);
        pe::put_u32(&mut b, h + 20, raw);
        pe::put_u32(&mut b, h + 36, s.flags);
        b.extend_from_slice(&s.data);
        b.resize((raw + raw_size) as usize, 0);
    }
    let sum = pe::checksum(&b, opt + 64);
    pe::put_u32(&mut b, opt + 64, sum);
    b
}

/// Builds an import directory containing both `IMPORTS` and `OPT_IMPORTS`, returning
/// `(blob, dir_size, opt_import_slot_rvas)`.
fn build_import_blob(rva: u32) -> (Vec<u8>, u32, Vec<(OptImp, u32)>) {
    let mut dlls: Vec<(&str, Vec<&str>)> = Vec::new();
    for &(d, f) in IMPORTS.iter().chain(OPT_IMPORTS.iter()) {
        match dlls.iter_mut().find(|(n, _)| n.eq_ignore_ascii_case(d)) {
            Some((_, fs)) => {
                if !fs.contains(&f) {
                    fs.push(f);
                }
            }
            None => dlls.push((d, vec![f])),
        }
    }
    let desc_size = 20 * (dlls.len() + 1);
    let mut tables = Vec::new();
    let mut off = desc_size;
    for (_, fs) in &dlls {
        let n = 8 * (fs.len() + 1);
        tables.push((off, off + n));
        off += 2 * n;
    }
    let mut b = vec![0u8; off];
    let mut opt_slots = Vec::new();
    for (i, (dll, fs)) in dlls.iter().enumerate() {
        let (ilt, iat) = tables[i];
        for (k, f) in fs.iter().enumerate() {
            let hint_name = rva + b.len() as u32;
            b.extend_from_slice(&[0, 0]);
            b.extend_from_slice(f.as_bytes());
            b.push(0);
            if b.len() % 2 == 1 {
                b.push(0);
            }
            pe::put_u64(&mut b, ilt + 8 * k, hint_name as u64);
            pe::put_u64(&mut b, iat + 8 * k, hint_name as u64);
            if let Some(opt) = OptImp::from_name(f) {
                opt_slots.push((opt, rva + (iat + 8 * k) as u32));
            }
        }
        let name = rva + b.len() as u32;
        b.extend_from_slice(dll.as_bytes());
        b.push(0);
        let d = 20 * i;
        pe::put_u32(&mut b, d, rva + ilt as u32);
        pe::put_u32(&mut b, d + 12, name);
        pe::put_u32(&mut b, d + 16, rva + iat as u32);
    }
    (b, desc_size as u32, opt_slots)
}

/// Writes a realistic GTA-style native handler at `text[off..]` (RVA = `text_rva + off`).
fn write_native_handler(text: &mut [u8], off: usize, hash: u64) {
    // push rsi; sub rsp, 0x20; cmp dword [rcx+0x10], 0; mov rsi, rcx; js +0x10
    let prologue = [0x56, 0x48, 0x83, 0xEC, 0x20, 0x83, 0x79, 0x10, 0x00, 0x48, 0x89, 0xCE, 0x78, 0x10];
    text[off..off + prologue.len()].copy_from_slice(&prologue);
    let target = off + prologue.len() + 0x10;
    text[target..target + 3].copy_from_slice(&[0x48, 0x8B, 0x06]); // mov rax, [rsi]
    text[target + 3] = 0x48;
    text[target + 4] = 0xB9;
    text[target + 5..target + 13].copy_from_slice(&hash.to_le_bytes());
}

/// Patch a signed 32-bit RIP-relative displacement inside `text[site_off + disp_off..]` so that
/// `(text_rva + site_off + instr_off + instr_len) + disp == target_rva`.
fn patch_rip_rel32(text: &mut [u8], text_rva: u32, site_off: usize, instr_off: usize, disp_off: usize, instr_len: usize, target_rva: u32) {
    let next_rip = text_rva as i64 + site_off as i64 + instr_off as i64 + instr_len as i64;
    let disp = i32::try_from(target_rva as i64 - next_rip).expect("rel32 fits");
    text[site_off + disp_off..site_off + disp_off + 4].copy_from_slice(&disp.to_le_bytes());
}

/// A single golden build test case: an executable image paired with its known golden offsets.
struct GoldenBuild {
    name: &'static str,
    exe: Vec<u8>,
    expected_code_bounds: (u32, u32),
    expected_pdata_entries: u32,
    expected_input_dispatch: (u32, u8),
    expected_early_dispatch: u32,
    expected_syms: Vec<(Sym, u32)>,
    expected_field_offsets: Vec<(FieldOff, u32)>,
    expected_opt_imports: Vec<(OptImp, u32)>,
    expected_natives: Vec<(u64, u32)>,
    expected_vtable_slots: Vec<(u32, u32, u32)>,
}

/// Constructs our golden synthetic build (with real VIper instruction patterns placed at completely
/// different RVAs from `game::SUPPORTED`, proving zero reliance on hardcoded build constants).
fn synthetic_golden_build() -> GoldenBuild {
    const TEXT_RVA: u32 = 0x1000;
    const TEXT_LEN: usize = 0x3000;
    const RDATA_RVA: u32 = 0x4000;
    const DATA_RVA: u32 = 0x6000;
    const RELOC_RVA: u32 = 0x8000;
    const IMAGE_SIZE: u32 = 0x9000;

    let mut text = vec![0xCCu8; TEXT_LEN];

    // Golden global RVAs inside `.data` (0x6000..0x7FFF)
    let g_keyboard_cur = DATA_RVA + 0x0040;
    let g_keyboard_state = DATA_RVA + 0x0080;
    let g_local_player_ped = DATA_RVA + 0x0200;
    let g_ped_pool = DATA_RVA + 0x0210;
    let g_vehicle_pool = DATA_RVA + 0x0220;
    let g_vehicle_model_pool = DATA_RVA + 0x0230;
    let g_entity_type_pools = DATA_RVA + 0x0240;
    let g_script_thread_count = DATA_RVA + 0x0250;
    let g_script_threads = DATA_RVA + 0x0258;
    let g_fire_pool = DATA_RVA + 0x0280;
    let g_frontend_audio = DATA_RVA + 0x02A0;

    // Golden function/site RVAs inside `.text` (0x1000..0x3FFF)
    let rva_cheat = TEXT_RVA + 0x0100;
    let rva_streamed_call = TEXT_RVA + 0x0200;
    let rva_gfx_create = TEXT_RVA + 0x0280;
    let rva_kbd_read = TEXT_RVA + 0x0300;
    let rva_find_player = TEXT_RVA + 0x0400;
    let rva_ped_from_id = TEXT_RVA + 0x0500;
    let rva_veh_from_id = TEXT_RVA + 0x0600;
    let rva_veh_model_hash = TEXT_RVA + 0x0700;
    let rva_text_get = TEXT_RVA + 0x0800;
    let rva_entity_types = TEXT_RVA + 0x0900;
    let rva_script_threads = TEXT_RVA + 0x0A00;
    let rva_current_script = TEXT_RVA + 0x0B00;
    let rva_start_fire = TEXT_RVA + 0x0C00;
    let rva_frontend_audio = TEXT_RVA + 0x0D00;
    let rva_carry_defaults = TEXT_RVA + 0x0E00;
    let rva_carry_max3_fn = TEXT_RVA + 0x0E80;
    let rva_carry_kind = TEXT_RVA + 0x0F00;

    // Golden struct field offsets (intentionally shifted from 1.0.2.1 defaults to prove inference!)
    let off_tls_script_ctx = 0x1490u32;
    let off_carry_def_2 = 0x024Cu32;
    let off_carry_def_1 = 0x0250u32;
    let off_carry_max_3 = 0x025Cu32;
    let off_weapon_info_data = 0x18u32;
    let off_weapon_carry_kind = 0x38u32;

    // 1. CHEAT_PROCESS_PAD_INPUT (7-byte prologue: push rsi; push rdi; push rbx; sub rsp, 0x30)
    let o = (rva_cheat - TEXT_RVA) as usize;
    text[o..o + g::CHEAT_PROCESS_PAD_INPUT.bytes.len()].copy_from_slice(g::CHEAT_PROCESS_PAD_INPUT.bytes);

    // 2. STREAMED_MOVIE_CREATE_CALL -> call rva_gfx_create
    let o = (rva_streamed_call - TEXT_RVA) as usize;
    text[o..o + g::STREAMED_MOVIE_CREATE_CALL.bytes.len()].copy_from_slice(g::STREAMED_MOVIE_CREATE_CALL.bytes);
    patch_rip_rel32(&mut text, TEXT_RVA, o, 0, 1, 5, rva_gfx_create);
    text[(rva_gfx_create - TEXT_RVA) as usize] = 0xC3;

    // 3. KEYBOARD_STATE_READ -> KEYBOARD_CURRENT & KEYBOARD_STATE
    let o = (rva_kbd_read - TEXT_RVA) as usize;
    text[o..o + g::KEYBOARD_STATE_READ.bytes.len()].copy_from_slice(g::KEYBOARD_STATE_READ.bytes);
    patch_rip_rel32(&mut text, TEXT_RVA, o, 0, 2, 6, g_keyboard_cur);
    patch_rip_rel32(&mut text, TEXT_RVA, o, 6, 9, 7, g_keyboard_state);

    // 4. FIND_PLAYER_PED -> LOCAL_PLAYER_PED
    let o = (rva_find_player - TEXT_RVA) as usize;
    text[o..o + g::FIND_PLAYER_PED.bytes.len()].copy_from_slice(g::FIND_PLAYER_PED.bytes);
    patch_rip_rel32(&mut text, TEXT_RVA, o, 4, 7, 7, g_local_player_ped);

    // 5. PED_FROM_ID -> PED_POOL
    let o = (rva_ped_from_id - TEXT_RVA) as usize;
    text[o..o + g::PED_FROM_ID.bytes.len()].copy_from_slice(g::PED_FROM_ID.bytes);
    patch_rip_rel32(&mut text, TEXT_RVA, o, 0, 3, 7, g_ped_pool);

    // 6. VEHICLE_FROM_ID -> VEHICLE_POOL
    let o = (rva_veh_from_id - TEXT_RVA) as usize;
    text[o..o + g::VEHICLE_FROM_ID.bytes.len()].copy_from_slice(g::VEHICLE_FROM_ID.bytes);
    patch_rip_rel32(&mut text, TEXT_RVA, o, 11, 14, 7, g_vehicle_pool);

    // 7. VEHICLE_MODEL_HASH_AT -> VEHICLE_MODEL_POOL
    let o = (rva_veh_model_hash - TEXT_RVA) as usize;
    text[o..o + g::VEHICLE_MODEL_HASH_AT.bytes.len()].copy_from_slice(g::VEHICLE_MODEL_HASH_AT.bytes);
    patch_rip_rel32(&mut text, TEXT_RVA, o, 2, 5, 7, g_vehicle_model_pool);

    // 8. TEXT_GET_STRING
    let o = (rva_text_get - TEXT_RVA) as usize;
    text[o..o + g::TEXT_GET_STRING.bytes.len()].copy_from_slice(g::TEXT_GET_STRING.bytes);

    // 9. ENTITY_TYPE_POOLS_READ -> ENTITY_TYPE_POOLS
    let o = (rva_entity_types - TEXT_RVA) as usize;
    text[o..o + g::ENTITY_TYPE_POOLS_READ.bytes.len()].copy_from_slice(g::ENTITY_TYPE_POOLS_READ.bytes);
    patch_rip_rel32(&mut text, TEXT_RVA, o, 0, 3, 7, g_entity_type_pools);

    // 10. SCRIPT_THREADS_READ -> SCRIPT_THREAD_COUNT & SCRIPT_THREADS
    let o = (rva_script_threads - TEXT_RVA) as usize;
    text[o..o + g::SCRIPT_THREADS_READ.bytes.len()].copy_from_slice(g::SCRIPT_THREADS_READ.bytes);
    patch_rip_rel32(&mut text, TEXT_RVA, o, 0, 3, 7, g_script_thread_count);
    patch_rip_rel32(&mut text, TEXT_RVA, o, 12, 15, 7, g_script_threads);

    // 11. CURRENT_SCRIPT_READ -> TLS_SCRIPT_CONTEXT disp32
    let o = (rva_current_script - TEXT_RVA) as usize;
    text[o..o + g::CURRENT_SCRIPT_READ.bytes.len()].copy_from_slice(g::CURRENT_SCRIPT_READ.bytes);
    text[o + 15..o + 19].copy_from_slice(&off_tls_script_ctx.to_le_bytes());

    // 12. START_FIRE -> FIRE_POOL
    let o = (rva_start_fire - TEXT_RVA) as usize;
    text[o..o + g::START_FIRE.bytes.len()].copy_from_slice(g::START_FIRE.bytes);
    patch_rip_rel32(&mut text, TEXT_RVA, o, 14, 17, 7, g_fire_pool);

    // 13. FRONTEND_AUDIO_READ -> FRONTEND_AUDIO
    let o = (rva_frontend_audio - TEXT_RVA) as usize;
    text[o..o + g::FRONTEND_AUDIO_READ.bytes.len()].copy_from_slice(g::FRONTEND_AUDIO_READ.bytes);
    patch_rip_rel32(&mut text, TEXT_RVA, o, 0, 3, 7, g_frontend_audio);

    // 14. INV_CARRY_DEFAULTS_READ + callee INV_CARRY_MAX3_READ at +0x14
    let o = (rva_carry_defaults - TEXT_RVA) as usize;
    text[o..o + g::INV_CARRY_DEFAULTS_READ.bytes.len()].copy_from_slice(g::INV_CARRY_DEFAULTS_READ.bytes);
    text[o + 2..o + 6].copy_from_slice(&off_carry_def_2.to_le_bytes());
    patch_rip_rel32(&mut text, TEXT_RVA, o, 9, 10, 5, rva_carry_max3_fn);
    text[o + 16..o + 20].copy_from_slice(&off_carry_def_1.to_le_bytes());
    let m3 = (rva_carry_max3_fn - TEXT_RVA) as usize + 0x14;
    text[m3..m3 + g::INV_CARRY_MAX3_READ.bytes.len()].copy_from_slice(g::INV_CARRY_MAX3_READ.bytes);
    text[m3 + 2..m3 + 6].copy_from_slice(&off_carry_max_3.to_le_bytes());

    // 15. INV_CARRY_KIND_READ -> WEAPON_INFO_DATA & WEAPON_DATA_CARRY_KIND (disp8)
    let o = (rva_carry_kind - TEXT_RVA) as usize;
    text[o..o + g::INV_CARRY_KIND_READ.bytes.len()].copy_from_slice(g::INV_CARRY_KIND_READ.bytes);
    text[o + 3] = off_weapon_info_data as u8;
    text[o + 11] = off_weapon_carry_kind as u8;

    // 16. Native command handlers registered in `.pdata`
    let natives = vec![
        (g::GET_GAME_TIMER.hash, TEXT_RVA + 0x1400),
        (g::GET_FRAME_TIME.hash, TEXT_RVA + 0x1500),
        (g::PLAYER_PED_ID.hash, TEXT_RVA + 0x1600),
        (g::GET_ENTITY_COORDS.hash, TEXT_RVA + 0x1700),
    ];
    for &(hash, rva) in &natives {
        write_native_handler(&mut text, (rva - TEXT_RVA) as usize, hash);
    }

    // 17. Vtable targets in `.text`
    let vt_set_pos_target = TEXT_RVA + 0x1900;
    let vt_set_hdg_target = TEXT_RVA + 0x1920;
    text[(vt_set_pos_target - TEXT_RVA) as usize] = 0xC3;
    text[(vt_set_hdg_target - TEXT_RVA) as usize] = 0xC3;

    // `.rdata`: imports (both IMPORTS and OPT_IMPORTS) + unwind info + `.pdata` + vtable
    let (mut rdata, idir_size, opt_slots) = build_import_blob(RDATA_RVA);
    rdata.resize(rdata.len().next_multiple_of(8), 0);
    let unwind_rva = RDATA_RVA + rdata.len() as u32;
    rdata.extend_from_slice(&[1, 0, 0, 0]);
    let cheat_unwind_rva = RDATA_RVA + rdata.len() as u32;
    // 7-byte prologue for Cheat_ProcessPadInput
    rdata.extend_from_slice(&[1, 7, 4, 0, 7, 0x52, 3, 0x30, 2, 0x70, 1, 0x60]);

    rdata.resize(rdata.len().next_multiple_of(4), 0);
    let pdata_rva = RDATA_RVA + rdata.len() as u32;
    let mut pdata_funcs: Vec<(u32, u32, u32)> = vec![(rva_cheat, rva_cheat + 0x40, cheat_unwind_rva)];
    for &(_, rva) in &natives {
        pdata_funcs.push((rva, rva + 0x40, unwind_rva));
    }
    pdata_funcs.sort_by_key(|e| e.0);
    for &(b, e, u) in &pdata_funcs {
        rdata.extend_from_slice(&b.to_le_bytes());
        rdata.extend_from_slice(&e.to_le_bytes());
        rdata.extend_from_slice(&u.to_le_bytes());
    }
    let pdata_size = (pdata_funcs.len() * 12) as u32;

    // Sample CPed vtable in `.rdata` (with SetPosition at +0x10 and SetHeading at +0x18)
    rdata.resize(rdata.len().next_multiple_of(8), 0);
    let vtable_rva = RDATA_RVA + rdata.len() as u32;
    let vt_entries = [0u64, 0u64, GAME_BASE + vt_set_pos_target as u64, GAME_BASE + vt_set_hdg_target as u64];
    for ptr in vt_entries {
        rdata.extend_from_slice(&ptr.to_le_bytes());
    }

    let data = vec![0u8; 0x1000];
    let reloc = pe::encode_relocs(vec![vtable_rva + 0x10, vtable_rva + 0x18]);
    let reloc_size = reloc.len() as u32;

    let exe = build_pe(
        GAME_BASE,
        0x7777_8888, // distinct timestamp from SUPPORTED
        false,
        TEXT_RVA,
        IMAGE_SIZE,
        &[
            Sec { name: ".text", rva: TEXT_RVA, data: text, flags: CODE_FLAGS },
            Sec { name: ".rdata", rva: RDATA_RVA, data: rdata, flags: RDATA_FLAGS },
            Sec { name: ".data", rva: DATA_RVA, data, flags: DATA_FLAGS },
            Sec { name: ".reloc", rva: RELOC_RVA, data: reloc, flags: RDATA_FLAGS },
        ],
        &[
            (dir::IMPORT, RDATA_RVA, idir_size),
            (dir::EXCEPTION, pdata_rva, pdata_size),
            (dir::BASERELOC, RELOC_RVA, reloc_size),
        ],
    );

    GoldenBuild {
        name: "synthetic shifted GTA VI build (vNext)",
        exe,
        expected_code_bounds: (TEXT_RVA, TEXT_RVA + TEXT_LEN as u32),
        expected_pdata_entries: pdata_funcs.len() as u32,
        expected_input_dispatch: (rva_cheat, 7),
        expected_early_dispatch: rva_streamed_call,
        expected_syms: vec![
            (Sym::CHEAT_PROCESS_PAD_INPUT, rva_cheat),
            (Sym::STREAMED_MOVIE_CREATE_CALL, rva_streamed_call),
            (Sym::GFX_CREATE_MOVIE, rva_gfx_create),
            (Sym::KEYBOARD_CURRENT, g_keyboard_cur),
            (Sym::KEYBOARD_STATE, g_keyboard_state),
            (Sym::FIND_PLAYER_PED, rva_find_player),
            (Sym::LOCAL_PLAYER_PED, g_local_player_ped),
            (Sym::PED_FROM_ID, rva_ped_from_id),
            (Sym::PED_POOL, g_ped_pool),
            (Sym::VEHICLE_FROM_ID, rva_veh_from_id),
            (Sym::VEHICLE_POOL, g_vehicle_pool),
            (Sym::VEHICLE_MODEL_HASH_AT, rva_veh_model_hash),
            (Sym::VEHICLE_MODEL_POOL, g_vehicle_model_pool),
            (Sym::TEXT_GET_STRING, rva_text_get),
            (Sym::ENTITY_TYPE_POOLS, g_entity_type_pools),
            (Sym::SCRIPT_THREAD_COUNT, g_script_thread_count),
            (Sym::SCRIPT_THREADS, g_script_threads),
            (Sym::START_FIRE, rva_start_fire),
            (Sym::FIRE_POOL, g_fire_pool),
            (Sym::FRONTEND_AUDIO, g_frontend_audio),
        ],
        expected_field_offsets: vec![
            (FieldOff::TLS_SCRIPT_CONTEXT, off_tls_script_ctx),
            (FieldOff::CARRY_DEFAULT_2, off_carry_def_2),
            (FieldOff::CARRY_DEFAULT_1, off_carry_def_1),
            (FieldOff::CARRY_MAX_3, off_carry_max_3),
            (FieldOff::WEAPON_INFO_DATA, off_weapon_info_data),
            (FieldOff::WEAPON_DATA_CARRY_KIND, off_weapon_carry_kind),
        ],
        expected_opt_imports: opt_slots,
        expected_natives: natives,
        expected_vtable_slots: vec![
            (vtable_rva, 0x10, vt_set_pos_target),
            (vtable_rva, 0x18, vt_set_hdg_target),
        ],
    }
}

/// Builds a minimal mod DLL exporting `VIPER_LINK`, `viper_input_hook`, `viper_early_init`, and
/// `VIPER_GAME_TABLE` to verify end-to-end generic patching.
fn fake_generic_mod_dll() -> (Vec<u8>, u32) {
    const MOD_HOOK: u32 = 0x1000;
    const MOD_EARLY: u32 = 0x1040;
    const MOD_LINK: u32 = 0x3000;
    const MOD_GAME_TABLE_SLOT: u32 = 0x3000 + lo::SIZE as u32 + 0x10;

    let mut text = vec![0xCCu8; 0x100];
    text[0] = 0xC3;
    text[0x40] = 0xC3;

    let mut names = vec![
        ("VIPER_LINK", MOD_LINK),
        ("viper_input_hook", MOD_HOOK),
        ("viper_early_init", MOD_EARLY),
        (GAME_TABLE_EXPORT, MOD_GAME_TABLE_SLOT),
    ];
    names.sort_by_key(|(n, _)| *n);
    let n = names.len();
    let rva = 0x2000u32;
    let mut rdata = vec![0u8; 40 + 4 * n + 4 * n + 2 * n];
    let (funcs, npt, ords) = (40, 40 + 4 * n, 40 + 8 * n);
    pe::put_u32(&mut rdata, 16, 1);
    pe::put_u32(&mut rdata, 20, n as u32);
    pe::put_u32(&mut rdata, 24, n as u32);
    pe::put_u32(&mut rdata, 28, rva + funcs as u32);
    pe::put_u32(&mut rdata, 32, rva + npt as u32);
    pe::put_u32(&mut rdata, 36, rva + ords as u32);
    for (i, (name, target)) in names.iter().enumerate() {
        let name_rva = rva + rdata.len() as u32;
        rdata.extend_from_slice(name.as_bytes());
        rdata.push(0);
        pe::put_u32(&mut rdata, funcs + 4 * i, *target);
        pe::put_u32(&mut rdata, npt + 4 * i, name_rva);
        pe::put_u16(&mut rdata, ords + 2 * i, i as u16);
    }
    let edir_size = rdata.len() as u32;

    let mut data = vec![0u8; (MOD_GAME_TABLE_SLOT - 0x3000) as usize + 8];
    let unlinked = Link::unlinked();
    pe::put_u64(&mut data, lo::MAGIC, unlinked.magic);
    pe::put_u32(&mut data, lo::ABI, unlinked.abi);

    let dll = build_pe(
        MOD_BASE,
        0x1111_2222,
        true,
        0,
        0x5000,
        &[
            Sec { name: ".text", rva: 0x1000, data: text, flags: CODE_FLAGS },
            Sec { name: ".rdata", rva: 0x2000, data: rdata, flags: RDATA_FLAGS },
            Sec { name: ".data", rva: 0x3000, data, flags: DATA_FLAGS },
        ],
        &[(dir::EXPORT, 0x2000, edir_size)],
    );
    (dll, MOD_GAME_TABLE_SLOT)
}

/// Runs EVERY build-generic offset inference method against `case` and asserts exact agreement with
/// its golden offsets.
fn assert_all_inference_methods(case: &GoldenBuild) {
    let pe = Pe::parse(&case.exe).expect("golden PE parses");

    // 1. PE code & .pdata geometry
    let cb = code_bounds(&pe).expect("code_bounds");
    assert_eq!(cb, case.expected_code_bounds, "{}: code_bounds", case.name);
    let (_pdata_rva, pdata_entries) = pdata_bounds(&pe, &case.exe).expect("pdata_bounds");
    assert_eq!(pdata_entries, case.expected_pdata_entries, "{}: pdata_entries", case.name);

    // 2. IAT optional import resolution by (dll, name)
    let opt = resolve_optional_imports(&pe, &case.exe).expect("resolve_optional_imports");
    for &(imp, golden_rva) in &case.expected_opt_imports {
        assert_eq!(opt[imp as usize], golden_rva, "{}: optional import {imp:?}", case.name);
    }

    // 3. `.pdata` native command handler indexing + crossmap translation
    let native_idx = index_native_handlers(&pe, &case.exe).expect("index_native_handlers");
    for &(hash, golden_rva) in &case.expected_natives {
        assert_eq!(resolve_native_rva(hash, &native_idx, None), Some(golden_rva), "{}: native {hash:#x}", case.name);
    }
    if let Some(&(real_hash, golden_rva)) = case.expected_natives.first() {
        let mut cm = NativeCrossmap::default();
        let rotated_canonical = 0xDEAD_BEEF_CAFE_0001u64;
        cm.insert(rotated_canonical, real_hash);
        assert_eq!(
            resolve_native_rva(rotated_canonical, &native_idx, Some(&cm)),
            Some(golden_rva),
            "{}: native crossmap lookup",
            case.name
        );
    }

    // 4 & 5. Masked AOB scanning, RIP-relative global extraction, branch target extraction, and
    // struct field displacement extraction (`infer_build`)
    let rules = default_pattern_rules();
    let resolved = infer_build(&pe, &case.exe, &rules).expect("infer_build");
    assert_eq!(resolved.method, ResolutionMethod::Inferred);
    assert!(resolved.missed_rules.is_empty(), "{}: missed rules: {:?}", case.name, resolved.missed_rules);
    assert!(
        resolved.table.has_capability(subsystem::CORE | subsystem::ENTITIES | subsystem::UI | subsystem::COMMANDS | subsystem::SCRIPTS | subsystem::FIRE | subsystem::CARRY | subsystem::AUDIO_OUTFIT),
        "{}: capabilities {:#x}",
        case.name,
        resolved.table.capabilities
    );
    for &(sym, golden_rva) in &case.expected_syms {
        assert_eq!(resolved.table.sym(sym), Some(golden_rva), "{}: sym {}", case.name, sym.name());
    }
    for &(field, golden_off) in &case.expected_field_offsets {
        assert_eq!(
            resolved.table.field_offsets[field as usize],
            golden_off,
            "{}: field {}",
            case.name,
            field.name()
        );
    }

    // 6. Vtable slot target resolution and reverse slot lookup
    for &(vt_rva, slot_off, target_rva) in &case.expected_vtable_slots {
        assert_eq!(
            resolve_vtable_target(&pe, &case.exe, vt_rva, slot_off).unwrap(),
            target_rva,
            "{}: vtable target {vt_rva:#x}+{slot_off:#x}",
            case.name
        );
        assert_eq!(
            find_vtable_slot_by_target(&pe, &case.exe, vt_rva, 8, target_rva),
            Some(slot_off),
            "{}: reverse vtable slot lookup",
            case.name
        );
    }

    // 7. Prologue length inference & trampoline relocation
    let hook = resolved.input_dispatch.expect("input_dispatch inferred");
    assert_eq!(hook.rva, case.expected_input_dispatch.0, "{}: input_dispatch rva", case.name);
    assert_eq!(
        hook.kind,
        viper_layout::HookKind::Prologue {
            len: case.expected_input_dispatch.1
        },
        "{}: input_dispatch prologue len",
        case.name
    );
    let early = resolved.early_dispatch.expect("early_dispatch inferred");
    assert_eq!(early.rva, case.expected_early_dispatch, "{}: early_dispatch rva", case.name);

    // 8. End-to-end generic patching + embedded `GameTable` verification
    let (mod_dll, mod_gt_slot) = fake_generic_mod_dll();
    let inputs = [ModInput {
        name: "generic_test_mod".into(),
        dll: &mod_dll,
        config: String::new(),
    }];
    let (patched, report, res) = patch_mods_generic(&case.exe, &inputs, None, None).expect("patch_mods_generic");
    assert_eq!(res.method, ResolutionMethod::Inferred);
    assert_ne!(report.game_table_rva, 0);

    let out_pe = Pe::parse(&patched).expect("patched PE parses");
    // Verify the mod's VIPER_GAME_TABLE slot points at the embedded GameTable.
    let mod_rva = report.mods[0].rva;
    let written_ptr = u64_at(out_pe.bytes(&patched, mod_rva + mod_gt_slot, 8).unwrap(), 0).unwrap();
    assert_eq!(written_ptr, GAME_BASE + report.game_table_rva as u64, "{}: VIPER_GAME_TABLE pointer", case.name);

    // Verify the embedded GameTable bytes in `.viper` hold valid magic, version, and golden offsets.
    let gt_bytes = out_pe
        .bytes(&patched, report.game_table_rva, viper_layout::GAME_TABLE_SIZE)
        .expect("GameTable readable in .viper");
    assert_eq!(u64_at(gt_bytes, 0).unwrap(), GAME_TABLE_MAGIC);
    assert_eq!(u32_at(gt_bytes, 8).unwrap(), GAME_TABLE_VERSION);
    // Read back as GameTable and spot-check golden values.
    let mut table_copy = GameTable::empty();
    // SAFETY: `GameTable` is `#[repr(C)]` plain integers and `gt_bytes.len() == size_of::<GameTable>()`.
    unsafe {
        std::ptr::copy_nonoverlapping(
            gt_bytes.as_ptr(),
            (&mut table_copy as *mut GameTable).cast::<u8>(),
            viper_layout::GAME_TABLE_SIZE,
        );
    }
    assert!(table_copy.is_valid());
    for &(sym, golden_rva) in &case.expected_syms {
        assert_eq!(table_copy.sym(sym), Some(golden_rva), "{}: embedded GameTable sym {}", case.name, sym.name());
    }
    for &(field, golden_off) in &case.expected_field_offsets {
        assert_eq!(
            table_copy.field_offset(field),
            golden_off as usize,
            "{}: embedded GameTable field {}",
            case.name,
            field.name()
        );
    }
}

/// Golden-image test table (currently one case; append new builds here as they appear).
fn golden_cases() -> Vec<GoldenBuild> {
    vec![synthetic_golden_build()]
}

#[test]
fn golden_builds_infer_all_offsets() {
    let cases = golden_cases();
    assert_eq!(cases.len(), 1, "currently one golden build case");
    for case in &cases {
        assert_all_inference_methods(case);
    }
}

#[test]
fn rip_relative_prologue_trampoline_relocates_disp32() {
    // Prologue starting with `mov rax, [rip + 0x1000]` (7 bytes) at site_rva = 0x2000 -> target = 0x3007.
    let site_rva = 0x2000u32;
    let tramp_rva = 0x9000u32;
    let code = [0x48u8, 0x8B, 0x05, 0x00, 0x10, 0x00, 0x00, 0xC3];
    let len = infer_prologue_len(&code, 5).expect("infer_prologue_len");
    assert_eq!(len, 7);
    let tramp = build_trampoline(&code, site_rva, len as usize, tramp_rva).expect("build_trampoline");
    assert_eq!(tramp.len(), 7 + 5);
    let new_disp = i32::from_le_bytes(tramp[3..7].try_into().unwrap()) as i64;
    let relocated_target = tramp_rva as i64 + 7 + new_disp;
    assert_eq!(relocated_target, 0x3007, "RIP-relative target preserved after relocation");
    // Final `jmp rel32` returns to `site_rva + 7`.
    assert_eq!(tramp[7], 0xE9);
    let back_disp = i32::from_le_bytes(tramp[8..12].try_into().unwrap()) as i64;
    assert_eq!(tramp_rva as i64 + 12 + back_disp, site_rva as i64 + 7);
}

#[test]
fn build_profile_toml_round_trip_and_generic_patch() {
    let case = synthetic_golden_build();
    let pe = Pe::parse(&case.exe).unwrap();
    let mut prof = BuildProfile {
        name: case.name.into(),
        timestamp: pe.timestamp,
        size_of_image: pe.size_of_image,
        preferred_base: pe.image_base,
        input_dispatch_rva: Some(case.expected_input_dispatch.0),
        input_dispatch_prologue_len: Some(case.expected_input_dispatch.1),
        early_dispatch_rva: Some(case.expected_early_dispatch),
        syms: case.expected_syms.iter().map(|(s, r)| (s.name().into(), *r)).collect(),
        field_offsets: case.expected_field_offsets.iter().map(|(f, o)| (f.name().into(), *o)).collect(),
        native_crossmap: [("0x1111222233334444".into(), format!("{:#x}", case.expected_natives[0].0))]
            .into_iter()
            .collect(),
    };
    let toml_text = prof.to_toml().expect("serialize BuildProfile");
    let parsed = BuildProfile::from_toml(&toml_text).expect("parse BuildProfile");
    assert_eq!(parsed, prof);
    let cm = parsed.crossmap().expect("parse crossmap");
    assert_eq!(cm.translate(0x1111_2222_3333_4444), case.expected_natives[0].0);

    let (mod_dll, _) = fake_generic_mod_dll();
    let inputs = [ModInput {
        name: "profile_mod".into(),
        dll: &mod_dll,
        config: String::new(),
    }];
    let (_patched, _report, res) = patch_mods_generic(&case.exe, &inputs, None, Some(&parsed)).expect("patch via profile");
    assert_eq!(res.method, ResolutionMethod::ExternalProfile);
    assert_eq!(res.table.sym(Sym::LOCAL_PLAYER_PED), Some(case.expected_syms.iter().find(|(s, _)| *s == Sym::LOCAL_PLAYER_PED).unwrap().1));
    prof.syms.clear();
}

/// When `VIPER_GAME_EXE` is set, runs pure dynamic inference against the real game executable and
/// asserts every inferred offset matches `viper_layout::game::SUPPORTED`.
#[test]
fn real_game_exe_golden_offsets() {
    let Ok(path) = std::env::var("VIPER_GAME_EXE") else {
        eprintln!("note: VIPER_GAME_EXE not set; skipping real-executable inference test");
        return;
    };
    let exe = std::fs::read(&path).expect("VIPER_GAME_EXE readable");
    let pe = Pe::parse(&exe).expect("real PE parses");
    let golden = GameTable::for_supported();

    let rules = default_pattern_rules();
    let resolved = infer_build(&pe, &exe, &rules).expect("infer_build on real exe");
    assert!(resolved.missed_rules.is_empty(), "missed rules on real exe: {:?}", resolved.missed_rules);
    assert_eq!(resolved.table.code_start, golden.code_start);
    assert_eq!(resolved.table.pdata_rva, golden.pdata_rva);
    assert_eq!(resolved.table.pdata_entries, golden.pdata_entries);
    for (i, &want) in golden.optional_imports.iter().enumerate() {
        assert_eq!(resolved.table.optional_imports[i], want, "optional import #{i}");
    }
    for (i, &got) in resolved.table.syms.iter().enumerate() {
        if got != 0 {
            assert_eq!(got, golden.syms[i], "sym {}", viper_layout::ALL_SYMS[i].name());
        }
    }
    for (i, &got) in resolved.table.field_offsets.iter().enumerate() {
        if got != 0 {
            assert_eq!(got, golden.field_offsets[i], "field {}", viper_layout::ALL_FIELD_OFFS[i].name());
        }
    }
    for c in g::COMMANDS {
        assert_eq!(resolve_native_rva(c.hash, &resolved.native_index, None), Some(c.handler.rva), "native {}", c.name);
    }
}
