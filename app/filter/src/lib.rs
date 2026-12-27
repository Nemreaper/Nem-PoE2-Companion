#![forbid(unsafe_code)]
//! Safe NeverSink `[[0100]]` loot filter merger, two-tier validator, and
//! `.bak`-backed app-owned writer for Nem PoE2 Companion.

pub mod baseline;
pub mod compiler;
pub mod sounds;
pub mod validator;
pub mod writer;

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

pub use baseline::{BUILTIN_BASELINE_FILTER, DEFAULT_CHANCING_BASES};
pub use compiler::{
    compile_filter, compile_with_builtin_baseline, extract_0301_chancing_bases,
    resolve_tier_bucket, splice_override_fence,
};
pub use sounds::{
    COOP_SLOT1_WAV, COOP_SLOT2_WAV, MAX_CUSTOM_SOUND_BYTES, SOLO_BOW_WAV, bundled_wav_attachments,
    load_custom_sound_attachment, synthesize_chime_wav,
};
pub use validator::{
    validate_compiled_filter, validate_filter_bundle, validate_override_fence,
    validate_whole_filter,
};
pub use writer::{is_owned_filter_filename, is_owned_sound_filename, write_filter_bundle};

/// Opening fence marker for Nem-PoE2-Companion override blocks.
pub const OVERRIDE_FENCE_BEGIN: &str = "# BEGIN NEM-POE2-COMPANION";
/// Closing fence marker for Nem-PoE2-Companion override blocks.
pub const OVERRIDE_FENCE_END: &str = "# END NEM-POE2-COMPANION";
/// Maximum allowed `.filter` payload size (4 MiB).
pub const MAX_FILTER_BYTES: usize = 4 * 1024 * 1024;
/// Maximum allowed sound attachments in a single `FilterBundle`.
pub const MAX_BUNDLE_ATTACHMENTS: usize = 8;

/// Target filter mode controlling which class-split `Show` blocks are emitted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FilterMode {
    /// Co-Op mode: Slot 1 `Daggers` + Slot 2 `Crossbows` / `Sceptres` & `Foci`.
    CoOp,
    /// Solo mode: `Bows` + `Quivers`.
    Solo,
}

impl FilterMode {
    /// Default app-owned `.filter` filename for this mode.
    #[must_use]
    pub const fn default_filename(self) -> &'static str {
        match self {
            Self::CoOp => "Nem-CoOp-NeverSink.filter",
            Self::Solo => "Nem-Solo-NeverSink.filter",
        }
    }
}

/// User-selected progression tier controlling the `AreaLevel <=` cap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProgressionTier {
    /// Acts 1–3 (`AreaLevel <= 40`).
    Acts1To3,
    /// Acts 4–6 (`AreaLevel <= 64`).
    Acts4To6,
    /// Early Maps (`AreaLevel <= 82`).
    EarlyMaps,
    /// Selects one of the three fixed tier buckets from live `Client.txt` area level.
    Auto { live_area_level: u8 },
}

/// Resolved fixed `AreaLevel` tier bucket emitted into override `Show` blocks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EffectiveTierBucket {
    /// Acts 1–3 (`AreaLevel <= 40`).
    Acts1To3,
    /// Acts 4–6 (`AreaLevel <= 64`).
    Acts4To6,
    /// Early Maps (`AreaLevel <= 82`).
    EarlyMaps,
}

impl EffectiveTierBucket {
    /// Inclusive `AreaLevel <=` cap for this bucket.
    #[must_use]
    pub const fn max_area_level(self) -> u8 {
        match self {
            Self::Acts1To3 => 40,
            Self::Acts4To6 => 64,
            Self::EarlyMaps => 82,
        }
    }

    /// Human-readable label for comments and UI display.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Acts1To3 => "Acts 1-3 (AreaLevel <= 40)",
            Self::Acts4To6 => "Acts 4-6 (AreaLevel <= 64)",
            Self::EarlyMaps => "Early Maps (AreaLevel <= 82)",
        }
    }
}

/// Audio alert mode for generated override `Show` blocks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SoundMode {
    /// Built-in PoE 2 `PlayAlertSound` chimes only.
    ChimesOnly,
    /// Emits `CustomAlertSoundOptional "nem_<name>.wav" 260` alongside `PlayAlertSound`.
    /// When the `.wav` exists side-by-side it replaces the chime; if absent, PoE 2 falls back.
    ChimesPlusWav,
}

/// Configuration for compiling a NeverSink-safe Co-Op or Solo filter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilterProfile {
    pub mode: FilterMode,
    pub tier: ProgressionTier,
    pub sound_mode: SoundMode,
    /// Optional custom app-owned `.filter` filename (`Nem-*.filter`).
    /// When `None`, uses `mode.default_filename()`.
    pub output_filename: Option<String>,
    /// Optional binary audio attachments bundled alongside the filter.
    pub sound_attachments: Vec<SoundAttachment>,
}

impl FilterProfile {
    /// Default Co-Op profile (Acts 1–3, chimes only).
    #[must_use]
    pub fn default_coop() -> Self {
        Self {
            mode: FilterMode::CoOp,
            tier: ProgressionTier::Acts1To3,
            sound_mode: SoundMode::ChimesOnly,
            output_filename: None,
            sound_attachments: Vec::new(),
        }
    }

    /// Default Solo profile (Acts 1–3, chimes only).
    #[must_use]
    pub fn default_solo() -> Self {
        Self {
            mode: FilterMode::Solo,
            tier: ProgressionTier::Acts1To3,
            sound_mode: SoundMode::ChimesOnly,
            output_filename: None,
            sound_attachments: Vec::new(),
        }
    }

    /// Effective output `.filter` filename.
    #[must_use]
    pub fn resolved_filename(&self) -> &str {
        self.output_filename
            .as_deref()
            .unwrap_or_else(|| self.mode.default_filename())
    }
}

/// An app-owned audio attachment (`nem_*.wav` or `nem_*.mp3`) bundled with a filter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SoundAttachment {
    pub filename: String,
    pub bytes: Vec<u8>,
    pub sha256_hex: String,
}

impl SoundAttachment {
    /// Constructs a `SoundAttachment` and computes its lowercase SHA-256 hex digest.
    #[must_use]
    pub fn new(filename: impl Into<String>, bytes: Vec<u8>) -> Self {
        let sha256_hex = sha256_hex(&bytes);
        Self {
            filename: filename.into(),
            bytes,
            sha256_hex,
        }
    }
}

/// Output of `compile_filter`: validated filter text, digest, and metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompiledFilter {
    pub filename: String,
    pub content: String,
    pub sha256_hex: String,
    pub active_rule_count: usize,
    pub effective_tier: EffectiveTierBucket,
    pub wav_attachments: Vec<SoundAttachment>,
}

impl CompiledFilter {
    /// Converts this compiled filter into a transferable `FilterBundle`.
    #[must_use]
    pub fn into_bundle(self) -> FilterBundle {
        FilterBundle {
            filename: self.filename,
            content: self.content,
            sha256_hex: self.sha256_hex,
            attachments: self.wav_attachments,
        }
    }

    /// Clones this compiled filter into a transferable `FilterBundle`.
    #[must_use]
    pub fn to_bundle(&self) -> FilterBundle {
        FilterBundle {
            filename: self.filename.clone(),
            content: self.content.clone(),
            sha256_hex: self.sha256_hex.clone(),
            attachments: self.wav_attachments.clone(),
        }
    }
}

/// Self-contained, SHA-256-verified filter package for local installation or LAN transfer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilterBundle {
    pub filename: String,
    pub content: String,
    pub sha256_hex: String,
    pub attachments: Vec<SoundAttachment>,
}

/// Receipt returned after `write_filter_bundle` atomically installs a bundle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteReceipt {
    pub filter_path: PathBuf,
    pub filter_backup_path: Option<PathBuf>,
    pub sound_paths: Vec<PathBuf>,
    pub sound_backup_paths: Vec<PathBuf>,
    pub sha256_hex: String,
}

/// Errors produced during filter compilation.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum FilterError {
    #[error("base filter is missing the required NeverSink [[0100]] override anchor")]
    MissingOverrideAnchor,
    #[error("malformed existing override fence markers in base filter")]
    MalformedOverrideFence,
    #[error("unowned output filter filename '{0}'; expected Nem-<name>.filter")]
    UnownedFilterFilename(String),
    #[error("compiled filter failed safety validation: {0}")]
    SafetyViolation(#[from] SafetyViolation),
}

/// Violations reported by the two-tier validator.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum SafetyViolation {
    #[error("filter exceeds maximum allowed size of {max} bytes (got {actual} bytes)")]
    SizeLimitExceeded { actual: usize, max: usize },
    #[error("missing or malformed override fence markers")]
    MissingOverrideFence,
    #[error("override fence contains no Show blocks")]
    EmptyOverrideFence,
    #[error("forbidden keyword '{keyword}' at line {line}")]
    ForbiddenKeyword { line: usize, keyword: String },
    #[error("unknown PoE 2 filter keyword '{keyword}' at line {line}")]
    UnknownKeyword { line: usize, keyword: String },
    #[error("override block {block_index} is missing required safety gate: {gate}")]
    MissingRequiredGate {
        block_index: usize,
        gate: &'static str,
    },
    #[error("override block {block_index} has invalid safety gate value: {detail}")]
    InvalidGateValue { block_index: usize, detail: String },
    #[error("invalid syntax or value for '{keyword}' at line {line}: {detail}")]
    InvalidDirective {
        line: usize,
        keyword: String,
        detail: String,
    },
    #[error("invalid sound path '{path}' at line {line}: {detail}")]
    InvalidSoundPath {
        line: usize,
        path: String,
        detail: String,
    },
    #[error("digest mismatch for '{target}': expected {expected}, got {actual}")]
    DigestMismatch {
        target: String,
        expected: String,
        actual: String,
    },
    #[error("too many attachments ({actual} > {max})")]
    TooManyAttachments { actual: usize, max: usize },
    #[error("invalid attachment filename '{0}'")]
    InvalidAttachmentFilename(String),
}

/// Errors produced during filter file I/O (base import or atomic bundle write).
#[derive(Debug, Error)]
pub enum FilterIoError {
    #[error("target directory does not exist or is not a directory: {0}")]
    InvalidTargetDirectory(PathBuf),
    #[error("base filter exceeds maximum allowed size of {max} bytes (got {actual} bytes)")]
    BaseFilterTooLarge { actual: usize, max: usize },
    #[error("unowned filter filename '{0}'; expected ^Nem-[A-Za-z0-9_-]+\\.filter$")]
    UnownedFilterFilename(String),
    #[error("unowned sound filename '{0}'; expected ^nem_[A-Za-z0-9_-]+\\.(wav|mp3)$")]
    UnownedSoundFilename(String),
    #[error("duplicate attachment filename '{0}'")]
    DuplicateAttachmentFilename(String),
    #[error("too many attachments ({actual} > {max})")]
    TooManyAttachments { actual: usize, max: usize },
    #[error("SHA-256 digest mismatch for '{target}': expected {expected}, got {actual}")]
    DigestMismatch {
        target: String,
        expected: String,
        actual: String,
    },
    #[error("refusing to overwrite unmanaged existing filter lacking Nem marker: {path}")]
    UnmanagedExistingFile { path: PathBuf },
    #[error("filter failed safety validation before write: {0}")]
    SafetyViolation(#[from] SafetyViolation),
    #[error("I/O error on {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

/// Computes the lowercase hexadecimal SHA-256 digest of `bytes`.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

/// Loads a base NeverSink filter from disk strictly read-only.
///
/// Accepts any filename including extensionless account-synced filter files
/// such as `OnlineFilters\LNvjELiB` (does NOT require a `.filter` extension).
/// Enforces the 4 MiB size cap and strips a leading UTF-8 BOM if present.
pub fn load_base_filter(path: &Path) -> Result<String, FilterIoError> {
    let file = File::open(path).map_err(|source| FilterIoError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let mut bytes = Vec::new();
    let limit = (MAX_FILTER_BYTES as u64) + 1;
    file.take(limit)
        .read_to_end(&mut bytes)
        .map_err(|source| FilterIoError::Io {
            path: path.to_path_buf(),
            source,
        })?;
    if bytes.len() > MAX_FILTER_BYTES {
        return Err(FilterIoError::BaseFilterTooLarge {
            actual: bytes.len(),
            max: MAX_FILTER_BYTES,
        });
    }
    let text = String::from_utf8(bytes).map_err(|err| FilterIoError::Io {
        path: path.to_path_buf(),
        source: std::io::Error::new(std::io::ErrorKind::InvalidData, err),
    })?;
    Ok(text.strip_prefix('\u{feff}').unwrap_or(&text).to_owned())
}
