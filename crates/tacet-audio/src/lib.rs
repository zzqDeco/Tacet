//! Lock-free real-time acoustic piano / SoundFont audio engine, MIDI bridge, and playback clock.

pub mod engine;
pub mod midi;
pub mod scheduler;
pub mod synth;

/// Default synthesis sample rate fallback for headless environments.
pub const DEFAULT_SAMPLE_RATE: u32 = 44_100;

pub use engine::{AudioEngine, PlaybackSnapshot};
pub use midi::MidiInputBridge;
pub use scheduler::{compile_score_timeline, CompiledTimeline, ScheduledMidiEvent};
pub use synth::{ActiveSynth, BuiltinPianoSynth};

#[cfg(test)]
mod tests {
    use std::thread;
    use std::time::Duration;

    use super::*;
    use tacet_ir::ScoreDocument;

    #[test]
    fn builtin_piano_synth_generates_bounded_audible_pcm_and_decays() {
        let mut synth = BuiltinPianoSynth::new(44_100);
        synth.note_on(60, 100, 0.25);

        let mut left = vec![0.0f32; 1024];
        let mut right = vec![0.0f32; 1024];
        synth.render(&mut left, &mut right);

        let peak = left
            .iter()
            .chain(&right)
            .fold(0.0f32, |acc, &s| acc.max(s.abs()));
        assert!(
            peak > 0.05 && peak <= 1.0,
            "unexpected peak amplitude: {peak}"
        );

        // Render past auto-release window and ensure silence returns.
        for _ in 0..30 {
            synth.render(&mut left, &mut right);
        }
        let tail_peak = left
            .iter()
            .chain(&right)
            .fold(0.0f32, |acc, &s| acc.max(s.abs()));
        assert!(
            tail_peak < 1e-4,
            "expected decay to silence, got {tail_peak}"
        );
    }

    #[test]
    fn timeline_compiler_merges_ties_and_spans_both_grand_staff_parts() {
        let autumn = ScoreDocument::sample_autumn_leaves_etude();
        let tl = compile_score_timeline(&autumn, 0);
        assert_eq!(tl.total_beats, 32.0);
        assert!(tl.events.len() > 20);

        // Two-part Minuet has simultaneous Treble + Bass events starting at beat 0.
        let minuet = ScoreDocument::sample_minuet_two_part();
        let tl_m = compile_score_timeline(&minuet, 0);
        let beat0_count = tl_m
            .events
            .iter()
            .filter(|e| e.start_beat.abs() < 1e-6)
            .count();
        assert_eq!(beat0_count, 2);
    }

    #[test]
    fn headless_audio_engine_advances_atomic_playback_clock() {
        let engine = AudioEngine::new_headless();
        let doc = ScoreDocument::sample_ode_to_joy();
        engine.play_score(&doc, 0);
        thread::sleep(Duration::from_millis(80));
        let snap = engine.playback_snapshot();
        assert!(snap.is_playing);
        assert!(snap.current_quarter_beat > 0.02);

        engine.stop();
        thread::sleep(Duration::from_millis(40));
        assert!(!engine.playback_snapshot().is_playing);
    }
}
