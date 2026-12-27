#![forbid(unsafe_code)]
//! Zero-config LAN co-op actor for Nem PoE2 Companion (Joiner-probe UDP discovery,
//! 4-digit CSPRNG PIN authentication + per-IP lockout, LWW bonus sync, and
//! bidirectional SHA-256 + two-tier validated filter bundle transfer).
//!
//! Public signatures expose ZERO `tokio` types: [`LanNode::spawn`] hides a
//! private single-threaded `tokio` `current_thread` runtime on a dedicated
//! `"nem-lan"` `std::thread`, communicating strictly over `std::sync::mpsc`
//! channels plus an injectable `ui_wake` callback.

mod actor;
pub mod auth;
mod discovery;
mod host;
pub mod http_client;
mod joiner;
pub mod protocol;
pub mod transport;

use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::path::PathBuf;
use std::time::Duration;

use nem_poe2_core::{BonusSyncDelta, PlayerStatus};
use nem_poe2_filter::FilterBundle;
use thiserror::Error;

pub use actor::{LanHandle, LanNode};
pub use auth::{generate_session_pin, is_valid_pin_format, verify_bearer_pin};
pub use protocol::{DiscoveryOffer, DiscoveryProbe, FilterSyncAck, LwwBonusStore, WsMessage};
pub use transport::{InMemoryLanTransport, LanTransport, RealLanTransport};

/// Default Host TCP port for HTTP/WebSocket sync (`0.0.0.0:47222`).
pub const DEFAULT_TCP_PORT: u16 = 47222;
/// Default Host UDP port for Joiner-probe discovery (`0.0.0.0:47223`).
pub const DEFAULT_UDP_DISCOVERY_PORT: u16 = 47223;
/// Discovery protocol magic string (`P2-F7`).
pub const DISCOVERY_MAGIC: &str = "NEM_POE2_LAN_V1";
/// Maximum WebSocket `/v1/ws` frame size (`256 KiB`).
pub const MAX_WS_FRAME_BYTES: usize = 256 * 1024;
/// Maximum HTTP filter bundle transfer size (`8 MiB`).
pub const MAX_FILTER_BUNDLE_BYTES: usize = 8 * 1024 * 1024;
/// Maximum audio attachments allowed in a single LAN filter bundle.
pub const MAX_FILTER_BUNDLE_ATTACHMENTS: usize = 8;
/// Default WebSocket ping keepalive interval (`15s`).
pub const DEFAULT_PING_INTERVAL: Duration = Duration::from_secs(15);
/// Default WebSocket pong timeout (`45s`).
pub const DEFAULT_PONG_TIMEOUT: Duration = Duration::from_secs(45);
/// Default Joiner reconnect minimum backoff (`500ms`).
pub const DEFAULT_RECONNECT_MIN: Duration = Duration::from_millis(500);
/// Default Joiner reconnect maximum backoff (`5s`).
pub const DEFAULT_RECONNECT_MAX: Duration = Duration::from_secs(5);
/// Default failed PIN attempts before per-IP lockout.
pub const DEFAULT_LOCKOUT_MAX_ATTEMPTS: u32 = 5;
/// Default per-IP lockout duration (`30s`).
pub const DEFAULT_LOCKOUT_DURATION: Duration = Duration::from_secs(30);
/// Default Joiner UDP discovery listen timeout.
pub const DEFAULT_DISCOVERY_TIMEOUT: Duration = Duration::from_millis(1200);

/// Configuration for [`LanNode::spawn`].
///
/// Production uses `LanConfig::new(display_name, app_paths.poe2_user_dir)`
/// (`0.0.0.0:47222` TCP, `0.0.0.0:47223` UDP, `255.255.255.255:47223` discovery target).
/// Tests inject `127.0.0.1:0` binds, loopback `discovery_target`, and short
/// lockout/reconnect durations.
#[derive(Debug, Clone)]
pub struct LanConfig {
    pub display_name: String,
    pub poe2_user_dir: PathBuf,
    pub host_tcp_bind: SocketAddr,
    pub host_udp_bind: SocketAddr,
    pub discovery_target: SocketAddr,
    pub discovery_timeout: Duration,
    pub lockout_max_attempts: u32,
    pub lockout_duration: Duration,
    pub ping_interval: Duration,
    pub pong_timeout: Duration,
    pub reconnect_min: Duration,
    pub reconnect_max: Duration,
}

impl LanConfig {
    /// Creates a production-default [`LanConfig`].
    #[must_use]
    pub fn new(display_name: impl Into<String>, poe2_user_dir: PathBuf) -> Self {
        Self {
            display_name: display_name.into(),
            poe2_user_dir,
            host_tcp_bind: SocketAddr::V4(SocketAddrV4::new(
                Ipv4Addr::UNSPECIFIED,
                DEFAULT_TCP_PORT,
            )),
            host_udp_bind: SocketAddr::V4(SocketAddrV4::new(
                Ipv4Addr::UNSPECIFIED,
                DEFAULT_UDP_DISCOVERY_PORT,
            )),
            discovery_target: SocketAddr::V4(SocketAddrV4::new(
                Ipv4Addr::BROADCAST,
                DEFAULT_UDP_DISCOVERY_PORT,
            )),
            discovery_timeout: DEFAULT_DISCOVERY_TIMEOUT,
            lockout_max_attempts: DEFAULT_LOCKOUT_MAX_ATTEMPTS,
            lockout_duration: DEFAULT_LOCKOUT_DURATION,
            ping_interval: DEFAULT_PING_INTERVAL,
            pong_timeout: DEFAULT_PONG_TIMEOUT,
            reconnect_min: DEFAULT_RECONNECT_MIN,
            reconnect_max: DEFAULT_RECONNECT_MAX,
        }
    }

    /// Creates an isolated loopback [`LanConfig`] using ephemeral `127.0.0.1:0`
    /// ports for deterministic tests.
    #[must_use]
    pub fn loopback_for_tests(display_name: impl Into<String>, poe2_user_dir: PathBuf) -> Self {
        let mut cfg = Self::new(display_name, poe2_user_dir);
        cfg.host_tcp_bind = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0));
        cfg.host_udp_bind = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0));
        cfg.discovery_target = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0));
        cfg.discovery_timeout = Duration::from_millis(300);
        cfg.reconnect_min = Duration::from_millis(50);
        cfg.reconnect_max = Duration::from_millis(200);
        cfg
    }
}

/// Commands sent from the UI/caller to the `"nem-lan"` actor via [`LanHandle::send`].
#[derive(Debug, Clone)]
pub enum LanCommand {
    /// Starts Host TCP + UDP listeners on-demand. If `pin` is `None`, generates
    /// a fresh CSPRNG 4-digit Session PIN.
    StartHost { pin: Option<String> },
    /// Immediately stops Host TCP + UDP listeners and disconnects any peer.
    StopHost,
    /// Sends a Joiner-initiated ephemeral `0.0.0.0:0` UDP probe to
    /// `target_override` (or `config.discovery_target`).
    DiscoverHosts { target_override: Option<SocketAddr> },
    /// Connects as Joiner to a Host at `addr` (discovered or manual `IP:port`)
    /// using `Authorization: Bearer <pin>`.
    JoinHost { addr: SocketAddr, pin: String },
    /// Disconnects the Joiner and stops reconnect attempts.
    Disconnect,
    /// Updates local character/zone status and broadcasts `StatusUpdate` to peer.
    UpdateLocalStatus(PlayerStatus),
    /// Updates the actor's local LWW bonus snapshot and broadcasts `BonusSnapshot`.
    UpdateLocalBonusSnapshot(Vec<BonusSyncDelta>),
    /// Merges and broadcasts an incremental LWW `BonusDelta`.
    BroadcastBonusDelta(BonusSyncDelta),
    /// Transfers a [`FilterBundle`] to the connected peer:
    /// - Host -> Joiner: offers via WS so Joiner pulls via `GET /v1/filter-bundle/{id}`.
    /// - Joiner -> Host: uploads via `POST /v1/filter-bundle`.
    PushFilterBundle(FilterBundle),
}

/// Events emitted by the `"nem-lan"` actor and polled via [`LanHandle::try_recv`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LanEvent {
    HostStarted {
        tcp_addr: SocketAddr,
        udp_addr: SocketAddr,
        pin: String,
    },
    HostStopped,
    HostDiscovered {
        name: String,
        tcp_addr: SocketAddr,
        from_addr: SocketAddr,
    },
    DiscoveryFinished {
        found: usize,
    },
    PeerConnected {
        peer_addr: SocketAddr,
    },
    PeerDisconnected {
        peer_addr: SocketAddr,
        reason: String,
    },
    Reconnecting {
        host_addr: SocketAddr,
        attempt: u32,
        retry_in_ms: u64,
        reason: String,
    },
    RemoteStatus(PlayerStatus),
    RemoteBonusDelta(BonusSyncDelta),
    RemoteBonusSnapshot(Vec<BonusSyncDelta>),
    RemoteFilterInstalled {
        filename: String,
        sha256_hex: String,
        filter_path: PathBuf,
    },
    FilterSyncAck(FilterSyncAck),
    AuthRejected {
        status: u16,
        retry_after_secs: Option<u64>,
        message: String,
    },
    Error(String),
}

/// Errors returned by `nem-poe2-lan`.
#[derive(Debug, Error)]
pub enum LanError {
    #[error("LAN actor thread has stopped")]
    ActorStopped,
    #[error("CSPRNG error: {0}")]
    Rng(String),
    #[error("authentication rejected (HTTP {status}): {message}")]
    AuthRejected { status: u16, message: String },
    #[error("payload exceeds maximum allowed size of {max} bytes (got {actual} bytes)")]
    PayloadTooLarge { actual: usize, max: usize },
    #[error("protocol error: {0}")]
    Protocol(String),
    #[error("I/O error: {0}")]
    Io(String),
}
