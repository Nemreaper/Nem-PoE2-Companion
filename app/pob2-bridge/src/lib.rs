//! Deep-module bridge to the bundled out-of-process Path of Building 2 (`1.0`)
//! calculation engine (`pob2-worker.exe`).
//!
//! All protocol, XML synthesis/alignment, atomic runtime extraction, and
//! controller orchestration are strictly zero-`unsafe`; Win32 Job Object
//! lifecycle (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`) is isolated solely inside
//! `windows_job.rs`.

pub mod adapter;
pub mod controller;
pub mod protocol;
pub mod runtime_extract;
mod windows_job;
pub mod xml_bridge;

pub use adapter::{
    DEFAULT_COLD_START_TIMEOUT, DEFAULT_IDLE_REAP_TIMEOUT, DEFAULT_SWAP_TIMEOUT,
    InMemoryFakePob2Adapter, Pob2AdapterFactory, Pob2EnginePort, SubprocessPob2Adapter,
    SubprocessPob2Config, WorkerKillHandle, WorkerLifecycleState,
};
pub use controller::{Pob2WorkerController, RepaintNotify};
pub use protocol::{
    Pob2DeltaReport, Pob2Error, Pob2EvalOutcome, Pob2EvalTarget, Pob2Fidelity, Pob2StatSnapshot,
    SwapEvalRequest, WorkerSwapRequest, equipped_slot_to_pob2_slot_name,
};
pub use runtime_extract::{
    EXTRACTION_CHUNK_BYTES, MAX_RUNTIME_EXTRACTED_BYTES, RuntimeExtractionHooks, RuntimeSource,
    ensure_runtime_ready, prune_stale_runtime_siblings, prune_stale_runtime_siblings_cancellable,
};
pub use xml_bridge::{
    BuiltPob2Xml, Pob2XmlInput, build_pob2_eval_xml, pob2_item_fingerprint,
    reconstruct_pob2_item_text, synthesize_pob2_xml,
};
