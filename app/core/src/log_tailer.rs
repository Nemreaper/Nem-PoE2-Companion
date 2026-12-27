use std::fs::OpenOptions;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::log_parser::{LogEvent, parse_client_log_line};

/// Maximum trailing bytes read during silent startup seeding (`256 KiB`).
pub const MAX_SEED_TAIL_BYTES: u64 = 256 * 1024;

/// Default poll cadence for the read-only `Client.txt` tailer thread.
pub const DEFAULT_TAIL_POLL_INTERVAL: Duration = Duration::from_millis(100);

/// Parsed `Client.txt` log event paired with the exact byte offset immediately
/// after that line's terminating `\n`, enabling strictly consume-time watermark
/// persistence (`F1`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TailerEvent {
    pub event: LogEvent,
    pub end_offset: u64,
}

/// Read-only incremental `Client.txt` tailer.
///
/// Never opens `Client.txt` with write permissions; handles missing files at
/// startup, partial trailing lines, non-UTF-8 bytes (lossy), log
/// rotation/truncation, and clean shutdown on `stop`.
pub struct LogTailer;

impl LogTailer {
    /// Silently reads up to the trailing `256 KiB` of `path` (strictly
    /// read-only) and returns parsed [`LogEvent`]s plus the end byte offset so
    /// the live tailer can continue from EOF without replaying history.
    ///
    /// If `path` does not exist yet, returns `Ok((Vec::new(), 0))`.
    pub fn seed_from_tail(path: &Path) -> io::Result<(Vec<LogEvent>, u64)> {
        Self::seed_from_watermark(path, None)
    }

    /// Reads only complete newline-terminated lines AFTER `watermark_offset`
    /// (capped at the trailing `256 KiB` of `path`), preventing already-processed
    /// passive events from replaying across restarts (`F1`).
    ///
    /// Any incomplete trailing line without `\n` is strictly excluded from
    /// seeding so it will be read exactly once on live tail or restart once
    /// completed. If `watermark_offset` is `Some(wm)` and `wm == file_len`,
    /// returns `Ok((Vec::new(), file_len))` immediately with zero replay. If
    /// the file was truncated/rotated (`wm > file_len`), falls back to the
    /// trailing `256 KiB`.
    pub fn seed_from_watermark(
        path: &Path,
        watermark_offset: Option<u64>,
    ) -> io::Result<(Vec<LogEvent>, u64)> {
        let mut file = match OpenOptions::new().read(true).open(path) {
            Ok(f) => f,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                return Ok((Vec::new(), 0));
            }
            Err(err) => return Err(err),
        };

        let len = file.metadata()?.len();
        let tail_floor = len.saturating_sub(MAX_SEED_TAIL_BYTES);
        let (start_offset, aligned_at_watermark) = match watermark_offset {
            Some(wm) if wm == len => return Ok((Vec::new(), len)),
            Some(wm) if wm < len => {
                if wm >= tail_floor {
                    (wm, true)
                } else {
                    (tail_floor, false)
                }
            }
            _ => (tail_floor, false),
        };

        file.seek(SeekFrom::Start(start_offset))?;

        let mut buf = Vec::with_capacity((len - start_offset) as usize);
        file.read_to_end(&mut buf)?;

        // Truncate strictly at the last complete `\n` BEFORE parsing lines so
        // an incomplete trailing line without `\n` is never emitted during
        // seeding and then replayed when completed on live tail or restart.
        let Some(last_nl) = buf.iter().rposition(|&b| b == b'\n') else {
            return Ok((Vec::new(), start_offset));
        };
        let complete_buf = &buf[..last_nl];
        let complete_end = start_offset + (last_nl as u64) + 1;

        // Drop a leading partial line ONLY when we started mid-file without a
        // known newline-aligned watermark.
        let slice = if start_offset > 0 && !aligned_at_watermark {
            match complete_buf.iter().position(|&b| b == b'\n') {
                Some(idx) => &complete_buf[idx + 1..],
                None => &[],
            }
        } else {
            complete_buf
        };

        let mut events = Vec::new();
        for raw_line in slice.split(|&b| b == b'\n') {
            if raw_line.is_empty() {
                continue;
            }
            let decoded = String::from_utf8_lossy(raw_line);
            if let Some(ev) = parse_client_log_line(&decoded) {
                events.push(ev);
            }
        }

        Ok((events, complete_end))
    }

    /// Spawns a read-only background tailer starting at current EOF (if the
    /// file exists) or offset `0` (if the file is missing at startup), so
    /// historical lines never fire live alerts.
    pub fn spawn(
        path: PathBuf,
        tx: mpsc::Sender<LogEvent>,
        stop: Arc<AtomicBool>,
    ) -> JoinHandle<()> {
        let initial_offset = OpenOptions::new()
            .read(true)
            .open(&path)
            .and_then(|f| f.metadata())
            .map(|m| m.len())
            .unwrap_or(0);
        Self::spawn_with_options(path, initial_offset, DEFAULT_TAIL_POLL_INTERVAL, tx, stop)
    }

    /// Spawns a read-only background tailer starting from an explicit byte
    /// offset (for example the offset returned by [`LogTailer::seed_from_tail`])
    /// and a custom poll interval (useful for fast deterministic tests).
    pub fn spawn_with_options(
        path: PathBuf,
        initial_offset: u64,
        poll_interval: Duration,
        tx: mpsc::Sender<LogEvent>,
        stop: Arc<AtomicBool>,
    ) -> JoinHandle<()> {
        thread::Builder::new()
            .name("nem-log-tailer".to_string())
            .spawn(move || {
                tail_loop(&path, initial_offset, poll_interval, &stop, |te| {
                    tx.send(te.event).is_ok()
                });
            })
            .expect("spawn nem-log-tailer thread")
    }

    /// Spawns a read-only background tailer delivering each parsed event paired
    /// with its exact post-newline byte offset (`TailerEvent`) so consumers
    /// advance their persisted watermark strictly upon consumption (`F1`).
    pub fn spawn_with_offsets(
        path: PathBuf,
        initial_offset: u64,
        poll_interval: Duration,
        tx: mpsc::Sender<TailerEvent>,
        stop: Arc<AtomicBool>,
    ) -> JoinHandle<()> {
        thread::Builder::new()
            .name("nem-log-tailer".to_string())
            .spawn(move || {
                tail_loop(&path, initial_offset, poll_interval, &stop, |te| {
                    tx.send(te).is_ok()
                });
            })
            .expect("spawn nem-log-tailer thread")
    }
}

fn tail_loop<F>(
    path: &Path,
    initial_offset: u64,
    poll_interval: Duration,
    stop: &Arc<AtomicBool>,
    mut emit: F,
) where
    F: FnMut(TailerEvent) -> bool,
{
    let mut offset = initial_offset;
    let mut complete_offset = initial_offset;
    let mut pending_bytes: Vec<u8> = Vec::new();
    let mut read_buf = [0u8; 8192];

    while !stop.load(Ordering::Acquire) {
        match OpenOptions::new().read(true).open(path) {
            Ok(mut file) => {
                if let Ok(meta) = file.metadata() {
                    let len = meta.len();
                    if len < offset {
                        // Log truncated or rotated: reset to start of file.
                        offset = 0;
                        complete_offset = 0;
                        pending_bytes.clear();
                    }

                    if len > offset && file.seek(SeekFrom::Start(offset)).is_ok() {
                        loop {
                            match file.read(&mut read_buf) {
                                Ok(0) => break,
                                Ok(n) => {
                                    offset += n as u64;
                                    pending_bytes.extend_from_slice(&read_buf[..n]);
                                    if !drain_complete_lines(
                                        &mut pending_bytes,
                                        &mut complete_offset,
                                        &mut emit,
                                    ) {
                                        return;
                                    }
                                }
                                Err(_) => break,
                            }
                        }
                    }
                }
            }
            Err(_) => {
                // Missing or temporarily unavailable file: tolerate and retry.
            }
        }

        thread::sleep(poll_interval);
    }
}

/// Extracts all newline-terminated lines from `pending_bytes`, leaving any
/// incomplete trailing bytes buffered until `\n` arrives. Emits each parsed
/// event paired with the exact byte offset immediately after that line's `\n`.
/// Returns `false` if the consumer channel has closed.
fn drain_complete_lines<F>(
    pending_bytes: &mut Vec<u8>,
    complete_offset: &mut u64,
    emit: &mut F,
) -> bool
where
    F: FnMut(TailerEvent) -> bool,
{
    let mut start = 0usize;
    while let Some(rel_nl) = pending_bytes[start..].iter().position(|&b| b == b'\n') {
        let line_end = start + rel_nl;
        let line_len = (line_end + 1 - start) as u64;
        *complete_offset += line_len;
        let raw_line = &pending_bytes[start..line_end];
        let decoded = String::from_utf8_lossy(raw_line);
        if let Some(event) = parse_client_log_line(&decoded)
            && !emit(TailerEvent {
                event,
                end_offset: *complete_offset,
            })
        {
            return false;
        }
        start = line_end + 1;
    }

    if start > 0 {
        pending_bytes.drain(..start);
    }
    true
}
