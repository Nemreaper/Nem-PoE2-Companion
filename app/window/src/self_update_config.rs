//! Option A1 self-updater configuration for `Nem PoE2 Companion`.

use std::path::{Path, PathBuf};

use crate::self_update::{SelfUpdateConfig, absolutize_cli_path};

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const REPO_NAME: &str = "Nem-PoE2-Companion";
pub const APP_DISPLAY_NAME: &str = "Nem PoE2 Companion";
pub const DATA_DIR_NAME: &str = "NemPoE2Companion";

/// Resolves the default per-user runtime data directory (`%LOCALAPPDATA%\NemPoE2Companion` on
/// Windows, or `$HOME/.local/share/NemPoE2Companion` elsewhere).
pub fn default_data_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(local_app_data).join(DATA_DIR_NAME);
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home)
            .join(".local")
            .join("share")
            .join(DATA_DIR_NAME);
    }
    PathBuf::from(DATA_DIR_NAME)
}

/// Builds relaunch CLI arguments, preserving an absolutized `--data-dir <path>` when explicitly
/// supplied on startup.
pub fn build_relaunch_args(cli_data_dir: Option<&Path>) -> Vec<String> {
    match cli_data_dir {
        Some(dir) => vec![
            "--data-dir".to_string(),
            absolutize_cli_path(dir).to_string_lossy().into_owned(),
        ],
        None => Vec::new(),
    }
}

/// Builds the canonical Option A1 `SelfUpdateConfig` for `Nem PoE2 Companion`.
pub fn poe2_companion_self_update_config(
    data_dir: PathBuf,
    cli_data_dir: Option<&Path>,
) -> SelfUpdateConfig {
    SelfUpdateConfig {
        repo_name: REPO_NAME,
        app_display_name: APP_DISPLAY_NAME,
        windows_zip_pattern: "Nem-PoE2-Companion-v{version}-windows-x64.zip",
        macos_zip_pattern: "Nem-PoE2-Companion-v{version}-macos-universal.zip",
        windows_primary_exe: "NemPoE2Companion.exe",
        windows_companion_exes: &[],
        macos_app_bundle: "Nem PoE2 Companion.app",
        macos_primary_exe: "NemPoE2Companion",
        data_dir,
        user_agent: format!("{REPO_NAME}/{CURRENT_VERSION}"),
        relaunch_args: build_relaunch_args(cli_data_dir),
    }
}
