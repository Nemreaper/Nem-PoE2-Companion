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
/// `refresh_bundled_presets()`, and returning `(session, migrated)` so startup
/// can atomically persist migrated state.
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
    session.refresh_bundled_presets();
    Ok(Some((session, migrated_v030)))
}

/// Loads `<data_dir>/state.json` if present, validating `schema_version == 1`.
pub fn load_session(data_dir: &Path) -> Result<Option<CompanionSession>, StorageError> {
    Ok(load_session_with_migration_flag(data_dir)?.map(|(session, _)| session))
}
