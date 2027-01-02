//! Background worker lifecycle coordination (`LogTailer` + user-initiated
//! NeverSink deploy worker) ensuring deterministic shutdown and thread joining
//! strictly before Option A1 binary swap, plus clean restart on rolled-back
//! update failure.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread::JoinHandle;
use std::time::Duration;

use eframe::egui;
use nem_poe2_core::{
    DEFAULT_TAIL_POLL_INTERVAL, LogEvent, LogTailer, MaxrollError, MaxrollImportReceipt,
    NeverSinkDeployReceipt, NeverSinkError, NeverSinkStrictness, TailerEvent,
    deploy_neversink_filter, import_maxroll_url,
};
use nem_poe2_pob2_bridge::{
    Pob2AdapterFactory, Pob2EvalOutcome, Pob2WorkerController, RuntimeSource,
    SubprocessPob2Adapter, SubprocessPob2Config, SwapEvalRequest,
};

/// Running read-only `Client.txt` tailer thread handle.
pub struct LogTailerWorker {
    path: PathBuf,
    stop: Arc<AtomicBool>,
    rx: Receiver<TailerEvent>,
    handle: Option<JoinHandle<()>>,
}

impl LogTailerWorker {
    /// Seeds silently from the trailing `256 KiB` of `path` and spawns the live
    /// read-only tailer from the end of the last complete newline.
    pub fn spawn(path: PathBuf, poll_interval: Duration) -> (Self, Vec<LogEvent>, Option<String>) {
        let (worker, seed_events, _end_offset, err) =
            Self::spawn_with_watermark(path, poll_interval, None);
        (worker, seed_events, err)
    }

    /// Seeds silently from `watermark_offset` (or the trailing `256 KiB` when
    /// `None` / truncated) and spawns the live read-only tailer delivering
    /// consume-time byte offsets on each [`TailerEvent`].
    pub fn spawn_with_watermark(
        path: PathBuf,
        poll_interval: Duration,
        watermark_offset: Option<u64>,
    ) -> (Self, Vec<LogEvent>, Option<u64>, Option<String>) {
        let (seed_events, start_offset, seeded_offset, seed_err) =
            match LogTailer::seed_from_watermark(&path, watermark_offset) {
                Ok((events, offset)) => (events, offset, Some(offset), None),
                Err(err) => (Vec::new(), 0, None, Some(err.to_string())),
            };
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let handle = LogTailer::spawn_with_offsets(
            path.clone(),
            start_offset,
            poll_interval,
            tx,
            Arc::clone(&stop),
        );
        (
            Self {
                path,
                stop,
                rx,
                handle: Some(handle),
            },
            seed_events,
            seeded_offset,
            seed_err,
        )
    }

    pub fn path(&self) -> &PathBuf {
        &self.path
    }

    pub fn try_recv(&self) -> Option<LogEvent> {
        self.rx.try_recv().ok().map(|te| te.event)
    }

    pub fn try_recv_with_offset(&self) -> Option<TailerEvent> {
        self.rx.try_recv().ok()
    }

    pub fn is_running(&self) -> bool {
        self.handle.is_some()
    }

    /// Signals stop and joins the `nem-log-tailer` thread synchronously.
    pub fn shutdown(mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for LogTailerWorker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

struct NeverSinkDeployWorker {
    rx: Receiver<Result<NeverSinkDeployReceipt, NeverSinkError>>,
    handle: Option<JoinHandle<()>>,
}

impl NeverSinkDeployWorker {
    fn shutdown(mut self) {
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for NeverSinkDeployWorker {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

struct MaxrollImportWorker {
    rx: Receiver<Result<MaxrollImportReceipt, MaxrollError>>,
    handle: Option<JoinHandle<()>>,
}

impl MaxrollImportWorker {
    fn shutdown(mut self) {
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for MaxrollImportWorker {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(feature = "embed-pob2-runtime")]
mod embedded_pob2_runtime {
    include!(concat!(env!("OUT_DIR"), "/embedded_pob2_runtime.rs"));
}

/// Resolves the default production/dev [`RuntimeSource`] for PoB2 evaluation.
/// Strictly lazy: does NOT touch disk or extract until the first Tab 3 eval runs.
///
/// `NB2`: Release builds compiled with `embed-pob2-runtime` ALWAYS use the verified
/// embedded archive and ignore `POB2_RUNTIME_DIR` env overrides.
pub fn resolve_default_pob2_runtime_source(data_dir: &std::path::Path) -> RuntimeSource {
    #[cfg(feature = "embed-pob2-runtime")]
    {
        RuntimeSource::EmbeddedZip {
            zip_bytes: embedded_pob2_runtime::EMBEDDED_POB2_RUNTIME_ZIP,
            sha256_16: embedded_pob2_runtime::EMBEDDED_POB2_RUNTIME_SHA256_16.to_string(),
            extract_root: data_dir.join("pob2-runtime"),
        }
    }

    #[cfg(not(feature = "embed-pob2-runtime"))]
    {
        if let Ok(env_dir) = std::env::var("POB2_RUNTIME_DIR") {
            let p = PathBuf::from(env_dir);
            if p.join("pob2-worker.exe").is_file() {
                return RuntimeSource::Directory(p);
            }
        }
        // Local dev fallback: `app/target/pob2-runtime/` next to executable or workspace root.
        if let Ok(exe) = std::env::current_exe()
            && let Some(exe_dir) = exe.parent()
        {
            let sibling = exe_dir.join("pob2-runtime");
            if sibling.join("pob2-worker.exe").is_file() {
                return RuntimeSource::Directory(sibling);
            }
            if let Some(target_dir) = exe_dir.parent() {
                let dev_dir = target_dir.join("pob2-runtime");
                if dev_dir.join("pob2-worker.exe").is_file() {
                    return RuntimeSource::Directory(dev_dir);
                }
            }
        }
        let workspace_dev =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/pob2-runtime");
        if workspace_dev.join("pob2-worker.exe").is_file() {
            return RuntimeSource::Directory(workspace_dev);
        }
        RuntimeSource::Directory(data_dir.join("pob2-runtime"))
    }
}

/// Builds the default [`Pob2AdapterFactory`] for `BackgroundWorkers` rollback recovery.
pub fn default_pob2_adapter_factory(data_dir: PathBuf) -> Pob2AdapterFactory {
    Arc::new(move || {
        let source = resolve_default_pob2_runtime_source(&data_dir);
        Box::new(SubprocessPob2Adapter::new(SubprocessPob2Config::new(
            source,
        )))
    })
}

/// Owns all non-updater background workers (`LogTailer` + on-demand NeverSink
/// deploy worker + on-demand Maxroll URL import worker + lazy PoB2 worker controller)
/// so `release_background_workers()` and `restart_background_workers()` execute cleanly
/// in deterministic order.
pub struct BackgroundWorkers {
    tailer: Option<LogTailerWorker>,
    neversink: Option<NeverSinkDeployWorker>,
    maxroll: Option<MaxrollImportWorker>,
    pob2_factory: Option<Pob2AdapterFactory>,
    pob2: Option<Pob2WorkerController>,
    tail_poll_interval: Duration,
}

impl BackgroundWorkers {
    /// Spawns the read-only `LogTailer` (when `client_log_path` is set).
    /// Zero background network threads are spawned at startup.
    pub fn spawn(
        client_log_path: Option<PathBuf>,
        tail_poll_interval: Duration,
    ) -> (Self, Vec<LogEvent>, Vec<String>) {
        let (workers, seed_events, _end_offset, warnings) =
            Self::spawn_with_watermark(client_log_path, None, tail_poll_interval);
        (workers, seed_events, warnings)
    }

    /// Spawns `LogTailer` resuming from a persisted `watermark_offset` (so
    /// previously processed `Client.txt` lines are never replayed on restart)
    /// and returns the new complete-line byte offset alongside seed events.
    pub fn spawn_with_watermark(
        client_log_path: Option<PathBuf>,
        watermark_offset: Option<u64>,
        tail_poll_interval: Duration,
    ) -> (Self, Vec<LogEvent>, Option<u64>, Vec<String>) {
        let mut seed_events = Vec::new();
        let mut seed_end_offset = None;
        let mut warnings = Vec::new();

        let tailer = client_log_path.map(|path| {
            let (worker, events, end_offset, err) =
                LogTailerWorker::spawn_with_watermark(path, tail_poll_interval, watermark_offset);
            seed_events = events;
            seed_end_offset = end_offset;
            if let Some(msg) = err {
                warnings.push(format!("Client.txt seed warning: {msg}"));
            }
            worker
        });

        (
            Self {
                tailer,
                neversink: None,
                maxroll: None,
                pob2_factory: None,
                pob2: None,
                tail_poll_interval,
            },
            seed_events,
            seed_end_offset,
            warnings,
        )
    }

    pub fn default_poll_interval() -> Duration {
        DEFAULT_TAIL_POLL_INTERVAL
    }

    pub fn is_tailer_running(&self) -> bool {
        self.tailer
            .as_ref()
            .is_some_and(LogTailerWorker::is_running)
    }

    pub fn is_neversink_deploying(&self) -> bool {
        self.neversink.is_some()
    }

    pub fn has_pob2_factory(&self) -> bool {
        self.pob2_factory.is_some()
    }

    pub fn has_pob2_controller(&self) -> bool {
        self.pob2
            .as_ref()
            .is_some_and(Pob2WorkerController::is_running)
    }

    /// Registers a [`Pob2AdapterFactory`] and spawns a lazy [`Pob2WorkerController`]
    /// (zero runtime extraction or `pob2-worker.exe` spawn occurs until `request_pob2_eval`).
    pub fn set_pob2_factory(&mut self, factory: Pob2AdapterFactory) {
        if let Some(mut prev) = self.pob2.take() {
            prev.release();
        }
        let ctrl = Pob2WorkerController::spawn(factory());
        self.pob2_factory = Some(factory);
        self.pob2 = Some(ctrl);
    }

    /// Enqueues a latest-wins PoB2 swap evaluation on the background controller.
    pub fn request_pob2_eval(&mut self, req: SwapEvalRequest, ctx: egui::Context) -> Option<u64> {
        if self.pob2.is_none()
            && let Some(factory) = self.pob2_factory.as_ref()
        {
            self.pob2 = Some(Pob2WorkerController::spawn(factory()));
        }
        let ctrl = self.pob2.as_mut()?;
        Some(ctrl.request_eval(req, Some(Arc::new(move || ctx.request_repaint()))))
    }

    /// Drains ALL completed and superseded PoB2 evaluation outcomes in FIFO order (`B1`).
    pub fn poll_pob2_outcomes(&mut self) -> Vec<Pob2EvalOutcome> {
        self.pob2
            .as_mut()
            .map(Pob2WorkerController::poll_results)
            .unwrap_or_default()
    }

    /// Polls the latest completed PoB2 evaluation outcome (non-blocking).
    pub fn poll_pob2_eval(&mut self) -> Option<Pob2EvalOutcome> {
        self.pob2.as_mut()?.poll_latest()
    }

    pub fn tailer_path(&self) -> Option<&PathBuf> {
        self.tailer.as_ref().map(LogTailerWorker::path)
    }

    pub fn poll_log_event(&self) -> Option<LogEvent> {
        self.tailer.as_ref()?.try_recv()
    }

    pub fn poll_tailer_event(&self) -> Option<TailerEvent> {
        self.tailer.as_ref()?.try_recv_with_offset()
    }

    /// Spawns a strictly user-initiated one-shot thread to fetch, validate, and
    /// atomically deploy the requested official NeverSink PoE 2 filter preset.
    pub fn start_neversink_deploy(
        &mut self,
        ctx: egui::Context,
        strictness: NeverSinkStrictness,
        data_dir: PathBuf,
        poe2_user_dir: PathBuf,
    ) -> Result<(), String> {
        if self.neversink.is_some() {
            return Err("A NeverSink filter deploy is already in progress.".to_string());
        }
        let (tx, rx) = mpsc::channel();
        let handle = std::thread::Builder::new()
            .name("nem-neversink-deploy".into())
            .spawn(move || {
                let res = deploy_neversink_filter(strictness, &data_dir, &poe2_user_dir);
                let _ = tx.send(res);
                ctx.request_repaint();
            })
            .map_err(|e| format!("Could not spawn NeverSink deploy thread: {e}"))?;
        self.neversink = Some(NeverSinkDeployWorker {
            rx,
            handle: Some(handle),
        });
        Ok(())
    }

    /// Polls the on-demand NeverSink deploy worker and joins it once complete.
    pub fn poll_neversink_deploy(
        &mut self,
    ) -> Option<Result<NeverSinkDeployReceipt, NeverSinkError>> {
        let result = match self.neversink.as_ref()?.rx.try_recv() {
            Ok(res) => Some(res),
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Err(NeverSinkError::Network(
                "NeverSink deploy worker exited unexpectedly".to_string(),
            ))),
        };
        if let Some(worker) = self.neversink.take() {
            worker.shutdown();
        }
        result
    }

    pub fn is_maxroll_importing(&self) -> bool {
        self.maxroll.is_some()
    }

    /// Spawns a strictly user-initiated one-shot thread to fetch, cache, and
    /// parse a Maxroll PoE 2 Planner or Build Guide URL.
    pub fn start_maxroll_import(
        &mut self,
        ctx: egui::Context,
        raw_url: String,
        data_dir: PathBuf,
    ) -> Result<(), String> {
        if self.maxroll.is_some() {
            return Err("A Maxroll URL import is already in progress.".to_string());
        }
        let (tx, rx) = mpsc::channel();
        let handle = std::thread::Builder::new()
            .name("nem-maxroll-import".into())
            .spawn(move || {
                let res = import_maxroll_url(&raw_url, &data_dir);
                let _ = tx.send(res);
                ctx.request_repaint();
            })
            .map_err(|e| format!("Could not spawn Maxroll import thread: {e}"))?;
        self.maxroll = Some(MaxrollImportWorker {
            rx,
            handle: Some(handle),
        });
        Ok(())
    }

    /// Polls the on-demand Maxroll URL import worker and joins it once complete.
    pub fn poll_maxroll_import(&mut self) -> Option<Result<MaxrollImportReceipt, MaxrollError>> {
        let result = match self.maxroll.as_ref()?.rx.try_recv() {
            Ok(res) => Some(res),
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Err(MaxrollError::Network(
                "Maxroll import worker exited unexpectedly".to_string(),
            ))),
        };
        if let Some(worker) = self.maxroll.take() {
            worker.shutdown();
        }
        result
    }

    /// Updates `Client.txt` path and restarts only the read-only `LogTailer`.
    pub fn restart_tailer(&mut self, new_path: Option<PathBuf>) -> (Vec<LogEvent>, Option<String>) {
        let (events, _end_offset, err) = self.restart_tailer_with_offset(new_path);
        (events, err)
    }

    /// Updates `Client.txt` path, restarts only the read-only `LogTailer`, and
    /// returns the exact seeded complete-line byte offset.
    pub fn restart_tailer_with_offset(
        &mut self,
        new_path: Option<PathBuf>,
    ) -> (Vec<LogEvent>, Option<u64>, Option<String>) {
        if let Some(prev) = self.tailer.take() {
            prev.shutdown();
        }
        match new_path {
            Some(path) => {
                let (worker, seed_events, end_offset, err) =
                    LogTailerWorker::spawn_with_watermark(path, self.tail_poll_interval, None);
                self.tailer = Some(worker);
                (seed_events, end_offset, err)
            }
            None => (Vec::new(), None, None),
        }
    }

    /// Stops and joins `LogTailer`, any in-flight NeverSink/Maxroll threads, and the
    /// PoB2 worker controller (`<100 ms` abort via `kill_now()`) strictly before Option A1
    /// binary swap (`F5`).
    pub fn release_all(&mut self) {
        if let Some(mut pob2) = self.pob2.take() {
            pob2.release();
        }
        if let Some(tailer) = self.tailer.take() {
            tailer.shutdown();
        }
        if let Some(ns) = self.neversink.take() {
            ns.shutdown();
        }
        if let Some(mr) = self.maxroll.take() {
            mr.shutdown();
        }
    }

    /// Restarts `LogTailer` (when a path is configured) and recreates the PoB2
    /// worker controller from `pob2_factory` after a rolled-back update swap/spawn failure (`F5`).
    pub fn restart_all(&mut self, client_log_path: Option<PathBuf>) -> Vec<String> {
        self.restart_all_with_watermark(client_log_path, None)
    }

    /// Restarts `LogTailer` resuming from `watermark_offset` and recreates the PoB2
    /// worker controller from `pob2_factory` after a rolled-back update swap/spawn failure (`F5`).
    pub fn restart_all_with_watermark(
        &mut self,
        client_log_path: Option<PathBuf>,
        watermark_offset: Option<u64>,
    ) -> Vec<String> {
        self.release_all();
        let mut warnings = Vec::new();
        if let Some(path) = client_log_path {
            let (worker, _seed, _off, err) = LogTailerWorker::spawn_with_watermark(
                path,
                self.tail_poll_interval,
                watermark_offset,
            );
            self.tailer = Some(worker);
            if let Some(msg) = err {
                warnings.push(format!("Client.txt restart warning: {msg}"));
            }
        }
        if let Some(factory) = self.pob2_factory.as_ref() {
            self.pob2 = Some(Pob2WorkerController::spawn(factory()));
        }
        warnings
    }
}

impl Drop for BackgroundWorkers {
    fn drop(&mut self) {
        self.release_all();
    }
}
