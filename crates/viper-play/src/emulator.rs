//! On-demand downloader for the default `victory.exe` runtime from `trustno1-coder/VIctory-NVIDIA`.

use std::path::{Path, PathBuf};

pub const EXE_NAME: &str = "victory.exe";
const MAX_EXE_BYTES: u64 = 128 << 20;

const UPSTREAM_LATEST_URL: &str =
    "https://github.com/trustno1-coder/VIctory-NVIDIA/releases/latest/download/victory.exe";
const MIRROR_LATEST_URL: &str =
    "https://viper-marketplace.viper-mods.workers.dev/releases/latest/victory.exe";

pub fn exe_path(program_dir: &Path) -> PathBuf {
    program_dir.join(EXE_NAME)
}

pub fn is_installed(program_dir: &Path) -> bool {
    exe_path(program_dir).is_file()
}

/// Ensures `victory.exe` exists next to `viper.exe`, downloading the latest release from
/// `trustno1-coder/VIctory-NVIDIA` if it is not already on disk.
pub fn ensure_downloaded(program_dir: &Path, status: &dyn Fn(&str)) -> Result<PathBuf, String> {
    let dest = exe_path(program_dir);
    if dest.is_file() {
        return Ok(dest);
    }

    let mut urls = Vec::new();
    if let Ok(custom) = std::env::var("VIPER_EMULATOR_URL") {
        let custom = custom.trim().to_string();
        if !custom.is_empty() {
            urls.push(custom);
        }
    }
    urls.push(UPSTREAM_LATEST_URL.to_owned());
    urls.push(MIRROR_LATEST_URL.to_owned());

    let mut last_err = String::new();
    for url in &urls {
        status("Downloading default VIctory runtime (trustno1-coder/VIctory-NVIDIA)...");
        println!("downloading default VIctory runtime from {url}");
        match viper_patch::fetch::get(url, MAX_EXE_BYTES) {
            Ok(bytes) => {
                if bytes.len() < 4096 || &bytes[..2] != b"MZ" {
                    last_err = format!("{url}: downloaded file is not a valid Windows executable");
                    continue;
                }
                viper_patch::fetch::write_atomic(&dest, &bytes)?;
                println!("saved {} ({} bytes)", dest.display(), bytes.len());
                return Ok(dest);
            }
            Err(e) => {
                last_err = e;
            }
        }
    }
    Err(format!("could not download {EXE_NAME}: {last_err}"))
}
