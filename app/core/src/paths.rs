use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

/// Canonical relative path to `Client.txt` under a Steam library root.
const STEAM_POE2_LOG_REL: &str = "steamapps/common/Path of Exile 2/logs/Client.txt";

/// Canonical relative paths to `Client.txt` under standalone GGG install roots.
const STANDALONE_POE2_LOG_RELS: &[&str] = &[
    "Grinding Gear Games/Path of Exile 2/logs/Client.txt",
    "Path of Exile 2/logs/Client.txt",
    "logs/Client.txt",
];

/// Injected filesystem roots used by `nem-poe2-core`, `nem-poe2-filter`,
/// `nem-poe2-lan`, and `nem-poe2-window`.
///
/// Tests construct `AppPaths::with_roots` pointing at a `tempfile::TempDir` so
/// zero host directories are ever touched.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppPaths {
    pub data_dir: PathBuf,
    pub client_log_path: Option<PathBuf>,
    pub poe2_user_dir: PathBuf,
}

impl AppPaths {
    /// Construct explicit paths (used by tests and `--data-dir` overrides).
    pub fn with_roots(
        data_dir: PathBuf,
        client_log_path: Option<PathBuf>,
        poe2_user_dir: PathBuf,
    ) -> Self {
        Self {
            data_dir,
            client_log_path,
            poe2_user_dir,
        }
    }

    /// Resolve runtime defaults for the local Windows/desktop host.
    /// Never call from unit/integration tests; use [`AppPaths::with_roots`].
    pub fn resolve_default() -> Self {
        let data_dir = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
            .join("NemPoE2Companion");

        let poe2_user_dir = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Documents")
            .join("My Games")
            .join("Path of Exile 2");

        let client_log_path = detect_default_client_log_path();

        Self {
            data_dir,
            client_log_path,
            poe2_user_dir,
        }
    }

    /// Path to persisted `state.json` inside `data_dir`.
    pub fn state_file_path(&self) -> PathBuf {
        self.data_dir.join(crate::storage::STATE_FILENAME)
    }
}

/// Pure parser for Valve Steam `libraryfolders.vdf` contents (`D7`).
///
/// Extracts every `"path"` value, unescaping doubled backslashes (`D:\\Steam`
/// -> `D:\Steam`) and deduplicating while preserving discovery order.
pub fn parse_steam_library_folders_vdf(vdf_contents: &str) -> Vec<PathBuf> {
    static PATH_RE: OnceLock<Regex> = OnceLock::new();
    let re = PATH_RE.get_or_init(|| {
        Regex::new(r#"(?i)^\s*"path"\s+"([^"]+)"\s*$"#).expect("valid libraryfolders.vdf regex")
    });

    let mut folders = Vec::new();
    for line in vdf_contents.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("//") {
            continue;
        }
        if let Some(caps) = re.captures(trimmed) {
            let raw = &caps[1];
            let unescaped = raw.replace("\\\\", "\\");
            let candidate = unescaped.trim();
            if !candidate.is_empty() {
                let path = PathBuf::from(candidate);
                if !folders.iter().any(|existing: &PathBuf| {
                    existing
                        .to_string_lossy()
                        .eq_ignore_ascii_case(&path.to_string_lossy())
                }) {
                    folders.push(path);
                }
            }
        }
    }
    folders
}

/// Pure testable helper that discovers a PoE 2 `logs\Client.txt` from optional
/// Steam `libraryfolders.vdf` contents plus standalone/custom candidate roots.
///
/// Returns the first candidate path that exists as a file on disk.
pub fn detect_client_log_path(
    steam_vdf_contents: Option<&str>,
    candidate_roots: &[PathBuf],
) -> Option<PathBuf> {
    if let Some(vdf) = steam_vdf_contents {
        for library_root in parse_steam_library_folders_vdf(vdf) {
            let candidate = join_relative_unix(&library_root, STEAM_POE2_LOG_REL);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    for root in candidate_roots {
        // Check Steam layout under this root first, then standalone GGG layouts.
        let steam_candidate = join_relative_unix(root, STEAM_POE2_LOG_REL);
        if steam_candidate.is_file() {
            return Some(steam_candidate);
        }
        for rel in STANDALONE_POE2_LOG_RELS {
            let candidate = join_relative_unix(root, rel);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    None
}

/// Runtime Windows auto-detection for Steam (including non-C: drives via
/// `libraryfolders.vdf`) and standalone GGG PoE 2 installs.
pub fn detect_default_client_log_path() -> Option<PathBuf> {
    let vdf_candidates = [
        PathBuf::from(r"C:\Program Files (x86)\Steam\steamapps\libraryfolders.vdf"),
        PathBuf::from(r"C:\Program Files\Steam\steamapps\libraryfolders.vdf"),
        PathBuf::from(r"D:\Steam\steamapps\libraryfolders.vdf"),
        PathBuf::from(r"D:\SteamLibrary\steamapps\libraryfolders.vdf"),
    ];

    for vdf_path in &vdf_candidates {
        if let Ok(contents) = std::fs::read_to_string(vdf_path)
            && let Some(found) = detect_client_log_path(Some(&contents), &[])
        {
            return Some(found);
        }
    }

    let standalone_roots = [
        PathBuf::from(r"C:\Program Files (x86)\Steam"),
        PathBuf::from(r"C:\Program Files\Steam"),
        PathBuf::from(r"D:\Steam"),
        PathBuf::from(r"D:\SteamLibrary"),
        PathBuf::from(r"C:\Program Files (x86)"),
        PathBuf::from(r"C:\Program Files"),
        PathBuf::from(r"D:\Games"),
        PathBuf::from(r"D:\"),
    ];
    detect_client_log_path(None, &standalone_roots)
}

fn join_relative_unix(root: &Path, rel: &str) -> PathBuf {
    let mut out = root.to_path_buf();
    for segment in rel.split('/') {
        out.push(segment);
    }
    out
}
