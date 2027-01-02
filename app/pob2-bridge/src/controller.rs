//! Non-blocking latest-wins background controller for `Pob2EnginePort`.
//!
//! `Rev4-F2` lock discipline:
//! - `stopped: bool` and `pending: Option<PendingEvalRequest>` live together inside
//!   `Mutex<ControllerMailbox>` paired with `Condvar`.
//! - `release()` locks `mailbox_mu`, sets `stopped = true` and `pending = None`, calls
//!   `notify_all()`, **drops `mailbox_mu`**, THEN invokes `kill_handle.kill_now()` directly
//!   on the calling thread and joins the worker thread in `<100 ms`.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::adapter::{Pob2EnginePort, WorkerKillHandle};
use crate::protocol::{Pob2Error, Pob2EvalOutcome, Pob2EvalTarget, SwapEvalRequest};

/// Callback invoked from the controller thread whenever a new outcome is ready
/// (e.g. `Arc::new(move || ctx.request_repaint())` in `app/window`).
pub type RepaintNotify = Arc<dyn Fn() + Send + Sync>;

struct PendingEvalRequest {
    seq: u64,
    req: SwapEvalRequest,
    notify: Option<RepaintNotify>,
}

struct ControllerMailbox {
    stopped: bool,
    /// Per-target-kind latest-wins pending slots (at most 1 `Equipped` + 1 `Candidate`)
    /// so an open Paste Box comparison and an Equipped Item Card never ping-pong or drop
    /// each other, while rapid slot clicking still coalesces latest-wins (`B1`).
    pending_equipped: Option<PendingEvalRequest>,
    pending_candidate: Option<PendingEvalRequest>,
}

impl ControllerMailbox {
    fn is_empty(&self) -> bool {
        self.pending_equipped.is_none() && self.pending_candidate.is_none()
    }

    fn take_next(&mut self) -> Option<PendingEvalRequest> {
        // Prioritize active candidate comparison slightly if both are queued, else equipped.
        self.pending_candidate
            .take()
            .or_else(|| self.pending_equipped.take())
    }

    fn insert_coalesced(&mut self, item: PendingEvalRequest) -> Option<PendingEvalRequest> {
        match item.req.target {
            Pob2EvalTarget::Equipped(_) => self.pending_equipped.replace(item),
            Pob2EvalTarget::Candidate(_) => self.pending_candidate.replace(item),
        }
    }

    fn take_all(&mut self) -> Vec<PendingEvalRequest> {
        let mut out = Vec::new();
        if let Some(p) = self.pending_equipped.take() {
            out.push(p);
        }
        if let Some(p) = self.pending_candidate.take() {
            out.push(p);
        }
        out
    }
}

/// UI-facing deep-module controller hiding worker threads, latest-wins coalescing,
/// idle reaping, and `<100 ms` abort during self-update teardown.
pub struct Pob2WorkerController {
    mailbox: Arc<(Mutex<ControllerMailbox>, Condvar)>,
    kill_handle: Arc<dyn WorkerKillHandle>,
    result_tx: Sender<Pob2EvalOutcome>,
    result_rx: Receiver<Pob2EvalOutcome>,
    join_handle: Option<JoinHandle<()>>,
    next_seq: u64,
}

impl Pob2WorkerController {
    /// Spawns a controller thread owning `adapter`. Strictly lazy: does NOT extract
    /// the runtime or spawn `pob2-worker.exe` until the first `request_eval` arrives.
    pub fn spawn(adapter: Box<dyn Pob2EnginePort>) -> Self {
        Self::spawn_with_idle_hook(adapter, None)
    }

    /// Spawns a controller with an optional test hook fired right before the idle
    /// `mailbox_mu` lock acquisition so tests can deterministically exercise the
    /// predicate-to-`Condvar::wait` interleaving (`Rev4-F2`).
    pub fn spawn_with_idle_hook(
        mut adapter: Box<dyn Pob2EnginePort>,
        before_idle_lock_hook: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Self {
        let kill_handle = adapter.kill_handle();
        let mailbox = Arc::new((
            Mutex::new(ControllerMailbox {
                stopped: false,
                pending_equipped: None,
                pending_candidate: None,
            }),
            Condvar::new(),
        ));
        let (result_tx, result_rx) = mpsc::channel::<Pob2EvalOutcome>();
        let result_tx_bg = result_tx.clone();

        let mailbox_bg = Arc::clone(&mailbox);
        let join_handle = thread::Builder::new()
            .name("nem-pob2-controller".into())
            .spawn(move || {
                let (mu, cv) = &*mailbox_bg;
                loop {
                    if let Some(hook) = before_idle_lock_hook.as_ref() {
                        hook();
                    }
                    let pending = {
                        let mut guard = mu.lock().unwrap_or_else(|p| p.into_inner());
                        while !guard.stopped && guard.is_empty() {
                            let (next_guard, wait_res) = cv
                                .wait_timeout(guard, Duration::from_secs(15))
                                .unwrap_or_else(|p| p.into_inner());
                            guard = next_guard;
                            if wait_res.timed_out() && !guard.stopped && guard.is_empty() {
                                // Drop mailbox lock before calling idle reap.
                                drop(guard);
                                adapter.reap_if_idle();
                                guard = mu.lock().unwrap_or_else(|p| p.into_inner());
                            }
                        }
                        if guard.stopped {
                            break;
                        }
                        guard.take_next()
                    };

                    let Some(item) = pending else {
                        continue;
                    };

                    let slot = item.req.worker_req.slot;
                    let result = adapter.evaluate_swap(&item.req.worker_req);
                    let outcome = Pob2EvalOutcome {
                        seq: item.seq,
                        request_key: item.req.request_key,
                        target: item.req.target,
                        slot,
                        result,
                    };
                    let _ = result_tx_bg.send(outcome);
                    if let Some(notify) = item.notify {
                        notify();
                    }
                }
                adapter.shutdown();
            })
            .expect("spawn nem-pob2-controller thread");

        Self {
            mailbox,
            kill_handle,
            result_tx,
            result_rx,
            join_handle: Some(join_handle),
            next_seq: 1,
        }
    }

    /// Enqueues a swap evaluation with per-target-kind latest-wins coalescing (`B1`: any
    /// superseded pending request immediately emits `Err(Pob2Error::Superseded)` so UI slots
    /// never stick permanently on `"Computing"`). Returns the monotonic sequence ID.
    pub fn request_eval(&mut self, req: SwapEvalRequest, notify: Option<RepaintNotify>) -> u64 {
        let seq = self.next_seq;
        self.next_seq = self.next_seq.saturating_add(1);
        let superseded = {
            let (mu, cv) = &*self.mailbox;
            let mut guard = mu.lock().unwrap_or_else(|p| p.into_inner());
            if guard.stopped {
                let _ = self.result_tx.send(Pob2EvalOutcome {
                    seq,
                    request_key: req.request_key,
                    target: req.target,
                    slot: req.worker_req.slot,
                    result: Err(Pob2Error::Cancelled),
                });
                if let Some(cb) = notify {
                    cb();
                }
                return seq;
            }
            let prev = guard.insert_coalesced(PendingEvalRequest { seq, req, notify });
            cv.notify_one();
            prev
        };
        if let Some(old) = superseded {
            let _ = self.result_tx.send(Pob2EvalOutcome {
                seq: old.seq,
                request_key: old.req.request_key,
                target: old.req.target,
                slot: old.req.worker_req.slot,
                result: Err(Pob2Error::Superseded),
            });
            if let Some(cb) = old.notify {
                cb();
            }
        }
        seq
    }

    /// Drains ALL ready outcomes in FIFO order without discarding earlier completions or
    /// superseded notifications (`B1`).
    pub fn poll_results(&mut self) -> Vec<Pob2EvalOutcome> {
        let mut out = Vec::new();
        while let Ok(outcome) = self.result_rx.try_recv() {
            out.push(outcome);
        }
        out
    }

    /// Drains all ready outcomes, returning the latest one (if any).
    pub fn poll_latest(&mut self) -> Option<Pob2EvalOutcome> {
        self.poll_results().into_iter().last()
    }

    /// Stops the controller, aborts any in-flight extraction or worker eval in `<100 ms`
    /// via `kill_handle.kill_now()`, emits `Cancelled` for any queued pending items, and
    /// joins the controller thread synchronously (`F5`, `Rev4-F2`, `B1`).
    pub fn release(&mut self) {
        let dropped = {
            let (mu, cv) = &*self.mailbox;
            let mut guard = mu.lock().unwrap_or_else(|p| p.into_inner());
            guard.stopped = true;
            let prev = guard.take_all();
            cv.notify_all();
            prev
        };
        for old in dropped {
            let _ = self.result_tx.send(Pob2EvalOutcome {
                seq: old.seq,
                request_key: old.req.request_key,
                target: old.req.target,
                slot: old.req.worker_req.slot,
                result: Err(Pob2Error::Cancelled),
            });
        }
        // Drop `mailbox_mu` strictly BEFORE invoking `kill_now()` and joining (`Rev4-F2`).
        self.kill_handle.kill_now();
        if let Some(handle) = self.join_handle.take() {
            let _ = handle.join();
        }
    }

    pub fn is_running(&self) -> bool {
        self.join_handle.is_some()
    }
}

impl Drop for Pob2WorkerController {
    fn drop(&mut self) {
        self.release();
    }
}
