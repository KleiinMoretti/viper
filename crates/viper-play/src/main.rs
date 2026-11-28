//! `viper.exe`: the whole of VIper for players, in one file.
//!
//! Double-click it: it finds your copy of the game (by its contents, next to itself, in the
//! current folder, the parent folder or their subfolders; otherwise it asks you to pick the
//! `.exe`), writes `<game>.viper` next to it with the built-in mod and its settings (only when
//! that file is missing or out of date; the original is never changed), and runs it with VIctory
//! in this process.
//!
//! Every DLL in the `mods` folder next to the game is linked in (see `viper_patch::mods`); the
//! folder is created with the built-in trainer in it on the first start. Before the game starts,
//! a newer signed VIper release and newer versions of store mods are installed
//! (`viper_patch::update`), unless `viper.toml` says `update = false`. The version an update
//! replaced is kept, and the window offers to go back to it (and forward again): the player
//! decides, nothing switches by itself.
//!
//! Command line: `viper [<game.exe or patched.exe>] [-- <arguments for the game>]`, plus the
//! `mods`, `store ...` and `update` commands. The game restarts itself by starting this program
//! again with the same arguments, so that form must keep working.
//!
//! On Windows it is a windowed program: double-clicked, it shows a small window with the steps
//! and a progress bar (see `ui`), never a console; its messages go to a log file. The command-line
//! uses print into the console they were started from.

// No console window when double-clicked.
#![cfg_attr(windows, windows_subsystem = "windows")]

// Hint NVIDIA Optimus and AMD Switchable Graphics drivers to prefer the discrete GPU.
// Exported from the PE image by build.rs on MSVC.
#[cfg(windows)]
#[used]
#[no_mangle]
pub static NvOptimusEnablement: u32 = 1;

#[cfg(windows)]
#[used]
#[no_mangle]
pub static AmdPowerXpressRequestHighPerformance: i32 = 1;

#[cfg(windows)]
mod d3d12;
#[cfg(windows)]
mod emulator;
#[cfg(windows)]
mod system;
#[cfg(windows)]
mod tuned;
#[cfg(windows)]
mod ui;
mod victory_patch;

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::exit;

use viper_patch::{easy, find, inspect};

const HELP: &str = "\
viper: patch your own copy of the game with VIper and run it with VIctory

USAGE:
  viper                         (or double-click it) find the game, patch it, run it
  viper <game.exe>              the same, for this file (or drop the file onto viper.exe)
  viper --no-mods               run your original copy, unmodified
  viper --runtime <victory.exe> run the game with another VIctory build instead of the built-in
                                one (or: runtime = \"<path>\" under [viper] in viper.toml)
  viper patch [<game.exe>]      only make the modded copy (after changing the mods folder)
  viper ... -- <arguments>      pass arguments to the game
  viper --license               licenses, and where the source code is

viper.exe is VIper linked with VIctory, licensed under the GPL-3.0-or-later. Settings: viper.toml
next to the game. Logs: %LOCALAPPDATA%\\VIper\\launcher.log (starting the game), viper.log next to
the game (the mods, once the game runs).
";

/// The VIctory-NVIDIA commit built in (the rev in Cargo.toml).
const VICTORY_REV: &str = "d12eb1b23da4cad2f551a3dd49e82a87e564122a";

/// `viper --license`: what the GPL asks to go with the program, since it ships as viper.exe alone.
fn license() -> String {
    format!(
        "viper.exe {version}: VIper, licensed under the GNU General Public License, version 3 or (at\n\
         your option) any later version, without any warranty. Complete source code:\n\
         \x20 VIper:          https://github.com/viper-community/viper/tree/v{version}\n\
         \x20 VIctory-NVIDIA: https://github.com/trustno1-coder/VIctory-NVIDIA/tree/{VICTORY_REV}\n\
         \x20                 (fork of VIctory: https://github.com/Marvisak/VIctory)\n\
         The menu font is DejaVu Sans (license below).\n\n\
         ==== GNU General Public License, version 3 ====\n\n{gpl}\n\
         ==== DejaVu fonts ====\n\n{dejavu}",
        version = env!("CARGO_PKG_VERSION"),
        gpl = include_str!("../../../LICENSE"),
        dejavu = include_str!("../../viper/menu/DejaVu-LICENSE"),
    )
}

/// Set by VIctory when the game restarts itself through this program.
const RELAUNCH_ENV: &str = "VICTORY_RELAUNCHED_FROM";

/// Internal: set when the player clicked "Update & Play" so the updated launcher proceeds straight
/// into launching the game after restarting itself.
const AUTO_PLAY_ENV: &str = "VIPER_AUTO_PLAY";

/// Ensures only one interactive `viper.exe` launcher instance runs at a time on Windows.
/// If another instance is already open, focuses its window and returns `false`.
#[cfg(windows)]
static SINGLE_INSTANCE_HANDLE: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

#[cfg(windows)]
fn acquire_single_instance() -> bool {
    use std::ffi::c_void;
    use std::ptr::null;
    use std::sync::atomic::Ordering;
    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, SW_RESTORE, SetForegroundWindow, ShowWindow,
    };

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateMutexW(attrs: *const c_void, initial_owner: i32, name: *const u16) -> HANDLE;
    }

    let name: Vec<u16> = "Local\\VIperLauncherSingleInstance\0".encode_utf16().collect();
    // SAFETY: valid NUL-terminated UTF-16 mutex name.
    let h = unsafe { CreateMutexW(null(), 0, name.as_ptr()) };
    if h.is_null() {
        return true;
    }
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        unsafe { CloseHandle(h) };
        let title: Vec<u16> = "VIper\0".encode_utf16().collect();
        let hwnd = unsafe { FindWindowW(null(), title.as_ptr()) };
        if !hwnd.is_null() {
            unsafe {
                ShowWindow(hwnd, SW_RESTORE);
                SetForegroundWindow(hwnd);
            }
        }
        return false;
    }
    SINGLE_INSTANCE_HANDLE.store(h as isize, Ordering::Release);
    true
}

#[cfg(windows)]
fn release_single_instance() {
    use std::sync::atomic::Ordering;
    use windows_sys::Win32::Foundation::CloseHandle;
    let h = SINGLE_INSTANCE_HANDLE.swap(0, Ordering::AcqRel);
    if h != 0 {
        unsafe { CloseHandle(h as windows_sys::Win32::Foundation::HANDLE) };
    }
}

#[cfg(not(windows))]
fn acquire_single_instance() -> bool {
    true
}

#[cfg(not(windows))]
fn release_single_instance() {}

fn main() {
    #[cfg(windows)]
    d3d12::match_d3d12_core();
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    // Asked by the updater before it installs this program: can it start and update itself?
    if std::env::args().nth(1).as_deref() == Some(viper_patch::update::SELF_TEST_ARG) {
        match viper_patch::update::self_test(env!("CARGO_PKG_VERSION")) {
            Ok(line) => {
                println!("{line}");
                exit(0)
            }
            Err(e) => {
                eprintln!("self-test failed: {e}");
                exit(1)
            }
        }
    }
    let first = args.first().and_then(|a| a.to_str()).unwrap_or("");
    // Command-line uses print into the console they were started from.
    let cli = matches!(first, "mods" | "store" | "update" | "rollback" | "patch")
        || args.iter().any(|a| matches!(a.to_str(), Some("-h" | "--help" | "--license")));
    if cli {
        #[cfg(windows)]
        ui::attach_console();
        if args.iter().any(|a| a == "--license") {
            print!("{}", license());
            exit(0);
        }
        if args.iter().any(|a| matches!(a.to_str(), Some("-h" | "--help"))) {
            print!("{HELP}\n{}", viper_patch::cli::HELP);
            exit(0);
        }
        if first == "patch" {
            exit(patch_only(args.get(1).map(PathBuf::from)));
        }
        // `viper mods`, `viper store ...`, `viper update`.
        let text: Vec<String> = args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
        if let Some(code) = viper_patch::cli::dispatch(&text) {
            exit(code);
        }
    }
    if std::env::var_os(RELAUNCH_ENV).is_none() && !acquire_single_instance() {
        exit(0);
    }
    exit(launcher(&args))
}

/// `viper patch [<game.exe>]`: makes the modded copy and stops.
fn patch_only(game: Option<PathBuf>) -> i32 {
    let result = game.map_or_else(find::game, Ok).and_then(|g| easy::ensure_patched(&g));
    match result {
        Ok(p) => {
            println!("modded copy ready: {}", p.display());
            0
        }
        Err(e) => {
            eprintln!("error: {e}");
            1
        }
    }
}

/// What the launcher does, step by step, as the window (or the console) shows it.
const STEPS: [&str; 6] = [
    "Checking for updates",
    "Finding your game",
    "Adding your mods",
    "Downloading default emulator",
    "Patching VIctory to allow modded game exe",
    "Starting the game",
];
const STEP_UPDATE: usize = 0;
const STEP_FIND: usize = 1;
const STEP_MODS: usize = 2;
const STEP_EMU: usize = 3;
const STEP_PATCH_VICTORY: usize = 4;
const STEP_START: usize = 5;

/// Where the launcher reports its progress.
trait Report {
    fn step(&self, i: usize);
    fn skip(&self, i: usize);
    fn status(&self, text: &str);
    /// The game is starting in process `pid`.
    #[cfg_attr(not(windows), allow(dead_code))]
    fn started(&self, pid: u32);
    /// Play, or play without mods: waits for the player to press Play (never autoplays).
    fn choose(&self, text: &str, mods_dir: &std::path::Path) -> Choice;
    /// Pauses at `step` in a waiting (yellow) state until the player clicks "Choose game exe file".
    fn wait_for_game(&self, _step: usize, _status: &str) -> Result<PathBuf, String> {
        find::game()
    }
    /// Returns a game `.exe` already picked via the launcher drawer before pressing Play, if any.
    fn picked_game_exe(&self) -> Option<PathBuf> {
        None
    }
    /// Sets the detected game folder so the Marketplace and Installed Mods tabs can inspect `mods/`.
    fn set_game_dir(&self, _dir: &std::path::Path) {}
    /// Offers switching to the other installed version: (the line with its `<a>` link, the
    /// question asked before switching).
    fn offer_switch(&self, _offer: Option<(String, String)>) {}
    /// Shows an available update in the launcher UI (large "Update & Play" + smaller "Play").
    fn set_update_available(&self, _offer: Option<viper_patch::update::Offer>) {}
    /// Sets the selected and previously added VIctory / custom runtimes, persisted in `dir`.
    fn set_runtimes(
        &self,
        _selected: Option<&str>,
        _saved: &[viper_patch::update::RuntimeEntry],
        _dir: &std::path::Path,
    ) {}
    /// Shows the "Become Beta Tester" toggle with its current state, persisted in `dir`.
    fn set_beta(&self, _enabled: bool, _dir: &std::path::Path) {}
}

/// What the player picked before the game starts.
#[cfg(windows)]
use ui::Choice;
#[cfg(not(windows))]
#[derive(Clone, Copy, PartialEq)]
#[allow(dead_code)]
enum Choice {
    Play,
    UpdateAndPlay,
    UpdateOnly,
    WithoutMods,
    Switch,
}

#[cfg(windows)]
impl Report for ui::Progress {
    fn step(&self, i: usize) {
        ui::Progress::step(self, i);
        println!("== {}", STEPS[i]);
    }
    fn skip(&self, i: usize) {
        ui::Progress::skip(self, i);
    }
    fn status(&self, text: &str) {
        ui::Progress::status(self, text);
        println!("{text}");
    }
    fn started(&self, pid: u32) {
        ui::Progress::ready(self, pid);
    }
    fn choose(&self, text: &str, mods_dir: &std::path::Path) -> Choice {
        let c = ui::Progress::choose(self, text, mods_dir);
        println!("choice: {c:?}");
        c
    }
    fn wait_for_game(&self, step: usize, status: &str) -> Result<PathBuf, String> {
        println!("waiting for game exe: {status}");
        ui::Progress::wait_for_game(self, step, status)
            .ok_or_else(|| "no game executable chosen".to_string())
    }
    fn picked_game_exe(&self) -> Option<PathBuf> {
        ui::Progress::picked_game_exe(self)
    }
    fn set_game_dir(&self, dir: &std::path::Path) {
        ui::Progress::set_game_dir(self, dir);
    }
    fn offer_switch(&self, offer: Option<(String, String)>) {
        ui::Progress::offer_switch(self, offer.map(|(link, confirm)| ui::Switch { link, confirm }));
    }
    fn set_update_available(&self, offer: Option<viper_patch::update::Offer>) {
        ui::Progress::set_update_available(self, offer);
    }
    fn set_runtimes(
        &self,
        selected: Option<&str>,
        saved: &[viper_patch::update::RuntimeEntry],
        dir: &std::path::Path,
    ) {
        ui::Progress::set_runtimes(self, selected, saved, dir);
    }
    fn set_beta(&self, enabled: bool, dir: &std::path::Path) {
        ui::Progress::set_beta(self, enabled, dir);
    }
}

/// Without a window (other systems): the steps as lines.
#[cfg(not(windows))]
struct Lines;
#[cfg(not(windows))]
impl Report for Lines {
    fn step(&self, i: usize) {
        println!("== {}", STEPS[i]);
    }
    fn skip(&self, _: usize) {}
    fn status(&self, text: &str) {
        println!("{text}");
    }
    fn started(&self, _: u32) {}
    fn choose(&self, _: &str, _: &std::path::Path) -> Choice {
        Choice::Play
    }
}

#[cfg(windows)]
fn launcher(args: &[OsString]) -> i32 {
    let log = ui::log_to_file();
    let since = std::time::SystemTime::now();
    let window = ui::Progress::open("VIper", &STEPS, &log);
    let (code, text) = match run(args, &window) {
        // The window closed itself when the game's window came up; the game has ended now.
        Ok(0) => return 0,
        Ok(code) => (code, system::explain_stop(code, since, &log)),
        Err(e) => (1, format!("{e}\n\nDetails: {}", log.display())),
    };
    if !window.fail(text) {
        return code;
    }
    // The player chose the other version on the problem screen.
    match switch_version(args) {
        Ok(code) => code,
        Err(e) => {
            ui::Progress::open("VIper", &[], &log).fail(format!("Could not switch versions: {e}"));
            1
        }
    }
}

#[cfg(not(windows))]
fn launcher(args: &[OsString]) -> i32 {
    match run(args, &Lines) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("error: {e}");
            1
        }
    }
}

fn run(args: &[OsString], r: &dyn Report) -> Result<i32, String> {
    let ours: Vec<&OsString> = args.iter().take_while(|a| *a != "--").collect();
    let game_args: Vec<&OsString> = args.iter().skip_while(|a| *a != "--").collect();
    let mut game: Option<PathBuf> = None;
    let mut runtime: Option<PathBuf> = None;
    let mut no_mods = false;
    let mut it = ours.into_iter();
    while let Some(a) = it.next() {
        match a.to_str() {
            Some("--no-mods") => no_mods = true,
            Some("--runtime") => {
                runtime = Some(it.next().ok_or("--runtime needs the path of a victory.exe")?.into());
            }
            Some(s) if s.starts_with('-') => return Err(format!("Unknown option {s}. Run \"viper --help\" for the options.")),
            _ if game.is_some() => return Err("More than one game file was given.".into()),
            _ => game = Some(PathBuf::from(a)),
        }
    }

    let program_dir = viper_patch::cli::program_dir();
    let was_beta = viper_patch::update::is_beta_tester(&program_dir);
    r.set_beta(was_beta, &program_dir);
    let saved_runtimes = viper_patch::update::saved_runtimes(&program_dir);
    let initial_selected = viper_patch::update::selected_runtime(&program_dir);
    r.set_runtimes(
        initial_selected.as_ref().map(|e| e.id.as_str()),
        &saved_runtimes,
        &program_dir,
    );

    let auto_play = std::env::var_os(AUTO_PLAY_ENV).is_some();
    if auto_play {
        std::env::remove_var(AUTO_PLAY_ENV);
    }
    let interactive = args.is_empty() && std::env::var_os(RELAUNCH_ENV).is_none() && !auto_play;
    if std::env::var_os(RELAUNCH_ENV).is_none() {
        r.step(STEP_UPDATE);
        r.status("Looking for a newer VIper...");
        if interactive {
            let opts = viper_patch::update::Options::default();
            match viper_patch::update::check_offer(&program_dir, &opts) {
                Ok(Some(offer)) => {
                    println!("update available: {} -> {}", offer.current, offer.version);
                    r.set_update_available(Some(offer));
                }
                Ok(None) => {}
                Err(e) => eprintln!("VIper: update check skipped: {e}"),
            }
        } else if !auto_play {
            if let Some(code) = update(args, true, false)? {
                return Ok(code);
            }
        }
    } else {
        // The game restarting itself: no update in between.
        r.skip(STEP_UPDATE);
    }
    r.offer_switch(switch_offer());

    let already_patched = game.as_ref().is_some_and(|p| std::fs::read(p).is_ok_and(|b| inspect(&b).is_ok()));
    if game.is_none() {
        // Check locally first, then fall back to the last user-selected game .exe, without
        // popping up a file picker on launcher startup.
        let found = find::find_local().or_else(|| {
            let saved = viper_patch::update::saved_game_exe(&program_dir)?;
            if saved.is_file() && find::validate_game(&saved).is_ok() {
                Some(saved)
            } else {
                None
            }
        });
        if let Some(local) = found {
            let local = std::path::absolute(&local).unwrap_or(local);
            let dir = local.parent().map(PathBuf::from).unwrap_or_default();
            r.set_game_dir(&dir);
            r.step(STEP_FIND);
            r.status(&format!("Found {}", local.display()));
            game = Some(local);
        }
    } else if let Some(ref g) = game {
        let abs = std::path::absolute(g).unwrap_or_else(|_| g.clone());
        let dir = abs.parent().map(PathBuf::from).unwrap_or_default();
        r.set_game_dir(&dir);
        r.step(STEP_FIND);
        r.status(&format!("Found {}", abs.display()));
        game = Some(abs);
    }

    // Double-clicked (no options, not a restart): Play / Update & Play / Update / Without mods.
    if interactive {
        #[cfg_attr(not(windows), allow(unused_mut))]
        let mut text = vec![match &game {
            Some(g) => format!("Ready: {}", g.file_name().unwrap_or_default().to_string_lossy()),
            None => "Press Play when ready — you'll be asked to choose your game .exe.".to_string(),
        }];
        #[cfg(windows)]
        text.push(system::controls());
        let mods_dir_hint = game
            .as_ref()
            .and_then(|g| g.parent())
            .unwrap_or(&program_dir)
            .join("mods");
        match r.choose(&text.join("\n"), &mods_dir_hint) {
            Choice::UpdateAndPlay => {
                r.step(STEP_UPDATE);
                r.status("Downloading and installing VIper update...");
                if let Some(code) = update(args, false, true)? {
                    return Ok(code);
                }
            }
            Choice::UpdateOnly => {
                r.step(STEP_UPDATE);
                r.status("Downloading and installing VIper update...");
                if let Some(code) = update(args, false, false)? {
                    return Ok(code);
                }
                return Ok(0);
            }
            Choice::WithoutMods => no_mods = true,
            Choice::Switch => return switch_version(args),
            Choice::Play => {}
        }
        if !was_beta && viper_patch::update::is_beta_tester(&program_dir) {
            r.step(STEP_UPDATE);
            r.status("Checking for beta updates...");
            if let Some(code) = update(args, true, false)? {
                return Ok(code);
            }
        }
    }

    let game = match r.picked_game_exe().or(game) {
        Some(p) => p,
        None => {
            r.step(STEP_FIND);
            let mut prompt = "Game executable not found in this folder. Choose your game .exe file to continue.".to_string();
            loop {
                let picked = r.wait_for_game(STEP_FIND, &prompt)?;
                match find::validate_game(&picked) {
                    Ok(()) => {
                        let abs = std::path::absolute(&picked).unwrap_or(picked);
                        let dir = abs.parent().map(PathBuf::from).unwrap_or_default();
                        let _ = viper_patch::update::set_saved_game_exe(&program_dir, &abs);
                        r.set_game_dir(&dir);
                        r.status(&format!("Found {}", abs.display()));
                        break abs;
                    }
                    Err(e) => {
                        prompt = format!("{e}\nChoose the supported game .exe file to continue.");
                    }
                }
            }
        }
    };
    let game_dir = game.parent().map(PathBuf::from).unwrap_or_default();

    let exe = if no_mods || already_patched {
        // Without mods, or already the modded copy (how the game names itself when it restarts).
        r.skip(STEP_MODS);
        game
    } else {
        r.step(STEP_MODS);
        r.status("Linking the mods in your mods folder into a copy of the game...\nYour original file is not changed.");
        let patched = easy::ensure_patched(&game)?;
        std::path::absolute(&patched).unwrap_or(patched)
    };

    enum ChosenRuntime {
        BuiltIn,
        Victory(PathBuf),
        Custom { name: String, command: String },
    }
    let chosen_runtime = if let Some(rt) = runtime {
        ChosenRuntime::Victory(rt)
    } else if let Some(entry) = viper_patch::update::selected_runtime(&program_dir) {
        match entry.kind {
            viper_patch::update::RuntimeKind::Victory { path } => ChosenRuntime::Victory(PathBuf::from(path)),
            viper_patch::update::RuntimeKind::Custom { command } => ChosenRuntime::Custom {
                name: entry.name,
                command,
            },
        }
    } else if let Some(rt) = runtime_setting(&game_dir) {
        ChosenRuntime::Victory(rt)
    } else {
        ChosenRuntime::BuiltIn
    };
    let is_builtin = matches!(chosen_runtime, ChosenRuntime::BuiltIn);

    // Download the default victory.exe from trustno1-coder/VIctory-NVIDIA (and Microsoft's D3D12
    // Agility SDK on Windows 10 / older Windows 11 where the inbox D3D12 stops before Shader Model
    // 6.6) on demand when using the default runtime.
    #[cfg(windows)]
    let default_victory_exe = if is_builtin {
        if !emulator::is_installed(&program_dir) || d3d12::needs_agility_sdk(&program_dir) {
            r.step(STEP_EMU);
            let path = emulator::ensure_downloaded(&program_dir, &|msg| r.status(msg))?;
            if d3d12::needs_agility_sdk(&program_dir) {
                d3d12::ensure_agility_sdk(&program_dir, &|msg| r.status(msg))?;
            }
            Some(path)
        } else {
            r.skip(STEP_EMU);
            Some(emulator::exe_path(&program_dir))
        }
    } else {
        r.skip(STEP_EMU);
        None
    };
    #[cfg(not(windows))]
    let default_victory_exe: Option<PathBuf> = {
        let _ = is_builtin;
        r.skip(STEP_EMU);
        None
    };

    // Resolve wrapper executables (e.g. Kelvaroq.exe -> native/kelvaroq-engine.exe) and patch any
    // victory.exe runtime's RETAIL_BUILD hash to match our patched game exe so VIctory's 1440p,
    // DLSS, and build identification work without modifying the original binary.
    let victory_source: Option<&std::path::Path> = match &chosen_runtime {
        ChosenRuntime::Victory(rt) => Some(rt.as_path()),
        ChosenRuntime::BuiltIn => default_victory_exe.as_deref(),
        ChosenRuntime::Custom { .. } => None,
    };
    let launch_victory = match victory_source {
        Some(rt) => {
            r.step(STEP_PATCH_VICTORY);
            r.status("Patching VIctory to allow modded game exe...");
            let resolved = victory_patch::resolve_runtime_exe(rt);
            if resolved != rt {
                println!(
                    "resolved runtime wrapper {} -> {}",
                    rt.display(),
                    resolved.display()
                );
            }
            match victory_patch::prepare(&resolved, &exe, &program_dir) {
                Ok(victory_patch::Outcome::Unchanged(p)) => Some(p),
                Ok(victory_patch::Outcome::Cached(p)) => {
                    println!("using cached patched VIctory runtime: {}", p.display());
                    Some(p)
                }
                Ok(victory_patch::Outcome::Patched { path, replacements }) => {
                    println!(
                        "patched VIctory runtime ({replacements} RETAIL_BUILD occurrence(s)): {}",
                        path.display()
                    );
                    Some(path)
                }
                Err(e) => {
                    eprintln!("VIper: could not patch VIctory runtime (using original): {e}");
                    Some(resolved)
                }
            }
        }
        None => {
            r.skip(STEP_PATCH_VICTORY);
            None
        }
    };

    // Ensure Windows routes the spawned game process to the discrete GPU when an iGPU is listed
    // first by DXGI (Windows 10/11 ignores NvOptimusEnablement in some hybrid setups).
    #[cfg(windows)]
    let gpu_exe = launch_victory.clone();
    #[cfg(windows)]
    let gpu_pref_set = gpu_exe.as_deref().is_some_and(system::ensure_high_performance_gpu);

    r.step(STEP_START);
    let mut notes = Vec::new();
    #[cfg(windows)]
    notes.extend(system::preflight(!is_builtin, gpu_pref_set));
    notes.push(match &chosen_runtime {
        ChosenRuntime::Victory(rt) => format!("Starting the game with {}...", rt.display()),
        ChosenRuntime::Custom { name, .. } => format!("Starting the game with {name}..."),
        ChosenRuntime::BuiltIn => "Starting the game...".into(),
    });
    r.status(&notes.join("\n"));
    println!("running {}", exe.display());

    // The game runs in a process of its own: when it stops, this one is still here to say why.
    let use_victory_play = matches!(&chosen_runtime, ChosenRuntime::Victory(_))
        && game_args.is_empty()
        && launch_victory.as_deref().is_some_and(victory_supports_play);
    let mut cmd = match &chosen_runtime {
        ChosenRuntime::Victory(_) | ChosenRuntime::BuiltIn => {
            let bin = launch_victory
                .as_deref()
                .ok_or_else(|| "running the game needs Windows; the patched file is ready".to_owned())?;
            let mut c = std::process::Command::new(bin);
            if use_victory_play {
                println!("runtime        {} play {}", bin.display(), exe.display());
                c.arg("play").arg(&exe);
                c.stdin(std::process::Stdio::null());
            } else {
                c.arg("run").arg(&exe).arg("--execute");
                c.args(&game_args);
            }
            // A VIctory build is a console program: no console window on the player's screen
            // (its output goes to the launcher's log).
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
            }
            c
        }
        ChosenRuntime::Custom { command, .. } => {
            let exe_str = exe.to_string_lossy();
            let expanded = if command.contains("{exe}") {
                command.replace("{exe}", &exe_str)
            } else {
                format!("{command} \"{exe_str}\"")
            };
            #[cfg(windows)]
            let c = {
                use std::os::windows::process::CommandExt;
                let mut c = std::process::Command::new("cmd");
                c.arg("/C").raw_arg(&expanded);
                c
            };
            #[cfg(not(windows))]
            let c = {
                let mut c = std::process::Command::new("sh");
                c.arg("-c").arg(&expanded);
                c
            };
            c
        }
    };
    cmd.current_dir(&game_dir);
    // VIctory's step-by-step messages fill gigabytes over a session: warnings and errors only,
    // unless the player asks for more (VICTORY_LOG=info).
    if std::env::var_os("VICTORY_LOG").is_none() && std::env::var_os("RUST_LOG").is_none() {
        cmd.env("VICTORY_LOG", "warn");
    }
    #[cfg(windows)]
    match &chosen_runtime {
        ChosenRuntime::BuiltIn => tuned::apply(&mut cmd, &program_dir, &exe, Some(&program_dir)),
        ChosenRuntime::Victory(rt) if !use_victory_play => {
            tuned::apply(&mut cmd, &program_dir, &exe, rt.parent())
        }
        ChosenRuntime::Victory(_) | ChosenRuntime::Custom { .. } => {}
    }
    let mut child = cmd.spawn().map_err(|e| match &chosen_runtime {
        ChosenRuntime::Victory(rt) => format!("Cannot start the runtime {}: {e}", rt.display()),
        ChosenRuntime::Custom { name, .. } => format!("Cannot start custom runtime {name}: {e}"),
        ChosenRuntime::BuiltIn => format!("Cannot start the game: {e}"),
    })?;
    r.started(child.id());
    let status = child.wait().map_err(|e| format!("lost the game's process: {e}"))?;
    // All 32 bits of the Windows process status.
    Ok(status.code().unwrap_or(1))
}

/// Returns true when an external `victory.exe` supports the `play` subcommand (VIctory-NVIDIA's
/// player entry point, which loads `%LOCALAPPDATA%\victory\victory-settings.txt` and tuned defaults).
fn victory_supports_play(rt: &std::path::Path) -> bool {
    let mut c = std::process::Command::new(rt);
    c.arg("play")
        .arg("--help")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    c.status().is_ok_and(|s| s.success())
}

/// `runtime = "<path>"` under `[viper]` in the game folder's viper.toml, if set.
fn runtime_setting(game_dir: &std::path::Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(game_dir.join("viper.toml")).ok()?;
    let (cfg, _) = viper_rt::config::Config::parse(&text);
    let v = cfg.get("viper.runtime")?.trim();
    (!v.is_empty()).then(|| {
        let p = PathBuf::from(v);
        if p.is_absolute() { p } else { game_dir.join(p) }
    })
}

/// Installs a newer signed release (and store mod updates) into the folder of this program.
/// When this program itself was replaced, runs the new one with the same arguments and returns
/// its exit code. A failed check is reported and the installed version runs.
fn update(args: &[OsString], ask: bool, auto_play: bool) -> Result<Option<i32>, String> {
    use viper_patch::update::{check_and_apply, check_and_apply_forced, Decision, Options, Outcome};
    // Capture the original exe path BEFORE `check_and_apply` renames it to `viper.previous.exe`.
    let exe = std::env::current_exe().map_err(|e| format!("cannot find this program: {e}"))?;
    let dir = viper_patch::cli::program_dir();
    let opts = Options {
        ask: if ask { viper_patch::prompt::ask } else { |_| Decision::Update },
        ..Options::default()
    };
    let result = if ask {
        check_and_apply(&dir, &opts)
    } else {
        check_and_apply_forced(&dir, &opts)
    };
    match result {
        Ok(Outcome::Updated { version, restart: true }) => {
            println!("VIper {version} installed; starting it");
            // Release the single-instance mutex and spawn the new binary detached so this old
            // process exits immediately instead of staying alive and locking files.
            release_single_instance();
            let mut cmd = std::process::Command::new(&exe);
            cmd.args(args);
            cmd.env(viper_patch::update::NO_UPDATE_ENV, "1");
            if auto_play {
                cmd.env(AUTO_PLAY_ENV, "1");
            }
            cmd.spawn()
                .map_err(|e| format!("cannot start the updated VIper: {e}"))?;
            Ok(Some(0))
        }
        Ok(Outcome::Updated { version, restart: false }) => {
            println!("VIper {version} installed");
            Ok(None)
        }
        Ok(Outcome::UpToDate | Outcome::Disabled | Outcome::Skipped) => Ok(None),
        Err(e) => {
            eprintln!("VIper: no update installed: {e}");
            Ok(None)
        }
    }
}

/// The other installed version the player can switch to, if an update kept one: the line
/// offering it and the question asked first.
fn switch_offer() -> Option<(String, String)> {
    let exe = std::env::current_exe().ok()?;
    let (_, other) = viper_patch::update::previous_version(&exe)?;
    let this = env!("CARGO_PKG_VERSION");
    if other == this {
        return None;
    }
    Some(if viper_patch::signed::is_newer(this, &other) {
        (
            format!("Trouble with VIper {this}? <a>Go back to VIper {other}</a>"),
            format!(
                "Go back to VIper {other}?\n\nVIper {this} is kept, so you can switch to it again from this \
                 window. It won't be offered as an update again; newer versions will be."
            ),
        )
    } else {
        (
            format!("VIper {other} is installed too. <a>Switch to VIper {other}</a>"),
            format!("Switch to VIper {other}?\n\nVIper {this} is kept, so you can switch back from this window."),
        )
    })
}

/// Switches to the other installed version (see `viper_patch::update::roll_back`) and runs it with
/// the same arguments, returning its exit code.
fn switch_version(args: &[OsString]) -> Result<i32, String> {
    let exe = std::env::current_exe().map_err(|e| format!("cannot find this program: {e}"))?;
    let dir = viper_patch::cli::program_dir();
    let now = viper_patch::update::roll_back(&dir, &exe, env!("CARGO_PKG_VERSION"))?;
    println!("switched to VIper {now}; starting it");
    release_single_instance();
    std::process::Command::new(&exe)
        .args(args)
        // Just chosen: no update check on the way in.
        .env(viper_patch::update::NO_UPDATE_ENV, "1")
        .spawn()
        .map_err(|e| format!("cannot start VIper {now}: {e}"))?;
    Ok(0)
}
