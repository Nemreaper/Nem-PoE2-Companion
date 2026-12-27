//! App-owned `.bak`-backed atomic filter bundle writer (`P2-F4`).

use std::collections::HashSet;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;

use crate::validator::{validate_override_fence, validate_whole_filter};
use crate::{
    FilterBundle, FilterIoError, MAX_BUNDLE_ATTACHMENTS, OVERRIDE_FENCE_BEGIN, WriteReceipt,
    sha256_hex,
};

fn owned_filter_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^Nem-[A-Za-z0-9_-]+\.filter$").expect("valid owned filter regex")
    })
}

fn owned_sound_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^nem_[A-Za-z0-9_-]+\.(wav|mp3)$").expect("valid owned sound regex")
    })
}

/// Returns `true` iff `name` strictly matches `^Nem-[A-Za-z0-9_-]+\.filter$`.
#[must_use]
pub fn is_owned_filter_filename(name: &str) -> bool {
    owned_filter_regex().is_match(name)
}

/// Returns `true` iff `name` strictly matches `^nem_[A-Za-z0-9_-]+\.(wav|mp3)$`.
#[must_use]
pub fn is_owned_sound_filename(name: &str) -> bool {
    owned_sound_regex().is_match(name)
}

/// Atomically installs a `FilterBundle` into `poe2_user_dir` with full safety guards:
/// 1. Accepts ONLY `^Nem-[A-Za-z0-9_-]+\.filter$` and `^nem_[A-Za-z0-9_-]+\.(wav|mp3)$`.
/// 2. Verifies SHA-256 hex digests of the `.filter` and every attachment.
/// 3. Re-runs BOTH `validate_override_fence` and `validate_whole_filter` before touching disk.
/// 4. Refuses to overwrite an existing `.filter` lacking `# BEGIN NEM-POE2-COMPANION`
///    (`FilterIoError::UnmanagedExistingFile`).
/// 5. Copies any existing target to `<target>.bak` before `<target>.tmp.<pid>` +
///    `sync_all()` + `rename()`.
pub fn write_filter_bundle(
    poe2_user_dir: &Path,
    bundle: &FilterBundle,
) -> Result<WriteReceipt, FilterIoError> {
    if !poe2_user_dir.is_dir() {
        return Err(FilterIoError::InvalidTargetDirectory(
            poe2_user_dir.to_path_buf(),
        ));
    }

    if !is_owned_filter_filename(&bundle.filename) {
        return Err(FilterIoError::UnownedFilterFilename(
            bundle.filename.clone(),
        ));
    }

    if bundle.attachments.len() > MAX_BUNDLE_ATTACHMENTS {
        return Err(FilterIoError::TooManyAttachments {
            actual: bundle.attachments.len(),
            max: MAX_BUNDLE_ATTACHMENTS,
        });
    }

    let mut seen_attachments = HashSet::with_capacity(bundle.attachments.len());
    for att in &bundle.attachments {
        if !is_owned_sound_filename(&att.filename) {
            return Err(FilterIoError::UnownedSoundFilename(att.filename.clone()));
        }
        if !seen_attachments.insert(att.filename.to_ascii_lowercase()) {
            return Err(FilterIoError::DuplicateAttachmentFilename(
                att.filename.clone(),
            ));
        }
        let actual = sha256_hex(&att.bytes);
        if !actual.eq_ignore_ascii_case(&att.sha256_hex) {
            return Err(FilterIoError::DigestMismatch {
                target: att.filename.clone(),
                expected: att.sha256_hex.clone(),
                actual,
            });
        }
    }

    let actual_filter_hash = sha256_hex(bundle.content.as_bytes());
    if !actual_filter_hash.eq_ignore_ascii_case(&bundle.sha256_hex) {
        return Err(FilterIoError::DigestMismatch {
            target: bundle.filename.clone(),
            expected: bundle.sha256_hex.clone(),
            actual: actual_filter_hash,
        });
    }

    // Defense-in-depth: always run both validators before touching disk.
    validate_override_fence(&bundle.content)?;
    validate_whole_filter(&bundle.content)?;

    let filter_path = poe2_user_dir.join(&bundle.filename);
    if filter_path.exists() {
        let existing = fs::read_to_string(&filter_path).map_err(|source| FilterIoError::Io {
            path: filter_path.clone(),
            source,
        })?;
        if !existing.contains(OVERRIDE_FENCE_BEGIN) {
            return Err(FilterIoError::UnmanagedExistingFile { path: filter_path });
        }
    }

    let filter_backup_path = atomic_write_with_backup(&filter_path, bundle.content.as_bytes())?;

    let mut sound_paths = Vec::with_capacity(bundle.attachments.len());
    let mut sound_backup_paths = Vec::new();
    for att in &bundle.attachments {
        let sound_path = poe2_user_dir.join(&att.filename);
        if let Some(bak) = atomic_write_with_backup(&sound_path, &att.bytes)? {
            sound_backup_paths.push(bak);
        }
        sound_paths.push(sound_path);
    }

    Ok(WriteReceipt {
        filter_path,
        filter_backup_path,
        sound_paths,
        sound_backup_paths,
        sha256_hex: actual_filter_hash,
    })
}

fn append_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut os = OsString::from(path.as_os_str());
    os.push(suffix);
    PathBuf::from(os)
}

fn atomic_write_with_backup(target: &Path, bytes: &[u8]) -> Result<Option<PathBuf>, FilterIoError> {
    let backup_path = if target.exists() {
        let bak = append_suffix(target, ".bak");
        fs::copy(target, &bak).map_err(|source| FilterIoError::Io {
            path: bak.clone(),
            source,
        })?;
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

    if let Err(source) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(FilterIoError::Io {
            path: tmp_path,
            source,
        });
    }

    if let Err(source) = fs::rename(&tmp_path, target) {
        let _ = fs::remove_file(&tmp_path);
        return Err(FilterIoError::Io {
            path: target.to_path_buf(),
            source,
        });
    }

    Ok(backup_path)
}
