//! The launcher's window: what viper.exe shows instead of a console.
//!
//! Hosts the embedded single-file React UI (`ui/dist/index.html`) inside Windows' built-in
//! WebView2 via `wry`, with automatic fallback to plain Win32 controls if WebView2 is unavailable.
//!
//! The window runs on its own thread with its own message loop, so the work (and the game, which
//! VIctory runs in this process) stays on the main thread. The main thread talks to it by posting
//! messages; [`Progress`] wraps that.

use std::cell::RefCell;
use std::num::NonZeroIsize;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use raw_window_handle::{HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle};
use serde::{Deserialize, Serialize};
use viper_patch::update::{Offer, RuntimeEntry, RuntimeKind};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CreateFontW, CreateSolidBrush, GetSysColor, SetBkMode, SetTextColor, COLOR_WINDOW, HDC, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{
    InitCommonControlsEx, ICC_LINK_CLASS, ICC_PROGRESS_CLASS, INITCOMMONCONTROLSEX, NMHDR, NMLINK, NM_CLICK,
    NM_RETURN, PBM_SETPOS, PBM_SETRANGE32, PROGRESS_CLASSW,
};
use windows_sys::Win32::UI::HiDpi::{
    GetDpiForSystem, SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use wry::dpi::{PhysicalPosition, PhysicalSize};
use wry::{Rect as WryRect, WebView, WebViewBuilder};

/// Embedded single-file React launcher UI built from `crates/viper-play/ui`.
const UI_HTML: &str = include_str!("../ui/dist/index.html");

/// Default Cloudflare Mod Marketplace catalog URL (fallback if signed store-v1.toml is unavailable).
const MARKETPLACE_JSON_URL: &str = "https://viper-marketplace.viper-mods.workers.dev/mods.json";
/// Cloudflare Mod Suggestions upload endpoint (uploads under "Suggestion" tag, hidden from users).
const SUGGESTIONS_URL: &str = "https://viper-marketplace.viper-mods.workers.dev/suggestions";

/// A step's state, shown before its name.
#[derive(Clone, Copy, PartialEq)]
enum State {
    Todo,
    Now,
    Waiting,
    Done,
    Skipped,
    Failed,
}

impl State {
    fn as_str(self) -> &'static str {
        match self {
            State::Todo => "todo",
            State::Now => "now",
            State::Waiting => "waiting",
            State::Done => "done",
            State::Skipped => "skipped",
            State::Failed => "failed",
        }
    }
}

enum Msg {
    Step(usize),
    Skip(usize),
    Status(String),
    /// The game is starting in this process: close once its window shows (or after a while).
    Ready(u32),
    Fail(String),
    /// Offer Play / Update & Play / Without mods; waits until the user clicks (never autoplays).
    Choose(String, Sender<Choice>),
    /// Pause at `step` in yellow "waiting" state until the player picks the game .exe.
    NeedGame(usize, String, Sender<PathBuf>),
    /// Native file picker returned a game .exe path.
    GameExePicked(PathBuf),
    /// Detected game folder so Marketplace & Installed Mods can inspect `mods/`.
    GameDir(PathBuf),
    /// The other installed version the player can switch to (`None`: there is none).
    Switch(Option<Switch>),
    /// An available VIper update to display with a large "Update & Play" + smaller "Play" button.
    UpdateAvailable(Option<Offer>),
    /// Saved VIctory / custom runtimes and selected id, persisted in `dir`.
    Runtimes(Option<String>, Vec<RuntimeEntry>, PathBuf),
    /// Initial state of the "Become Beta Tester" toggle and the VIper folder where it is saved.
    Beta(bool, PathBuf),
    /// Background store refresh finished.
    StoreLoaded(Result<Vec<UiStoreMod>, String>),
    /// Background store action (install / remove / upgrade) finished.
    StoreActionDone(Option<String>),
    /// Background mod suggestion upload finished.
    SuggestionDone(Result<String, String>),
    /// Background update check after toggling "Become Beta Tester" finished.
    BetaCheckDone { enabled: bool, result: Result<Option<Offer>, String> },
    /// Native file picker returned a selected path for a UI field.
    FilePicked { target: String, path: String },
    /// JSON action posted by the React UI via `window.ipc.postMessage`.
    Ipc(String),
}

/// Switching to the other installed version (the one an update replaced, or the one left).
pub struct Switch {
    /// The line offering it; the part in `<a>...</a>` is the link.
    pub link: String,
    /// Asked (Yes/No) before switching.
    pub confirm: String,
}

/// What the player picked before the game starts.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Choice {
    Play,
    UpdateAndPlay,
    UpdateOnly,
    WithoutMods,
    /// Switch to the other installed version and start that one.
    Switch,
}

/// Posted to the window with a boxed [`Msg`] in `lParam`.
const WM_VIPER: u32 = WM_APP + 1;
const TIMER_GAME_WINDOW: usize = 1;
const ID_CLOSE: usize = 100;
const ID_LOG: usize = 101;
const ID_PLAY: usize = 102;
const ID_NO_MODS: usize = 103;
const ID_MODS_FOLDER: usize = 104;
const ID_CREDIT: usize = 105;
const ID_SWITCH: usize = 106;
const ID_BETA: usize = 107;
/// Allowed external links opened from the launcher.
const AX_URL: &str = "https://github.com/LooperSalty/AnyXboxX";
const VICTORY_NVIDIA_URL: &str = "https://github.com/trustno1-coder/VIctory-NVIDIA";
const VICTORY_URL: &str = "https://github.com/Marvisak/VIctory";
const REPO_URL: &str = "https://github.com/viper-community/viper";
const DISCORD_URL: &str = "https://discord.gg/4hbkVNgXy";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UiStep<'a> {
    name: &'a str,
    state: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UiSwitchOffer {
    prefix: String,
    link: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UiUpdateAvailable<'a> {
    version: &'a str,
    notes: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UiRuntimeItem<'a> {
    id: &'a str,
    name: &'a str,
    kind: &'static str,
    value: &'a str,
}

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct UiAuthor {
    name: String,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    socials: std::collections::BTreeMap<String, String>,
}

impl<'de> Deserialize<'de> for UiAuthor {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum RawAuthor {
            Name(String),
            Obj {
                name: String,
                #[serde(default)]
                socials: std::collections::BTreeMap<String, String>,
            },
        }
        match RawAuthor::deserialize(deserializer)? {
            RawAuthor::Name(name) => Ok(UiAuthor {
                name,
                socials: std::collections::BTreeMap::new(),
            }),
            RawAuthor::Obj { name, socials } => Ok(UiAuthor { name, socials }),
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UiStoreMod {
    id: String,
    name: String,
    version: String,
    author: UiAuthor,
    description: String,
    file: String,
    size: u64,
    #[serde(default)]
    url: String,
    #[serde(default)]
    sha256: String,
    #[serde(default)]
    ui_url: Option<String>,
    #[serde(default)]
    thumbnail_url: Option<String>,
    #[serde(default)]
    source: String,
    #[serde(default)]
    license: String,
    #[serde(default)]
    min_viper_version: Option<String>,
    #[serde(default)]
    installed: Option<String>,
    #[serde(default = "default_true")]
    compatible: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct UiInstalledMod {
    name: String,
    display_name: String,
    file: String,
    size: u64,
    enabled: bool,
    store_id: Option<String>,
    store_version: Option<String>,
    latest_version: Option<String>,
    has_update: bool,
    config_text: String,
    custom_ui_html: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UiState<'a> {
    version: &'static str,
    steps: Vec<UiStep<'a>>,
    progress: usize,
    status: &'a str,
    choosing: bool,
    waiting_for_game: bool,
    failed: bool,
    update_available: Option<UiUpdateAvailable<'a>>,
    selected_runtime: Option<&'a str>,
    runtimes: Vec<UiRuntimeItem<'a>>,
    beta_enabled: bool,
    beta_visible: bool,
    switch_offer: Option<UiSwitchOffer>,
    game_dir: Option<String>,
    store_mods: &'a [UiStoreMod],
    store_loading: bool,
    store_error: Option<&'a str>,
    store_busy_id: Option<&'a str>,
    installed_mods: &'a [UiInstalledMod],
    suggestion_submitting: bool,
    suggestion_result: Option<&'a str>,
    suggestion_error: Option<&'a str>,
    toast: Option<&'a str>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum IpcAction {
    Ready,
    Play,
    UpdateAndPlay,
    UpdateOnly,
    NoMods,
    ModsFolder,
    ToggleBeta { enabled: bool },
    SelectRuntime { id: Option<String> },
    AddRuntime { kind: String, name: String, value: String },
    BrowseVictory,
    PickFile { target: String },
    PickGameExe,
    Switch,
    OpenLog,
    Close,
    OpenUrl { url: String },
    StoreRefresh,
    StoreInstall { id: String },
    StoreRemove { id: String },
    StoreUpgradeAll,
    ModsRefresh,
    ModToggle { name: String, enabled: bool },
    ModUninstall { name: String },
    ModSaveConfig { name: String, config: String },
    SubmitSuggestion {
        name: String,
        version: String,
        description: String,
        author_name: String,
        #[serde(default)]
        author_github: String,
        #[serde(default)]
        author_discord: String,
        #[serde(default)]
        author_x: String,
        #[serde(default)]
        author_website: String,
        #[serde(default)]
        video_url: String,
        #[serde(default)]
        source: String,
        dll_path: String,
        #[serde(default)]
        ui_path: String,
        #[serde(default)]
        thumbnail_path: String,
    },
}

/// Fallback Win32 child controls (used only if WebView2 fails to initialize).
struct Win32Fallback {
    step_labels: Vec<(HWND, HWND)>,
    status: HWND,
    bar: HWND,
    close: HWND,
    open_log: HWND,
    play: HWND,
    no_mods: HWND,
    mods_folder: HWND,
    beta: HWND,
    switch: HWND,
}

struct Shared {
    steps: Vec<(String, State)>,
    status_text: String,
    fallback: Option<Win32Fallback>,
    /// The VIper folder where settings (beta, runtimes) are saved.
    program_dir: Option<PathBuf>,
    beta_enabled: bool,
    selected_runtime: Option<String>,
    runtimes: Vec<RuntimeEntry>,
    update_available: Option<Offer>,
    switch_offer: Option<Switch>,
    /// The player chose to switch from the problem screen.
    switch_chosen: bool,
    /// While the choices are up: who gets the answer (waits indefinitely until clicked).
    choosing: Option<Sender<Choice>>,
    /// While waiting at "Finding your game": who gets the chosen `.exe` path.
    waiting_for_game: Option<Sender<PathBuf>>,
    /// Game `.exe` picked by the user via the drawer before pressing Play.
    selected_game_exe: Option<PathBuf>,
    /// The game folder & mods folder.
    game_dir: Option<PathBuf>,
    mods_dir: Option<PathBuf>,
    store_mods: Vec<UiStoreMod>,
    store_loading: bool,
    store_error: Option<String>,
    store_busy_id: Option<String>,
    installed_mods: Vec<UiInstalledMod>,
    suggestion_submitting: bool,
    suggestion_result: Option<String>,
    suggestion_error: Option<String>,
    toast: Option<String>,
    failed: bool,
    ready_since: Option<Instant>,
    /// The game's process, whose window closes this one.
    game_pid: u32,
    /// Told when the window is gone.
    closed: Option<Sender<()>>,
    log: PathBuf,
    dpi: i32,
}

// SAFETY: the handles are only used on the window's thread; the rest is plain data.
unsafe impl Send for Shared {}

static STATE: OnceLock<Mutex<Shared>> = OnceLock::new();

thread_local! {
    static WEBVIEW: RefCell<Option<WebView>> = const { RefCell::new(None) };
}

/// What label painting needs for the Win32 fallback, kept outside the lock.
static PAINT_BG: AtomicIsize = AtomicIsize::new(0);
static PAINT_STATUS: AtomicIsize = AtomicIsize::new(0);
static PAINT_FAILED: AtomicBool = AtomicBool::new(false);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn state() -> std::sync::MutexGuard<'static, Shared> {
    STATE.get().expect("window state").lock().unwrap_or_else(|e| e.into_inner())
}

struct ParentHwnd(HWND);

impl HasWindowHandle for ParentHwnd {
    fn window_handle(&self) -> Result<WindowHandle<'_>, raw_window_handle::HandleError> {
        let nz = NonZeroIsize::new(self.0 as isize).ok_or(raw_window_handle::HandleError::Unavailable)?;
        let handle = Win32WindowHandle::new(nz);
        // SAFETY: `self.0` is a live HWND owned by this thread for the duration of the call.
        Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Win32(handle)) })
    }
}

/// Asks Windows 10/11 DWM to draw a dark titlebar for `hwnd`. Fails harmlessly on older builds.
fn enable_dark_titlebar(hwnd: HWND) {
    #[link(name = "dwmapi")]
    extern "system" {
        fn DwmSetWindowAttribute(
            hwnd: HWND,
            attr: u32,
            value: *const std::ffi::c_void,
            size: u32,
        ) -> i32;
    }
    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    let dark: i32 = 1;
    // SAFETY: valid HWND and 4-byte BOOL attribute value.
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&dark as *const i32).cast(),
            size_of::<i32>() as u32,
        );
    }
}

/// Initializes STA COM on the current thread (required by WebView2).
fn init_com_sta() {
    #[link(name = "ole32")]
    extern "system" {
        fn OleInitialize(reserved: *mut std::ffi::c_void) -> i32;
    }
    // SAFETY: plain STA COM initialization on our dedicated UI thread.
    unsafe {
        let _ = OleInitialize(null_mut());
    }
}

/// Splits `"Trouble with VIper 0.2.0? <a>Go back to VIper 0.1.5</a>"` into `(prefix, link)`.
fn split_switch_link(s: &str) -> UiSwitchOffer {
    if let (Some(a), Some(b)) = (s.find("<a>"), s.find("</a>")) {
        if a + 3 <= b {
            return UiSwitchOffer {
                prefix: s[..a].trim().to_owned(),
                link: s[a + 3..b].trim().to_owned(),
            };
        }
    }
    UiSwitchOffer {
        prefix: String::new(),
        link: s.to_owned(),
    }
}

const MARKETPLACE_STATE_FILE: &str = ".viper-marketplace.json";

#[derive(Clone, Default, Serialize, Deserialize)]
struct MarketplaceRecord {
    file: String,
    name: String,
    version: String,
    sha256: String,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct MarketplaceState {
    #[serde(default)]
    installed: std::collections::BTreeMap<String, MarketplaceRecord>,
}

impl MarketplaceState {
    fn load(mods_dir: &Path) -> Self {
        std::fs::read_to_string(mods_dir.join(MARKETPLACE_STATE_FILE))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }
    fn save(&self, mods_dir: &Path) {
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let _ = viper_patch::fetch::write_atomic(&mods_dir.join(MARKETPLACE_STATE_FILE), text.as_bytes());
        }
    }
}

fn file_sha256_hex(path: &Path) -> Option<String> {
    std::fs::read(path).ok().map(|b| viper_patch::signed::sha256_hex(&b))
}

fn default_display_name(stem: &str) -> String {
    if stem.eq_ignore_ascii_case("viper_trainer") {
        "Default Mod".to_string()
    } else {
        stem.to_string()
    }
}

/// Scans `game_dir/mods` for enabled (`.dll`) and disabled (`.dll.disabled`) mods, their TOML
/// configs, version info against the Marketplace catalog, and optional custom UI HTML.
fn scan_installed_mods(game_dir: &Path, store_mods: &[UiStoreMod]) -> Vec<UiInstalledMod> {
    let mods_dir = viper_patch::mods::dir(game_dir);
    let store_state = viper_patch::store::State::load(game_dir).unwrap_or_default();
    let mp_state = MarketplaceState::load(&mods_dir);
    let Ok(entries) = std::fs::read_dir(&mods_dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let file_name = entry.file_name().to_string_lossy().into_owned();
        let lower = file_name.to_ascii_lowercase();
        let (enabled, dll_name) = if lower.ends_with(".dll") {
            (true, file_name.clone())
        } else if let Some(stripped) = lower.strip_suffix(".disabled") {
            if stripped.ends_with(".dll") {
                (false, file_name[..file_name.len() - ".disabled".len()].to_string())
            } else {
                continue;
            }
        } else {
            continue;
        };
        let stem = dll_name
            .strip_suffix(".dll")
            .or_else(|| dll_name.strip_suffix(".DLL"))
            .unwrap_or(&dll_name)
            .to_string();
        let size = entry.metadata().map_or(0, |m| m.len());
        let config_text = std::fs::read_to_string(mods_dir.join(format!("{stem}.toml"))).unwrap_or_default();
        let custom_ui_html = std::fs::read_to_string(mods_dir.join(format!("{stem}.ui.html")))
            .or_else(|_| std::fs::read_to_string(mods_dir.join(&stem).join("ui.html")))
            .ok();
        let catalog_match = store_mods.iter().find(|m| m.file.eq_ignore_ascii_case(&dll_name));
        let mp_match = mp_state
            .installed
            .iter()
            .find(|(_, r)| r.file.eq_ignore_ascii_case(&dll_name));
        let store_match = store_state
            .installed
            .iter()
            .find(|(_, i)| i.file.eq_ignore_ascii_case(&dll_name));

        let store_id = catalog_match
            .map(|m| m.id.clone())
            .or_else(|| mp_match.map(|(id, _)| id.clone()))
            .or_else(|| store_match.map(|(id, _)| id.clone()));
        let display_name = catalog_match
            .map(|m| m.name.clone())
            .or_else(|| mp_match.map(|(_, r)| r.name.clone()).filter(|n| !n.is_empty()))
            .unwrap_or_else(|| default_display_name(&stem));
        let latest_version = catalog_match.map(|m| m.version.clone());
        let installed_version = catalog_match
            .and_then(|m| m.installed.clone())
            .or_else(|| mp_match.map(|(_, r)| r.version.clone()))
            .or_else(|| store_match.map(|(_, i)| i.version.clone()));
        let has_update = match (catalog_match, installed_version.as_deref()) {
            (Some(c), Some(inst)) => inst != c.version && c.compatible,
            _ => false,
        };

        out.push(UiInstalledMod {
            name: stem,
            display_name,
            file: dll_name,
            size,
            enabled,
            store_id,
            store_version: installed_version,
            latest_version,
            has_update,
            config_text,
            custom_ui_html,
        });
    }
    out.sort_by(|a, b| a.display_name.to_ascii_lowercase().cmp(&b.display_name.to_ascii_lowercase()));
    out
}

fn mod_stem(file: &str) -> &str {
    file.strip_suffix(".dll")
        .or_else(|| file.strip_suffix(".DLL"))
        .unwrap_or(file)
}

fn is_safe_mod_file(file: &str) -> bool {
    !file.is_empty()
        && !file.contains('/')
        && !file.contains('\\')
        && !file.contains("..")
        && file.to_ascii_lowercase().ends_with(".dll")
}

fn fetch_cloudflare_catalog() -> Result<Vec<UiStoreMod>, String> {
    #[derive(Deserialize)]
    struct CfCatalog {
        #[serde(default)]
        mods: Vec<UiStoreMod>,
    }
    let bytes = viper_patch::fetch::get(MARKETPLACE_JSON_URL, 1 << 20)?;
    let catalog: CfCatalog =
        serde_json::from_slice(&bytes).map_err(|e| format!("marketplace catalog: {e}"))?;
    Ok(catalog.mods)
}

fn install_mod_ui(mods_dir: &Path, file: &str, ui_url: Option<&str>) {
    let Some(url) = ui_url.map(str::trim).filter(|u| !u.is_empty()) else {
        return;
    };
    match viper_patch::fetch::get(url, 1 << 20) {
        Ok(bytes) => {
            let ui_dest = mods_dir.join(format!("{}.ui.html", mod_stem(file)));
            if let Err(e) = viper_patch::fetch::write_atomic(&ui_dest, &bytes) {
                eprintln!("VIper: could not write {}: {e}", ui_dest.display());
            }
        }
        Err(e) => {
            eprintln!("VIper: could not download UI from {url}: {e}");
        }
    }
}

fn install_from_cloudflare(game_dir: &Path, id: &str, cached: Option<UiStoreMod>) -> Result<String, String> {
    let m = match cached {
        Some(m) if !m.url.is_empty() && !m.sha256.is_empty() => m,
        _ => fetch_cloudflare_catalog()?
            .into_iter()
            .find(|m| m.id == id)
            .ok_or_else(|| format!("marketplace has no mod `{id}`"))?,
    };
    if !is_safe_mod_file(&m.file) {
        return Err(format!("invalid mod filename `{}`", m.file));
    }
    if let Some(min_v) = m.min_viper_version.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if viper_patch::signed::is_newer(min_v, env!("CARGO_PKG_VERSION")) {
            return Err(format!(
                "{} requires VIper v{min_v} or newer (you have v{}) — please update VIper first",
                m.name,
                env!("CARGO_PKG_VERSION")
            ));
        }
    }
    if m.url.is_empty() || m.sha256.is_empty() {
        return Err(format!("`{id}` is missing download URL or SHA-256"));
    }
    let data = viper_patch::fetch::get_checked(&m.url, m.size, &m.sha256)?;
    let mods_dir = viper_patch::mods::dir(game_dir);
    let dest = mods_dir.join(&m.file);
    viper_patch::fetch::write_atomic(&dest, &data)?;
    let disabled = mods_dir.join(format!("{}.disabled", m.file));
    if disabled.exists() {
        let _ = std::fs::remove_file(&disabled);
    }
    install_mod_ui(&mods_dir, &m.file, m.ui_url.as_deref());
    let mut mp_state = MarketplaceState::load(&mods_dir);
    mp_state.installed.insert(
        m.id.clone(),
        MarketplaceRecord {
            file: m.file.clone(),
            name: m.name.clone(),
            version: m.version.clone(),
            sha256: m.sha256.clone(),
        },
    );
    mp_state.save(&mods_dir);
    Ok(format!("Installed {} v{}", m.name, m.version))
}

fn remove_from_cloudflare(game_dir: &Path, id: &str, cached: Option<UiStoreMod>) -> Result<String, String> {
    let m = match cached {
        Some(m) if !m.file.is_empty() => m,
        _ => fetch_cloudflare_catalog()?
            .into_iter()
            .find(|m| m.id == id)
            .ok_or_else(|| format!("marketplace has no mod `{id}`"))?,
    };
    if !is_safe_mod_file(&m.file) {
        return Err(format!("invalid mod filename `{}`", m.file));
    }
    let mods_dir = viper_patch::mods::dir(game_dir);
    let active = mods_dir.join(&m.file);
    let disabled = mods_dir.join(format!("{}.disabled", m.file));
    let mut removed = false;
    for p in [&active, &disabled] {
        match std::fs::remove_file(p) {
            Ok(()) => removed = true,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("cannot delete {}: {e}", p.display())),
        }
    }
    let ui_path = mods_dir.join(format!("{}.ui.html", mod_stem(&m.file)));
    let _ = std::fs::remove_file(&ui_path);
    let mut mp_state = MarketplaceState::load(&mods_dir);
    mp_state.installed.remove(id);
    mp_state.save(&mods_dir);
    if !removed {
        return Err(format!("`{id}` is not installed"));
    }
    Ok(format!("Removed {}", m.name))
}

/// Fetches the Mod Marketplace catalog directly from the Cloudflare Marketplace JSON endpoint
/// (tracking per-mod versions & SHA-256 against `game_dir/mods` when `game_dir` is known).
fn fetch_store_mods(game_dir: Option<&Path>) -> Result<Vec<UiStoreMod>, String> {
    let mut mods = fetch_cloudflare_catalog()?;
    let Some(game_dir) = game_dir else {
        for m in &mut mods {
            if let Some(min_v) = m.min_viper_version.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                if viper_patch::signed::is_newer(min_v, env!("CARGO_PKG_VERSION")) {
                    m.compatible = false;
                }
            }
        }
        return Ok(mods);
    };
    let mods_dir = viper_patch::mods::dir(game_dir);
    let mp_state = MarketplaceState::load(&mods_dir);
    for m in &mut mods {
        if let Some(min_v) = m.min_viper_version.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            if viper_patch::signed::is_newer(min_v, env!("CARGO_PKG_VERSION")) {
                m.compatible = false;
            }
        }
        let active = mods_dir.join(&m.file);
        let disabled = mods_dir.join(format!("{}.disabled", m.file));
        let disk_path = if active.is_file() {
            Some(active)
        } else if disabled.is_file() {
            Some(disabled)
        } else {
            None
        };
        if let Some(p) = disk_path {
            let disk_sha = file_sha256_hex(&p);
            let same_hash = disk_sha
                .as_deref()
                .is_some_and(|h| !m.sha256.is_empty() && h.eq_ignore_ascii_case(&m.sha256));
            if same_hash {
                m.installed = Some(m.version.clone());
            } else if let Some(rec) = mp_state.installed.get(&m.id) {
                if rec.version != m.version {
                    m.installed = Some(rec.version.clone());
                } else {
                    m.installed = Some(format!("{}-old", rec.version));
                }
            } else {
                m.installed = Some("outdated".to_string());
            }
        }
    }
    Ok(mods)
}

/// The launcher window, seen from the main thread.
pub struct Progress {
    hwnd: isize,
    closed: Receiver<()>,
}

impl Progress {
    /// Opens the window with these steps. `log` is where the details go ("Open log").
    pub fn open(title: &str, steps: &[&str], log: &Path) -> Progress {
        let (ready_tx, ready_rx) = channel();
        let (closed_tx, closed_rx) = channel();
        let title = title.to_owned();
        let steps: Vec<(String, State)> = steps.iter().map(|s| ((*s).to_owned(), State::Todo)).collect();
        let log = log.to_owned();
        std::thread::spawn(move || window_thread(&title, steps, log, ready_tx, closed_tx));
        let hwnd = ready_rx.recv().unwrap_or(0);
        viper_patch::owner::set(hwnd);
        Progress { hwnd, closed: closed_rx }
    }

    fn post(&self, m: Msg) {
        if self.hwnd != 0 {
            post_msg(self.hwnd as HWND, m);
        }
    }

    /// Marks the earlier steps done and step `i` as the current one.
    pub fn step(&self, i: usize) {
        self.post(Msg::Step(i));
    }

    /// Marks step `i` as not needed this time.
    pub fn skip(&self, i: usize) {
        self.post(Msg::Skip(i));
    }

    /// The line under the progress bar.
    pub fn status(&self, text: impl Into<String>) {
        self.post(Msg::Status(text.into()));
    }

    /// The game is starting in process `pid`: the window closes once the game's window shows.
    pub fn ready(&self, pid: u32) {
        self.post(Msg::Ready(pid));
    }

    /// Offers Play / Update & Play / Without mods / Mods folder and waits until the player clicks.
    pub fn choose(&self, text: &str, mods_dir: &Path) -> Choice {
        state().mods_dir = Some(mods_dir.to_owned());
        let (tx, rx) = channel();
        self.post(Msg::Choose(text.to_owned(), tx));
        rx.recv().unwrap_or(Choice::Play)
    }

    /// Marks `step` as waiting (yellow) and waits until the player picks the game `.exe` file.
    pub fn wait_for_game(&self, step: usize, status: &str) -> Option<PathBuf> {
        let (tx, rx) = channel();
        self.post(Msg::NeedGame(step, status.to_owned(), tx));
        rx.recv().ok()
    }

    /// Returns a validated game `.exe` picked from the drawer before pressing Play, if any.
    pub fn picked_game_exe(&self) -> Option<PathBuf> {
        state().selected_game_exe.clone()
    }

    /// Sets the detected game folder so the Marketplace and Installed Mods tabs can inspect `mods/`.
    pub fn set_game_dir(&self, dir: &Path) {
        self.post(Msg::GameDir(dir.to_owned()));
    }

    /// Offers switching to the other installed version, with the choices and on a problem.
    pub fn offer_switch(&self, offer: Option<Switch>) {
        self.post(Msg::Switch(offer));
    }

    /// Shows an available update in the launcher UI ("Update & Play" + smaller "Play").
    pub fn set_update_available(&self, offer: Option<Offer>) {
        self.post(Msg::UpdateAvailable(offer));
    }

    /// Sets the saved VIctory / custom runtimes and currently selected runtime id.
    pub fn set_runtimes(&self, selected: Option<&str>, saved: &[RuntimeEntry], dir: &Path) {
        self.post(Msg::Runtimes(selected.map(str::to_owned), saved.to_vec(), dir.to_owned()));
    }

    /// Shows the "Become Beta Tester" toggle with its current state, persisted in `dir`.
    pub fn set_beta(&self, enabled: bool, dir: &Path) {
        self.post(Msg::Beta(enabled, dir.to_owned()));
    }

    /// Shows the problem and waits until the window is closed. If this window is gone already
    /// (it closes when the game's window shows), a new one shows the problem, with the same offer
    /// to switch versions. Returns whether the player chose to switch.
    pub fn fail(self, text: impl Into<String>) -> bool {
        let text = text.into();
        // SAFETY: a plain query.
        if self.hwnd == 0 || unsafe { IsWindow(self.hwnd as HWND) } == 0 {
            let (log, offer) = {
                let mut s = state();
                (s.log.clone(), s.switch_offer.take())
            };
            let again = Progress::open("VIper", &[], &log);
            again.post(Msg::Switch(offer));
            again.post(Msg::Fail(text));
            let _ = again.closed.recv();
            return state().switch_chosen;
        }
        self.post(Msg::Fail(text));
        let _ = self.closed.recv();
        state().switch_chosen
    }
}

fn post_msg(hwnd: HWND, m: Msg) {
    let p = Box::into_raw(Box::new(m));
    // SAFETY: the window's procedure takes the box back; if posting fails, we do.
    if unsafe { PostMessageW(hwnd, WM_VIPER, 0, p as LPARAM) } == 0 {
        drop(unsafe { Box::from_raw(p) });
    }
}

fn window_thread(title: &str, steps: Vec<(String, State)>, log: PathBuf, ready: Sender<isize>, closed: Sender<()>) {
    init_com_sta();
    // SAFETY: plain Win32 calls on this thread's own window.
    unsafe {
        // Sharp text on high-DPI screens, for this thread's window only (the game is left alone).
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let dpi = GetDpiForSystem().max(96) as i32;
        let px = |v: i32| v * dpi / 96;

        let icc = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_PROGRESS_CLASS | ICC_LINK_CLASS,
        };
        InitCommonControlsEx(&icc);
        let instance = GetModuleHandleW(null());
        let class = wide("VIperLauncher");
        let dark_bg = CreateSolidBrush(0x0013_0C0A); // #0a0c13 (BGR)
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance,
            hIcon: LoadIconW(null_mut(), IDI_APPLICATION),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: dark_bg,
            lpszMenuName: null(),
            lpszClassName: class.as_ptr(),
            hIconSm: null_mut(),
        };
        RegisterClassExW(&wc);

        let w = px(1060);
        let h_client = if steps.is_empty() { px(420) } else { px(700) };
        let style = WS_OVERLAPPEDWINDOW;
        let mut r = RECT { left: 0, top: 0, right: w, bottom: h_client };
        AdjustWindowRectEx(&mut r, style, 0, 0);
        let (ww, wh) = (r.right - r.left, r.bottom - r.top);
        let x = ((GetSystemMetrics(SM_CXSCREEN) - ww) / 2).max(0);
        let y = ((GetSystemMetrics(SM_CYSCREEN) - wh) / 2).max(0);
        let title_w = wide(title);
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            title_w.as_ptr(),
            style,
            x,
            y,
            ww,
            wh,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        enable_dark_titlebar(hwnd);

        // Try hosting the React UI in WebView2; fall back to plain Win32 controls if unavailable.
        let hwnd_raw = hwnd as isize;
        let webview = WebViewBuilder::new()
            .with_html(UI_HTML)
            .with_background_color((10, 12, 19, 255))
            .with_devtools(false)
            .with_bounds(WryRect {
                position: PhysicalPosition::new(0, 0).into(),
                size: PhysicalSize::new(w as u32, h_client as u32).into(),
            })
            .with_ipc_handler(move |req| {
                post_msg(hwnd_raw as HWND, Msg::Ipc(req.into_body()));
            })
            .build_as_child(&ParentHwnd(hwnd))
            .ok();

        let fallback = if let Some(wv) = webview {
            WEBVIEW.with(|slot| *slot.borrow_mut() = Some(wv));
            None
        } else {
            // Classic Win32 fallback when WebView2 runtime isn't installed.
            Some(build_win32_fallback(hwnd, instance, steps.len() as i32, px))
        };

        let fresh = Shared {
            steps,
            status_text: String::new(),
            fallback,
            program_dir: None,
            beta_enabled: false,
            selected_runtime: None,
            runtimes: Vec::new(),
            update_available: None,
            switch_offer: None,
            switch_chosen: false,
            choosing: None,
            waiting_for_game: None,
            selected_game_exe: None,
            game_dir: None,
            mods_dir: None,
            store_mods: Vec::new(),
            store_loading: false,
            store_error: None,
            store_busy_id: None,
            installed_mods: Vec::new(),
            suggestion_submitting: false,
            suggestion_result: None,
            suggestion_error: None,
            toast: None,
            failed: false,
            ready_since: None,
            game_pid: 0,
            closed: Some(closed),
            log,
            dpi,
        };
        PAINT_FAILED.store(false, Ordering::Relaxed);
        if let Err(m) = STATE.set(Mutex::new(fresh)) {
            *state() = m.into_inner().unwrap_or_else(|e| e.into_inner());
        }
        redraw(&state());
        ShowWindow(hwnd, SW_SHOWNORMAL);
        SetForegroundWindow(hwnd);
        let _ = ready.send(hwnd as isize);

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if IsDialogMessageW(hwnd, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        if let Some(tx) = state().closed.take() {
            let _ = tx.send(());
        }
    }
}

unsafe fn build_win32_fallback(
    hwnd: HWND,
    instance: windows_sys::Win32::Foundation::HMODULE,
    n: i32,
    px: impl Fn(i32) -> i32,
) -> Win32Fallback {
    let bg_color = GetSysColor(COLOR_WINDOW);
    let bg = CreateSolidBrush(bg_color);
    let (w, inner) = (px(480), px(432));
    let steps_top = px(76);
    let bar_top = steps_top + n * px(28) + px(10);
    let status_top = bar_top + px(26);
    let buttons_top = status_top + px(64);
    let beta_top = buttons_top + px(40);
    let switch_top = beta_top + px(28);
    let credit_top = switch_top + px(28);
    let h_client = credit_top + px(30);
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
    let mut r = RECT { left: 0, top: 0, right: w, bottom: h_client };
    AdjustWindowRectEx(&mut r, style, 0, 0);
    SetWindowPos(hwnd, null_mut(), 0, 0, r.right - r.left, r.bottom - r.top, SWP_NOMOVE | SWP_NOZORDER);

    let face = wide("Segoe UI");
    let font = |size: i32, weight: i32| CreateFontW(-px(size), 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr());
    let (big, normal) = (font(22, 600), font(15, 400));
    let child = |class: *const u16, text: &str, style: u32, x: i32, y: i32, w: i32, h: i32, id: usize, f| {
        let t = wide(text);
        let c = CreateWindowExW(
            0,
            class,
            t.as_ptr(),
            WS_CHILD | WS_VISIBLE | style,
            x,
            y,
            w,
            h,
            hwnd,
            id as HMENU,
            instance,
            null(),
        );
        SendMessageW(c, WM_SETFONT, f as WPARAM, 1);
        c
    };
    let static_class = wide("STATIC");
    let button_class = wide("BUTTON");
    child(static_class.as_ptr(), "VIper", 0, px(24), px(16), inner, px(32), 0, big);
    child(static_class.as_ptr(), "Getting your game ready", 0, px(24), px(46), inner, px(22), 0, normal);
    let step_labels: Vec<(HWND, HWND)> = (0..n)
        .map(|i| {
            let y = steps_top + i * px(28);
            let mark = child(static_class.as_ptr(), "", 0x80, px(24), y, px(24), px(24), 0, normal);
            let name = child(static_class.as_ptr(), "", 0x80, px(52), y, inner - px(28), px(24), 0, normal);
            (mark, name)
        })
        .collect();
    let bar = child(PROGRESS_CLASSW, "", 0, px(24), bar_top, inner, px(14), 0, normal);
    SendMessageW(bar, PBM_SETRANGE32, 0, 100);
    let status = child(static_class.as_ptr(), "", 0x80, px(24), status_top, inner, px(58), 0, normal);
    let open_log = child(button_class.as_ptr(), "Open log", BS_PUSHBUTTON as u32, w - px(24) - px(212), buttons_top, px(100), px(30), ID_LOG, normal);
    let close = child(button_class.as_ptr(), "Close", BS_DEFPUSHBUTTON as u32, w - px(24) - px(100), buttons_top, px(100), px(30), ID_CLOSE, normal);
    let play = child(button_class.as_ptr(), "Play", BS_DEFPUSHBUTTON as u32, w - px(24) - px(120), buttons_top, px(120), px(30), ID_PLAY, normal);
    let no_mods = child(button_class.as_ptr(), "Without mods", BS_PUSHBUTTON as u32, w - px(24) - px(252), buttons_top, px(120), px(30), ID_NO_MODS, normal);
    let mods_folder = child(button_class.as_ptr(), "Mods folder", BS_PUSHBUTTON as u32, px(24), buttons_top, px(110), px(30), ID_MODS_FOLDER, normal);
    let beta = child(
        button_class.as_ptr(),
        "Become Beta Tester",
        BS_AUTOCHECKBOX as u32 | WS_TABSTOP,
        px(24),
        beta_top,
        inner,
        px(22),
        ID_BETA,
        normal,
    );
    let link_class = wide("SysLink");
    let switch = child(link_class.as_ptr(), "", 0, px(24), switch_top, inner, px(20), ID_SWITCH, normal);
    child(
        link_class.as_ptr(),
        &format!("Runtime: <a href=\"{VICTORY_NVIDIA_URL}\">VIctory-NVIDIA</a> / <a href=\"{VICTORY_URL}\">VIctory</a>"),
        0,
        px(24),
        credit_top,
        inner,
        px(20),
        ID_CREDIT,
        normal,
    );
    for b in [open_log, close, play, no_mods, mods_folder, beta, switch] {
        ShowWindow(b, SW_HIDE);
    }
    PAINT_BG.store(bg as isize, Ordering::Relaxed);
    PAINT_STATUS.store(status as isize, Ordering::Relaxed);
    Win32Fallback {
        step_labels,
        status,
        bar,
        close,
        open_log,
        play,
        no_mods,
        mods_folder,
        beta,
        switch,
    }
}

/// Pushes the current state to the React WebView (or updates Win32 fallback controls).
fn redraw(s: &Shared) {
    let n = s.steps.len().max(1);
    let done = s
        .steps
        .iter()
        .filter(|(_, st)| matches!(st, State::Done | State::Skipped))
        .count();
    let pos = if s.ready_since.is_some() { 100 } else { done * 100 / n };

    let pushed = WEBVIEW.with(|slot| {
        let borrow = slot.borrow();
        let Some(wv) = borrow.as_ref() else {
            return false;
        };
        let ui_state = UiState {
            version: env!("CARGO_PKG_VERSION"),
            steps: s
                .steps
                .iter()
                .map(|(name, st)| UiStep {
                    name: name.as_str(),
                    state: st.as_str(),
                })
                .collect(),
            progress: pos,
            status: s.status_text.as_str(),
            choosing: s.choosing.is_some(),
            waiting_for_game: s.waiting_for_game.is_some(),
            failed: s.failed,
            update_available: s.update_available.as_ref().map(|u| UiUpdateAvailable {
                version: u.version.as_str(),
                notes: u.notes.as_str(),
            }),
            selected_runtime: s.selected_runtime.as_deref(),
            runtimes: s
                .runtimes
                .iter()
                .map(|r| match &r.kind {
                    RuntimeKind::Victory { path } => UiRuntimeItem {
                        id: r.id.as_str(),
                        name: r.name.as_str(),
                        kind: "victory",
                        value: path.as_str(),
                    },
                    RuntimeKind::Custom { command } => UiRuntimeItem {
                        id: r.id.as_str(),
                        name: r.name.as_str(),
                        kind: "custom",
                        value: command.as_str(),
                    },
                })
                .collect(),
            beta_enabled: s.beta_enabled,
            beta_visible: s.program_dir.is_some() && !s.steps.is_empty() && s.ready_since.is_none(),
            switch_offer: s.switch_offer.as_ref().map(|o| split_switch_link(&o.link)),
            game_dir: s.game_dir.as_ref().map(|p| p.display().to_string()),
            store_mods: &s.store_mods,
            store_loading: s.store_loading,
            store_error: s.store_error.as_deref(),
            store_busy_id: s.store_busy_id.as_deref(),
            installed_mods: &s.installed_mods,
            suggestion_submitting: s.suggestion_submitting,
            suggestion_result: s.suggestion_result.as_deref(),
            suggestion_error: s.suggestion_error.as_deref(),
            toast: s.toast.as_deref(),
        };
        if let Ok(json) = serde_json::to_string(&ui_state) {
            let script = format!("window.__VIPER_STATE__={json};window.__viperUpdate&&window.__viperUpdate({json});");
            let _ = wv.evaluate_script(&script);
        }
        true
    });
    if pushed {
        return;
    }

    let Some(fb) = &s.fallback else {
        return;
    };
    for ((name, st), &(mark_label, name_label)) in s.steps.iter().zip(&fb.step_labels) {
        let mark = match st {
            State::Todo => "\u{25CB}",
            State::Now => "\u{25B6}",
            State::Waiting => "!",
            State::Done => "\u{2714}",
            State::Skipped => "\u{2013}",
            State::Failed => "\u{2716}",
        };
        let (mark, name) = (wide(mark), wide(name));
        // SAFETY: live child windows of ours.
        unsafe {
            SetWindowTextW(mark_label, mark.as_ptr());
            SetWindowTextW(name_label, name.as_ptr());
        }
    }
    // SAFETY: as above.
    unsafe {
        SendMessageW(fb.bar, PBM_SETPOS, pos, 0);
        let status_w = wide(&s.status_text);
        SetWindowTextW(fb.status, status_w.as_ptr());
        let show = if s.failed { SW_SHOW } else { SW_HIDE };
        ShowWindow(fb.close, show);
        ShowWindow(fb.open_log, show);
        let choose = if s.choosing.is_some() { SW_SHOW } else { SW_HIDE };
        for b in [fb.play, fb.no_mods, fb.mods_folder] {
            ShowWindow(b, choose);
        }
        let beta = s.program_dir.is_some() && !s.steps.is_empty() && s.ready_since.is_none();
        ShowWindow(fb.beta, if beta { SW_SHOW } else { SW_HIDE });
        SendMessageW(fb.beta, BM_SETCHECK, usize::from(s.beta_enabled), 0);
        let switch = s.switch_offer.is_some() && (s.choosing.is_some() || s.failed);
        ShowWindow(fb.switch, if switch { SW_SHOW } else { SW_HIDE });
        let play = wide(if s.update_available.is_some() { "Update & Play" } else { "Play" });
        SetWindowTextW(fb.play, play.as_ptr());
    }
}

/// The visible top-level window of process `pid` (the game's), if it shows one.
fn game_window(pid: u32) -> Option<HWND> {
    struct Find {
        pid: u32,
        found: HWND,
    }
    unsafe extern "system" fn each(hwnd: HWND, l: LPARAM) -> i32 {
        let f = unsafe { &mut *(l as *mut Find) };
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        if pid == f.pid && unsafe { IsWindowVisible(hwnd) } != 0 && unsafe { GetWindow(hwnd, GW_OWNER) }.is_null() {
            f.found = hwnd;
            return 0;
        }
        1
    }
    unsafe {
        let mut find = Find { pid, found: null_mut() };
        EnumWindows(Some(each), &mut find as *mut Find as LPARAM);
        (!find.found.is_null()).then_some(find.found)
    }
}

fn spawn_file_picker(hwnd: HWND, target: String) {
    let (title, filter, def_ext) = match target.as_str() {
        "suggestion_dll" => (
            "VIper: select mod DLL",
            "Mod DLL (*.dll)\0*.dll\0All files (*.*)\0*.*\0\0",
            "dll",
        ),
        "suggestion_ui" => (
            "VIper: select mod config UI (HTML)",
            "HTML files (*.html;*.htm)\0*.html;*.htm\0All files (*.*)\0*.*\0\0",
            "html",
        ),
        "suggestion_thumb" => (
            "VIper: select thumbnail image",
            "Images (*.png;*.jpg;*.jpeg;*.webp)\0*.png;*.jpg;*.jpeg;*.webp\0All files (*.*)\0*.*\0\0",
            "png",
        ),
        "victory_exe" => (
            "VIper: select VIctory executable",
            "Executable (*.exe)\0*.exe\0All files (*.*)\0*.*\0\0",
            "exe",
        ),
        _ => (
            "VIper: select file",
            "All files (*.*)\0*.*\0\0",
            "",
        ),
    };
    let hwnd_raw = hwnd as isize;
    std::thread::spawn(move || {
        if let Some(path) = pick_native_file(title, filter, def_ext) {
            post_msg(
                hwnd_raw as HWND,
                Msg::FilePicked {
                    target,
                    path: path.display().to_string(),
                },
            );
        }
    });
}

fn pick_native_file(title: &str, filter_double_null: &str, def_ext: &str) -> Option<PathBuf> {
    use std::ffi::{c_void, OsString};
    use std::os::windows::ffi::OsStringExt;

    #[repr(C)]
    struct OpenFileNameW {
        struct_size: u32,
        owner: *mut c_void,
        instance: *mut c_void,
        filter: *const u16,
        custom_filter: *mut u16,
        max_cust_filter: u32,
        filter_index: u32,
        file: *mut u16,
        max_file: u32,
        file_title: *mut u16,
        max_file_title: u32,
        initial_dir: *const u16,
        title: *const u16,
        flags: u32,
        file_offset: u16,
        file_extension: u16,
        def_ext: *const u16,
        cust_data: isize,
        hook: *const c_void,
        template_name: *const u16,
        reserved_ptr: *mut c_void,
        reserved: u32,
        flags_ex: u32,
    }

    const OFN_HIDEREADONLY: u32 = 0x4;
    const OFN_NOCHANGEDIR: u32 = 0x8;
    const OFN_PATHMUSTEXIST: u32 = 0x800;
    const OFN_FILEMUSTEXIST: u32 = 0x1000;
    const OFN_DONTADDTORECENT: u32 = 0x0200_0000;
    const OFN_EXPLORER: u32 = 0x8_0000;

    #[link(name = "comdlg32")]
    extern "system" {
        fn GetOpenFileNameW(ofn: *mut OpenFileNameW) -> i32;
    }
    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(reserved: *mut c_void, model: u32) -> i32;
    }

    let filter: Vec<u16> = filter_double_null.encode_utf16().collect();
    let title_w = wide(title);
    let def_ext_w = (!def_ext.is_empty()).then(|| wide(def_ext));
    let mut file = vec![0u16; 32 * 1024];
    let mut ofn = OpenFileNameW {
        struct_size: std::mem::size_of::<OpenFileNameW>() as u32,
        owner: null_mut(),
        instance: null_mut(),
        filter: filter.as_ptr(),
        custom_filter: null_mut(),
        max_cust_filter: 0,
        filter_index: 1,
        file: file.as_mut_ptr(),
        max_file: file.len() as u32,
        file_title: null_mut(),
        max_file_title: 0,
        initial_dir: null(),
        title: title_w.as_ptr(),
        flags: OFN_EXPLORER
            | OFN_FILEMUSTEXIST
            | OFN_PATHMUSTEXIST
            | OFN_HIDEREADONLY
            | OFN_NOCHANGEDIR
            | OFN_DONTADDTORECENT,
        file_offset: 0,
        file_extension: 0,
        def_ext: def_ext_w.as_ref().map_or(null(), |d| d.as_ptr()),
        cust_data: 0,
        hook: null(),
        template_name: null(),
        reserved_ptr: null_mut(),
        reserved: 0,
        flags_ex: 0,
    };
    unsafe {
        CoInitializeEx(null_mut(), 0x2);
        if GetOpenFileNameW(&mut ofn) == 0 {
            return None;
        }
    }
    let len = file.iter().position(|&c| c == 0).unwrap_or(file.len());
    Some(OsString::from_wide(&file[..len]).into())
}

fn spawn_store_refresh(hwnd: HWND, game_dir: Option<PathBuf>) {
    let hwnd_raw = hwnd as isize;
    std::thread::spawn(move || {
        let res = fetch_store_mods(game_dir.as_deref());
        post_msg(hwnd_raw as HWND, Msg::StoreLoaded(res));
    });
}

fn handle_ipc(hwnd: HWND, body: &str) {
    let Ok(action) = serde_json::from_str::<IpcAction>(body) else {
        return;
    };
    match action {
        IpcAction::Ready => {
            let s = state();
            redraw(&s);
        }
        IpcAction::Play | IpcAction::UpdateAndPlay | IpcAction::UpdateOnly | IpcAction::NoMods => {
            let choice = match action {
                IpcAction::Play => Choice::Play,
                IpcAction::UpdateAndPlay => Choice::UpdateAndPlay,
                IpcAction::UpdateOnly => Choice::UpdateOnly,
                IpcAction::NoMods => Choice::WithoutMods,
                _ => unreachable!(),
            };
            let mut s = state();
            if let Some(tx) = s.choosing.take() {
                let _ = tx.send(choice);
            }
            redraw(&s);
        }
        IpcAction::ModsFolder => {
            if let Some(dir) = state().mods_dir.clone() {
                let _ = std::fs::create_dir_all(&dir);
                let _ = std::process::Command::new("explorer.exe").arg(dir).spawn();
            }
        }
        IpcAction::ToggleBeta { enabled } => {
            let dir = {
                let mut s = state();
                s.beta_enabled = enabled;
                if enabled {
                    s.toast = Some("Checking for beta updates...".into());
                }
                redraw(&s);
                s.program_dir.clone()
            };
            if let Some(dir) = dir {
                match viper_patch::update::set_beta_tester(&dir, enabled) {
                    Ok(()) => println!("beta tester: {}", if enabled { "on" } else { "off" }),
                    Err(e) => eprintln!("VIper: could not save beta tester setting: {e}"),
                }
                let hwnd_raw = hwnd as isize;
                std::thread::spawn(move || {
                    let opts = viper_patch::update::Options {
                        current_version: env!("CARGO_PKG_VERSION").into(),
                        ..Default::default()
                    };
                    let result = viper_patch::update::check_offer_now(&dir, &opts);
                    post_msg(hwnd_raw as HWND, Msg::BetaCheckDone { enabled, result });
                });
            }
        }
        IpcAction::SelectRuntime { id } => {
            let dir = {
                let mut s = state();
                s.selected_runtime = id.clone();
                redraw(&s);
                s.program_dir.clone()
            };
            if let Some(dir) = dir {
                if let Err(e) = viper_patch::update::select_runtime(&dir, id.as_deref()) {
                    eprintln!("VIper: could not save runtime selection: {e}");
                }
            }
        }
        IpcAction::AddRuntime { kind, name, value } => {
            let dir = state().program_dir.clone();
            if let Some(dir) = dir {
                let rt_kind = if kind == "custom" {
                    RuntimeKind::Custom { command: value }
                } else {
                    RuntimeKind::Victory { path: value }
                };
                match viper_patch::update::add_runtime(&dir, &name, rt_kind) {
                    Ok(entry) => {
                        let mut s = state();
                        s.runtimes = viper_patch::update::saved_runtimes(&dir);
                        s.selected_runtime = Some(entry.id);
                        s.toast = Some(format!("Added {}", entry.name));
                        redraw(&s);
                    }
                    Err(e) => {
                        let mut s = state();
                        s.toast = Some(format!("Could not add runtime: {e}"));
                        redraw(&s);
                    }
                }
            }
        }
        IpcAction::BrowseVictory => {
            spawn_file_picker(hwnd, "victory_exe".into());
        }
        IpcAction::PickFile { target } => {
            spawn_file_picker(hwnd, target);
        }
        IpcAction::PickGameExe => {
            let hwnd_raw = hwnd as isize;
            std::thread::spawn(move || {
                if let Some(path) = pick_native_file(
                    "VIper: select game exe",
                    "Game executable (*.exe)\0*.exe\0\0",
                    "exe",
                ) {
                    post_msg(hwnd_raw as HWND, Msg::GameExePicked(path));
                }
            });
        }
        IpcAction::Switch => switch_clicked(hwnd),
        IpcAction::OpenLog => {
            let log = state().log.clone();
            let _ = std::process::Command::new("notepad.exe").arg(log).spawn();
        }
        IpcAction::Close => unsafe {
            DestroyWindow(hwnd);
        },
        IpcAction::OpenUrl { url } => {
            let allowed = url.starts_with("https://")
                && !url.contains(|c: char| c.is_whitespace() || c == '"' || c == '\'');
            if allowed {
                let _ = std::process::Command::new("explorer.exe").arg(url).spawn();
            }
        }
        IpcAction::StoreRefresh => {
            let game_dir = {
                let mut s = state();
                s.store_loading = true;
                s.store_error = None;
                redraw(&s);
                s.game_dir.clone()
            };
            spawn_store_refresh(hwnd, game_dir);
        }
        IpcAction::StoreInstall { id } => {
            let (game_dir, cached) = {
                let mut s = state();
                s.store_busy_id = Some(id.clone());
                let cached = s.store_mods.iter().find(|m| m.id == id).cloned();
                redraw(&s);
                (s.game_dir.clone(), cached)
            };
            if let Some(dir) = game_dir {
                let hwnd_raw = hwnd as isize;
                std::thread::spawn(move || {
                    let msg = match viper_patch::store::install(&dir, &id, |l| println!("{l}")) {
                        Ok(_) => {
                            if let Some(m) = cached.as_ref() {
                                install_mod_ui(&viper_patch::mods::dir(&dir), &m.file, m.ui_url.as_deref());
                            }
                            Some(format!("Installed {id}"))
                        }
                        Err(store_err) => match install_from_cloudflare(&dir, &id, cached) {
                            Ok(ok_msg) => Some(ok_msg),
                            Err(cf_err) => Some(format!("Install failed: {cf_err} ({store_err})")),
                        },
                    };
                    post_msg(hwnd_raw as HWND, Msg::StoreActionDone(msg));
                });
            }
        }
        IpcAction::StoreRemove { id } => {
            let (game_dir, cached) = {
                let mut s = state();
                s.store_busy_id = Some(id.clone());
                let cached = s.store_mods.iter().find(|m| m.id == id).cloned();
                redraw(&s);
                (s.game_dir.clone(), cached)
            };
            if let Some(dir) = game_dir {
                let hwnd_raw = hwnd as isize;
                std::thread::spawn(move || {
                    let msg = match viper_patch::store::remove(&dir, &id) {
                        Ok(_) => Some(format!("Removed {id}")),
                        Err(store_err) => match remove_from_cloudflare(&dir, &id, cached) {
                            Ok(ok_msg) => Some(ok_msg),
                            Err(cf_err) => Some(format!("Remove failed: {cf_err} ({store_err})")),
                        },
                    };
                    post_msg(hwnd_raw as HWND, Msg::StoreActionDone(msg));
                });
            }
        }
        IpcAction::StoreUpgradeAll => {
            let (game_dir, cached_mods) = {
                let mut s = state();
                s.store_loading = true;
                redraw(&s);
                (s.game_dir.clone(), s.store_mods.clone())
            };
            if let Some(dir) = game_dir {
                let hwnd_raw = hwnd as isize;
                std::thread::spawn(move || {
                    let mut updated = 0usize;
                    if let Ok(n) = viper_patch::store::upgrade_all(&dir, |l| println!("{l}")) {
                        updated += n.len();
                    }
                    let mods = if cached_mods.is_empty() {
                        fetch_store_mods(Some(&dir)).unwrap_or_default()
                    } else {
                        cached_mods
                    };
                    let mut last_err = None;
                    for m in mods {
                        if m.compatible && m.installed.as_deref().is_some_and(|v| v != m.version) {
                            match install_from_cloudflare(&dir, &m.id, Some(m.clone())) {
                                Ok(_) => updated += 1,
                                Err(e) => last_err = Some(e),
                            }
                        }
                    }
                    let msg = if let Some(e) = last_err {
                        Some(format!("Updated {updated} mod(s); error: {e}"))
                    } else if updated == 0 {
                        Some("All mods are up to date".into())
                    } else {
                        Some(format!("Updated {updated} mod(s)"))
                    };
                    post_msg(hwnd_raw as HWND, Msg::StoreActionDone(msg));
                });
            }
        }
        IpcAction::ModsRefresh => {
            let mut s = state();
            if let Some(dir) = s.game_dir.clone() {
                s.installed_mods = scan_installed_mods(&dir, &s.store_mods);
                redraw(&s);
            }
        }
        IpcAction::ModToggle { name, enabled } => {
            let mut s = state();
            if let Some(dir) = s.game_dir.clone() {
                let mods_dir = viper_patch::mods::dir(&dir);
                let active = mods_dir.join(format!("{name}.dll"));
                let disabled = mods_dir.join(format!("{name}.dll.disabled"));
                let res = if enabled {
                    std::fs::rename(&disabled, &active)
                } else {
                    std::fs::rename(&active, &disabled)
                };
                if let Err(e) = res {
                    s.toast = Some(format!("Could not toggle {name}: {e}"));
                }
                s.installed_mods = scan_installed_mods(&dir, &s.store_mods);
                redraw(&s);
            }
        }
        IpcAction::ModUninstall { name } => {
            let mut s = state();
            if let Some(dir) = s.game_dir.clone() {
                let mods_dir = viper_patch::mods::dir(&dir);
                let dll_name = format!("{name}.dll");
                let active = mods_dir.join(&dll_name);
                let disabled = mods_dir.join(format!("{name}.dll.disabled"));
                let ui_path = mods_dir.join(format!("{name}.ui.html"));
                let _ = std::fs::remove_file(&active);
                let _ = std::fs::remove_file(&disabled);
                let _ = std::fs::remove_file(&ui_path);
                let mut mp_state = MarketplaceState::load(&mods_dir);
                mp_state.installed.retain(|_, r| !r.file.eq_ignore_ascii_case(&dll_name));
                mp_state.save(&mods_dir);
                if let Some(id) = s
                    .store_mods
                    .iter()
                    .find(|m| m.file.eq_ignore_ascii_case(&dll_name))
                    .map(|m| m.id.clone())
                {
                    let _ = viper_patch::store::remove(&dir, &id);
                }
                for m in &mut s.store_mods {
                    if m.file.eq_ignore_ascii_case(&dll_name) {
                        m.installed = None;
                    }
                }
                s.toast = Some(format!("Uninstalled {}", default_display_name(&name)));
                s.installed_mods = scan_installed_mods(&dir, &s.store_mods);
                redraw(&s);
            }
        }
        IpcAction::ModSaveConfig { name, config } => {
            let mut s = state();
            if let Some(dir) = s.game_dir.clone() {
                let mods_dir = viper_patch::mods::dir(&dir);
                let _ = std::fs::create_dir_all(&mods_dir);
                let path = mods_dir.join(format!("{name}.toml"));
                match std::fs::write(&path, config.as_bytes()) {
                    Ok(()) => s.toast = Some(format!("Saved mods/{name}.toml")),
                    Err(e) => s.toast = Some(format!("Could not save config: {e}")),
                }
                s.installed_mods = scan_installed_mods(&dir, &s.store_mods);
                redraw(&s);
            }
        }
        IpcAction::SubmitSuggestion {
            name,
            version,
            description,
            author_name,
            author_github,
            author_discord,
            author_x,
            author_website,
            video_url,
            source,
            dll_path,
            ui_path,
            thumbnail_path,
        } => {
            {
                let mut s = state();
                s.suggestion_submitting = true;
                s.suggestion_result = None;
                s.suggestion_error = None;
                redraw(&s);
            }
            let hwnd_raw = hwnd as isize;
            std::thread::spawn(move || {
                let res = (|| -> Result<String, String> {
                    let dll = PathBuf::from(dll_path.trim());
                    if !dll.is_file() {
                        return Err(format!("DLL file not found: {}", dll.display()));
                    }
                    let mut socials = std::collections::BTreeMap::new();
                    if !author_github.trim().is_empty() {
                        socials.insert("github", author_github.trim());
                    }
                    if !author_discord.trim().is_empty() {
                        socials.insert("discord", author_discord.trim());
                    }
                    if !author_x.trim().is_empty() {
                        socials.insert("x", author_x.trim());
                    }
                    if !author_website.trim().is_empty() {
                        socials.insert("website", author_website.trim());
                    }
                    let socials_json = serde_json::to_string(&socials).unwrap_or_else(|_| "{}".into());
                    let mut cmd = std::process::Command::new("curl");
                    #[cfg(windows)]
                    cmd.arg("--ssl-revoke-best-effort");
                    cmd.args(["-sS", "-X", "POST", SUGGESTIONS_URL])
                        .args(["-F", &format!("name={}", name.trim())])
                        .args(["-F", &format!("version={}", version.trim())])
                        .args(["-F", &format!("description={}", description.trim())])
                        .args(["-F", &format!("authorName={}", author_name.trim())])
                        .args(["-F", &format!("authorSocials={socials_json}")])
                        .args(["-F", &format!("dll=@{}", dll.display())]);
                    if !video_url.trim().is_empty() {
                        cmd.args(["-F", &format!("videoUrl={}", video_url.trim())]);
                    }
                    if !source.trim().is_empty() {
                        cmd.args(["-F", &format!("source={}", source.trim())]);
                    }
                    if !ui_path.trim().is_empty() {
                        let p = PathBuf::from(ui_path.trim());
                        if !p.is_file() {
                            return Err(format!("UI HTML file not found: {}", p.display()));
                        }
                        cmd.args(["-F", &format!("ui=@{}", p.display())]);
                    }
                    if !thumbnail_path.trim().is_empty() {
                        let p = PathBuf::from(thumbnail_path.trim());
                        if !p.is_file() {
                            return Err(format!("Thumbnail file not found: {}", p.display()));
                        }
                        cmd.args(["-F", &format!("thumbnail=@{}", p.display())]);
                    }
                    #[cfg(windows)]
                    {
                        use std::os::windows::process::CommandExt;
                        cmd.creation_flags(0x0800_0000);
                    }
                    let out = cmd.output().map_err(|e| format!("failed to run curl: {e}"))?;
                    let body = String::from_utf8_lossy(&out.stdout).into_owned();
                    if !out.status.success() {
                        return Err(format!("upload failed: {}", String::from_utf8_lossy(&out.stderr)));
                    }
                    let v: serde_json::Value = serde_json::from_str(&body)
                        .map_err(|_| format!("unexpected server response: {body}"))?;
                    if v.get("ok").and_then(|b| b.as_bool()) == Some(true) {
                        let id = v
                            .get("suggestion")
                            .and_then(|s| s.get("id"))
                            .and_then(|s| s.as_str())
                            .unwrap_or("submitted");
                        Ok(format!("Submitted `{}` under Suggestion tag (id: {id})", name.trim()))
                    } else {
                        let err = v
                            .get("message")
                            .or_else(|| v.get("error"))
                            .and_then(|s| s.as_str())
                            .unwrap_or("unknown error");
                        Err(format!("Server rejected submission: {err}"))
                    }
                })();
                post_msg(hwnd_raw as HWND, Msg::SuggestionDone(res));
            });
        }
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if STATE.get().is_none() {
        return unsafe { DefWindowProcW(hwnd, msg, w, l) };
    }
    match msg {
        WM_GETMINMAXINFO => {
            let dpi = state().dpi;
            let px = |v: i32| v * dpi / 96;
            let info = unsafe { &mut *(l as *mut MINMAXINFO) };
            info.ptMinTrackSize.x = px(820);
            info.ptMinTrackSize.y = px(560);
            0
        }
        WM_VIPER => {
            let m = *unsafe { Box::from_raw(l as *mut Msg) };
            if let Msg::Ipc(body) = m {
                handle_ipc(hwnd, &body);
                return 0;
            }
            if let Msg::FilePicked { target, path } = m {
                WEBVIEW.with(|slot| {
                    if let Some(wv) = slot.borrow().as_ref() {
                        if let (Ok(t), Ok(p)) = (serde_json::to_string(&target), serde_json::to_string(&path)) {
                            let script = format!("window.__viperFilePicked&&window.__viperFilePicked({t},{p});");
                            let _ = wv.evaluate_script(&script);
                        }
                    }
                });
                return 0;
            }
            let mut s = state();
            match m {
                Msg::Step(i) => {
                    for (j, (_, st)) in s.steps.iter_mut().enumerate() {
                        if j < i && *st != State::Skipped {
                            *st = State::Done;
                        } else if j == i {
                            *st = State::Now;
                        }
                    }
                }
                Msg::Skip(i) => {
                    if let Some((_, st)) = s.steps.get_mut(i) {
                        *st = State::Skipped;
                    }
                }
                Msg::Status(t) => {
                    s.status_text = t;
                }
                Msg::Choose(text, reply) => {
                    s.status_text = text;
                    s.choosing = Some(reply);
                }
                Msg::NeedGame(step_idx, text, reply) => {
                    for (j, (_, st)) in s.steps.iter_mut().enumerate() {
                        if j < step_idx && *st != State::Skipped {
                            *st = State::Done;
                        } else if j == step_idx {
                            *st = State::Waiting;
                        }
                    }
                    s.status_text = text;
                    s.waiting_for_game = Some(reply);
                }
                Msg::GameExePicked(path) => {
                    if let Some(tx) = s.waiting_for_game.take() {
                        let _ = tx.send(path);
                    } else {
                        match viper_patch::find::validate_game(&path) {
                            Ok(()) => {
                                let abs = std::path::absolute(&path).unwrap_or(path);
                                let dir = abs.parent().map(PathBuf::from).unwrap_or_default();
                                if let Some(ref pdir) = s.program_dir {
                                    let _ = viper_patch::update::set_saved_game_exe(pdir, &abs);
                                }
                                s.selected_game_exe = Some(abs.clone());
                                s.mods_dir = Some(viper_patch::mods::dir(&dir));
                                s.game_dir = Some(dir.clone());
                                s.installed_mods = scan_installed_mods(&dir, &s.store_mods);
                                s.status_text = format!(
                                    "Ready: {}",
                                    abs.file_name().unwrap_or_default().to_string_lossy()
                                );
                                s.toast = Some(format!(
                                    "Selected game: {}",
                                    abs.file_name().unwrap_or_default().to_string_lossy()
                                ));
                                if !s.store_loading {
                                    s.store_loading = true;
                                    spawn_store_refresh(hwnd, Some(dir));
                                }
                            }
                            Err(e) => {
                                s.toast = Some(e);
                            }
                        }
                    }
                }
                Msg::GameDir(dir) => {
                    s.installed_mods = scan_installed_mods(&dir, &s.store_mods);
                    s.mods_dir = Some(viper_patch::mods::dir(&dir));
                    s.game_dir = Some(dir.clone());
                    if s.store_mods.is_empty() && !s.store_loading {
                        s.store_loading = true;
                        spawn_store_refresh(hwnd, Some(dir));
                    }
                }
                Msg::Switch(offer) => {
                    if let Some(fb) = &s.fallback {
                        let t = wide(offer.as_ref().map_or("", |o| o.link.as_str()));
                        unsafe { SetWindowTextW(fb.switch, t.as_ptr()) };
                    }
                    s.switch_offer = offer;
                }
                Msg::UpdateAvailable(offer) => {
                    s.update_available = offer;
                }
                Msg::Runtimes(selected, saved, dir) => {
                    s.program_dir = Some(dir);
                    s.selected_runtime = selected;
                    s.runtimes = saved;
                }
                Msg::Beta(enabled, dir) => {
                    s.program_dir = Some(dir);
                    s.beta_enabled = enabled;
                }
                Msg::StoreLoaded(res) => {
                    s.store_loading = false;
                    match res {
                        Ok(mods) => {
                            s.store_mods = mods;
                            s.store_error = None;
                            if let Some(dir) = s.game_dir.clone() {
                                s.installed_mods = scan_installed_mods(&dir, &s.store_mods);
                            }
                        }
                        Err(e) => s.store_error = Some(e),
                    }
                }
                Msg::StoreActionDone(toast) => {
                    s.store_busy_id = None;
                    s.store_loading = false;
                    s.toast = toast;
                    if let Some(dir) = s.game_dir.clone() {
                        s.installed_mods = scan_installed_mods(&dir, &s.store_mods);
                        s.store_loading = true;
                        spawn_store_refresh(hwnd, Some(dir));
                    }
                }
                Msg::SuggestionDone(res) => {
                    s.suggestion_submitting = false;
                    match res {
                        Ok(msg) => {
                            s.suggestion_result = Some(msg.clone());
                            s.suggestion_error = None;
                            s.toast = Some(msg);
                        }
                        Err(err) => {
                            s.suggestion_error = Some(err.clone());
                            s.suggestion_result = None;
                            s.toast = Some(err);
                        }
                    }
                }
                Msg::BetaCheckDone { enabled, result } => match result {
                    Ok(Some(offer)) => {
                        let v = offer.version.clone();
                        s.update_available = Some(offer);
                        s.toast = Some(if enabled {
                            format!("Beta update v{v} available!")
                        } else {
                            format!("Update v{v} available!")
                        });
                    }
                    Ok(None) => {
                        s.update_available = None;
                        s.toast = Some(if enabled {
                            "Beta channel enabled — you're on the latest beta.".into()
                        } else {
                            "Beta channel disabled.".into()
                        });
                    }
                    Err(e) => {
                        s.toast = Some(format!("Beta update check failed: {e}"));
                    }
                },
                Msg::Ready(pid) => {
                    s.game_pid = pid;
                    unsafe { AllowSetForegroundWindow(pid) };
                    for (_, st) in s.steps.iter_mut() {
                        if *st != State::Skipped {
                            *st = State::Done;
                        }
                    }
                    s.ready_since = Some(Instant::now());
                    unsafe { SetTimer(hwnd, TIMER_GAME_WINDOW, 250, None) };
                }
                Msg::Fail(t) => {
                    s.failed = true;
                    s.status_text = t;
                    PAINT_FAILED.store(true, Ordering::Relaxed);
                    s.ready_since = None;
                    for (_, st) in s.steps.iter_mut() {
                        if *st == State::Now {
                            *st = State::Failed;
                        }
                    }
                    unsafe {
                        KillTimer(hwnd, TIMER_GAME_WINDOW);
                        ShowWindow(hwnd, SW_SHOW);
                        SetForegroundWindow(hwnd);
                    }
                }
                Msg::FilePicked { .. } | Msg::Ipc(_) => unreachable!(),
            }
            redraw(&s);
            0
        }
        WM_SIZE => {
            let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            if unsafe { GetClientRect(hwnd, &mut rc) } != 0 {
                let cw = (rc.right - rc.left).max(0) as u32;
                let ch = (rc.bottom - rc.top).max(0) as u32;
                WEBVIEW.with(|slot| {
                    if let Some(wv) = slot.borrow().as_ref() {
                        let _ = wv.set_bounds(WryRect {
                            position: PhysicalPosition::new(0, 0).into(),
                            size: PhysicalSize::new(cw, ch).into(),
                        });
                    }
                });
            }
            0
        }
        WM_TIMER if w == TIMER_GAME_WINDOW => {
            let (since, pid) = {
                let s = state();
                (s.ready_since, s.game_pid)
            };
            let game = game_window(pid);
            if since.is_some_and(|t| t.elapsed() > Duration::from_secs(120)) || game.is_some() {
                unsafe {
                    if let Some(g) = game {
                        SetForegroundWindow(g);
                    }
                    KillTimer(hwnd, TIMER_GAME_WINDOW);
                    DestroyWindow(hwnd);
                }
            }
            0
        }
        WM_NOTIFY => {
            let hdr = unsafe { &*(l as *const NMHDR) };
            if hdr.idFrom == ID_SWITCH && (hdr.code == NM_CLICK || hdr.code == NM_RETURN) {
                switch_clicked(hwnd);
            } else if hdr.idFrom == ID_CREDIT && (hdr.code == NM_CLICK || hdr.code == NM_RETURN) {
                let link = unsafe { &*(l as *const NMLINK) };
                let len = link.item.szUrl.iter().position(|&c| c == 0).unwrap_or(0);
                let url = String::from_utf16_lossy(&link.item.szUrl[..len]);
                if matches!(url.as_str(), AX_URL | VICTORY_NVIDIA_URL | VICTORY_URL) {
                    let _ = std::process::Command::new("explorer.exe").arg(url).spawn();
                }
            }
            0
        }
        WM_COMMAND => {
            match w & 0xFFFF {
                id @ (ID_PLAY | ID_NO_MODS) => {
                    let mut s = state();
                    let choice = if id == ID_NO_MODS {
                        Choice::WithoutMods
                    } else if s.update_available.is_some() {
                        Choice::UpdateAndPlay
                    } else {
                        Choice::Play
                    };
                    if let Some(tx) = s.choosing.take() {
                        let _ = tx.send(choice);
                    }
                    redraw(&s);
                }
                ID_MODS_FOLDER => {
                    if let Some(dir) = state().mods_dir.clone() {
                        let _ = std::fs::create_dir_all(&dir);
                        let _ = std::process::Command::new("explorer.exe").arg(dir).spawn();
                    }
                }
                ID_BETA => {
                    let (beta_hwnd, dir) = {
                        let s = state();
                        (s.fallback.as_ref().map(|f| f.beta), s.program_dir.clone())
                    };
                    if let (Some(beta_hwnd), Some(dir)) = (beta_hwnd, dir) {
                        let checked = unsafe { SendMessageW(beta_hwnd, BM_GETCHECK, 0, 0) } == 1;
                        state().beta_enabled = checked;
                        match viper_patch::update::set_beta_tester(&dir, checked) {
                            Ok(()) => println!("beta tester: {}", if checked { "on" } else { "off" }),
                            Err(e) => eprintln!("VIper: could not save beta tester setting: {e}"),
                        }
                    }
                }
                ID_CLOSE => unsafe {
                    DestroyWindow(hwnd);
                },
                ID_LOG => {
                    let log = state().log.clone();
                    let _ = std::process::Command::new("notepad.exe").arg(log).spawn();
                }
                _ => {}
            }
            0
        }
        WM_CTLCOLORSTATIC => {
            let hdc = w as HDC;
            unsafe {
                SetBkMode(hdc, TRANSPARENT as i32);
                if PAINT_FAILED.load(Ordering::Relaxed) && l as isize == PAINT_STATUS.load(Ordering::Relaxed) {
                    SetTextColor(hdc, 0x0000_20C0);
                }
            }
            PAINT_BG.load(Ordering::Relaxed) as LRESULT
        }
        WM_CLOSE => {
            if state().failed {
                unsafe { DestroyWindow(hwnd) };
            } else {
                std::process::exit(1);
            }
            0
        }
        WM_DESTROY => {
            WEBVIEW.with(|slot| {
                slot.borrow_mut().take();
            });
            viper_patch::owner::set(0);
            unsafe { PostQuitMessage(0) };
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, w, l) },
    }
}

/// The switch link was clicked: asks, then switches (from the choices or from a problem).
fn switch_clicked(hwnd: HWND) {
    let Some(confirm) = state().switch_offer.as_ref().map(|o| o.confirm.clone()) else {
        return;
    };
    let (text, caption) = (wide(&confirm), wide("VIper"));
    let yes = unsafe { MessageBoxW(hwnd, text.as_ptr(), caption.as_ptr(), MB_YESNO | MB_ICONQUESTION) } == IDYES;
    if !yes {
        return;
    }
    {
        let mut s = state();
        if let Some(tx) = s.choosing.take() {
            let _ = tx.send(Choice::Switch);
        } else {
            s.switch_chosen = true;
        }
    }
    unsafe {
        DestroyWindow(hwnd);
    }
}

/// Where the launcher's (and VIctory's) messages go when there is no console: a log file in
/// `%LOCALAPPDATA%\VIper`, started afresh each time. Returns its path.
pub fn log_to_file() -> PathBuf {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::Console::{SetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE};
    let dir = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("VIper");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("launcher.log");
    if let Ok(file) = std::fs::File::create(&path) {
        let h = file.as_raw_handle();
        unsafe {
            SetStdHandle(STD_OUTPUT_HANDLE, h as _);
            SetStdHandle(STD_ERROR_HANDLE, h as _);
        }
        std::mem::forget(file);
    }
    path
}

/// For command-line use (`viper store ...`, `--help`): print into the console it was started
/// from, if any.
pub fn attach_console() {
    use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
    unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
}
