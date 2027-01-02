//! `Pob2EnginePort` seam with two real adapters:
//! - [`SubprocessPob2Adapter`]: production out-of-process `pob2-worker.exe` host with
//!   unified `lifecycle_mu` + `cancelled_atomic` lock discipline (`Rev3-F4`, `Rev4-F2`, `IN1`),
//!   Windows Job Object (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`), 16 KiB `stderr` ring buffer,
//!   `10 s` cold-start / `3 s` swap timeouts, `5 min` idle reap, and 1-shot crash recovery.
//! - [`InMemoryFakePob2Adapter`]: deterministic test adapter supporting instant results,
//!   scripted errors, and `Condvar`-blocked cancellation for UI and `<100 ms` abort tests.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::protocol::{
    Pob2DeltaReport, Pob2Error, Pob2StatSnapshot, WireRequest, WireResponse, WorkerSwapRequest,
};
use crate::runtime_extract::{RuntimeExtractionHooks, RuntimeSource, ensure_runtime_ready};
use crate::windows_job::WindowsJobObject;

/// Maximum cold-start timeout for first worker boot + tree load (`10 s`).
pub const DEFAULT_COLD_START_TIMEOUT: Duration = Duration::from_secs(10);
/// Maximum per-swap calculation timeout once warm (`3 s`).
pub const DEFAULT_SWAP_TIMEOUT: Duration = Duration::from_secs(3);
/// Idle worker reap duration to reclaim the 150-300 MB LuaJIT heap (`5 min`).
pub const DEFAULT_IDLE_REAP_TIMEOUT: Duration = Duration::from_secs(5 * 60);

const STDERR_RING_CAPACITY: usize = 16 * 1024;
/// Upper bound on a single serialized request written to worker stdin (`6 MiB`, `NB4`).
const MAX_WIRE_REQUEST_BYTES: usize = 6 * 1024 * 1024;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Thread-safe handle allowing immediate out-of-thread termination of any active worker
/// while the controller thread is blocked inside `evaluate_swap` (`F5`).
pub trait WorkerKillHandle: Send + Sync + 'static {
    fn kill_now(&self);
}

/// External port seam for Path of Building 2 swap evaluation (`DESIGN-IT-TWICE` Design 3).
pub trait Pob2EnginePort: Send + 'static {
    fn kill_handle(&self) -> Arc<dyn WorkerKillHandle>;
    fn evaluate_swap(&mut self, req: &WorkerSwapRequest) -> Result<Pob2DeltaReport, Pob2Error>;
    fn shutdown(&mut self);
    /// Optional periodic idle-reap tick invoked by the controller thread when idle.
    fn reap_if_idle(&mut self) {}
}

/// Factory closure stored by `BackgroundWorkers` to recreate a fresh worker adapter
/// after a rolled-back self-update (`F5`).
pub type Pob2AdapterFactory = Arc<dyn Fn() -> Box<dyn Pob2EnginePort> + Send + Sync>;

struct ChildKillSlot {
    job: Option<WindowsJobObject>,
}

impl ChildKillSlot {
    fn terminate(mut self) {
        if let Some(job) = self.job.take() {
            job.terminate_and_close();
        }
    }
}

/// Shared lifecycle state synchronized by `lifecycle_mu` (`Rev3-F4`, `Rev4-F2`).
pub struct WorkerLifecycleState {
    pub cancelled: bool,
    active_child: Option<ChildKillSlot>,
}

impl WorkerLifecycleState {
    pub fn new() -> Self {
        Self {
            cancelled: false,
            active_child: None,
        }
    }
}

impl Default for WorkerLifecycleState {
    fn default() -> Self {
        Self::new()
    }
}

struct SubprocessKillHandle {
    lifecycle_mu: Arc<Mutex<WorkerLifecycleState>>,
    cancelled_atomic: Arc<AtomicBool>,
}

impl WorkerKillHandle for SubprocessKillHandle {
    fn kill_now(&self) {
        let taken = {
            let mut state = self
                .lifecycle_mu
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            state.cancelled = true;
            self.cancelled_atomic.store(true, Ordering::SeqCst);
            state.active_child.take()
        };
        // Terminate child & close Job Object strictly OUTSIDE `lifecycle_mu`.
        if let Some(slot) = taken {
            slot.terminate();
        }
    }
}

struct StderrRingBuffer {
    bytes: VecDeque<u8>,
}

impl StderrRingBuffer {
    fn new() -> Self {
        Self {
            bytes: VecDeque::with_capacity(STDERR_RING_CAPACITY),
        }
    }

    fn push_slice(&mut self, data: &[u8]) {
        for &b in data {
            if self.bytes.len() >= STDERR_RING_CAPACITY {
                self.bytes.pop_front();
            }
            self.bytes.push_back(b);
        }
    }

    fn snapshot(&self) -> String {
        let slice: Vec<u8> = self.bytes.iter().copied().collect();
        String::from_utf8_lossy(&slice).trim().to_string()
    }
}

struct RunningWorker {
    child: Child,
    stdin: ChildStdin,
    line_rx: Receiver<Result<String, String>>,
    _stdout_thread: JoinHandle<()>,
    _stderr_thread: JoinHandle<()>,
    stderr_ring: Arc<Mutex<StderrRingBuffer>>,
    cached_build_hash: Option<String>,
    last_used: Instant,
    next_rpc_id: u64,
    warm: bool,
}

/// Configuration for [`SubprocessPob2Adapter`].
#[derive(Clone)]
pub struct SubprocessPob2Config {
    pub runtime_source: RuntimeSource,
    pub cold_start_timeout: Duration,
    pub swap_timeout: Duration,
    pub idle_reap_timeout: Duration,
    pub extraction_hooks: RuntimeExtractionHooks,
    /// Optional deterministic test hook invoked right before acquiring `lifecycle_mu` to spawn.
    pub before_spawn_hook: Option<Arc<dyn Fn() + Send + Sync>>,
    /// Hidden test seam allowing deterministic active-child kill tests without requiring
    /// a pre-staged `pob2-runtime` directory on disk.
    #[doc(hidden)]
    pub worker_command_override: Option<(PathBuf, Vec<String>)>,
}

impl SubprocessPob2Config {
    pub fn new(runtime_source: RuntimeSource) -> Self {
        Self {
            runtime_source,
            cold_start_timeout: DEFAULT_COLD_START_TIMEOUT,
            swap_timeout: DEFAULT_SWAP_TIMEOUT,
            idle_reap_timeout: DEFAULT_IDLE_REAP_TIMEOUT,
            extraction_hooks: RuntimeExtractionHooks::default(),
            before_spawn_hook: None,
            worker_command_override: None,
        }
    }
}

/// Production out-of-process `pob2-worker.exe` adapter.
pub struct SubprocessPob2Adapter {
    config: SubprocessPob2Config,
    lifecycle_mu: Arc<Mutex<WorkerLifecycleState>>,
    cancelled_atomic: Arc<AtomicBool>,
    runtime_dir: Option<PathBuf>,
    worker: Option<RunningWorker>,
    consecutive_crashes: u8,
}

impl SubprocessPob2Adapter {
    pub fn new(config: SubprocessPob2Config) -> Self {
        Self {
            config,
            lifecycle_mu: Arc::new(Mutex::new(WorkerLifecycleState::new())),
            cancelled_atomic: Arc::new(AtomicBool::new(false)),
            runtime_dir: None,
            worker: None,
            consecutive_crashes: 0,
        }
    }

    /// Returns whether an active child process is currently registered under `lifecycle_mu`.
    pub fn has_active_child(&self) -> bool {
        let state = self
            .lifecycle_mu
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.active_child.is_some()
    }

    fn ensure_spawned(&mut self) -> Result<(), Pob2Error> {
        if self.worker.is_some() {
            return Ok(());
        }
        if self.cancelled_atomic.load(Ordering::SeqCst) {
            return Err(Pob2Error::Cancelled);
        }

        let (spawn_exe, spawn_args, spawn_cwd) =
            if let Some((exe, args)) = self.config.worker_command_override.as_ref() {
                (exe.clone(), args.clone(), None)
            } else {
                let runtime_dir = if let Some(dir) = &self.runtime_dir {
                    dir.clone()
                } else {
                    let dir = ensure_runtime_ready(
                        &self.config.runtime_source,
                        &self.lifecycle_mu,
                        &self.cancelled_atomic,
                        &self.config.extraction_hooks,
                    )?;
                    self.runtime_dir = Some(dir.clone());
                    dir
                };

                let worker_exe = runtime_dir.join("pob2-worker.exe");
                let src_dir = runtime_dir.join("src");
                if !worker_exe.is_file() {
                    return Err(Pob2Error::RuntimeUnavailable(format!(
                        "missing pob2-worker.exe at {}",
                        worker_exe.display()
                    )));
                }
                if !src_dir.is_dir() {
                    return Err(Pob2Error::RuntimeUnavailable(format!(
                        "missing PoB2 src directory at {}",
                        src_dir.display()
                    )));
                }
                (worker_exe, Vec::new(), Some(src_dir))
            };

        if let Some(cb) = self.config.before_spawn_hook.as_ref() {
            cb();
        }

        // Rev3-F4: Final `!state.cancelled` check, `Command::spawn()`, Job Object assignment,
        // and `state.active_child = Some(...)` execute inside the SAME `lifecycle_mu` boundary.
        let mut child = {
            let mut state = self
                .lifecycle_mu
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if state.cancelled || self.cancelled_atomic.load(Ordering::SeqCst) {
                return Err(Pob2Error::Cancelled);
            }

            let mut cmd = Command::new(&spawn_exe);
            if !spawn_args.is_empty() {
                cmd.args(&spawn_args);
            }
            if let Some(cwd) = &spawn_cwd {
                cmd.current_dir(cwd);
            }
            cmd.stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(CREATE_NO_WINDOW);
            }

            let spawned = cmd.spawn().map_err(|e| {
                Pob2Error::Io(format!("failed to spawn '{}': {e}", spawn_exe.display()))
            })?;

            let job = match WindowsJobObject::create_and_assign(&spawned) {
                Ok(job) => Some(job),
                Err(err) => {
                    eprintln!("[pob2-bridge] warning: Windows Job Object assignment failed: {err}");
                    None
                }
            };
            state.active_child = Some(ChildKillSlot { job });
            spawned
        };

        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| Pob2Error::Io("worker stdin pipe unavailable".to_string()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| Pob2Error::Io("worker stdout pipe unavailable".to_string()))?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| Pob2Error::Io("worker stderr pipe unavailable".to_string()))?;

        let (line_tx, line_rx) = mpsc::channel::<Result<String, String>>();
        let stdout_thread = thread::Builder::new()
            .name("nem-pob2-stdout".into())
            .spawn(move || {
                let mut reader = BufReader::new(stdout);
                let mut line = String::new();
                loop {
                    line.clear();
                    match reader.read_line(&mut line) {
                        Ok(0) => break,
                        Ok(_) => {
                            if line_tx.send(Ok(line.trim_end().to_string())).is_err() {
                                break;
                            }
                        }
                        Err(err) => {
                            let _ = line_tx.send(Err(err.to_string()));
                            break;
                        }
                    }
                }
            })
            .map_err(|e| Pob2Error::Io(format!("failed to spawn stdout reader: {e}")))?;

        let stderr_ring = Arc::new(Mutex::new(StderrRingBuffer::new()));
        let stderr_ring_bg = Arc::clone(&stderr_ring);
        let stderr_thread = thread::Builder::new()
            .name("nem-pob2-stderr".into())
            .spawn(move || {
                let mut reader = stderr;
                let mut buf = [0u8; 2048];
                while let Ok(n) = reader.read(&mut buf) {
                    if n == 0 {
                        break;
                    }
                    let mut ring = stderr_ring_bg
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    ring.push_slice(&buf[..n]);
                }
            })
            .map_err(|e| Pob2Error::Io(format!("failed to spawn stderr reader: {e}")))?;

        self.worker = Some(RunningWorker {
            child,
            stdin,
            line_rx,
            _stdout_thread: stdout_thread,
            _stderr_thread: stderr_thread,
            stderr_ring,
            cached_build_hash: None,
            last_used: Instant::now(),
            next_rpc_id: 1,
            warm: false,
        });
        Ok(())
    }

    fn kill_active_worker(&mut self) {
        let taken_slot = {
            let mut state = self
                .lifecycle_mu
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            state.active_child.take()
        };
        if let Some(slot) = taken_slot {
            slot.terminate();
        }
        if let Some(mut w) = self.worker.take() {
            drop(w.stdin);
            let _ = w.child.kill();
            let _ = w.child.wait();
        }
    }

    fn send_eval_once(&mut self, req: &WorkerSwapRequest) -> Result<Pob2DeltaReport, Pob2Error> {
        self.send_eval_attempt(req, false)
    }

    fn send_eval_attempt(
        &mut self,
        req: &WorkerSwapRequest,
        force_send_xml: bool,
    ) -> Result<Pob2DeltaReport, Pob2Error> {
        self.ensure_spawned()?;
        let worker = self.worker.as_mut().ok_or_else(|| {
            Pob2Error::WorkerCrashed("worker unavailable after spawn".to_string())
        })?;

        let rpc_id = worker.next_rpc_id;
        worker.next_rpc_id = worker.next_rpc_id.saturating_add(1);

        let needs_xml =
            force_send_xml || worker.cached_build_hash.as_deref() != Some(req.build_hash.as_str());
        let timeout = if !worker.warm || needs_xml {
            self.config.cold_start_timeout
        } else {
            self.config.swap_timeout
        };

        let wire_req = WireRequest {
            id: rpc_id,
            cmd: "eval_swap",
            build_hash: Some(&req.build_hash),
            build_xml: if needs_xml {
                Some(&req.build_xml)
            } else {
                None
            },
            slot_name: Some(req.slot_name),
            candidate_item_raw: Some(&req.candidate_item_raw),
            include_ehp: Some(req.include_ehp),
        };
        let encoded = serde_json::to_string(&wire_req)
            .map_err(|e| Pob2Error::EvalFailed(format!("JSON encode failed: {e}")))?;
        if encoded.len() > MAX_WIRE_REQUEST_BYTES {
            return Err(Pob2Error::InvalidXml(format!(
                "worker request exceeds {MAX_WIRE_REQUEST_BYTES} byte limit ({} bytes)",
                encoded.len()
            )));
        }

        if writeln!(worker.stdin, "{encoded}").is_err() || worker.stdin.flush().is_err() {
            worker.cached_build_hash = None;
            if self.cancelled_atomic.load(Ordering::SeqCst) {
                return Err(Pob2Error::Cancelled);
            }
            return Err(Pob2Error::WorkerCrashed(
                "worker stdin pipe closed while writing request".to_string(),
            ));
        }

        // Wait on stdout line strictly OUTSIDE `lifecycle_mu` with bounded polling so
        // cancellation (`kill_now`) and timeouts both exit promptly.
        let deadline = Instant::now() + timeout;
        let line = loop {
            if self.cancelled_atomic.load(Ordering::SeqCst) {
                worker.cached_build_hash = None;
                return Err(Pob2Error::Cancelled);
            }
            let now = Instant::now();
            if now >= deadline {
                worker.cached_build_hash = None;
                return Err(Pob2Error::Timeout(format!(
                    "PoB2 worker exceeded {} ms timeout",
                    timeout.as_millis()
                )));
            }
            let step = (deadline - now).min(Duration::from_millis(25));
            match worker.line_rx.recv_timeout(step) {
                Ok(Ok(line)) => break line,
                Ok(Err(io_err)) => {
                    worker.cached_build_hash = None;
                    if self.cancelled_atomic.load(Ordering::SeqCst) {
                        return Err(Pob2Error::Cancelled);
                    }
                    return Err(Pob2Error::WorkerCrashed(format!(
                        "stdout read failed: {io_err}"
                    )));
                }
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    worker.cached_build_hash = None;
                    if self.cancelled_atomic.load(Ordering::SeqCst) {
                        return Err(Pob2Error::Cancelled);
                    }
                    let stderr_tail = worker
                        .stderr_ring
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .snapshot();
                    let detail = if stderr_tail.is_empty() {
                        "worker closed stdout unexpectedly".to_string()
                    } else {
                        format!("worker exited: {stderr_tail}")
                    };
                    return Err(Pob2Error::WorkerCrashed(detail));
                }
            }
        };

        let wire_resp: WireResponse = serde_json::from_str(&line)
            .map_err(|e| Pob2Error::WorkerCrashed(format!("malformed worker JSON: {e}")))?;
        if wire_resp.id != rpc_id {
            worker.cached_build_hash = None;
            return Err(Pob2Error::WorkerCrashed(format!(
                "mismatched worker response id (expected {rpc_id}, got {})",
                wire_resp.id
            )));
        }

        worker.last_used = Instant::now();
        worker.warm = true;

        if !wire_resp.ok {
            // B2: Always clear cached_build_hash on ANY failed evaluation so a subsequent
            // request never omits build_xml against an uncertain or desynced worker state.
            worker.cached_build_hash = None;
            let err_msg = wire_resp
                .error
                .unwrap_or_else(|| "PoB2 evaluation failed".to_string());
            // B2: If we omitted build_xml and the worker reported a cache miss, immediately
            // resend once with the full build_xml.
            if !needs_xml
                && (err_msg.contains("build_hash cache miss")
                    || err_msg.contains("No PoB2 build loaded"))
            {
                return self.send_eval_attempt(req, true);
            }
            return Err(Pob2Error::EvalFailed(err_msg));
        }

        worker.cached_build_hash = Some(req.build_hash.clone());
        let base = wire_resp.base.unwrap_or_default();
        let candidate = wire_resp.candidate.unwrap_or_default();
        Ok(Pob2DeltaReport::from_snapshots(
            req.slot,
            req.fidelity.clone(),
            base,
            candidate,
            wire_resp.elapsed_ms.unwrap_or(0),
            wire_resp.build_reloaded.unwrap_or(needs_xml),
        ))
    }
}

impl Pob2EnginePort for SubprocessPob2Adapter {
    fn kill_handle(&self) -> Arc<dyn WorkerKillHandle> {
        Arc::new(SubprocessKillHandle {
            lifecycle_mu: Arc::clone(&self.lifecycle_mu),
            cancelled_atomic: Arc::clone(&self.cancelled_atomic),
        })
    }

    fn evaluate_swap(&mut self, req: &WorkerSwapRequest) -> Result<Pob2DeltaReport, Pob2Error> {
        self.reap_if_idle();
        if self.cancelled_atomic.load(Ordering::SeqCst) {
            return Err(Pob2Error::Cancelled);
        }
        if self.consecutive_crashes >= 2 {
            return Err(Pob2Error::WorkerCrashed(
                "PoB2 worker disabled after repeated crashes".to_string(),
            ));
        }

        match self.send_eval_once(req) {
            Ok(report) => {
                self.consecutive_crashes = 0;
                Ok(report)
            }
            Err(Pob2Error::Cancelled) => {
                self.kill_active_worker();
                Err(Pob2Error::Cancelled)
            }
            Err(Pob2Error::Superseded) => Err(Pob2Error::Superseded),
            Err(Pob2Error::EvalFailed(msg)) => Err(Pob2Error::EvalFailed(msg)),
            Err(Pob2Error::RuntimeUnavailable(msg)) => Err(Pob2Error::RuntimeUnavailable(msg)),
            Err(Pob2Error::RuntimeCorrupt(msg)) => Err(Pob2Error::RuntimeCorrupt(msg)),
            Err(Pob2Error::InvalidXml(msg)) => Err(Pob2Error::InvalidXml(msg)),
            Err(err @ (Pob2Error::WorkerCrashed(_) | Pob2Error::Timeout(_) | Pob2Error::Io(_))) => {
                self.kill_active_worker();
                if self.cancelled_atomic.load(Ordering::SeqCst) {
                    return Err(Pob2Error::Cancelled);
                }
                self.consecutive_crashes = self.consecutive_crashes.saturating_add(1);
                if self.consecutive_crashes >= 2 {
                    return Err(err);
                }
                // 1-shot crash recovery passing through the exact same `lifecycle_mu` spawn boundary.
                match self.send_eval_once(req) {
                    Ok(report) => {
                        self.consecutive_crashes = 0;
                        Ok(report)
                    }
                    Err(retry_err) => {
                        self.kill_active_worker();
                        if self.cancelled_atomic.load(Ordering::SeqCst) {
                            return Err(Pob2Error::Cancelled);
                        }
                        self.consecutive_crashes = self.consecutive_crashes.saturating_add(1);
                        Err(retry_err)
                    }
                }
            }
        }
    }

    fn shutdown(&mut self) {
        if let Some(mut w) = self.worker.take() {
            let shutdown_req = WireRequest {
                id: w.next_rpc_id,
                cmd: "shutdown",
                build_hash: None,
                build_xml: None,
                slot_name: None,
                candidate_item_raw: None,
                include_ehp: None,
            };
            if let Ok(line) = serde_json::to_string(&shutdown_req) {
                let _ = writeln!(w.stdin, "{line}");
                let _ = w.stdin.flush();
            }
            drop(w.stdin);
            let _ = w.child.kill();
            let _ = w.child.wait();
        }
        let taken = {
            let mut state = self
                .lifecycle_mu
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            state.active_child.take()
        };
        if let Some(slot) = taken {
            slot.terminate();
        }
    }

    fn reap_if_idle(&mut self) {
        if let Some(w) = &self.worker
            && w.last_used.elapsed() >= self.config.idle_reap_timeout
        {
            self.shutdown();
        }
    }
}

impl Drop for SubprocessPob2Adapter {
    fn drop(&mut self) {
        self.kill_active_worker();
    }
}

type FakeResponseFn = dyn Fn(&WorkerSwapRequest) -> Result<(Pob2StatSnapshot, Pob2StatSnapshot), Pob2Error>
    + Send
    + Sync;

/// Deterministic test adapter (`DESIGN-IT-TWICE` Design 3) supporting instant results,
/// scripted errors, and `Condvar`-blocked cancellation released immediately by `kill_now()`.
pub struct InMemoryFakePob2Adapter {
    cancel_pair: Arc<(Mutex<bool>, Condvar)>,
    block_duration: Duration,
    on_enter_eval: Option<Arc<dyn Fn() + Send + Sync>>,
    response_fn: Arc<FakeResponseFn>,
}

struct FakeKillHandle {
    cancel_pair: Arc<(Mutex<bool>, Condvar)>,
}

impl WorkerKillHandle for FakeKillHandle {
    fn kill_now(&self) {
        let (mu, cv) = &*self.cancel_pair;
        let mut cancelled = mu.lock().unwrap_or_else(|p| p.into_inner());
        *cancelled = true;
        cv.notify_all();
    }
}

impl InMemoryFakePob2Adapter {
    pub fn instant(base: Pob2StatSnapshot, candidate: Pob2StatSnapshot) -> Self {
        Self {
            cancel_pair: Arc::new((Mutex::new(false), Condvar::new())),
            block_duration: Duration::ZERO,
            on_enter_eval: None,
            response_fn: Arc::new(move |_| Ok((base.clone(), candidate.clone()))),
        }
    }

    pub fn failing(err: Pob2Error) -> Self {
        Self {
            cancel_pair: Arc::new((Mutex::new(false), Condvar::new())),
            block_duration: Duration::ZERO,
            on_enter_eval: None,
            response_fn: Arc::new(move |_| Err(err.clone())),
        }
    }

    pub fn with_response_fn<F>(f: F) -> Self
    where
        F: Fn(&WorkerSwapRequest) -> Result<(Pob2StatSnapshot, Pob2StatSnapshot), Pob2Error>
            + Send
            + Sync
            + 'static,
    {
        Self {
            cancel_pair: Arc::new((Mutex::new(false), Condvar::new())),
            block_duration: Duration::ZERO,
            on_enter_eval: None,
            response_fn: Arc::new(f),
        }
    }

    pub fn with_blocking(
        mut self,
        block_duration: Duration,
        on_enter_eval: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Self {
        self.block_duration = block_duration;
        self.on_enter_eval = on_enter_eval;
        self
    }
}

impl Pob2EnginePort for InMemoryFakePob2Adapter {
    fn kill_handle(&self) -> Arc<dyn WorkerKillHandle> {
        Arc::new(FakeKillHandle {
            cancel_pair: Arc::clone(&self.cancel_pair),
        })
    }

    fn evaluate_swap(&mut self, req: &WorkerSwapRequest) -> Result<Pob2DeltaReport, Pob2Error> {
        if let Some(cb) = self.on_enter_eval.as_ref() {
            cb();
        }
        let (mu, cv) = &*self.cancel_pair;
        {
            let mut cancelled = mu.lock().unwrap_or_else(|p| p.into_inner());
            if *cancelled {
                return Err(Pob2Error::Cancelled);
            }
            if !self.block_duration.is_zero() {
                let deadline = Instant::now() + self.block_duration;
                while !*cancelled {
                    let now = Instant::now();
                    if now >= deadline {
                        break;
                    }
                    let (guard, _) = cv
                        .wait_timeout(cancelled, deadline - now)
                        .unwrap_or_else(|p| p.into_inner());
                    cancelled = guard;
                }
                if *cancelled {
                    return Err(Pob2Error::Cancelled);
                }
            }
        }
        let (base, candidate) = (self.response_fn)(req)?;
        Ok(Pob2DeltaReport::from_snapshots(
            req.slot,
            req.fidelity.clone(),
            base,
            candidate,
            1,
            false,
        ))
    }

    fn shutdown(&mut self) {
        let (mu, cv) = &*self.cancel_pair;
        let mut cancelled = mu.lock().unwrap_or_else(|p| p.into_inner());
        *cancelled = true;
        cv.notify_all();
    }
}
