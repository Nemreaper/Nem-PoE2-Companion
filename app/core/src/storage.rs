use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use thiserror::Error;

use crate::session::CompanionSession;

/// Current persisted `state.json` schema version.
pub const STATE_SCHEMA_VERSION: u32 = 1;

/// Canonical filename for persisted session state inside `AppPaths::data_dir`.
pub const STATE_FILENAME: &str = "state.json";

/// Rolling backup filename holding the previous valid `state.json` snapshot.
pub const STATE_BACKUP_FILENAME: &str = "state.json.bak";

/// Detailed result returned by [`load_session_for_startup`], including any
/// backup recovery and unique `.corrupt.*` preservation metadata.
#[derive(Debug, Clone)]
pub struct SessionLoadReport {
    pub session: CompanionSession,
    pub needs_persist: bool,
    pub recovered_from_backup: bool,
    pub preserved_corrupt_path: Option<PathBuf>,
    pub preservation_error: Option<String>,
}

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("I/O error while accessing session state: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON serialization/deserialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("unsupported state.json schema_version {found} (expected {expected})")]
    UnsupportedSchemaVersion { found: u32, expected: u32 },
    #[error("invalid or oversized persisted PoB2 XML payload: {0}")]
    InvalidPob2Payload(String),
}

fn append_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut os = OsString::from(path.as_os_str());
    os.push(suffix);
    PathBuf::from(os)
}

fn write_file_atomic(target: &Path, bytes: &[u8]) -> Result<(), std::io::Error> {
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

    Ok(())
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

    write_file_atomic(target, bytes)?;
    Ok(backup_path)
}

fn parse_and_validate_session(bytes: &[u8]) -> Result<CompanionSession, StorageError> {
    let mut session: CompanionSession = serde_json::from_slice(bytes)?;
    if session.schema_version != STATE_SCHEMA_VERSION {
        return Err(StorageError::UnsupportedSchemaVersion {
            found: session.schema_version,
            expected: STATE_SCHEMA_VERSION,
        });
    }
    for pack in &mut session.builds {
        if let Some(ref b64_gz) = pack.raw_pob2_xml_b64_gz {
            let sanitized_xml = crate::importers::decode_sanitized_pob2_xml_b64_gz(b64_gz)
                .map_err(|e| StorageError::InvalidPob2Payload(e.to_string()))?;
            let reencoded = crate::importers::encode_sanitized_pob2_xml_b64_gz(&sanitized_xml)
                .map_err(|e| StorageError::InvalidPob2Payload(e.to_string()))?;
            pack.raw_pob2_xml_b64_gz = Some(reencoded);
        }
    }
    Ok(session)
}

/// Copies an unreadable/corrupt `<data_dir>/state.json` to a guaranteed-unique
/// `<data_dir>/state.json.corrupt.<timestamp_ms>[.<n>]` file using `create_new(true)`
/// so prior corrupt snapshots are never overwritten or skipped.
pub fn preserve_corrupt_state_file(data_dir: &Path) -> Result<PathBuf, std::io::Error> {
    let state_path = data_dir.join(STATE_FILENAME);
    let raw_bytes = fs::read(&state_path)?;
    let ts_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);

    for attempt in 0u32..=10_000 {
        let name = if attempt == 0 {
            format!("{STATE_FILENAME}.corrupt.{ts_ms}")
        } else {
            format!("{STATE_FILENAME}.corrupt.{ts_ms}.{attempt}")
        };
        let candidate = data_dir.join(name);
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(mut file) => {
                if let Err(err) = file.write_all(&raw_bytes).and_then(|()| file.sync_all()) {
                    drop(file);
                    let _ = fs::remove_file(&candidate);
                    return Err(err);
                }
                return Ok(candidate);
            }
            Err(err) if err.kind() == ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }

    Err(std::io::Error::new(
        ErrorKind::AlreadyExists,
        "could not allocate unique state.json.corrupt filename",
    ))
}

/// Atomically persists `session` to `<data_dir>/state.json` using
/// `state.json.tmp.<pid>` + `sync_all()` + `rename()`, preserving a rolling
/// `<data_dir>/state.json.bak` of the previous valid snapshot whenever an
/// existing `state.json` is replaced with different contents.
///
/// If updating `state.json.bak` fails (e.g. unwritable `.bak` path), still
/// commits `state.json` atomically and returns a non-empty warning string so
/// callers can surface the degraded backup status without blocking saves (`N2`).
pub fn save_session_atomic_with_warning(
    data_dir: &Path,
    session: &CompanionSession,
) -> Result<(PathBuf, Option<String>), StorageError> {
    fs::create_dir_all(data_dir)?;

    let mut snapshot = session.clone();
    snapshot.schema_version = STATE_SCHEMA_VERSION;
    let payload = serde_json::to_vec_pretty(&snapshot)?;

    let final_path = data_dir.join(STATE_FILENAME);
    let mut backup_warning = None;
    if final_path.exists()
        && let Ok(existing) = fs::read(&final_path)
    {
        if existing == payload {
            return Ok((final_path, None));
        }
        // Roll valid state.json snapshots into state.json.bak before replacing
        // state.json; surface any backup write error as a warning without
        // blocking the primary state.json write (`N2`).
        if parse_and_validate_session(&existing).is_ok() {
            let backup_path = data_dir.join(STATE_BACKUP_FILENAME);
            if let Err(err) = write_file_atomic(&backup_path, &existing) {
                backup_warning = Some(format!("could not update {STATE_BACKUP_FILENAME} ({err})"));
            }
        }
    }

    write_file_atomic(&final_path, &payload)?;
    Ok((final_path, backup_warning))
}

/// Atomically persists `session` to `<data_dir>/state.json` using
/// `state.json.tmp.<pid>` + `sync_all()` + `rename()`, preserving a rolling
/// `<data_dir>/state.json.bak` of the previous valid snapshot whenever an
/// existing `state.json` is replaced with different contents.
pub fn save_session_atomic(
    data_dir: &Path,
    session: &CompanionSession,
) -> Result<PathBuf, StorageError> {
    let (path, _warning) = save_session_atomic_with_warning(data_dir, session)?;
    Ok(path)
}

/// Loads `<data_dir>/state.json` for startup with full recovery telemetry:
/// - If `state.json` is absent, returns `Ok(None)` (allowing manual reset by deleting `state.json`).
/// - If `state.json` is corrupt/unreadable and `<data_dir>/state.json.bak` is valid,
///   preserves the corrupt `state.json` to a unique `.corrupt.<ts>` file first, recovers
///   from `.bak`, and reports both the preserved path (or preservation error) and recovery flag.
/// - Runs one-time `v0.3.0` legacy starter ID migration strictly BEFORE `refresh_bundled_presets()`.
pub fn load_session_for_startup(
    data_dir: &Path,
) -> Result<Option<SessionLoadReport>, StorageError> {
    let final_path = data_dir.join(STATE_FILENAME);
    if !final_path.exists() {
        return Ok(None);
    }

    let backup_path = data_dir.join(STATE_BACKUP_FILENAME);
    let (mut session, recovered_from_backup, preserved_corrupt_path, preservation_error) =
        match fs::read(&final_path)
            .map_err(StorageError::from)
            .and_then(|bytes| parse_and_validate_session(&bytes))
        {
            Ok(loaded) => (loaded, false, None, None),
            Err(StorageError::UnsupportedSchemaVersion { found, expected }) => {
                return Err(StorageError::UnsupportedSchemaVersion { found, expected });
            }
            Err(primary_err) => {
                if backup_path.exists()
                    && let Ok(bak_bytes) = fs::read(&backup_path)
                    && let Ok(bak_session) = parse_and_validate_session(&bak_bytes)
                {
                    match preserve_corrupt_state_file(data_dir) {
                        Ok(preserved) => (bak_session, true, Some(preserved), None),
                        Err(copy_err) => (bak_session, true, None, Some(copy_err.to_string())),
                    }
                } else {
                    return Err(primary_err);
                }
            }
        };

    let migrated_v030 = session.migrate_v030_legacy_build_ids();
    let migrated_v024_bonuses = session.migrate_legacy_bonus_claims();
    session.refresh_bundled_presets();
    let sanitized_cross_char = session.sanitize_cross_character_state();
    let sanitized_prompt = session.sanitize_active_zone_prompt();
    let needs_persist = preservation_error.is_none()
        && (recovered_from_backup
            || migrated_v030
            || migrated_v024_bonuses
            || sanitized_cross_char
            || sanitized_prompt);

    Ok(Some(SessionLoadReport {
        session,
        needs_persist,
        recovered_from_backup,
        preserved_corrupt_path,
        preservation_error,
    }))
}

/// Loads `<data_dir>/state.json` if present, validating `schema_version == 1`,
/// running one-time `v0.3.0` legacy starter ID migration strictly BEFORE
/// `refresh_bundled_presets()`, sanitizing any stale `active_zone_prompt`, and
/// returning `(session, changed)` so startup can atomically persist migrated,
/// recovered, or sanitized state.
pub fn load_session_with_migration_flag(
    data_dir: &Path,
) -> Result<Option<(CompanionSession, bool)>, StorageError> {
    Ok(load_session_for_startup(data_dir)?.map(|r| (r.session, r.needs_persist)))
}

/// Loads `<data_dir>/state.json` if present, validating `schema_version == 1`.
pub fn load_session(data_dir: &Path) -> Result<Option<CompanionSession>, StorageError> {
    Ok(load_session_with_migration_flag(data_dir)?.map(|(session, _)| session))
}
