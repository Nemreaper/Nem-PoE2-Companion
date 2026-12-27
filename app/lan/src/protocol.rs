//! Wire protocol DTOs, LWW bonus state store, and shared filter bundle
//! validation & installation pipeline for `nem-poe2-lan`.

use std::collections::BTreeMap;
use std::path::Path;

use nem_poe2_core::{
    BonusClaimRegister, BonusKey, BonusSyncDelta, PlayerStatus, apply_remote_bonus_delta,
};
use nem_poe2_filter::{
    FilterBundle, WriteReceipt, is_owned_filter_filename, is_owned_sound_filename, sha256_hex,
    validate_override_fence, validate_whole_filter, write_filter_bundle,
};
use serde::{Deserialize, Serialize};

use crate::{DISCOVERY_MAGIC, MAX_FILTER_BUNDLE_ATTACHMENTS, MAX_FILTER_BUNDLE_BYTES};

/// UDP probe sent by a Joiner from an ephemeral `0.0.0.0:0` port (`P2-F7`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveryProbe {
    pub magic: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub nonce: String,
}

impl DiscoveryProbe {
    #[must_use]
    pub fn new(nonce: String) -> Self {
        Self {
            magic: DISCOVERY_MAGIC.to_owned(),
            kind: "discover".to_owned(),
            nonce,
        }
    }

    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.magic == DISCOVERY_MAGIC && self.kind == "discover" && !self.nonce.trim().is_empty()
    }
}

/// Unicast UDP reply sent by the Host back to the Joiner's ephemeral port.
///
/// Contains ONLY host display name and TCP port — NEVER the Session PIN.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveryOffer {
    pub magic: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub nonce: String,
    pub host_name: String,
    pub tcp_port: u16,
}

impl DiscoveryOffer {
    #[must_use]
    pub fn new(nonce: String, host_name: String, tcp_port: u16) -> Self {
        Self {
            magic: DISCOVERY_MAGIC.to_owned(),
            kind: "offer".to_owned(),
            nonce,
            host_name,
            tcp_port,
        }
    }

    #[must_use]
    pub fn matches_probe(&self, expected_nonce: &str) -> bool {
        self.magic == DISCOVERY_MAGIC
            && self.kind == "offer"
            && self.nonce == expected_nonce
            && self.tcp_port > 0
            && !self.host_name.trim().is_empty()
    }
}

/// Acknowledgement returned after bidirectional filter bundle transfer
/// (`Host -> Joiner` via WS `FilterSyncAck`, `Joiner -> Host` via HTTP `POST` response).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilterSyncAck {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle_id: Option<String>,
    pub filename: String,
    pub sha256_hex: String,
    pub accepted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// WebSocket JSON frames exchanged over `/v1/ws` (capped at `256 KiB`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WsMessage {
    /// Incremental local character/zone status update.
    StatusUpdate { status: PlayerStatus },
    /// Single incremental LWW campaign bonus delta.
    BonusDelta { delta: BonusSyncDelta },
    /// Full LWW campaign bonus snapshot exchanged on every connect/reconnect.
    BonusSnapshot { deltas: Vec<BonusSyncDelta> },
    /// Host notifies Joiner of a ready filter bundle so Joiner pulls via
    /// authenticated `GET /v1/filter-bundle/{bundle_id}` (zero inbound port on Joiner).
    FilterBundleOffer {
        bundle_id: String,
        filename: String,
        sha256_hex: String,
        total_bytes: usize,
    },
    /// Filter bundle sync acknowledgement.
    FilterSyncAck(FilterSyncAck),
}

/// Error classifying why a LAN filter bundle was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BundleRejectKind {
    PayloadTooLarge(String),
    UnmanagedExistingFile(String),
    InvalidBundle(String),
    Io(String),
}

impl BundleRejectKind {
    #[must_use]
    pub fn message(&self) -> &str {
        match self {
            Self::PayloadTooLarge(m)
            | Self::UnmanagedExistingFile(m)
            | Self::InvalidBundle(m)
            | Self::Io(m) => m,
        }
    }
}

/// Computes the raw payload size of a [`FilterBundle`] (`.filter` UTF-8 bytes
/// plus all attachment bytes).
#[must_use]
pub fn bundle_payload_bytes(bundle: &FilterBundle) -> usize {
    bundle
        .attachments
        .iter()
        .fold(bundle.content.len(), |acc, att| {
            acc.saturating_add(att.bytes.len())
        })
}

/// Enforces `<= 8 MiB` total size, `<= 8` attachments, app-owned filenames,
/// SHA-256 digests, and both `validate_override_fence` + `validate_whole_filter`.
pub fn validate_bundle_for_lan(
    bundle: &FilterBundle,
    wire_bytes: Option<usize>,
) -> Result<(), BundleRejectKind> {
    if let Some(actual) = wire_bytes
        && actual > MAX_FILTER_BUNDLE_BYTES
    {
        return Err(BundleRejectKind::PayloadTooLarge(format!(
            "filter bundle wire payload {actual} bytes exceeds {MAX_FILTER_BUNDLE_BYTES} byte cap"
        )));
    }

    let raw_bytes = bundle_payload_bytes(bundle);
    if raw_bytes > MAX_FILTER_BUNDLE_BYTES {
        return Err(BundleRejectKind::PayloadTooLarge(format!(
            "filter bundle payload {raw_bytes} bytes exceeds {MAX_FILTER_BUNDLE_BYTES} byte cap"
        )));
    }

    if bundle.attachments.len() > MAX_FILTER_BUNDLE_ATTACHMENTS {
        return Err(BundleRejectKind::InvalidBundle(format!(
            "too many attachments ({} > {MAX_FILTER_BUNDLE_ATTACHMENTS})",
            bundle.attachments.len()
        )));
    }

    if !is_owned_filter_filename(&bundle.filename) {
        return Err(BundleRejectKind::InvalidBundle(format!(
            "unowned filter filename '{}'; expected Nem-<name>.filter",
            bundle.filename
        )));
    }

    let actual_filter_hash = sha256_hex(bundle.content.as_bytes());
    if !actual_filter_hash.eq_ignore_ascii_case(&bundle.sha256_hex) {
        return Err(BundleRejectKind::InvalidBundle(format!(
            "SHA-256 mismatch for '{}': expected {}, got {actual_filter_hash}",
            bundle.filename, bundle.sha256_hex
        )));
    }

    for att in &bundle.attachments {
        if !is_owned_sound_filename(&att.filename) {
            return Err(BundleRejectKind::InvalidBundle(format!(
                "unowned sound attachment filename '{}'; expected nem_<name>.(wav|mp3)",
                att.filename
            )));
        }
        let actual_att_hash = sha256_hex(&att.bytes);
        if !actual_att_hash.eq_ignore_ascii_case(&att.sha256_hex) {
            return Err(BundleRejectKind::InvalidBundle(format!(
                "SHA-256 mismatch for attachment '{}': expected {}, got {actual_att_hash}",
                att.filename, att.sha256_hex
            )));
        }
    }

    // Explicit two-tier validation required by Spec (`01-Spec.md:148,165`).
    validate_override_fence(&bundle.content)
        .map_err(|err| BundleRejectKind::InvalidBundle(err.to_string()))?;
    validate_whole_filter(&bundle.content)
        .map_err(|err| BundleRejectKind::InvalidBundle(err.to_string()))?;

    Ok(())
}

/// Validates and atomically installs a LAN-received [`FilterBundle`] into
/// `poe2_user_dir` via `nem_poe2_filter::write_filter_bundle`.
pub fn validate_and_install_bundle(
    poe2_user_dir: &Path,
    bundle: &FilterBundle,
    wire_bytes: Option<usize>,
) -> Result<WriteReceipt, BundleRejectKind> {
    validate_bundle_for_lan(bundle, wire_bytes)?;
    write_filter_bundle(poe2_user_dir, bundle).map_err(|err| match err {
        nem_poe2_filter::FilterIoError::UnmanagedExistingFile { path } => {
            BundleRejectKind::UnmanagedExistingFile(format!(
                "refusing to overwrite unmanaged existing filter lacking Nem marker: {}",
                path.display()
            ))
        }
        nem_poe2_filter::FilterIoError::Io { path, source } => {
            BundleRejectKind::Io(format!("I/O error on {}: {source}", path.display()))
        }
        other => BundleRejectKind::InvalidBundle(other.to_string()),
    })
}

/// In-memory LWW bonus register map held by the LAN actor so every connect or
/// reconnect exchanges a complete convergent snapshot.
#[derive(Debug, Default, Clone)]
pub struct LwwBonusStore {
    claims: BTreeMap<BonusKey, BonusClaimRegister>,
}

impl LwwBonusStore {
    /// Applies a single delta using `nem_poe2_core::apply_remote_bonus_delta`.
    pub fn merge_delta(&mut self, delta: &BonusSyncDelta) -> bool {
        apply_remote_bonus_delta(&mut self.claims, delta)
    }

    /// Applies all deltas in a snapshot, returning those that advanced local state.
    pub fn merge_snapshot(&mut self, deltas: &[BonusSyncDelta]) -> Vec<BonusSyncDelta> {
        let mut applied = Vec::new();
        for delta in deltas {
            if self.merge_delta(delta) {
                applied.push(delta.clone());
            }
        }
        applied
    }

    /// Exports the full current LWW snapshot as a deterministic `Vec<BonusSyncDelta>`.
    #[must_use]
    pub fn snapshot(&self) -> Vec<BonusSyncDelta> {
        self.claims
            .iter()
            .map(|(key, reg)| BonusSyncDelta {
                bonus_id: key.bonus_id.clone(),
                player_slot: key.player_slot,
                claimed: reg.claimed,
                updated_at_ms: reg.updated_at_ms,
                seq: reg.seq,
                writer_id: reg.writer_id.clone(),
            })
            .collect()
    }
}
