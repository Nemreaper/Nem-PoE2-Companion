//! Internal `LanTransport` seam (`03-Design.md` §2) providing:
//! - [`InMemoryLanTransport`]: deterministic in-memory two-peer transport for
//!   fast unit/behavior tests covering auth, lockout, LWW snapshot convergence,
//!   and bidirectional filter bundle transfer + rejections.
//! - [`RealLanTransport`]: production loopback/LAN transport backed by `tokio`
//!   + `axum` + `tokio-tungstenite` + UDP discovery.

use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use nem_poe2_core::{BonusSyncDelta, PlayerStatus};
use nem_poe2_filter::FilterBundle;

use crate::auth::{IpRateLimiter, verify_bearer_pin};
use crate::protocol::{
    DiscoveryOffer, DiscoveryProbe, FilterSyncAck, LwwBonusStore, validate_and_install_bundle,
};
use crate::{LanConfig, LanError, LanHandle, LanNode, MAX_FILTER_BUNDLE_BYTES};

/// Internal transport seam separating protocol/sync semantics from sockets.
pub trait LanTransport {
    /// Authenticates a Joiner with `bearer_header` from `peer_ip` at `now`.
    fn authenticate(
        &mut self,
        peer_ip: IpAddr,
        bearer_header: Option<&str>,
        now: Instant,
    ) -> Result<(), (u16, String)>;

    /// Exchanges full LWW bonus snapshots between Host and Joiner upon connect/reconnect.
    fn sync_reconnect_snapshots(&mut self);

    /// Sends a live `PlayerStatus` update from Host -> Joiner or Joiner -> Host.
    fn send_status(&mut self, from_host: bool, status: PlayerStatus);

    /// Sends an incremental LWW `BonusSyncDelta` from Host -> Joiner or Joiner -> Host.
    fn send_bonus_delta(&mut self, from_host: bool, delta: BonusSyncDelta);

    /// Transfers a [`FilterBundle`] bidirectionally (`from_host == true` models
    /// Host offer -> Joiner authenticated `GET`; `from_host == false` models
    /// Joiner authenticated `POST` -> Host), returning [`FilterSyncAck`].
    fn transfer_filter_bundle(&mut self, from_host: bool, bundle: &FilterBundle) -> FilterSyncAck;
}

/// Deterministic in-memory two-peer transport implementing [`LanTransport`].
pub struct InMemoryLanTransport {
    pub host_name: String,
    pub host_tcp_port: u16,
    pin: String,
    host_poe2_dir: PathBuf,
    joiner_poe2_dir: PathBuf,
    rate_limiter: IpRateLimiter,
    pub connected: bool,
    pub host_bonuses: LwwBonusStore,
    pub joiner_bonuses: LwwBonusStore,
    pub host_remote_status: Option<PlayerStatus>,
    pub joiner_remote_status: Option<PlayerStatus>,
}

impl InMemoryLanTransport {
    /// Creates an in-memory Host <-> Joiner pair backed by caller-provided `TempDir` paths.
    #[must_use]
    pub fn new(
        host_name: impl Into<String>,
        host_tcp_port: u16,
        pin: impl Into<String>,
        host_poe2_dir: PathBuf,
        joiner_poe2_dir: PathBuf,
        lockout_max_attempts: u32,
        lockout_duration: Duration,
    ) -> Self {
        Self {
            host_name: host_name.into(),
            host_tcp_port,
            pin: pin.into(),
            host_poe2_dir,
            joiner_poe2_dir,
            rate_limiter: IpRateLimiter::new(lockout_max_attempts, lockout_duration),
            connected: false,
            host_bonuses: LwwBonusStore::default(),
            joiner_bonuses: LwwBonusStore::default(),
            host_remote_status: None,
            joiner_remote_status: None,
        }
    }

    /// Simulates a Joiner-initiated UDP discovery probe and returns Host's unicast
    /// [`DiscoveryOffer`] (never containing the PIN).
    #[must_use]
    pub fn probe_discovery(&self, probe: &DiscoveryProbe) -> Option<DiscoveryOffer> {
        if !probe.is_valid() {
            return None;
        }
        Some(DiscoveryOffer::new(
            probe.nonce.clone(),
            self.host_name.clone(),
            self.host_tcp_port,
        ))
    }

    /// Simulates a network disconnect; subsequent offline bonus edits diverge until
    /// [`Self::reconnect`] exchanges full LWW snapshots.
    pub fn disconnect(&mut self) {
        self.connected = false;
    }

    /// Re-authenticates and reconnects, exchanging full LWW snapshots.
    pub fn reconnect(
        &mut self,
        peer_ip: IpAddr,
        bearer_header: Option<&str>,
        now: Instant,
    ) -> Result<(), (u16, String)> {
        self.authenticate(peer_ip, bearer_header, now)?;
        self.connected = true;
        self.sync_reconnect_snapshots();
        Ok(())
    }

    /// Default loopback peer IP helper for tests.
    #[must_use]
    pub const fn default_peer_ip() -> IpAddr {
        IpAddr::V4(Ipv4Addr::LOCALHOST)
    }
}

impl LanTransport for InMemoryLanTransport {
    fn authenticate(
        &mut self,
        peer_ip: IpAddr,
        bearer_header: Option<&str>,
        now: Instant,
    ) -> Result<(), (u16, String)> {
        if let Err(remaining) = self.rate_limiter.check(peer_ip, now) {
            return Err((
                429,
                format!("locked out for {}s", remaining.as_secs().max(1)),
            ));
        }
        if verify_bearer_pin(bearer_header, &self.pin) {
            self.rate_limiter.record_success(peer_ip);
            self.connected = true;
            Ok(())
        } else {
            let _ = self.rate_limiter.record_failure(peer_ip, now);
            Err((401, "Invalid Session PIN".to_owned()))
        }
    }

    fn sync_reconnect_snapshots(&mut self) {
        if !self.connected {
            return;
        }
        let host_snap = self.host_bonuses.snapshot();
        let joiner_snap = self.joiner_bonuses.snapshot();
        let _ = self.joiner_bonuses.merge_snapshot(&host_snap);
        let _ = self.host_bonuses.merge_snapshot(&joiner_snap);
    }

    fn send_status(&mut self, from_host: bool, status: PlayerStatus) {
        if !self.connected {
            return;
        }
        if from_host {
            self.joiner_remote_status = Some(status);
        } else {
            self.host_remote_status = Some(status);
        }
    }

    fn send_bonus_delta(&mut self, from_host: bool, delta: BonusSyncDelta) {
        if from_host {
            let _ = self.host_bonuses.merge_delta(&delta);
            if self.connected {
                let _ = self.joiner_bonuses.merge_delta(&delta);
            }
        } else {
            let _ = self.joiner_bonuses.merge_delta(&delta);
            if self.connected {
                let _ = self.host_bonuses.merge_delta(&delta);
            }
        }
    }

    fn transfer_filter_bundle(&mut self, from_host: bool, bundle: &FilterBundle) -> FilterSyncAck {
        let target_dir = if from_host {
            &self.joiner_poe2_dir
        } else {
            &self.host_poe2_dir
        };
        let wire_bytes = serde_json::to_vec(bundle)
            .map(|b| b.len())
            .unwrap_or(MAX_FILTER_BUNDLE_BYTES + 1);
        match validate_and_install_bundle(target_dir, bundle, Some(wire_bytes)) {
            Ok(receipt) => FilterSyncAck {
                bundle_id: from_host.then(|| "in-memory-bundle".to_owned()),
                filename: bundle.filename.clone(),
                sha256_hex: receipt.sha256_hex,
                accepted: true,
                message: None,
            },
            Err(reject) => FilterSyncAck {
                bundle_id: from_host.then(|| "in-memory-bundle".to_owned()),
                filename: bundle.filename.clone(),
                sha256_hex: bundle.sha256_hex.clone(),
                accepted: false,
                message: Some(reject.message().to_owned()),
            },
        }
    }
}

/// Real loopback/LAN transport facade spawning the encapsulated [`LanNode`] actor.
#[derive(Debug, Default, Clone, Copy)]
pub struct RealLanTransport;

impl RealLanTransport {
    /// Spawns a real [`LanNode`] actor backed by `tokio` + `axum` + `tokio-tungstenite` + UDP.
    pub fn spawn(
        config: LanConfig,
        ui_wake: Box<dyn Fn() + Send + Sync>,
    ) -> Result<LanHandle, LanError> {
        LanNode::spawn(config, ui_wake)
    }
}
