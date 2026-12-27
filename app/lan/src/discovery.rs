//! Joiner-initiated ephemeral UDP probe discovery (`P2-F7`).
//!
//! - Host binds `host_udp_bind` (default `0.0.0.0:47223`, injectable `127.0.0.1:0`)
//!   strictly while hosting and replies via **unicast** directly to the Joiner's
//!   ephemeral source address, omitting the Session PIN.
//! - Joiner binds a short-lived ephemeral outbound UDP socket (`0.0.0.0:0`),
//!   sends `{"magic":"NEM_POE2_LAN_V1","type":"discover","nonce":"..."}` to
//!   `discovery_target` (default `255.255.255.255:47223`), collects unicast
//!   replies until timeout, and immediately drops the socket (zero inbound ports).

use std::collections::HashSet;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::time::Duration;

use tokio::net::UdpSocket;
use tokio::sync::watch;

use crate::LanError;
use crate::auth::generate_hex_nonce;
use crate::protocol::{DiscoveryOffer, DiscoveryProbe};

/// Maximum UDP discovery datagram size accepted on either side.
const MAX_DISCOVERY_PACKET_BYTES: usize = 2048;

/// Discovered host returned by [`run_joiner_discovery`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredHost {
    pub name: String,
    pub tcp_addr: SocketAddr,
    pub from_addr: SocketAddr,
}

/// Runs the Host UDP responder loop until `stop_rx` signals `true`.
///
/// The caller passes an already-bound [`UdpSocket`] so the bound address is
/// immediately known (including ephemeral `127.0.0.1:0` in tests). Dropping this
/// future drops the socket and immediately releases the UDP port.
pub async fn run_host_udp_responder(
    socket: UdpSocket,
    host_name: String,
    tcp_port: u16,
    mut stop_rx: watch::Receiver<bool>,
) {
    let mut buf = [0u8; MAX_DISCOVERY_PACKET_BYTES];
    loop {
        tokio::select! {
            changed = stop_rx.changed() => {
                if changed.is_err() || *stop_rx.borrow() {
                    break;
                }
            }
            recv = socket.recv_from(&mut buf) => {
                let Ok((len, peer_addr)) = recv else {
                    continue;
                };
                let Ok(probe) = serde_json::from_slice::<DiscoveryProbe>(&buf[..len]) else {
                    continue;
                };
                if !probe.is_valid() {
                    continue;
                }
                let offer = DiscoveryOffer::new(probe.nonce, host_name.clone(), tcp_port);
                if let Ok(payload) = serde_json::to_vec(&offer) {
                    let _ = socket.send_to(&payload, peer_addr).await;
                }
            }
        }
    }
}

/// Runs a single Joiner-initiated discovery probe from an ephemeral `0.0.0.0:0`
/// outbound UDP socket and returns all unique hosts that answered via unicast.
pub async fn run_joiner_discovery(
    discovery_target: SocketAddr,
    timeout: Duration,
) -> Result<Vec<DiscoveredHost>, LanError> {
    let bind_addr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0));
    let socket = UdpSocket::bind(bind_addr)
        .await
        .map_err(|err| LanError::Io(format!("failed to bind ephemeral UDP socket: {err}")))?;
    let _ = socket.set_broadcast(true);

    let nonce = generate_hex_nonce()?;
    let probe = DiscoveryProbe::new(nonce.clone());
    let payload = serde_json::to_vec(&probe)
        .map_err(|err| LanError::Protocol(format!("failed to serialize discovery probe: {err}")))?;

    socket
        .send_to(&payload, discovery_target)
        .await
        .map_err(|err| {
            LanError::Io(format!(
                "failed to send UDP discovery probe to {discovery_target}: {err}"
            ))
        })?;

    let mut discovered = Vec::new();
    let mut seen = HashSet::new();
    let mut buf = [0u8; MAX_DISCOVERY_PACKET_BYTES];
    let deadline = tokio::time::Instant::now() + timeout;

    loop {
        let now = tokio::time::Instant::now();
        if now >= deadline {
            break;
        }
        let remaining = deadline.saturating_duration_since(now);
        match tokio::time::timeout(remaining, socket.recv_from(&mut buf)).await {
            Ok(Ok((len, from_addr))) => {
                let Ok(offer) = serde_json::from_slice::<DiscoveryOffer>(&buf[..len]) else {
                    continue;
                };
                if !offer.matches_probe(&nonce) {
                    continue;
                }
                let tcp_addr = SocketAddr::new(from_addr.ip(), offer.tcp_port);
                if seen.insert(tcp_addr) {
                    discovered.push(DiscoveredHost {
                        name: offer.host_name,
                        tcp_addr,
                        from_addr,
                    });
                }
            }
            Ok(Err(_)) | Err(_) => break,
        }
    }

    drop(socket);
    Ok(discovered)
}
