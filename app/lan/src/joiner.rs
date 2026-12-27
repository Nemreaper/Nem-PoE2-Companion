//! Joiner WebSocket `/v1/ws` client + authenticated HTTP filter pull/push
//! client (zero inbound firewall ports on Joiner laptop).

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use nem_poe2_core::PlayerStatus;
use nem_poe2_filter::FilterBundle;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;

use crate::http_client::{http_get, http_post_json};
use crate::protocol::{
    FilterSyncAck, LwwBonusStore, WsMessage, validate_and_install_bundle, validate_bundle_for_lan,
};
use crate::{LanConfig, LanError, LanEvent, MAX_FILTER_BUNDLE_BYTES, MAX_WS_FRAME_BYTES};

/// Shared Joiner state updated by both the actor loop and the WS client task.
pub struct JoinerSharedState {
    pub host_addr: SocketAddr,
    pub pin: String,
    pub poe2_user_dir: PathBuf,
    pub ping_interval: Duration,
    pub pong_timeout: Duration,
    pub reconnect_min: Duration,
    pub reconnect_max: Duration,
    pub local_status: Mutex<Option<PlayerStatus>>,
    pub bonus_store: Mutex<LwwBonusStore>,
    pub event_sink: Arc<dyn Fn(LanEvent) + Send + Sync>,
}

impl JoinerSharedState {
    fn emit(&self, event: LanEvent) {
        (self.event_sink)(event);
    }
}

/// Active Joiner connection + reconnect loop.
pub struct RunningJoiner {
    pub shared: Arc<JoinerSharedState>,
    out_tx: mpsc::UnboundedSender<WsMessage>,
    stop_tx: watch::Sender<bool>,
    task: JoinHandle<()>,
}

impl RunningJoiner {
    /// Starts connecting to `host_addr` with `Authorization: Bearer <pin>`.
    pub fn start(
        config: &LanConfig,
        host_addr: SocketAddr,
        pin: String,
        initial_status: Option<PlayerStatus>,
        initial_bonuses: LwwBonusStore,
        event_sink: Arc<dyn Fn(LanEvent) + Send + Sync>,
    ) -> Self {
        let (stop_tx, stop_rx) = watch::channel(false);
        let (out_tx, out_rx) = mpsc::unbounded_channel();

        let shared = Arc::new(JoinerSharedState {
            host_addr,
            pin,
            poe2_user_dir: config.poe2_user_dir.clone(),
            ping_interval: config.ping_interval,
            pong_timeout: config.pong_timeout,
            reconnect_min: config.reconnect_min,
            reconnect_max: config.reconnect_max,
            local_status: Mutex::new(initial_status),
            bonus_store: Mutex::new(initial_bonuses),
            event_sink,
        });

        let task = tokio::spawn(joiner_reconnect_loop(Arc::clone(&shared), out_rx, stop_rx));

        Self {
            shared,
            out_tx,
            stop_tx,
            task,
        }
    }

    /// Queues an outbound WS message (StatusUpdate / BonusDelta).
    pub fn send_ws(&self, msg: WsMessage) {
        let _ = self.out_tx.send(msg);
    }

    /// Uploads a [`FilterBundle`] from Joiner -> Host via authenticated
    /// `POST /v1/filter-bundle` and emits [`LanEvent::FilterSyncAck`].
    pub async fn push_filter_bundle(
        &self,
        bundle: FilterBundle,
    ) -> Result<FilterSyncAck, LanError> {
        let bytes = serde_json::to_vec(&bundle).map_err(|err| {
            LanError::Protocol(format!("failed to serialize filter bundle: {err}"))
        })?;
        // Note: allow pushing over HTTP even if oversized/invalid? Wait: normal
        // actor calls validate locally? Let's enforce size cap on the wire too,
        // and let Host validate everything independently.
        let resp = http_post_json(
            self.shared.host_addr,
            "/v1/filter-bundle",
            &self.shared.pin,
            &bytes,
            64 * 1024,
        )
        .await?;

        if resp.status == 401 || resp.status == 429 {
            let msg = String::from_utf8_lossy(&resp.body).into_owned();
            self.shared.emit(LanEvent::AuthRejected {
                status: resp.status,
                retry_after_secs: resp.retry_after_secs,
                message: msg.clone(),
            });
            return Err(LanError::AuthRejected {
                status: resp.status,
                message: msg,
            });
        }

        let ack: FilterSyncAck = serde_json::from_slice(&resp.body).unwrap_or(FilterSyncAck {
            bundle_id: None,
            filename: bundle.filename,
            sha256_hex: bundle.sha256_hex,
            accepted: resp.status == 200,
            message: Some(String::from_utf8_lossy(&resp.body).into_owned()),
        });
        self.shared.emit(LanEvent::FilterSyncAck(ack.clone()));
        Ok(ack)
    }

    /// Stops the Joiner WS connection and reconnect loop immediately.
    pub async fn stop(self) {
        let _ = self.stop_tx.send(true);
        let abort = self.task.abort_handle();
        if tokio::time::timeout(Duration::from_secs(2), self.task)
            .await
            .is_err()
        {
            abort.abort();
        }
    }
}

async fn joiner_reconnect_loop(
    shared: Arc<JoinerSharedState>,
    mut out_rx: mpsc::UnboundedReceiver<WsMessage>,
    mut stop_rx: watch::Receiver<bool>,
) {
    let mut backoff = shared.reconnect_min;
    let mut attempt: u32 = 0;

    loop {
        if *stop_rx.borrow() {
            break;
        }

        let ws_url = format!("ws://{}/v1/ws", shared.host_addr);
        let mut req = match ws_url.into_client_request() {
            Ok(r) => r,
            Err(err) => {
                shared.emit(LanEvent::Error(format!("invalid WS request URL: {err}")));
                break;
            }
        };
        let auth_val = format!("Bearer {}", shared.pin);
        match HeaderValue::from_str(&auth_val) {
            Ok(hv) => {
                req.headers_mut().insert("Authorization", hv);
            }
            Err(err) => {
                shared.emit(LanEvent::Error(format!(
                    "invalid Authorization header value: {err}"
                )));
                break;
            }
        }

        let mut ws_cfg = WebSocketConfig::default();
        ws_cfg.max_frame_size = Some(MAX_WS_FRAME_BYTES);
        ws_cfg.max_message_size = Some(MAX_WS_FRAME_BYTES);

        let connect_res = tokio::select! {
            changed = stop_rx.changed() => {
                if changed.is_err() || *stop_rx.borrow() {
                    break;
                }
                continue;
            }
            res = tokio_tungstenite::connect_async_with_config(req, Some(ws_cfg), false) => res,
        };

        let retry_reason = match connect_res {
            Ok((ws_stream, _resp)) => {
                backoff = shared.reconnect_min;
                attempt = 0;
                shared.emit(LanEvent::PeerConnected {
                    peer_addr: shared.host_addr,
                });

                let (mut ws_tx, mut ws_rx) = ws_stream.split();

                // Exchange full LWW bonus snapshot + current status on every connect/reconnect.
                let snapshot = {
                    let guard = shared
                        .bonus_store
                        .lock()
                        .expect("bonus_store mutex poisoned");
                    guard.snapshot()
                };
                if send_ws_json(&mut ws_tx, &WsMessage::BonusSnapshot { deltas: snapshot })
                    .await
                    .is_err()
                {
                    let reason = "failed sending initial snapshot".to_owned();
                    shared.emit(LanEvent::PeerDisconnected {
                        peer_addr: shared.host_addr,
                        reason: reason.clone(),
                    });
                    reason
                } else {
                    let initial_status = {
                        shared
                            .local_status
                            .lock()
                            .expect("local_status mutex poisoned")
                            .clone()
                    };
                    if let Some(status) = initial_status
                        && send_ws_json(&mut ws_tx, &WsMessage::StatusUpdate { status })
                            .await
                            .is_err()
                    {
                        let reason = "failed sending initial status".to_owned();
                        shared.emit(LanEvent::PeerDisconnected {
                            peer_addr: shared.host_addr,
                            reason: reason.clone(),
                        });
                        reason
                    } else {
                        let mut ping_ticker = tokio::time::interval(shared.ping_interval);
                        ping_ticker.tick().await;
                        let mut last_activity = tokio::time::Instant::now();
                        let mut disconnect_reason = "host closed connection".to_owned();

                        loop {
                            tokio::select! {
                                changed = stop_rx.changed() => {
                                    if changed.is_err() || *stop_rx.borrow() {
                                        let _ = ws_tx.send(Message::Close(None)).await;
                                        shared.emit(LanEvent::PeerDisconnected {
                                            peer_addr: shared.host_addr,
                                            reason: "disconnected by user".to_owned(),
                                        });
                                        return;
                                    }
                                }
                                _ = ping_ticker.tick() => {
                                    if last_activity.elapsed() >= shared.pong_timeout {
                                        disconnect_reason = "pong keepalive timeout".to_owned();
                                        let _ = ws_tx.send(Message::Close(None)).await;
                                        break;
                                    }
                                    if ws_tx.send(Message::Ping(Vec::new().into())).await.is_err() {
                                        disconnect_reason = "failed to send ping".to_owned();
                                        break;
                                    }
                                }
                                outbound = out_rx.recv() => {
                                    let Some(msg) = outbound else {
                                        let _ = ws_tx.send(Message::Close(None)).await;
                                        return;
                                    };
                                    if send_ws_json(&mut ws_tx, &msg).await.is_err() {
                                        disconnect_reason = "failed to send WS frame".to_owned();
                                        break;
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
                                            if let Ok(msg) = serde_json::from_str::<WsMessage>(&text)
                                                && let Some(reply) =
                                                    handle_joiner_inbound_msg(&shared, msg).await
                                                && send_ws_json(&mut ws_tx, &reply).await.is_err()
                                            {
                                                disconnect_reason = "failed sending FilterSyncAck".to_owned();
                                                break;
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
                                        Some(Ok(_)) => {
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

                        shared.emit(LanEvent::PeerDisconnected {
                            peer_addr: shared.host_addr,
                            reason: disconnect_reason.clone(),
                        });
                        disconnect_reason
                    }
                }
            }
            Err(tokio_tungstenite::tungstenite::Error::Http(resp)) => {
                let status = resp.status().as_u16();
                let retry_after_secs = resp
                    .headers()
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|s| s.parse::<u64>().ok());
                let body_msg = resp
                    .body()
                    .as_ref()
                    .map(|b| String::from_utf8_lossy(b).into_owned())
                    .unwrap_or_else(|| format!("HTTP {status}"));
                if status == 401 || status == 429 {
                    shared.emit(LanEvent::AuthRejected {
                        status,
                        retry_after_secs,
                        message: body_msg,
                    });
                    // Do not auto-retry invalid PINs; let user re-enter.
                    return;
                }
                format!("HTTP {status}: {body_msg}")
            }
            Err(err) => {
                // Transient connection error: emit retry status and back off.
                err.to_string()
            }
        };

        if *stop_rx.borrow() {
            break;
        }

        // Exponential reconnect backoff (`500ms..5s` by default).
        let sleep_dur = backoff;
        backoff = backoff
            .checked_mul(2)
            .unwrap_or(shared.reconnect_max)
            .min(shared.reconnect_max);
        attempt = attempt.saturating_add(1);

        shared.emit(LanEvent::Reconnecting {
            host_addr: shared.host_addr,
            attempt,
            retry_in_ms: sleep_dur.as_millis() as u64,
            reason: retry_reason,
        });

        tokio::select! {
            changed = stop_rx.changed() => {
                if changed.is_err() || *stop_rx.borrow() {
                    break;
                }
            }
            _ = tokio::time::sleep(sleep_dur) => {}
        }
    }
}

async fn send_ws_json<S>(ws_tx: &mut S, msg: &WsMessage) -> Result<(), ()>
where
    S: SinkExt<Message> + Unpin,
{
    let text = serde_json::to_string(msg).map_err(|_| ())?;
    if text.len() > MAX_WS_FRAME_BYTES {
        return Err(());
    }
    ws_tx.send(Message::Text(text.into())).await.map_err(|_| ())
}

async fn handle_joiner_inbound_msg(
    shared: &JoinerSharedState,
    msg: WsMessage,
) -> Option<WsMessage> {
    match msg {
        WsMessage::StatusUpdate { status } => {
            shared.emit(LanEvent::RemoteStatus(status));
            None
        }
        WsMessage::BonusDelta { delta } => {
            let changed = {
                let mut guard = shared
                    .bonus_store
                    .lock()
                    .expect("bonus_store mutex poisoned");
                guard.merge_delta(&delta)
            };
            if changed {
                shared.emit(LanEvent::RemoteBonusDelta(delta));
            }
            None
        }
        WsMessage::BonusSnapshot { deltas } => {
            let applied = {
                let mut guard = shared
                    .bonus_store
                    .lock()
                    .expect("bonus_store mutex poisoned");
                guard.merge_snapshot(&deltas)
            };
            if !applied.is_empty() {
                shared.emit(LanEvent::RemoteBonusSnapshot(applied));
            }
            None
        }
        WsMessage::FilterBundleOffer {
            bundle_id,
            filename,
            sha256_hex,
            total_bytes,
        } => {
            let ack = pull_and_install_offered_bundle(
                shared,
                bundle_id,
                filename,
                sha256_hex,
                total_bytes,
            )
            .await;
            shared.emit(LanEvent::FilterSyncAck(ack.clone()));
            Some(WsMessage::FilterSyncAck(ack))
        }
        WsMessage::FilterSyncAck(ack) => {
            shared.emit(LanEvent::FilterSyncAck(ack));
            None
        }
    }
}

/// Pulls an offered filter bundle via authenticated `GET /v1/filter-bundle/{bundle_id}`,
/// verifies size, SHA-256, `validate_override_fence` + `validate_whole_filter`,
/// writes via `write_filter_bundle`, and returns `FilterSyncAck`.
async fn pull_and_install_offered_bundle(
    shared: &JoinerSharedState,
    bundle_id: String,
    offered_filename: String,
    offered_sha256: String,
    offered_total_bytes: usize,
) -> FilterSyncAck {
    if offered_total_bytes > MAX_FILTER_BUNDLE_BYTES {
        return FilterSyncAck {
            bundle_id: Some(bundle_id),
            filename: offered_filename,
            sha256_hex: offered_sha256,
            accepted: false,
            message: Some(format!(
                "offered filter bundle exceeds {MAX_FILTER_BUNDLE_BYTES} byte limit"
            )),
        };
    }

    let path = format!("/v1/filter-bundle/{bundle_id}");
    let resp = match http_get(
        shared.host_addr,
        &path,
        &shared.pin,
        MAX_FILTER_BUNDLE_BYTES,
    )
    .await
    {
        Ok(r) => r,
        Err(err) => {
            return FilterSyncAck {
                bundle_id: Some(bundle_id),
                filename: offered_filename,
                sha256_hex: offered_sha256,
                accepted: false,
                message: Some(format!("failed to fetch filter bundle: {err}")),
            };
        }
    };

    if resp.status != 200 {
        return FilterSyncAck {
            bundle_id: Some(bundle_id),
            filename: offered_filename,
            sha256_hex: offered_sha256,
            accepted: false,
            message: Some(format!("GET {path} returned HTTP {}", resp.status)),
        };
    }

    let bundle: FilterBundle = match serde_json::from_slice(&resp.body) {
        Ok(b) => b,
        Err(err) => {
            return FilterSyncAck {
                bundle_id: Some(bundle_id),
                filename: offered_filename,
                sha256_hex: offered_sha256,
                accepted: false,
                message: Some(format!("invalid FilterBundle JSON from host: {err}")),
            };
        }
    };

    if !bundle.sha256_hex.eq_ignore_ascii_case(&offered_sha256) {
        return FilterSyncAck {
            bundle_id: Some(bundle_id),
            filename: bundle.filename,
            sha256_hex: bundle.sha256_hex,
            accepted: false,
            message: Some("fetched filter bundle SHA-256 does not match offer".to_owned()),
        };
    }

    if let Err(reject) = validate_bundle_for_lan(&bundle, Some(resp.body.len())) {
        return FilterSyncAck {
            bundle_id: Some(bundle_id),
            filename: bundle.filename,
            sha256_hex: bundle.sha256_hex,
            accepted: false,
            message: Some(reject.message().to_owned()),
        };
    }

    match validate_and_install_bundle(&shared.poe2_user_dir, &bundle, Some(resp.body.len())) {
        Ok(receipt) => {
            shared.emit(LanEvent::RemoteFilterInstalled {
                filename: bundle.filename.clone(),
                sha256_hex: receipt.sha256_hex.clone(),
                filter_path: receipt.filter_path,
            });
            FilterSyncAck {
                bundle_id: Some(bundle_id),
                filename: bundle.filename,
                sha256_hex: receipt.sha256_hex,
                accepted: true,
                message: None,
            }
        }
        Err(reject) => FilterSyncAck {
            bundle_id: Some(bundle_id),
            filename: bundle.filename,
            sha256_hex: bundle.sha256_hex,
            accepted: false,
            message: Some(reject.message().to_owned()),
        },
    }
}
