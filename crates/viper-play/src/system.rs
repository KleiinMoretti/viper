//! What the launcher checks about this PC before the game starts (graphics adapters, free
//! memory), and how it explains a game that stopped (VIctory's crash log).

use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The game needs about this much commit memory (RAM plus paging file), in GiB.
const NEEDED_COMMIT_GIB: u64 = 33;

/// On hybrid-GPU systems where DXGI lists an integrated GPU before a discrete GPU (more dedicated
/// VRAM), writes Windows' per-app "High performance" preference (`GpuPreference=2;`) under
/// `HKCU\Software\Microsoft\DirectX\UserGpuPreferences` for `exe`, unless the user already set a
/// preference there. Takes effect for the child process (`--play` / `--warm` / external `victory.exe`)
/// spawned right after. Returns `true` if the preference was written just now.
pub fn ensure_high_performance_gpu(exe: &Path) -> bool {
    let adapters = adapters();
    let Some(first) = adapters.first() else {
        return false;
    };
    let Some(best) = adapters.iter().max_by_key(|a| a.dedicated_mb) else {
        return false;
    };
    // Only intervene when another hardware adapter has strictly more dedicated VRAM than adapter 0.
    if best.dedicated_mb <= first.dedicated_mb {
        return false;
    }
    let raw = exe.to_string_lossy();
    let exe_key = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
    match set_windows_gpu_preference(exe_key) {
        Ok(true) => {
            println!(
                "graphics preference: set Windows High Performance GPU for {exe_key} \
                 (DXGI adapter 0 was {} ({} MB), preferring {} ({} MB))",
                first.name, first.dedicated_mb, best.name, best.dedicated_mb
            );
            true
        }
        Ok(false) => false,
        Err(e) => {
            println!("graphics preference: could not set High Performance GPU for {exe_key}: {e}");
            false
        }
    }
}

/// Writes `GpuPreference=2;` for `exe_path` in `HKCU\Software\Microsoft\DirectX\UserGpuPreferences`
/// if no explicit preference (1 or 2) is already stored. Returns `Ok(true)` if written.
fn set_windows_gpu_preference(exe_path: &str) -> Result<bool, String> {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    const HKEY_CURRENT_USER: isize = 0x8000_0001u32 as i32 as isize;
    const KEY_READ: u32 = 0x0002_0019;
    const KEY_WRITE: u32 = 0x0002_0006;
    const REG_SZ: u32 = 1;

    #[link(name = "advapi32")]
    extern "system" {
        fn RegCreateKeyExW(
            key: isize,
            subkey: *const u16,
            reserved: u32,
            class: *const u16,
            options: u32,
            access: u32,
            security: *const c_void,
            result: *mut isize,
            disposition: *mut u32,
        ) -> i32;
        fn RegQueryValueExW(
            key: isize,
            name: *const u16,
            reserved: *mut u32,
            kind: *mut u32,
            data: *mut u8,
            size: *mut u32,
        ) -> i32;
        fn RegSetValueExW(
            key: isize,
            name: *const u16,
            reserved: u32,
            kind: u32,
            data: *const u8,
            size: u32,
        ) -> i32;
        fn RegCloseKey(key: isize) -> i32;
    }

    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain([0]).collect() };
    let subkey = wide(r"Software\Microsoft\DirectX\UserGpuPreferences");
    let name = wide(exe_path);
    let mut hkey: isize = 0;
    // SAFETY: valid NUL-terminated UTF-16 strings and output pointer.
    let rc = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            null(),
            0,
            KEY_READ | KEY_WRITE,
            null(),
            &mut hkey,
            null_mut(),
        )
    };
    if rc != 0 {
        return Err(format!("RegCreateKeyExW failed ({rc})"));
    }

    struct KeyGuard(isize);
    impl Drop for KeyGuard {
        fn drop(&mut self) {
            // SAFETY: handle opened by RegCreateKeyExW above.
            unsafe { RegCloseKey(self.0) };
        }
    }
    let _guard = KeyGuard(hkey);

    // Check existing value: preserve an explicit user choice (GpuPreference=1 or 2).
    let mut buf = [0u16; 128];
    let mut bytes = std::mem::size_of_val(&buf) as u32;
    let mut kind = 0u32;
    // SAFETY: `buf` holds `bytes` bytes.
    let qrc = unsafe {
        RegQueryValueExW(
            hkey,
            name.as_ptr(),
            null_mut(),
            &mut kind,
            buf.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if qrc == 0 && kind == REG_SZ {
        let words = (bytes as usize / 2).min(buf.len());
        let len = buf[..words].iter().position(|&c| c == 0).unwrap_or(words);
        let existing = String::from_utf16_lossy(&buf[..len]);
        if existing.contains("GpuPreference=2") || existing.contains("GpuPreference=1") {
            return Ok(false);
        }
    }

    let val = wide("GpuPreference=2;");
    // SAFETY: `val` is NUL-terminated UTF-16; length is in bytes including the NUL.
    let src = unsafe {
        RegSetValueExW(
            hkey,
            name.as_ptr(),
            0,
            REG_SZ,
            val.as_ptr().cast(),
            (val.len() * 2) as u32,
        )
    };
    if src != 0 {
        return Err(format!("RegSetValueExW failed ({src})"));
    }
    Ok(true)
}

/// One line per point worth knowing before the game starts, for the window and the log.
pub fn preflight(external_runtime: bool, gpu_pref_set: bool) -> Vec<String> {
    let mut notes = Vec::new();
    let adapters = adapters();
    let best = adapters.iter().max_by_key(|a| a.dedicated_mb);
    for (i, a) in adapters.iter().enumerate() {
        let tag = if gpu_pref_set {
            if best.is_some_and(|b| b.name == a.name && b.dedicated_mb == a.dedicated_mb) {
                " <- High Performance (used by game)"
            } else {
                ""
            }
        } else if i == 0 {
            " <- used"
        } else {
            ""
        };
        println!(
            "graphics adapter {i}: {} (vendor {:#06x}, {} MB dedicated){tag}",
            a.name,
            a.vendor,
            a.dedicated_mb,
        );
    }
    let chosen = if gpu_pref_set { best } else { adapters.first() };
    if let Some(a) = chosen {
        notes.push(format!("Graphics: {} ({} GB)", a.name, (a.dedicated_mb + 512) / 1024));
        if !gpu_pref_set {
            if let Some(b) = best {
                if b.dedicated_mb > a.dedicated_mb {
                    notes.push(format!(
                        "Note: Windows is routing this app to {} instead of {}. \
                         In Windows Settings -> System -> Display -> Graphics, set viper.exe to High Performance.",
                        a.name, b.name
                    ));
                }
            }
        }
        if a.vendor == VENDOR_NVIDIA && !external_runtime {
            println!(
                "note: VIctory's support for NVIDIA cards is newer than for AMD ones; if the game stops \
                 with \"device removed\", see the README (Troubleshoot Installation)"
            );
        }
    }
    if let Some((free, limit)) = commit_gib() {
        println!("memory: {free} GiB of {limit} GiB commit free (the game needs about {NEEDED_COMMIT_GIB})");
        if free < NEEDED_COMMIT_GIB {
            notes.push(format!(
                "Low memory: {free} GB free, the game needs about {NEEDED_COMMIT_GIB} GB (RAM plus paging file). \
                 Close other programs or enlarge the paging file."
            ));
        }
    }
    notes
}

const VENDOR_NVIDIA: u32 = 0x10DE;

/// One line on how to control the game here: an Xbox-style (XInput) controller if one is
/// connected, otherwise the keyboard (VIctory reads no other controllers).
pub fn controls() -> String {
    use windows_sys::Win32::UI::Input::XboxController::{XInputGetState, XINPUT_STATE};
    // SAFETY: plain queries into a zeroed struct.
    let pads = (0..4u32)
        .filter(|&i| unsafe {
            let mut st: XINPUT_STATE = std::mem::zeroed();
            XInputGetState(i, &mut st) == 0
        })
        .count();
    println!("xbox-style controllers connected: {pads}");
    if pads > 0 {
        "Controller connected.".into()
    } else {
        "No Xbox controller: keyboard WASD/IJKL sticks, arrows D-pad, Enter = A, Esc = menu \
         (PlayStation pads need DS4Windows or Steam Input)."
            .into()
    }
}

struct Adapter {
    name: String,
    vendor: u32,
    dedicated_mb: u64,
}

/// The hardware graphics adapters in DXGI's order; VIctory uses the first one (Windows' per-app
/// graphics preference changes the order).
fn adapters() -> Vec<Adapter> {
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE};
    let mut out = Vec::new();
    // SAFETY: plain DXGI queries; no device is made.
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else {
            return out;
        };
        let mut i = 0;
        while let Ok(a) = factory.EnumAdapters1(i) {
            i += 1;
            let Ok(d) = a.GetDesc1() else { continue };
            if d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                continue;
            }
            let len = d.Description.iter().position(|&c| c == 0).unwrap_or(d.Description.len());
            out.push(Adapter {
                name: String::from_utf16_lossy(&d.Description[..len]),
                vendor: d.VendorId,
                dedicated_mb: d.DedicatedVideoMemory as u64 >> 20,
            });
        }
    }
    out
}

/// Free and total commit memory (RAM plus paging file), in GiB.
fn commit_gib() -> Option<(u64, u64)> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: a plain query into a zeroed struct of the documented size.
    unsafe {
        let mut m: MEMORYSTATUSEX = std::mem::zeroed();
        m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        (GlobalMemoryStatusEx(&mut m) != 0).then(|| (m.ullAvailPageFile >> 30, m.ullTotalPageFile >> 30))
    }
}

/// What to tell the player when the game stopped with `code`: VIctory's crash report from this
/// start (if it wrote one), in plain words where the cause is known.
pub fn explain_stop(code: i32, since: SystemTime, log: &Path) -> String {
    let crash = newest_crash_log(since);
    let tail = crash.as_ref().map(|(_, t)| t.as_str()).unwrap_or("");
    let lower = tail.to_ascii_lowercase();
    let mut msg = if lower.contains("device removed") || lower.contains("host gpu failure") {
        "The game stopped: the graphics card refused one of the game's commands (\"device removed\").\n\
         Make sure your graphics driver is up to date and that VIper is the newest version. If it keeps \
         happening, the README's Troubleshoot Installation section has more."
            .to_string()
    } else if lower.contains("1455") || lower.contains("paging file") {
        "The game ran out of memory. Close other programs or enlarge the paging file (the game needs \
         about 33 GB of RAM plus paging file)."
            .to_string()
    } else {
        format!("The game stopped unexpectedly (code {:#x}).", code as u32)
    };
    if let Some((path, tail)) = &crash {
        let last: Vec<&str> = tail.lines().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect();
        msg.push_str(&format!("\n\nCrash report ({}):\n{}", path.display(), last.join("\n")));
    }
    msg.push_str(&format!("\n\nDetails: {}", log.display()));
    println!("{msg}");
    msg
}

/// The newest `crashes.log` VIctory wrote since `since`, with its last few KB.
fn newest_crash_log(since: SystemTime) -> Option<(PathBuf, String)> {
    let data = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("victory").join("data");
    let newest = std::fs::read_dir(&data)
        .ok()?
        .flatten()
        .map(|e| e.path().join("crashes.log"))
        .filter_map(|p| Some((p.metadata().ok()?.modified().ok()?, p)))
        .filter(|(t, _)| *t >= since)
        .max_by_key(|(t, _)| *t)?
        .1;
    let bytes = std::fs::read(&newest).ok()?;
    let tail = &bytes[bytes.len().saturating_sub(4096)..];
    Some((newest, String::from_utf8_lossy(tail).into_owned()))
}

/// Dedicated memory of the graphics adapter VIctory will use (DXGI's first), in MB.
pub fn first_adapter_vram_mb() -> Option<u64> {
    adapters().first().map(|a| a.dedicated_mb)
}

/// Free space where VIctory keeps its cache (its configured folder, by default under
/// `%LOCALAPPDATA%`), in GiB.
pub fn free_cache_gib() -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let dir = std::env::var_os("VICTORY_CACHE_DIR")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(|p| std::path::PathBuf::from(p).join("VIctory")))?;
    // The folder may not exist yet: ask about the nearest one that does.
    let dir = dir.ancestors().find(|d| d.exists())?.to_owned();
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0u64;
    // SAFETY: a plain query; `wide` is NUL-terminated and outlives the call.
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) };
    (ok != 0).then_some(free >> 30)
}
