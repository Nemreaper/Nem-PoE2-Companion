//! Self-update ZIP compatibility gate (`F1`, Ticket 09).
//!
//! Invoked in CI and local release verification against the packaged Windows x64
//! release ZIP via:
//! `RELEASE_ZIP_PATH=<path> cargo test --locked -p nem-poe2-window --test release_zip_gate -- --ignored --nocapture`

use std::fs::{self, File};
use std::io::copy;
use std::path::PathBuf;

use nem_poe2_window::self_update::{
    MAX_ARCHIVE_BYTES, MAX_DECOMPRESSED_BYTES, MAX_ZIP_ENTRIES, validate_pe_file,
    validate_zip_archive,
};

#[test]
#[ignore = "requires packaged release ZIP via RELEASE_ZIP_PATH (run with -- --ignored)"]
fn release_zip_passes_v05x_self_update_contract() {
    let zip_path = PathBuf::from(
        std::env::var("RELEASE_ZIP_PATH")
            .expect("RELEASE_ZIP_PATH must point to the packaged Windows x64 release ZIP"),
    );
    let zip_bytes = fs::metadata(&zip_path)
        .unwrap_or_else(|e| panic!("failed stating '{}': {e}", zip_path.display()))
        .len();
    assert!(
        zip_bytes <= MAX_ARCHIVE_BYTES,
        "release ZIP ({zip_bytes} B) exceeds MAX_ARCHIVE_BYTES ({MAX_ARCHIVE_BYTES} B)"
    );

    let summary = validate_zip_archive(&zip_path).expect("self_update::validate_zip_archive");
    assert!(
        summary.entry_names.len() <= MAX_ZIP_ENTRIES,
        "entry count {} exceeds MAX_ZIP_ENTRIES ({MAX_ZIP_ENTRIES})",
        summary.entry_names.len()
    );
    assert!(
        summary.total_actual_bytes <= MAX_DECOMPRESSED_BYTES,
        "decompressed bytes {} exceeds MAX_DECOMPRESSED_BYTES ({MAX_DECOMPRESSED_BYTES})",
        summary.total_actual_bytes
    );

    assert!(
        summary
            .entry_names
            .iter()
            .any(|n| n == "NemPoE2Companion.exe"),
        "release ZIP missing top-level NemPoE2Companion.exe: {:?}",
        summary.entry_names
    );
    assert!(
        summary
            .entry_names
            .iter()
            .all(|n| !n.to_ascii_lowercase().contains("pob2-runtime")),
        "release ZIP MUST NOT contain loose pob2-runtime entries (breaks v0.5.x self-update): {:?}",
        summary.entry_names
    );

    // Verify extracted NemPoE2Companion.exe passes self_update::validate_pe_file.
    let tmp = tempfile::tempdir().expect("tempdir");
    let extracted_exe = tmp.path().join("NemPoE2Companion.exe");
    {
        let fh = File::open(&zip_path).expect("open zip");
        let mut archive = zip::ZipArchive::new(fh).expect("zip archive");
        let mut entry = archive
            .by_name("NemPoE2Companion.exe")
            .expect("NemPoE2Companion.exe entry");
        let mut out = File::create(&extracted_exe).expect("create temp exe");
        copy(&mut entry, &mut out).expect("extract exe");
    }
    validate_pe_file(&extracted_exe).expect("extracted NemPoE2Companion.exe must be valid PE");
    let exe_bytes = fs::metadata(&extracted_exe).expect("stat exe").len();

    eprintln!(
        "SELF-UPDATE ZIP GATE PASS: entries={} (<= {}), zip_bytes={} ({:.2} MB <= 64 MiB), decompressed_bytes={} ({:.2} MB <= 128 MiB), exe_bytes={} ({:.2} MB)",
        summary.entry_names.len(),
        MAX_ZIP_ENTRIES,
        zip_bytes,
        zip_bytes as f64 / (1024.0 * 1024.0),
        summary.total_actual_bytes,
        summary.total_actual_bytes as f64 / (1024.0 * 1024.0),
        exe_bytes,
        exe_bytes as f64 / (1024.0 * 1024.0),
    );
}
