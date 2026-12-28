use std::ffi::OsString;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::session::CompanionSession;

/// Current persisted `state.json` schema version.
pub const STATE_SCHEMA_VERSION: u32 = 1;

/// Canonical filename for persisted session state inside `AppPaths::data_dir`.
pub const STATE_FILENAME: &str = "state.json";

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("I/O error while accessing session state: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON serialization/deserialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("unsupported state.json schema_version {found} (expected {expected})")]
    UnsupportedSchemaVersion { found: u32, expected: u32 },
}

fn append_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut os = OsString::from(path.as_os_str());
    os.push(suffix);
    PathBuf::from(os)
}

/// Atomically writes `bytes` to `target` using a same-directory `.tmp.<pid>`
/// file + `sync_all()` + `rename()`.
///
/// Safety guarantees (`v0.4.0 F1`):
/// - If `target` already exists with byte-identical contents, skips rewriting
///   and returns `Ok(None)`.
/// - When `target` already exists with different contents, creates `<target>.bak`
///   ONLY if `<target>.bak` does not already exist so a user's original
///   pre-NeverSink `.filter` backup is never clobbered on subsequent deploys.
pub fn atomic_write_with_backup(
    target: &Path,
    bytes: &[u8],
) -> Result<Option<PathBuf>, std::io::Error> {
    let backup_path = if target.exists() {
        if let Ok(existing) = fs::read(target)
            && existing == bytes
        {
            return Ok(None);
        }
        let bak = append_suffix(target, ".bak");
        if !bak.exists() {
            fs::copy(target, &bak)?;
        }
        Some(bak)
    } else {
        None
    };

    let tmp_suffix = format!(".tmp.{}", std::process::id());
    let tmp_path = append_suffix(target, &tmp_suffix);

    let write_res = (|| -> Result<(), std::io::Error> {
        let mut file = File::create(&tmp_path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    if let Err(err) = fs::rename(&tmp_path, target) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    Ok(backup_path)
}

/// Atomically persists `session` to `<data_dir>/state.json` using
/// `state.json.tmp.<pid>` + `sync_all()` + `rename()`.
pub fn save_session_atomic(
    data_dir: &Path,
    session: &CompanionSession,
) -> Result<PathBuf, StorageError> {
    fs::create_dir_all(data_dir)?;

    let mut snapshot = session.clone();
    snapshot.schema_version = STATE_SCHEMA_VERSION;
    let payload = serde_json::to_vec_pretty(&snapshot)?;

    let tmp_name = format!("{STATE_FILENAME}.tmp.{}", std::process::id());
    let tmp_path = data_dir.join(tmp_name);
    let final_path = data_dir.join(STATE_FILENAME);

    let mut file = File::create(&tmp_path)?;
    file.write_all(&payload)?;
    file.sync_all()?;
    drop(file);

    fs::rename(&tmp_path, &final_path)?;
    Ok(final_path)
}

/// Loads `<data_dir>/state.json` if present, validating `schema_version == 1`,
/// running one-time `v0.3.0` legacy starter ID migration strictly BEFORE
/// `refresh_bundled_presets()`, sanitizing any stale `active_zone_prompt`, and
/// returning `(session, changed)` so startup can atomically persist migrated or
/// sanitized state.
pub fn load_session_with_migration_flag(
    data_dir: &Path,
) -> Result<Option<(CompanionSession, bool)>, StorageError> {
    let final_path = data_dir.join(STATE_FILENAME);
    if !final_path.exists() {
        return Ok(None);
    }

    let bytes = fs::read(&final_path)?;
    let mut session: CompanionSession = serde_json::from_slice(&bytes)?;
    if session.schema_version != STATE_SCHEMA_VERSION {
        return Err(StorageError::UnsupportedSchemaVersion {
            found: session.schema_version,
            expected: STATE_SCHEMA_VERSION,
        });
    }
    let migrated_v030 = session.migrate_v030_legacy_build_ids();
    let migrated_v024_bonuses = session.migrate_legacy_bonus_claims();
    session.refresh_bundled_presets();
    let sanitized_prompt = session.sanitize_active_zone_prompt();
    Ok(Some((
        session,
        migrated_v030 || migrated_v024_bonuses || sanitized_prompt,
    )))
}

/// Loads `<data_dir>/state.json` if present, validating `schema_version == 1`.
pub fn load_session(data_dir: &Path) -> Result<Option<CompanionSession>, StorageError> {
    Ok(load_session_with_migration_flag(data_dir)?.map(|(session, _)| session))
}
