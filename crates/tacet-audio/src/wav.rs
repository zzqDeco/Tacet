//! Offline 16-bit stereo PCM RIFF/WAVE score renderer using the exact same synth kernel
//! (supporting both the built-in piano and any out-of-process `TSP v1` external synth adapter).

use std::sync::atomic::Ordering;
use std::sync::Arc;

use tacet_ir::ScoreDocument;

use crate::engine::{AudioKernel, SharedClock};
use crate::scheduler::compile_score_timeline;
use crate::synth::{ActiveSynth, ExternalSynthSpec};

/// Renders `doc` offline into a valid 16-bit stereo PCM `.wav` buffer.
pub fn render_score_to_wav(
    doc: &ScoreDocument,
    external_synth: Option<&ExternalSynthSpec>,
    sample_rate: u32,
    include_metronome: bool,
) -> anyhow::Result<Vec<u8>> {
    render_score_to_wav_with_env(doc, external_synth, &[], sample_rate, include_metronome)
}

/// Same as [`render_score_to_wav`], passing optional environment variables to an external adapter.
pub fn render_score_to_wav_with_env(
    doc: &ScoreDocument,
    external_synth: Option<&ExternalSynthSpec>,
    extra_env: &[(&str, &str)],
    sample_rate: u32,
    include_metronome: bool,
) -> anyhow::Result<Vec<u8>> {
    let sr = sample_rate.max(8_000);
    let clock = Arc::new(SharedClock::default());
    clock.metronome.store(include_metronome, Ordering::Relaxed);
    let mut kernel = AudioKernel::new(sr, clock.clone());
    if let Some(spec) = external_synth {
        kernel.synth = ActiveSynth::from_offline_external_with_env(spec, sr, extra_env)?;
    }
    let tl = compile_score_timeline(doc, 0);
    kernel.start_timeline(tl);

    let mut pcm: Vec<i16> = Vec::with_capacity((sr as usize) * 8);
    let block = 1024usize;
    let max_blocks = (sr as usize * 300) / block; // hard 5-minute safety cap
    for _ in 0..max_blocks {
        let (l, r) = kernel.render_block(block);
        for (&ls, &rs) in l.iter().zip(r.iter()) {
            pcm.push((ls.clamp(-1.0, 1.0) * i16::MAX as f32) as i16);
            pcm.push((rs.clamp(-1.0, 1.0) * i16::MAX as f32) as i16);
        }
        if !clock.snapshot().is_playing {
            break;
        }
    }
    // Render brief 0.5s release tail so final notes decay naturally.
    let tail_blocks = ((sr as usize) / 2) / block;
    for _ in 0..tail_blocks {
        let (l, r) = kernel.render_block(block);
        for (&ls, &rs) in l.iter().zip(r.iter()) {
            pcm.push((ls.clamp(-1.0, 1.0) * i16::MAX as f32) as i16);
            pcm.push((rs.clamp(-1.0, 1.0) * i16::MAX as f32) as i16);
        }
    }

    let data_bytes = (pcm.len() * 2) as u32;
    let byte_rate = sr * 2 * 2;
    let mut wav = Vec::with_capacity(44 + data_bytes as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes()); // PCM chunk size
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM format
    wav.extend_from_slice(&2u16.to_le_bytes()); // stereo
    wav.extend_from_slice(&sr.to_le_bytes());
    wav.extend_from_slice(&byte_rate.to_le_bytes());
    wav.extend_from_slice(&4u16.to_le_bytes()); // block align
    wav.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());
    for s in pcm {
        wav.extend_from_slice(&s.to_le_bytes());
    }
    Ok(wav)
}
