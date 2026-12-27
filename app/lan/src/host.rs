//! On-demand Host TCP (`axum`) + UDP discovery responder (`0.0.0.0:47222` /
//! `0.0.0.0:47223`, injectable `127.0.0.1:0` in tests).
//!
//! Binds strictly while hosting and releases BOTH TCP and UDP sockets
//! immediately on `StopHost` or `shutdown()`.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Bytes;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, DefaultBodyLimit, Path as AxumPath, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use futures_util::{SinkExt, StreamExt};
use nem_poe2_core::PlayerStatus;
use nem_poe2_filter::FilterBundle;
use tokio::net::{TcpListener, UdpSocket};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

use crate::auth::{IpRateLimiter, generate_hex_nonce, verify_bearer_pin};
use crate::discovery::run_host_udp_responder;
use crate::protocol::{
    BundleRejectKind, FilterSyncAck, LwwBonusStore, WsMessage, validate_and_install_bundle,
    validate_bundle_for_lan,
};
use crate::{LanConfig, LanError, LanEvent, MAX_FILTER_BUNDLE_BYTES, MAX_WS_FRAME_BYTES};

/// Currently active WebSocket peer tracked by monotonic `connection_id` so
/// superseded connections are closed immediately and cannot emit a stale
/// `PeerDisconnected` event for a newer live peer.
pub struct ActivePeerSlot {
    pub connection_id: u64,
    pub out_tx: mpsc::UnboundedSender<WsMessage>,
    pub supersede_tx: watch::Sender<bool>,
}

/// Shared mutable state accessed by Host HTTP/WS handlers and the actor loop.
pub struct HostSharedState {
    pub pin: String,
    pub poe2_user_dir: PathBuf,
    pub ping_interval: Duration,
    pub pong_timeout: Duration,
    pub rate_limiter: Mutex<IpRateLimiter>,
    pub local_status: Mutex<Option<PlayerStatus>>,
    pub bonus_store: Mutex<LwwBonusStore>,
    pub cached_bundles: Mutex<HashMap<String, FilterBundle>>,
    pub next_connection_id: AtomicU64,
    pub active_peer: Mutex<Option<ActivePeerSlot>>,
    pub stop_rx: watch::Receiver<bool>,
    pub event_sink: Arc<dyn Fn(LanEvent) + Send + Sync>,
}

impl HostSharedState {
    fn emit(&self, event: LanEvent) {
        (self.event_sink)(event);
    }

    fn send_to_peer(&self, msg: WsMessage) -> bool {
        if let Ok(guard) = self.active_peer.lock()
            && let Some(slot) = guard.as_ref()
        {
            return slot.out_tx.send(msg).is_ok();
        }
        false
    }
}

/// Running Host server owning both the TCP HTTP/WS server and UDP responder.
pub struct RunningHost {
    pub tcp_addr: SocketAddr,
    pub udp_addr: SocketAddr,
    pub pin: String,
    pub shared: Arc<HostSharedState>,
    stop_tx: watch::Sender<bool>,
    http_task: JoinHandle<()>,
    udp_task: JoinHandle<()>,
}

impl RunningHost {
    /// Binds TCP and UDP listeners on-demand and starts serving immediately.
    pub async fn start(
        config: &LanConfig,
        pin: String,
        initial_status: Option<PlayerStatus>,
        initial_bonuses: LwwBonusStore,
        event_sink: Arc<dyn Fn(LanEvent) + Send + Sync>,
    ) -> Result<Self, LanError> {
        let tcp_listener = TcpListener::bind(config.host_tcp_bind)
            .await
            .map_err(|err| {
                LanError::Io(format!(
                    "failed to bind Host TCP listener {}: {err}",
                    config.host_tcp_bind
                ))
            })?;
        let tcp_addr = tcp_listener
            .local_addr()
            .map_err(|err| LanError::Io(format!("failed to read Host TCP local_addr: {err}")))?;

        let udp_socket = UdpSocket::bind(config.host_udp_bind).await.map_err(|err| {
            LanError::Io(format!(
                "failed to bind Host UDP discovery socket {}: {err}",
                config.host_udp_bind
            ))
        })?;
        let udp_addr = udp_socket
            .local_addr()
            .map_err(|err| LanError::Io(format!("failed to read Host UDP local_addr: {err}")))?;

        let (stop_tx, stop_rx) = watch::channel(false);

        let shared = Arc::new(HostSharedState {
            pin: pin.clone(),
            poe2_user_dir: config.poe2_user_dir.clone(),
            ping_interval: config.ping_interval,
            pong_timeout: config.pong_timeout,
            rate_limiter: Mutex::new(IpRateLimiter::new(
                config.lockout_max_attempts,
                config.lockout_duration,
            )),
            local_status: Mutex::new(initial_status),
            bonus_store: Mutex::new(initial_bonuses),
            cached_bundles: Mutex::new(HashMap::new()),
            next_connection_id: AtomicU64::new(0),
            active_peer: Mutex::new(None),
            stop_rx: stop_rx.clone(),
            event_sink,
        });

        let app = Router::new()
            .route("/v1/ws", get(ws_upgrade_handler))
            .route(
                "/v1/filter-bundle/{bundle_id}",
                get(get_filter_bundle_handler),
            )
            .route(
                "/v1/filter-bundle",
                post(post_filter_bundle_handler).layer(DefaultBodyLimit::max(
                    MAX_FILTER_BUNDLE_BYTES.saturating_add(1024),
                )),
            )
            .with_state(Arc::clone(&shared));

        let mut http_stop_rx = stop_rx.clone();
        let http_task = tokio::spawn(async move {
            let make_svc = app.into_make_service_with_connect_info::<SocketAddr>();
            let server = axum::serve(tcp_listener, make_svc).with_graceful_shutdown(async move {
                let _ = http_stop_rx.wait_for(|stopped| *stopped).await;
            });
            let _ = server.await;
        });

        let udp_task = tokio::spawn(run_host_udp_responder(
            udp_socket,
            config.display_name.clone(),
            tcp_addr.port(),
            stop_rx,
        ));

        Ok(Self {
            tcp_addr,
            udp_addr,
            pin,
            shared,
            stop_tx,
            http_task,
            udp_task,
        })
    }

    /// Broadcasts a WS message to the currently connected Joiner (if any).
    pub fn send_ws(&self, msg: WsMessage) -> bool {
        self.shared.send_to_peer(msg)
    }

    /// Caches a validated [`FilterBundle`] and sends a `FilterBundleOffer` over
    /// WebSocket so the Joiner pulls via authenticated `GET /v1/filter-bundle/{id}`.
    pub fn offer_filter_bundle(&self, bundle: FilterBundle) -> Result<String, LanError> {
        let serialized = serde_json::to_vec(&bundle).map_err(|err| {
            LanError::Protocol(format!("failed to serialize filter bundle: {err}"))
        })?;
        if let Err(reject) = validate_bundle_for_lan(&bundle, Some(serialized.len())) {
            return Err(match reject {
                BundleRejectKind::PayloadTooLarge(_) => LanError::PayloadTooLarge {
                    actual: serialized.len(),
                    max: MAX_FILTER_BUNDLE_BYTES,
                },
                other => LanError::Protocol(other.message().to_owned()),
            });
        }
        let bundle_id = generate_hex_nonce()?;
        let offer = WsMessage::FilterBundleOffer {
            bundle_id: bundle_id.clone(),
            filename: bundle.filename.clone(),
            sha256_hex: bundle.sha256_hex.clone(),
            total_bytes: serialized.len(),
        };
        if let Ok(mut cache) = self.shared.cached_bundles.lock() {
            // Keep cache bounded to recent offers.
            if cache.len() >= 16 {
                cache.clear();
            }
            cache.insert(bundle_id.clone(), bundle);
        }
        let _ = self.shared.send_to_peer(offer);
        Ok(bundle_id)
    }

    /// Immediately stops both TCP and UDP listeners and drops all connections.
    pub async fn stop(self) {
        let _ = self.stop_tx.send(true);
        if let Ok(mut peer) = self.shared.active_peer.lock()
            && let Some(slot) = peer.take()
        {
            let _ = slot.supersede_tx.send(true);
        }
        // Wait briefly for graceful shutdown; abort if anything lingers so ports
        // are guaranteed released immediately.
        let udp_abort = self.udp_task.abort_handle();
        if tokio::time::timeout(Duration::from_secs(2), self.udp_task)
            .await
            .is_err()
        {
            udp_abort.abort();
        }
        let http_abort = self.http_task.abort_handle();
        if tokio::time::timeout(Duration::from_secs(2), self.http_task)
            .await
            .is_err()
        {
            http_abort.abort();
        }
    }
}

/// Checks per-IP lockout and constant-time Bearer PIN auth.
fn authorize_request(
    state: &HostSharedState,
    ip: IpAddr,
    headers: &HeaderMap,
) -> Result<(), Response> {
    let now = Instant::now();
    {
        let mut limiter = state
            .rate_limiter
            .lock()
            .expect("rate_limiter mutex poisoned");
        if let Err(remaining) = limiter.check(ip, now) {
            let retry_secs = remaining.as_secs().max(1);
            let mut resp = (StatusCode::TOO_MANY_REQUESTS, "Too Many Requests").into_response();
            if let Ok(val) = HeaderValue::from_str(&retry_secs.to_string()) {
                resp.headers_mut().insert(header::RETRY_AFTER, val);
            }
            return Err(resp);
        }
    }

    let auth_header = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok());

    if verify_bearer_pin(auth_header, &state.pin) {
        let mut limiter = state
            .rate_limiter
            .lock()
            .expect("rate_limiter mutex poisoned");
        limiter.record_success(ip);
        Ok(())
    } else {
        let mut limiter = state
            .rate_limiter
            .lock()
            .expect("rate_limiter mutex poisoned");
        let _locked = limiter.record_failure(ip, now);
        Err((StatusCode::UNAUTHORIZED, "Invalid Session PIN").into_response())
    }
}

async fn ws_upgrade_handler(
    ws: WebSocketUpgrade,
    ConnectInfo(peer_addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    State(state): State<Arc<HostSharedState>>,
) -> Response {
    if let Err(resp) = authorize_request(&state, peer_addr.ip(), &headers) {
        return resp;
    }

    ws.max_frame_size(MAX_WS_FRAME_BYTES)
        .max_message_size(MAX_WS_FRAME_BYTES)
        .on_upgrade(move |socket| handle_host_ws(socket, peer_addr, state))
}

async fn handle_host_ws(socket: WebSocket, peer_addr: SocketAddr, state: Arc<HostSharedState>) {
    let (mut ws_tx, mut ws_rx) = socket.split();
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<WsMessage>();
    let (supersede_tx, mut supersede_rx) = watch::channel(false);
    let conn_id = state.next_connection_id.fetch_add(1, Ordering::Relaxed) + 1;

    let superseded_prev = {
        let mut guard = state
            .active_peer
            .lock()
            .expect("active_peer mutex poisoned");
        guard.replace(ActivePeerSlot {
            connection_id: conn_id,
            out_tx: out_tx.clone(),
            supersede_tx,
        })
    };
    if let Some(prev) = superseded_prev {
        // Immediately wake and close the superseded socket task.
        let _ = prev.supersede_tx.send(true);
    }

    state.emit(LanEvent::PeerConnected { peer_addr });

    // Send full LWW bonus snapshot + latest local status on every connect/reconnect.
    let snapshot_deltas = {
        let guard = state
            .bonus_store
            .lock()
            .expect("bonus_store mutex poisoned");
        guard.snapshot()
    };
    let _ = out_tx.send(WsMessage::BonusSnapshot {
        deltas: snapshot_deltas,
    });

    if let Some(status) = state
        .local_status
        .lock()
        .expect("local_status mutex poisoned")
        .clone()
    {
        let _ = out_tx.send(WsMessage::StatusUpdate { status });
    }
    // Drop our local Sender handle so out_rx can observe channel closure if needed.
    drop(out_tx);

    let mut stop_rx = state.stop_rx.clone();
    let mut ping_ticker = tokio::time::interval(state.ping_interval);
    ping_ticker.tick().await; // consume immediate initial tick
    let mut last_activity = tokio::time::Instant::now();
    let mut disconnect_reason = "peer closed connection".to_owned();

    loop {
        tokio::select! {
            changed = stop_rx.changed() => {
                if changed.is_err() || *stop_rx.borrow() {
                    disconnect_reason = "host stopped".to_owned();
                    let _ = ws_tx.send(Message::Close(None)).await;
                    break;
                }
            }
            changed = supersede_rx.changed() => {
                if changed.is_err() || *supersede_rx.borrow() {
                    disconnect_reason = "replaced by newer connection".to_owned();
                    let _ = ws_tx.send(Message::Close(None)).await;
                    break;
                }
            }
            _ = ping_ticker.tick() => {
                if last_activity.elapsed() >= state.pong_timeout {
                    disconnect_reason = "pong keepalive timeout".to_owned();
                    let _ = ws_tx.send(Message::Close(None)).await;
                    break;
                }
                if ws_tx.send(Message::Ping(Bytes::new())).await.is_err() {
                    disconnect_reason = "failed to send ping".to_owned();
                    break;
                }
            }
            outbound = out_rx.recv() => {
                let Some(msg) = outbound else {
                    disconnect_reason = "replaced by newer connection".to_owned();
                    let _ = ws_tx.send(Message::Close(None)).await;
                    break;
                };
                match serde_json::to_string(&msg) {
                    Ok(text) if text.len() <= MAX_WS_FRAME_BYTES => {
                        if ws_tx.send(Message::Text(text.into())).await.is_err() {
                            disconnect_reason = "failed to write WS frame".to_owned();
                            break;
                        }
                    }
                    Ok(_) => {
                        state.emit(LanEvent::Error(format!(
                            "dropped outbound WS frame exceeding {MAX_WS_FRAME_BYTES} bytes"
                        )));
                    }
                    Err(err) => {
                        state.emit(LanEvent::Error(format!("WS serialize error: {err}")));
                    }
                }
            }
            inbound = ws_rx.next() => {
                match inbound {
                    Some(Ok(Message::Text(text))) => {
                        last_activity = tokio::time::Instant::now();
                        if text.len() > MAX_WS_FRAME_BYTES {
                            disconnect_reason = "inbound frame exceeded 256 KiB cap".to_owned();
                            let _ = ws_tx.send(Message::Close(None)).await;
                            break;
                        }
                        if let Ok(msg) = serde_json::from_str::<WsMessage>(&text) {
                            handle_host_inbound_ws_msg(&state, msg);
                        }
                    }
                    Some(Ok(Message::Ping(payload))) => {
                        last_activity = tokio::time::Instant::now();
                        if ws_tx.send(Message::Pong(payload)).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(Message::Pong(_))) => {
                        last_activity = tokio::time::Instant::now();
                    }
                    Some(Ok(Message::Close(_))) | None => {
                        break;
                    }
                    Some(Ok(Message::Binary(_))) => {
                        last_activity = tokio::time::Instant::now();
                    }
                    Some(Err(err)) => {
                        disconnect_reason = format!("WS read error: {err}");
                        break;
                    }
                }
            }
        }
    }

    let was_current = if let Ok(mut guard) = state.active_peer.lock() {
        if guard
            .as_ref()
            .is_some_and(|slot| slot.connection_id == conn_id)
        {
            *guard = None;
            true
        } else {
            false
        }
    } else {
        false
    };

    if was_current {
        state.emit(LanEvent::PeerDisconnected {
            peer_addr,
            reason: disconnect_reason,
        });
    }
}

fn handle_host_inbound_ws_msg(state: &HostSharedState, msg: WsMessage) {
    match msg {
        WsMessage::StatusUpdate { status } => {
            state.emit(LanEvent::RemoteStatus(status));
        }
        WsMessage::BonusDelta { delta } => {
            let changed = {
                let mut guard = state
                    .bonus_store
                    .lock()
                    .expect("bonus_store mutex poisoned");
                guard.merge_delta(&delta)
            };
            if changed {
                state.emit(LanEvent::RemoteBonusDelta(delta));
            }
        }
        WsMessage::BonusSnapshot { deltas } => {
            let applied = {
                let mut guard = state
                    .bonus_store
                    .lock()
                    .expect("bonus_store mutex poisoned");
                guard.merge_snapshot(&deltas)
            };
            if !applied.is_empty() {
                state.emit(LanEvent::RemoteBonusSnapshot(applied));
            }
        }
        WsMessage::FilterSyncAck(ack) => {
            state.emit(LanEvent::FilterSyncAck(ack));
        }
        WsMessage::FilterBundleOffer { .. } => {
            // Joiner pushes filters via POST /v1/filter-bundle, not WS offer.
        }
    }
}

async fn get_filter_bundle_handler(
    ConnectInfo(peer_addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    AxumPath(bundle_id): AxumPath<String>,
    State(state): State<Arc<HostSharedState>>,
) -> Response {
    if let Err(resp) = authorize_request(&state, peer_addr.ip(), &headers) {
        return resp;
    }

    let bundle = {
        let guard = state
            .cached_bundles
            .lock()
            .expect("cached_bundles mutex poisoned");
        guard.get(&bundle_id).cloned()
    };

    let Some(bundle) = bundle else {
        return (StatusCode::NOT_FOUND, "Filter bundle not found").into_response();
    };

    match serde_json::to_vec(&bundle) {
        Ok(bytes) if bytes.len() <= MAX_FILTER_BUNDLE_BYTES => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/json")],
            bytes,
        )
            .into_response(),
        Ok(_) => (
            StatusCode::PAYLOAD_TOO_LARGE,
            "Filter bundle exceeds 8 MiB limit",
        )
            .into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("serialization failed: {err}"),
        )
            .into_response(),
    }
}

async fn post_filter_bundle_handler(
    ConnectInfo(peer_addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    State(state): State<Arc<HostSharedState>>,
    body: Bytes,
) -> Response {
    if let Err(resp) = authorize_request(&state, peer_addr.ip(), &headers) {
        return resp;
    }

    if body.len() > MAX_FILTER_BUNDLE_BYTES {
        let ack = FilterSyncAck {
            bundle_id: None,
            filename: String::new(),
            sha256_hex: String::new(),
            accepted: false,
            message: Some(format!(
                "filter bundle exceeds {MAX_FILTER_BUNDLE_BYTES} byte limit (got {} bytes)",
                body.len()
            )),
        };
        return json_ack_response(StatusCode::PAYLOAD_TOO_LARGE, &ack);
    }

    let bundle: FilterBundle = match serde_json::from_slice(&body) {
        Ok(b) => b,
        Err(err) => {
            let ack = FilterSyncAck {
                bundle_id: None,
                filename: String::new(),
                sha256_hex: String::new(),
                accepted: false,
                message: Some(format!("invalid FilterBundle JSON: {err}")),
            };
            return json_ack_response(StatusCode::BAD_REQUEST, &ack);
        }
    };

    match validate_and_install_bundle(&state.poe2_user_dir, &bundle, Some(body.len())) {
        Ok(receipt) => {
            state.emit(LanEvent::RemoteFilterInstalled {
                filename: bundle.filename.clone(),
                sha256_hex: receipt.sha256_hex.clone(),
                filter_path: receipt.filter_path,
            });
            let ack = FilterSyncAck {
                bundle_id: None,
                filename: bundle.filename,
                sha256_hex: receipt.sha256_hex,
                accepted: true,
                message: None,
            };
            json_ack_response(StatusCode::OK, &ack)
        }
        Err(reject) => {
            let status = match reject {
                BundleRejectKind::PayloadTooLarge(_) => StatusCode::PAYLOAD_TOO_LARGE,
                BundleRejectKind::UnmanagedExistingFile(_) => StatusCode::CONFLICT,
                BundleRejectKind::InvalidBundle(_) => StatusCode::BAD_REQUEST,
                BundleRejectKind::Io(_) => StatusCode::INTERNAL_SERVER_ERROR,
            };
            let ack = FilterSyncAck {
                bundle_id: None,
                filename: bundle.filename,
                sha256_hex: bundle.sha256_hex,
                accepted: false,
                message: Some(reject.message().to_owned()),
            };
            json_ack_response(status, &ack)
        }
    }
}

fn json_ack_response(status: StatusCode, ack: &FilterSyncAck) -> Response {
    let body = serde_json::to_vec(ack).unwrap_or_else(|_| b"{}".to_vec());
    (status, [(header::CONTENT_TYPE, "application/json")], body).into_response()
}
