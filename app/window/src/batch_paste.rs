//! Pure testable auto-pausing `BatchPasteController` state machine (`v0.5.0` Ticket 06).
//!
//! 100% GGG ToS safe: reads the local OS clipboard strictly while toggled ON inside
//! `AppTab::GearAndTrade`, ignores pre-existing clipboard contents on toggle-ON via
//! baseline hash capture, deduplicates repeated payloads, validates PoE 2
//! `Item Class:` blocks under `64 KiB`, routes rings deterministically
//! (`Ring1` empty -> `Ring2` empty -> active selected ring slot), and auto-pauses
//! on leaving Tab 3 or after `120,000 ms` idle.

use std::collections::BTreeMap;

use nem_poe2_core::{EquippedItem, EquippedSlot, MAX_GEAR_PASTE_BYTES};

use crate::app::AppTab;

/// Auto-pause idle timeout for Batch Paste Mode (`120,000 ms` = 2 minutes).
pub const BATCH_PASTE_IDLE_TIMEOUT_MS: u64 = 120_000;

/// Deterministic outcome returned by [`BatchPasteController::poll`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BatchPastePollResult {
    /// Batch Paste is currently OFF.
    Inactive,
    /// Auto-paused because the player navigated away from `AppTab::GearAndTrade`.
    AutoPausedTabLeave,
    /// Auto-paused after `BATCH_PASTE_IDLE_TIMEOUT_MS` with no new PoE 2 item copied.
    AutoPausedIdle,
    /// Clipboard is unchanged since baseline or last observed payload.
    NoChange,
    /// Clipboard changed to non-PoE-2 text (ignored cleanly without resetting idle clock).
    IgnoredNonItem,
    /// Clipboard text exceeded `MAX_GEAR_PASTE_BYTES` (`64 KiB`) safety cap.
    RejectedOversized,
    /// Fresh valid PoE 2 `Item Class:` payload ready for local parsing & equip.
    ReadyPayload(String),
}

/// Deterministic ring slot routing for Batch Paste Mode:
/// `Ring1` empty -> `Ring2` empty -> active selected ring slot (fallback `Ring1`).
pub fn resolve_batch_paste_ring_target(
    equipped: &BTreeMap<EquippedSlot, EquippedItem>,
    selected_slot: EquippedSlot,
) -> EquippedSlot {
    if !equipped.contains_key(&EquippedSlot::Ring1) {
        EquippedSlot::Ring1
    } else if !equipped.contains_key(&EquippedSlot::Ring2) {
        EquippedSlot::Ring2
    } else if matches!(selected_slot, EquippedSlot::Ring1 | EquippedSlot::Ring2) {
        selected_slot
    } else {
        EquippedSlot::Ring1
    }
}

/// Pure, clock-injected Batch Paste Mode controller.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BatchPasteController {
    enabled: bool,
    last_seen_hash: Option<u64>,
    last_activity_ms: u64,
    last_poll_ms: u64,
}

impl BatchPasteController {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Remaining idle milliseconds before auto-pause while enabled (`0` when OFF).
    pub fn remaining_idle_ms(&self, now_ms: u64) -> u64 {
        if !self.enabled {
            return 0;
        }
        BATCH_PASTE_IDLE_TIMEOUT_MS.saturating_sub(now_ms.saturating_sub(self.last_activity_ms))
    }

    /// Enables Batch Paste Mode, capturing `baseline_clipboard` hash so any
    /// pre-existing clipboard content is ignored until the player copies a new item.
    pub fn enable(&mut self, baseline_clipboard: Option<&str>, now_ms: u64) {
        self.enabled = true;
        self.last_seen_hash = baseline_clipboard.map(fnv1a_hash64);
        self.last_activity_ms = now_ms;
        self.last_poll_ms = now_ms;
    }

    /// Disables Batch Paste Mode cleanly.
    pub fn disable(&mut self) {
        self.enabled = false;
        self.last_seen_hash = None;
    }

    /// Auto-pauses if `active_tab != AppTab::GearAndTrade`, returning `true` when paused.
    pub fn sync_active_tab(&mut self, active_tab: AppTab) -> bool {
        if self.enabled && active_tab != AppTab::GearAndTrade {
            self.disable();
            return true;
        }
        false
    }

    /// Polls clipboard state at injected timestamp `now_ms`.
    pub fn poll(
        &mut self,
        clipboard_text: Option<&str>,
        active_tab: AppTab,
        now_ms: u64,
    ) -> BatchPastePollResult {
        if !self.enabled {
            return BatchPastePollResult::Inactive;
        }
        if active_tab != AppTab::GearAndTrade {
            self.disable();
            return BatchPastePollResult::AutoPausedTabLeave;
        }
        if now_ms.saturating_sub(self.last_activity_ms) >= BATCH_PASTE_IDLE_TIMEOUT_MS {
            self.disable();
            return BatchPastePollResult::AutoPausedIdle;
        }
        self.last_poll_ms = now_ms;

        let Some(raw) = clipboard_text else {
            return BatchPastePollResult::NoChange;
        };
        if raw.trim().is_empty() {
            return BatchPastePollResult::NoChange;
        }

        let hash = fnv1a_hash64(raw);
        if self.last_seen_hash == Some(hash) {
            return BatchPastePollResult::NoChange;
        }
        self.last_seen_hash = Some(hash);

        if raw.len() > MAX_GEAR_PASTE_BYTES {
            return BatchPastePollResult::RejectedOversized;
        }
        if !raw.contains("Item Class:") {
            return BatchPastePollResult::IgnoredNonItem;
        }

        self.last_activity_ms = now_ms;
        BatchPastePollResult::ReadyPayload(raw.to_string())
    }
}

/// Deterministic 64-bit FNV-1a hash (zero external dependencies, stable across runs).
fn fnv1a_hash64(input: &str) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in input.as_bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}
