//! Bundled pure-Rust PCM16 WAV alert chimes and safe local `nem_*.wav|mp3`
//! attachment loader for `SoundMode::ChimesPlusWav` (`F6`).

use std::f32::consts::TAU;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use crate::writer::is_owned_sound_filename;
use crate::{FilterIoError, FilterMode, SoundAttachment};

/// Maximum allowed size of a single user-picked custom sound attachment (`2 MiB`).
pub const MAX_CUSTOM_SOUND_BYTES: usize = 2 * 1024 * 1024;

/// App-owned WAV filename for Co-Op Slot 1 Daggers.
pub const COOP_SLOT1_WAV: &str = "nem_coop_slot1_dagger.wav";
/// App-owned WAV filename for Co-Op Slot 2 Crossbows / Sceptres & Foci.
pub const COOP_SLOT2_WAV: &str = "nem_coop_slot2_ranged.wav";
/// App-owned WAV filename for Solo Bows & Quivers.
pub const SOLO_BOW_WAV: &str = "nem_solo_bow.wav";

const SAMPLE_RATE_HZ: u32 = 22_050;

/// Synthesizes a compact, valid 16-bit mono PCM RIFF/WAVE harmonic alert chime.
#[must_use]
pub fn synthesize_chime_wav(freq_a_hz: f32, freq_b_hz: f32, duration_ms: u16) -> Vec<u8> {
    let num_samples = ((SAMPLE_RATE_HZ as usize) * (duration_ms.max(40) as usize)) / 1000;
    let data_bytes_len = (num_samples * 2) as u32;
    let riff_chunk_size = 36u32.saturating_add(data_bytes_len);
    let byte_rate = SAMPLE_RATE_HZ * 2;

    let mut out = Vec::with_capacity(44 + num_samples * 2);
    // RIFF header
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_chunk_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    // fmt chunk (PCM = 1, mono = 1, 16 bits/sample)
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&SAMPLE_RATE_HZ.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    // data chunk
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes_len.to_le_bytes());

    let attack_samples = (SAMPLE_RATE_HZ as usize / 200).max(1); // ~5 ms attack
    let total_secs = (num_samples as f32) / (SAMPLE_RATE_HZ as f32);

    for i in 0..num_samples {
        let t = (i as f32) / (SAMPLE_RATE_HZ as f32);
        let attack = if i < attack_samples {
            (i as f32) / (attack_samples as f32)
        } else {
            1.0
        };
        let decay = (-4.5 * (t / total_secs.max(0.01))).exp();
        let envelope = attack * decay;
        let wave = 0.55 * (TAU * freq_a_hz * t).sin() + 0.35 * (TAU * freq_b_hz * t).sin();
        let sample = (wave * envelope * 22_000.0).clamp(-32_767.0, 32_767.0) as i16;
        out.extend_from_slice(&sample.to_le_bytes());
    }

    out
}

/// Returns the bundled deterministic PCM16 WAV attachments referenced by the
/// active [`FilterMode`]'s `CustomAlertSoundOptional` directives.
#[must_use]
pub fn bundled_wav_attachments(mode: FilterMode) -> Vec<SoundAttachment> {
    match mode {
        FilterMode::CoOp => vec![
            SoundAttachment::new(COOP_SLOT1_WAV, synthesize_chime_wav(880.0, 1320.0, 180)),
            SoundAttachment::new(COOP_SLOT2_WAV, synthesize_chime_wav(660.0, 990.0, 180)),
        ],
        FilterMode::Solo => vec![SoundAttachment::new(
            SOLO_BOW_WAV,
            synthesize_chime_wav(740.0, 1110.0, 180),
        )],
    }
}

/// Loads a user-picked local `.wav`/`.mp3` file strictly read-only into an
/// app-owned [`SoundAttachment`] (`^nem_[A-Za-z0-9_-]+\.(wav|mp3)$`, `<= 2 MiB`).
pub fn load_custom_sound_attachment(
    target_filename: &str,
    path: &Path,
) -> Result<SoundAttachment, FilterIoError> {
    if !is_owned_sound_filename(target_filename) {
        return Err(FilterIoError::UnownedSoundFilename(
            target_filename.to_owned(),
        ));
    }
    let file = File::open(path).map_err(|source| FilterIoError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let mut bytes = Vec::new();
    let limit = (MAX_CUSTOM_SOUND_BYTES as u64) + 1;
    file.take(limit)
        .read_to_end(&mut bytes)
        .map_err(|source| FilterIoError::Io {
            path: path.to_path_buf(),
            source,
        })?;
    if bytes.is_empty() {
        return Err(FilterIoError::Io {
            path: path.to_path_buf(),
            source: std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "custom sound file is empty",
            ),
        });
    }
    if bytes.len() > MAX_CUSTOM_SOUND_BYTES {
        return Err(FilterIoError::BaseFilterTooLarge {
            actual: bytes.len(),
            max: MAX_CUSTOM_SOUND_BYTES,
        });
    }
    Ok(SoundAttachment::new(target_filename, bytes))
}
