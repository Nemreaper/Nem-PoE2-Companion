//! Lazy, atomic, chunked PoB2 runtime extractor and integrity verifier.
//!
//! Lock discipline & cancellation guarantees (`F1`, `Rev3-F4`, `Rev4-F2`, `IN1`):
//! - All ZIP streaming and SHA-256 manifest hashing run strictly **outside** `lifecycle_mu`
//!   in bounded `64 KiB` chunks checking `cancelled_atomic` on every chunk.
//! - On cancellation mid-chunk OR at the pre-`.ready` `lifecycle_mu` check, returns
//!   `Err(Pob2Error::Cancelled)` immediately WITHOUT running synchronous `remove_dir_all`
//!   (leaving aborted `<sha256-16>.tmp.*` dirs for next-startup / next-extraction sibling
//!   pruning so `release()` always finishes in `<100 ms` even under Windows Defender).
//! - Final `.ready` sentinel creation and atomic same-volume directory rename run under
//!   `lifecycle_mu` ONLY after confirming `!state.cancelled`.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{Cursor, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde::Deserialize;
use sha2::{Digest, Sha256};
use zip::ZipArchive;

use crate::adapter::WorkerLifecycleState;
use crate::protocol::Pob2Error;

/// Chunk size for extraction writes and manifest SHA-256 streaming (`64 KiB`).
pub const EXTRACTION_CHUNK_BYTES: usize = 64 * 1024;

/// Hard cumulative decompressed ceiling for `pob2-runtime.zip` (`96 MiB`).
pub const MAX_RUNTIME_EXTRACTED_BYTES: u64 = 96 * 1024 * 1024;

const MANIFEST_FILENAME: &str = "pob2-runtime-manifest.json";
const READY_SENTINEL: &str = ".ready";
const REQUIRED_MANIFEST_KEYS: &[&str] = &[
    "pob2-worker.exe",
    "lua51.dll",
    "lua-utf8.dll",
    "vcruntime140.dll",
];
const REQUIRED_READY_FILES: &[&str] = &[
    READY_SENTINEL,
    "pob2-worker.exe",
    "lua51.dll",
    "lua-utf8.dll",
    "vcruntime140.dll",
    "HeadlessWrapper.lua",
    "_SimpleGraphic.def.lua",
    MANIFEST_FILENAME,
    "src/Launch.lua",
    "lua/dkjson.lua",
    "src/TreeData/1_0/tree.lua",
];

fn is_complete_ready_runtime(dir: &Path) -> bool {
    REQUIRED_READY_FILES
        .iter()
        .all(|rel| dir.join(rel).is_file())
}

static TMP_DIR_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Where the PoB2 runtime comes from (embedded ZIP in release builds, or local directory in dev).
#[derive(Debug, Clone)]
pub enum RuntimeSource {
    /// Compiled-in Deflate-9 `pob2-runtime.zip` extracted lazily to `<extract_root>/<sha256_16>/`.
    EmbeddedZip {
        zip_bytes: &'static [u8],
        sha256_16: String,
        extract_root: PathBuf,
    },
    /// Owned archive bytes (used by deterministic tests and dynamic runtime loading).
    ZipBytes {
        zip_bytes: Arc<[u8]>,
        sha256_16: String,
        extract_root: PathBuf,
    },
    /// Pre-staged directory (e.g., `app/target/pob2-runtime/` in local dev builds).
    Directory(PathBuf),
}

/// Optional deterministic test hooks fired outside `lifecycle_mu` during extraction.
#[derive(Clone, Default)]
pub struct RuntimeExtractionHooks {
    pub on_chunk: Option<Arc<dyn Fn() + Send + Sync>>,
    pub before_ready: Option<Arc<dyn Fn() + Send + Sync>>,
}

#[derive(Debug, Deserialize)]
struct RuntimeManifest {
    files: BTreeMap<String, String>,
}

fn validate_zip_entry_relpath(raw: &str) -> Result<PathBuf, Pob2Error> {
    if raw.is_empty() || raw.starts_with('/') || raw.starts_with('\\') || raw.contains('\\') {
        return Err(Pob2Error::RuntimeCorrupt(format!(
            "forbidden path in runtime archive: '{raw}'"
        )));
    }
    let path = Path::new(raw);
    let mut clean = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg.to_string_lossy();
                if s.contains(':') || s.contains('\0') {
                    return Err(Pob2Error::RuntimeCorrupt(format!(
                        "forbidden path segment in runtime archive: '{raw}'"
                    )));
                }
                clean.push(seg);
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(Pob2Error::RuntimeCorrupt(format!(
                    "path traversal rejected in runtime archive: '{raw}'"
                )));
            }
        }
    }
    if clean.as_os_str().is_empty() {
        return Err(Pob2Error::RuntimeCorrupt(format!(
            "empty path in runtime archive: '{raw}'"
        )));
    }
    Ok(clean)
}

fn check_cancelled(cancelled_atomic: &AtomicBool) -> Result<(), Pob2Error> {
    if cancelled_atomic.load(Ordering::SeqCst) {
        Err(Pob2Error::Cancelled)
    } else {
        Ok(())
    }
}

fn verify_manifest_chunked(
    dir: &Path,
    cancelled_atomic: &AtomicBool,
    hooks: &RuntimeExtractionHooks,
) -> Result<(), Pob2Error> {
    check_cancelled(cancelled_atomic)?;
    let manifest_path = dir.join(MANIFEST_FILENAME);
    let raw = fs::read_to_string(&manifest_path).map_err(|e| {
        Pob2Error::RuntimeCorrupt(format!("missing or unreadable {MANIFEST_FILENAME}: {e}"))
    })?;
    let manifest: RuntimeManifest = serde_json::from_str(&raw)
        .map_err(|e| Pob2Error::RuntimeCorrupt(format!("invalid {MANIFEST_FILENAME}: {e}")))?;

    for &required_key in REQUIRED_MANIFEST_KEYS {
        if !manifest.files.contains_key(required_key) {
            return Err(Pob2Error::RuntimeCorrupt(format!(
                "runtime manifest missing required digest for '{required_key}'"
            )));
        }
    }

    let mut chunk_buf = vec![0u8; EXTRACTION_CHUNK_BYTES];
    for (rel, expected_hex) in &manifest.files {
        check_cancelled(cancelled_atomic)?;
        let clean_rel = validate_zip_entry_relpath(rel)?;
        let file_path = dir.join(&clean_rel);
        let mut fh = File::open(&file_path).map_err(|e| {
            Pob2Error::RuntimeCorrupt(format!("manifest file '{rel}' missing: {e}"))
        })?;
        let mut hasher = Sha256::new();
        loop {
            check_cancelled(cancelled_atomic)?;
            let n = fh
                .read(&mut chunk_buf)
                .map_err(|e| Pob2Error::Io(format!("reading '{rel}' for verification: {e}")))?;
            if n == 0 {
                break;
            }
            hasher.update(&chunk_buf[..n]);
            if let Some(cb) = hooks.on_chunk.as_ref() {
                cb();
            }
        }
        let digest = hasher.finalize();
        let mut actual_hex = String::with_capacity(64);
        for b in digest {
            use std::fmt::Write;
            let _ = write!(&mut actual_hex, "{b:02x}");
        }
        if !actual_hex.eq_ignore_ascii_case(expected_hex) {
            return Err(Pob2Error::RuntimeCorrupt(format!(
                "SHA-256 mismatch for '{rel}' (expected {expected_hex}, got {actual_hex})"
            )));
        }
    }
    Ok(())
}

/// Returns `true` for symlinks and Windows reparse points (including directory junctions)
/// so recursive deletion NEVER descends into a link target (`N1`).
fn is_link_or_reparse_point(meta: &fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
            return true;
        }
    }
    false
}

/// Removes a symlink or Windows directory junction link itself WITHOUT touching its target (`N1`).
fn remove_link_only(path: &Path, meta: &fs::Metadata) {
    if meta.is_dir() || fs::remove_file(path).is_err() {
        let _ = fs::remove_dir(path);
    }
}

/// Removes a directory tree iteratively, checking `cancelled_atomic` before every
/// file/directory deletion so `release()` aborts in `<100 ms` even while pruning a
/// large stale runtime tree (`NB1`, `IN1`), and NEVER following symlinks or Windows
/// directory junctions (`N1`).
fn remove_dir_all_cancellable(root: &Path, cancelled_atomic: &AtomicBool) -> bool {
    if cancelled_atomic.load(Ordering::SeqCst) {
        return false;
    }
    let Ok(root_meta) = fs::symlink_metadata(root) else {
        return true;
    };
    if is_link_or_reparse_point(&root_meta) {
        remove_link_only(root, &root_meta);
        return true;
    }
    if !root_meta.is_dir() {
        let _ = fs::remove_file(root);
        return true;
    }

    let mut stack: Vec<(PathBuf, bool)> = vec![(root.to_path_buf(), false)];
    while let Some((path, visited)) = stack.pop() {
        if cancelled_atomic.load(Ordering::SeqCst) {
            return false;
        }
        if visited {
            let _ = fs::remove_dir(&path);
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if is_link_or_reparse_point(&meta) {
            remove_link_only(&path, &meta);
            continue;
        }
        if !meta.is_dir() {
            let _ = fs::remove_file(&path);
            continue;
        }
        let Ok(entries) = fs::read_dir(&path) else {
            let _ = fs::remove_dir(&path);
            continue;
        };
        stack.push((path, true));
        for entry in entries.flatten() {
            if cancelled_atomic.load(Ordering::SeqCst) {
                return false;
            }
            let child = entry.path();
            let Ok(child_meta) = fs::symlink_metadata(&child) else {
                continue;
            };
            if is_link_or_reparse_point(&child_meta) {
                remove_link_only(&child, &child_meta);
            } else if child_meta.is_dir() {
                stack.push((child, false));
            } else {
                let _ = fs::remove_file(&child);
            }
        }
    }
    true
}

/// Removes stale `<other-hash>` runtime directories and abandoned `*.tmp.*` / `*.stale.*`
/// directories under `extract_root`, keeping only `keep_dir_name`, and stopping immediately
/// if `cancelled_atomic` becomes `true` (`NB1`, `IN1`). Never traverses directory junctions (`N1`).
/// Runs outside `lifecycle_mu`.
pub fn prune_stale_runtime_siblings_cancellable(
    extract_root: &Path,
    keep_dir_name: &str,
    cancelled_atomic: &AtomicBool,
) {
    if cancelled_atomic.load(Ordering::SeqCst) {
        return;
    }
    let Ok(entries) = fs::read_dir(extract_root) else {
        return;
    };
    for entry in entries.flatten() {
        if cancelled_atomic.load(Ordering::SeqCst) {
            return;
        }
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str == keep_dir_name {
            continue;
        }
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if is_link_or_reparse_point(&meta) {
            remove_link_only(&path, &meta);
        } else if meta.is_dir() && !remove_dir_all_cancellable(&path, cancelled_atomic) {
            return;
        }
    }
}

/// Removes stale `<other-hash>` runtime directories and abandoned `*.tmp.*` directories
/// under `extract_root`, keeping only `keep_dir_name`. Runs outside `lifecycle_mu`.
pub fn prune_stale_runtime_siblings(extract_root: &Path, keep_dir_name: &str) {
    let never = AtomicBool::new(false);
    prune_stale_runtime_siblings_cancellable(extract_root, keep_dir_name, &never);
}

/// Lazily ensures the PoB2 runtime directory is present, verified, and `.ready`, obeying
/// `lifecycle_mu` + `cancelled_atomic` non-blocking lock discipline (`IN1`).
pub fn ensure_runtime_ready(
    source: &RuntimeSource,
    lifecycle_mu: &Arc<Mutex<WorkerLifecycleState>>,
    cancelled_atomic: &Arc<AtomicBool>,
    hooks: &RuntimeExtractionHooks,
) -> Result<PathBuf, Pob2Error> {
    check_cancelled(cancelled_atomic)?;

    let (zip_slice, sha256_16, extract_root): (&[u8], &str, &Path) = match source {
        RuntimeSource::Directory(dir) => {
            let worker = dir.join("pob2-worker.exe");
            if !worker.is_file() {
                return Err(Pob2Error::RuntimeUnavailable(format!(
                    "pob2-worker.exe not found in {}",
                    dir.display()
                )));
            }
            return Ok(dir.clone());
        }
        RuntimeSource::EmbeddedZip {
            zip_bytes,
            sha256_16,
            extract_root,
        } => (zip_bytes, sha256_16.as_str(), extract_root.as_path()),
        RuntimeSource::ZipBytes {
            zip_bytes,
            sha256_16,
            extract_root,
        } => (
            zip_bytes.as_ref(),
            sha256_16.as_str(),
            extract_root.as_path(),
        ),
    };

    if sha256_16.is_empty()
        || sha256_16.contains('/')
        || sha256_16.contains('\\')
        || sha256_16.contains("..")
    {
        return Err(Pob2Error::RuntimeCorrupt(format!(
            "invalid runtime digest folder name '{sha256_16}'"
        )));
    }

    let final_dir = extract_root.join(sha256_16);
    if is_complete_ready_runtime(&final_dir) {
        prune_stale_runtime_siblings_cancellable(extract_root, sha256_16, cancelled_atomic);
        check_cancelled(cancelled_atomic)?;
        return Ok(final_dir);
    }

    fs::create_dir_all(extract_root).map_err(|e| {
        Pob2Error::Io(format!(
            "failed to create runtime root '{}': {e}",
            extract_root.display()
        ))
    })?;

    // Prune any leftover `.tmp.*`, `.stale.*`, or older sibling dirs from prior runs
    // at extraction startup (strictly outside `lifecycle_mu`, cancellable per `IN1`/`NB1`).
    prune_stale_runtime_siblings_cancellable(extract_root, sha256_16, cancelled_atomic);
    check_cancelled(cancelled_atomic)?;

    let seq = TMP_DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp_dir = extract_root.join(format!("{sha256_16}.tmp.{}.{seq}", std::process::id()));
    if tmp_dir.exists() {
        let _ = fs::remove_dir_all(&tmp_dir);
    }
    fs::create_dir_all(&tmp_dir).map_err(|e| {
        Pob2Error::Io(format!(
            "failed to create temp extraction dir '{}': {e}",
            tmp_dir.display()
        ))
    })?;

    // Stream archive entries in bounded 64 KiB chunks strictly OUTSIDE `lifecycle_mu`.
    let mut archive = ZipArchive::new(Cursor::new(zip_slice))
        .map_err(|e| Pob2Error::RuntimeCorrupt(format!("invalid pob2-runtime.zip: {e}")))?;

    let mut total_extracted: u64 = 0;
    let mut chunk_buf = vec![0u8; EXTRACTION_CHUNK_BYTES];

    for idx in 0..archive.len() {
        check_cancelled(cancelled_atomic)?;
        let mut entry = archive
            .by_index(idx)
            .map_err(|e| Pob2Error::RuntimeCorrupt(format!("corrupt zip entry #{idx}: {e}")))?;
        let raw_name = entry
            .name()
            .map_err(|e| Pob2Error::RuntimeCorrupt(format!("invalid zip entry name #{idx}: {e}")))?
            .into_owned();
        if raw_name.ends_with('/') {
            continue;
        }
        let clean_rel = validate_zip_entry_relpath(&raw_name)?;
        let dst = tmp_dir.join(&clean_rel);
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| Pob2Error::Io(format!("create_dir_all failed: {e}")))?;
        }

        let mut out = File::create(&dst)
            .map_err(|e| Pob2Error::Io(format!("failed to create '{}': {e}", dst.display())))?;
        loop {
            check_cancelled(cancelled_atomic)?;
            let n = entry.read(&mut chunk_buf).map_err(|e| {
                Pob2Error::RuntimeCorrupt(format!("failed reading '{raw_name}': {e}"))
            })?;
            if n == 0 {
                break;
            }
            total_extracted = total_extracted.saturating_add(n as u64);
            if total_extracted > MAX_RUNTIME_EXTRACTED_BYTES {
                return Err(Pob2Error::RuntimeCorrupt(format!(
                    "runtime archive exceeds {MAX_RUNTIME_EXTRACTED_BYTES} byte decompressed limit"
                )));
            }
            out.write_all(&chunk_buf[..n])
                .map_err(|e| Pob2Error::Io(format!("failed writing '{}': {e}", dst.display())))?;
            if let Some(cb) = hooks.on_chunk.as_ref() {
                cb();
            }
        }
    }

    // Verify manifest SHA-256 digests in 64 KiB chunks strictly OUTSIDE `lifecycle_mu`.
    verify_manifest_chunked(&tmp_dir, cancelled_atomic, hooks)?;

    if let Some(cb) = hooks.before_ready.as_ref() {
        cb();
    }

    // Final `.ready` publication and atomic rename execute under `lifecycle_mu` ONLY if `!cancelled`.
    {
        let state = lifecycle_mu
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if state.cancelled || cancelled_atomic.load(Ordering::SeqCst) {
            // IN1: Drop `lifecycle_mu` first and return immediately WITHOUT synchronous
            // `remove_dir_all` (aborted `.tmp.*` dir is pruned on next startup/extraction).
            drop(state);
            return Err(Pob2Error::Cancelled);
        }

        let ready_tmp = tmp_dir.join(READY_SENTINEL);
        fs::write(&ready_tmp, b"ready\n")
            .map_err(|e| Pob2Error::Io(format!("failed writing .ready sentinel: {e}")))?;

        // B3: If an incomplete/damaged `final_dir` exists (e.g., `pob2-worker.exe` was
        // quarantined/deleted by AV), move it aside via O(1) rename to a `.stale.*` sibling
        // so the atomic rename of `tmp_dir` -> `final_dir` self-heals cleanly without
        // blocking `lifecycle_mu` on recursive deletion.
        if final_dir.exists() && !is_complete_ready_runtime(&final_dir) {
            let stale_seq = TMP_DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
            let stale_dir = extract_root.join(format!(
                "{sha256_16}.stale.{}.{stale_seq}",
                std::process::id()
            ));
            let _ = fs::rename(&final_dir, &stale_dir);
        }

        if let Err(rename_err) = fs::rename(&tmp_dir, &final_dir)
            && !is_complete_ready_runtime(&final_dir)
        {
            return Err(Pob2Error::Io(format!(
                "atomic runtime rename failed ('{}' -> '{}'): {rename_err}",
                tmp_dir.display(),
                final_dir.display()
            )));
        }
    }

    // Prune stale siblings (including moved-aside `.stale.*`) strictly outside `lifecycle_mu`.
    prune_stale_runtime_siblings_cancellable(extract_root, sha256_16, cancelled_atomic);
    check_cancelled(cancelled_atomic)?;
    Ok(final_dir)
}
