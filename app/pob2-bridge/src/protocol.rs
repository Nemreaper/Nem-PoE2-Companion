//! Zero-`unsafe` wire protocol, error types, fidelity classification, and
//! `EquippedSlot` -> PoB2 slot-name mapping for `nem-poe2-pob2-bridge`.

use nem_poe2_core::EquippedSlot;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Errors returned by the PoB2 evaluation engine and runtime manager.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum Pob2Error {
    #[error("PoB2 evaluation cancelled")]
    Cancelled,
    #[error("PoB2 evaluation superseded by a newer request")]
    Superseded,
    #[error("PoB2 runtime unavailable: {0}")]
    RuntimeUnavailable(String),
    #[error("PoB2 runtime integrity check failed: {0}")]
    RuntimeCorrupt(String),
    #[error("PoB2 evaluation timed out: {0}")]
    Timeout(String),
    #[error("PoB2 worker exited unexpectedly: {0}")]
    WorkerCrashed(String),
    #[error("PoB2 XML error: {0}")]
    InvalidXml(String),
    #[error("PoB2 evaluation error: {0}")]
    EvalFailed(String),
    #[error("PoB2 I/O error: {0}")]
    Io(String),
}

/// Honesty provenance tier for a PoB2 delta report (`F6`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Pob2Fidelity {
    /// Imported native PoB2 XML (`1_0`) aligned on Spec, SkillSet, level, and passive nodes.
    Exact,
    /// Synthesized XML or diverged native PoB2 XML with an explicit user-facing reason.
    Estimated { reason: String },
}

impl Pob2Fidelity {
    pub fn is_exact(&self) -> bool {
        matches!(self, Pob2Fidelity::Exact)
    }

    pub fn estimated_reason(&self) -> Option<&str> {
        match self {
            Pob2Fidelity::Exact => None,
            Pob2Fidelity::Estimated { reason } => Some(reason.as_str()),
        }
    }
}

/// Raw numeric snapshot returned by `pob2-worker.exe` for baseline or candidate gear.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Pob2StatSnapshot {
    pub combined_dps: f64,
    pub total_ehp: f64,
    pub life: f64,
    pub energy_shield: f64,
    #[serde(default)]
    pub main_skill: String,
}

/// Complete upgrade delta report consumed by Tab 3 UI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pob2DeltaReport {
    pub slot: EquippedSlot,
    pub fidelity: Pob2Fidelity,
    pub base: Pob2StatSnapshot,
    pub candidate: Pob2StatSnapshot,
    /// Percentage DPS delta (`None` when `base.combined_dps <= 0.0`, i.e., Partial / EHP-only).
    pub dps_delta_pct: Option<f64>,
    /// Percentage EHP delta (`None` when `base.total_ehp <= 0.0`).
    pub ehp_delta_pct: Option<f64>,
    /// True when PoB2 returned usable EHP (`base.total_ehp > 0`) but unavailable DPS (`base.combined_dps <= 0`).
    pub is_partial_ehp_only: bool,
    pub elapsed_ms: u64,
    pub build_reloaded: bool,
}

impl Pob2DeltaReport {
    pub fn from_snapshots(
        slot: EquippedSlot,
        fidelity: Pob2Fidelity,
        base: Pob2StatSnapshot,
        candidate: Pob2StatSnapshot,
        elapsed_ms: u64,
        build_reloaded: bool,
    ) -> Self {
        let dps_delta_pct = if base.combined_dps.is_finite()
            && candidate.combined_dps.is_finite()
            && base.combined_dps > 0.0
        {
            Some(((candidate.combined_dps - base.combined_dps) / base.combined_dps) * 100.0)
        } else {
            None
        };

        let ehp_delta_pct = if base.total_ehp.is_finite()
            && candidate.total_ehp.is_finite()
            && base.total_ehp > 0.0
        {
            Some(((candidate.total_ehp - base.total_ehp) / base.total_ehp) * 100.0)
        } else {
            None
        };

        let is_partial_ehp_only = dps_delta_pct.is_none() && ehp_delta_pct.is_some();

        Self {
            slot,
            fidelity,
            base,
            candidate,
            dps_delta_pct,
            ehp_delta_pct,
            is_partial_ehp_only,
            elapsed_ms,
            build_reloaded,
        }
    }
}

/// Low-level swap request passed to [`crate::Pob2EnginePort::evaluate_swap`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerSwapRequest {
    pub build_hash: String,
    pub build_xml: String,
    pub slot: EquippedSlot,
    pub slot_name: &'static str,
    pub candidate_item_raw: String,
    pub include_ehp: bool,
    pub fidelity: Pob2Fidelity,
}

/// Typed UI target for a PoB2 evaluation (`NB4`, replacing prefix-based string routing).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Pob2EvalTarget {
    Equipped(EquippedSlot),
    Candidate(EquippedSlot),
}

impl Pob2EvalTarget {
    #[must_use]
    pub const fn slot(self) -> EquippedSlot {
        match self {
            Pob2EvalTarget::Equipped(s) | Pob2EvalTarget::Candidate(s) => s,
        }
    }
}

/// High-level request submitted to [`crate::Pob2WorkerController::request_eval`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwapEvalRequest {
    pub request_key: String,
    pub target: Pob2EvalTarget,
    pub worker_req: WorkerSwapRequest,
}

/// Outcome emitted by [`crate::Pob2WorkerController::poll_results`].
#[derive(Debug, Clone, PartialEq)]
pub struct Pob2EvalOutcome {
    pub seq: u64,
    pub request_key: String,
    pub target: Pob2EvalTarget,
    pub slot: EquippedSlot,
    pub result: Result<Pob2DeltaReport, Pob2Error>,
}

/// Maps all 17 logical [`EquippedSlot`] variants to exact Path of Building 2 slot names.
#[must_use]
pub const fn equipped_slot_to_pob2_slot_name(slot: EquippedSlot) -> &'static str {
    match slot {
        EquippedSlot::Weapon => "Weapon 1",
        EquippedSlot::Offhand => "Weapon 2",
        EquippedSlot::Weapon2 => "Weapon 1 Swap",
        EquippedSlot::Offhand2 => "Weapon 2 Swap",
        EquippedSlot::Helmet => "Helmet",
        EquippedSlot::BodyArmour => "Body Armour",
        EquippedSlot::Gloves => "Gloves",
        EquippedSlot::Boots => "Boots",
        EquippedSlot::Amulet => "Amulet",
        EquippedSlot::Ring1 => "Ring 1",
        EquippedSlot::Ring2 => "Ring 2",
        EquippedSlot::Belt => "Belt",
        EquippedSlot::LifeFlask => "Flask 1",
        EquippedSlot::ManaFlask => "Flask 2",
        EquippedSlot::Charm1 => "Charm 1",
        EquippedSlot::Charm2 => "Charm 2",
        EquippedSlot::Charm3 => "Charm 3",
    }
}

#[derive(Debug, Serialize)]
pub(crate) struct WireRequest<'a> {
    pub id: u64,
    pub cmd: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub build_hash: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub build_xml: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slot_name: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub candidate_item_raw: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub include_ehp: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct WireResponse {
    pub id: u64,
    pub ok: bool,
    #[serde(default)]
    pub build_reloaded: Option<bool>,
    #[serde(default)]
    pub elapsed_ms: Option<u64>,
    #[serde(default)]
    pub base: Option<Pob2StatSnapshot>,
    #[serde(default)]
    pub candidate: Option<Pob2StatSnapshot>,
    #[serde(default)]
    pub error: Option<String>,
}
