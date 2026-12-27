//! Encapsulated `"nem-lan"` `std::thread` actor owning a private single-threaded
//! `tokio` `current_thread` runtime behind blocking `std::sync::mpsc` channels.
//!
//! Zero `tokio` types appear in any public signature of [`LanNode`] or [`LanHandle`].

use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};

use nem_poe2_core::PlayerStatus;
use tokio::sync::Notify;

use crate::auth::{generate_session_pin, is_valid_pin_format};
use crate::discovery::run_joiner_discovery;
use crate::host::RunningHost;
use crate::joiner::RunningJoiner;
use crate::protocol::{LwwBonusStore, WsMessage};
use crate::{LanCommand, LanConfig, LanError, LanEvent};

enum ActorInput {
    Command(LanCommand),
    Shutdown,
}

/// Entry point for spawning the encapsulated LAN co-op actor.
pub struct LanNode;

impl LanNode {
    /// Spawns ONE `"nem-lan"` `std::thread` owning a private single-threaded
    /// `tokio` `current_thread` runtime and returns a synchronous [`LanHandle`].
    pub fn spawn(
        config: LanConfig,
        ui_wake: Box<dyn Fn() + Send + Sync>,
    ) -> Result<LanHandle, LanError> {
        let (cmd_tx, cmd_rx) = mpsc::channel::<ActorInput>();
        let (evt_tx, evt_rx) = mpsc::channel::<LanEvent>();
        let wake_actor = Arc::new(Notify::new());
        let wake_actor_bg = Arc::clone(&wake_actor);
        let ui_wake: Arc<dyn Fn() + Send + Sync> = Arc::from(ui_wake);

        let thread = thread::Builder::new()
            .name("nem-lan".to_owned())
            .spawn(move || {
                let rt = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(rt) => rt,
                    Err(err) => {
                        let _ = evt_tx.send(LanEvent::Error(format!(
                            "failed to build private tokio runtime: {err}"
                        )));
                        (ui_wake)();
                        return;
                    }
                };
                rt.block_on(actor_loop(config, cmd_rx, wake_actor_bg, evt_tx, ui_wake));
            })
            .map_err(|err| LanError::Io(format!("failed to spawn nem-lan thread: {err}")))?;

        Ok(LanHandle {
            cmd_tx,
            evt_rx,
            wake_actor,
            thread: Some(thread),
        })
    }
}

/// Synchronous handle to the `"nem-lan"` actor.
///
/// Exposes ONLY `send`, `try_recv`, and `shutdown` with zero `tokio` types
/// in public signatures.
pub struct LanHandle {
    cmd_tx: mpsc::Sender<ActorInput>,
    evt_rx: mpsc::Receiver<LanEvent>,
    wake_actor: Arc<Notify>,
    thread: Option<JoinHandle<()>>,
}

impl LanHandle {
    /// Enqueues a [`LanCommand`] for the background `"nem-lan"` actor.
    pub fn send(&self, cmd: LanCommand) -> Result<(), LanError> {
        self.cmd_tx
            .send(ActorInput::Command(cmd))
            .map_err(|_| LanError::ActorStopped)?;
        self.wake_actor.notify_one();
        Ok(())
    }

    /// Non-blocking poll for the next [`LanEvent`] emitted by the actor.
    #[must_use]
    pub fn try_recv(&self) -> Option<LanEvent> {
        self.evt_rx.try_recv().ok()
    }

    /// Signals graceful shutdown, immediately closes all TCP/UDP listeners and
    /// active peer connections, and joins the `"nem-lan"` thread.
    pub fn shutdown(mut self) {
        let _ = self.cmd_tx.send(ActorInput::Shutdown);
        self.wake_actor.notify_one();
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for LanHandle {
    fn drop(&mut self) {
        let _ = self.cmd_tx.send(ActorInput::Shutdown);
        self.wake_actor.notify_one();
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

async fn actor_loop(
    config: LanConfig,
    cmd_rx: mpsc::Receiver<ActorInput>,
    wake_actor: Arc<Notify>,
    evt_tx: mpsc::Sender<LanEvent>,
    ui_wake: Arc<dyn Fn() + Send + Sync>,
) {
    let emit_tx = evt_tx.clone();
    let emit_wake = Arc::clone(&ui_wake);
    let event_sink: Arc<dyn Fn(LanEvent) + Send + Sync> = Arc::new(move |evt: LanEvent| {
        let _ = emit_tx.send(evt);
        (emit_wake)();
    });

    let mut host: Option<RunningHost> = None;
    let mut joiner: Option<RunningJoiner> = None;
    let mut local_status: Option<PlayerStatus> = None;
    let mut local_bonuses = LwwBonusStore::default();

    'outer: loop {
        loop {
            match cmd_rx.try_recv() {
                Ok(ActorInput::Shutdown) => {
                    if let Some(h) = host.take() {
                        h.stop().await;
                    }
                    if let Some(j) = joiner.take() {
                        j.stop().await;
                    }
                    break 'outer;
                }
                Ok(ActorInput::Command(cmd)) => {
                    handle_command(
                        cmd,
                        &config,
                        &mut host,
                        &mut joiner,
                        &mut local_status,
                        &mut local_bonuses,
                        &event_sink,
                    )
                    .await;
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    if let Some(h) = host.take() {
                        h.stop().await;
                    }
                    if let Some(j) = joiner.take() {
                        j.stop().await;
                    }
                    break 'outer;
                }
            }
        }

        wake_actor.notified().await;
    }
}

async fn handle_command(
    cmd: LanCommand,
    config: &LanConfig,
    host: &mut Option<RunningHost>,
    joiner: &mut Option<RunningJoiner>,
    local_status: &mut Option<PlayerStatus>,
    local_bonuses: &mut LwwBonusStore,
    event_sink: &Arc<dyn Fn(LanEvent) + Send + Sync>,
) {
    match cmd {
        LanCommand::StartHost { pin } => {
            if let Some(j) = joiner.take() {
                j.stop().await;
            }
            if let Some(h) = host.take() {
                h.stop().await;
            }

            let resolved_pin = match pin {
                Some(p) if is_valid_pin_format(&p) => p,
                Some(p) => {
                    (event_sink)(LanEvent::Error(format!(
                        "invalid Session PIN '{p}'; expected 4 ASCII digits"
                    )));
                    return;
                }
                None => match generate_session_pin() {
                    Ok(p) => p,
                    Err(err) => {
                        (event_sink)(LanEvent::Error(err.to_string()));
                        return;
                    }
                },
            };

            match RunningHost::start(
                config,
                resolved_pin,
                local_status.clone(),
                local_bonuses.clone(),
                Arc::clone(event_sink),
            )
            .await
            {
                Ok(running) => {
                    let evt = LanEvent::HostStarted {
                        tcp_addr: running.tcp_addr,
                        udp_addr: running.udp_addr,
                        pin: running.pin.clone(),
                    };
                    *host = Some(running);
                    (event_sink)(evt);
                }
                Err(err) => {
                    (event_sink)(LanEvent::Error(err.to_string()));
                }
            }
        }
        LanCommand::StopHost => {
            if let Some(h) = host.take() {
                // Capture latest merged bonuses from host before stopping.
                if let Ok(guard) = h.shared.bonus_store.lock() {
                    *local_bonuses = guard.clone();
                }
                h.stop().await;
                (event_sink)(LanEvent::HostStopped);
            }
        }
        LanCommand::DiscoverHosts { target_override } => {
            let target = target_override.unwrap_or(config.discovery_target);
            let timeout = config.discovery_timeout;
            let sink = Arc::clone(event_sink);
            tokio::spawn(async move {
                match run_joiner_discovery(target, timeout).await {
                    Ok(hosts) => {
                        let found = hosts.len();
                        for h in hosts {
                            (sink)(LanEvent::HostDiscovered {
                                name: h.name,
                                tcp_addr: h.tcp_addr,
                                from_addr: h.from_addr,
                            });
                        }
                        (sink)(LanEvent::DiscoveryFinished { found });
                    }
                    Err(err) => {
                        (sink)(LanEvent::Error(err.to_string()));
                        (sink)(LanEvent::DiscoveryFinished { found: 0 });
                    }
                }
            });
        }
        LanCommand::JoinHost { addr, pin } => {
            if let Some(h) = host.take() {
                if let Ok(guard) = h.shared.bonus_store.lock() {
                    *local_bonuses = guard.clone();
                }
                h.stop().await;
                (event_sink)(LanEvent::HostStopped);
            }
            if let Some(j) = joiner.take() {
                if let Ok(guard) = j.shared.bonus_store.lock() {
                    *local_bonuses = guard.clone();
                }
                j.stop().await;
            }
            let running = RunningJoiner::start(
                config,
                addr,
                pin,
                local_status.clone(),
                local_bonuses.clone(),
                Arc::clone(event_sink),
            );
            *joiner = Some(running);
        }
        LanCommand::Disconnect => {
            if let Some(j) = joiner.take() {
                if let Ok(guard) = j.shared.bonus_store.lock() {
                    *local_bonuses = guard.clone();
                }
                j.stop().await;
            }
        }
        LanCommand::UpdateLocalStatus(status) => {
            *local_status = Some(status.clone());
            if let Some(h) = host.as_ref() {
                if let Ok(mut guard) = h.shared.local_status.lock() {
                    *guard = Some(status.clone());
                }
                h.send_ws(WsMessage::StatusUpdate { status });
            } else if let Some(j) = joiner.as_ref() {
                if let Ok(mut guard) = j.shared.local_status.lock() {
                    *guard = Some(status.clone());
                }
                j.send_ws(WsMessage::StatusUpdate { status });
            }
        }
        LanCommand::UpdateLocalBonusSnapshot(deltas) => {
            let _ = local_bonuses.merge_snapshot(&deltas);
            if let Some(h) = host.as_ref() {
                if let Ok(mut guard) = h.shared.bonus_store.lock() {
                    let _ = guard.merge_snapshot(&deltas);
                }
                h.send_ws(WsMessage::BonusSnapshot { deltas });
            } else if let Some(j) = joiner.as_ref() {
                if let Ok(mut guard) = j.shared.bonus_store.lock() {
                    let _ = guard.merge_snapshot(&deltas);
                }
                j.send_ws(WsMessage::BonusSnapshot { deltas });
            }
        }
        LanCommand::BroadcastBonusDelta(delta) => {
            let _ = local_bonuses.merge_delta(&delta);
            if let Some(h) = host.as_ref() {
                if let Ok(mut guard) = h.shared.bonus_store.lock() {
                    let _ = guard.merge_delta(&delta);
                }
                h.send_ws(WsMessage::BonusDelta { delta });
            } else if let Some(j) = joiner.as_ref() {
                if let Ok(mut guard) = j.shared.bonus_store.lock() {
                    let _ = guard.merge_delta(&delta);
                }
                j.send_ws(WsMessage::BonusDelta { delta });
            }
        }
        LanCommand::PushFilterBundle(bundle) => {
            if let Some(h) = host.as_ref() {
                if let Err(err) = h.offer_filter_bundle(bundle) {
                    (event_sink)(LanEvent::Error(format!(
                        "failed to offer filter bundle: {err}"
                    )));
                }
            } else if let Some(j) = joiner.as_ref() {
                if let Err(err) = j.push_filter_bundle(bundle).await {
                    (event_sink)(LanEvent::Error(format!(
                        "failed to push filter bundle to host: {err}"
                    )));
                }
            } else {
                (event_sink)(LanEvent::Error(
                    "cannot push filter bundle while neither hosting nor joined".to_owned(),
                ));
            }
        }
    }
}
