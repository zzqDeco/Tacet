//! Lock-free real-time acoustic piano / SoundFont audio engine, MIDI bridge, and playback clock.

pub mod engine;
pub mod midi;
pub mod scheduler;
pub mod synth;
pub mod wav;

/// Default synthesis sample rate fallback for headless environments.
pub const DEFAULT_SAMPLE_RATE: u32 = 44_100;

pub use engine::{AudioEngine, PlaybackSnapshot};
pub use midi::MidiInputBridge;
pub use scheduler::{
    compile_score_timeline, expand_playback_measure_order, CompiledTimeline, ScheduledMidiEvent,
    TimelineSegment,
};
pub use synth::{ActiveSynth, BuiltinPianoSynth};
pub use wav::render_score_to_wav;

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

    #[test]
    fn offline_wav_renderer_and_repeat_expansion_work() {
        let mut doc = ScoreDocument::sample_ode_to_joy();
        doc.parts[0].measures[0].repeat.start = true;
        doc.parts[0].measures[1].repeat.end = true;
        let order = expand_playback_measure_order(&doc, 0);
        assert_eq!(order, vec![0, 1, 0, 1, 2, 3, 4, 5, 6, 7]);

        let wav = render_score_to_wav(&doc, None, 22_050, true).expect("render wav");
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert!(wav.len() > 20_000);
    }

    #[test]
    fn mid_score_tempo_and_compound_meter_metronome_work() {
        use std::sync::atomic::Ordering;
        use std::sync::Arc;
        use tacet_ir::{
            DiatonicStep, EventKind, KeySignature, MeasureAttributes, NoteData, Pitch,
            ScoreMetadata, TimeSignature, TimedEvent,
        };

        // 2 bars of 6/8: bar 0 at 60 BPM, bar 1 at 120 BPM.
        let mut doc = ScoreDocument::new(ScoreMetadata {
            title: "Tempo & 6/8".to_owned(),
            composer: String::new(),
            initial_key: KeySignature::new(0),
            initial_time: TimeSignature::new(6, 8),
            initial_tempo_bpm: 60,
        });
        doc.add_part("p1", "Lead", tacet_ir::Clef::Treble);
        doc.alloc_measure(0);
        doc.alloc_measure(0);
        doc.parts[0].measures[1].attributes_change = Some(MeasureAttributes {
            tempo_bpm: Some(120),
            ..Default::default()
        });
        for m in 0..2 {
            doc.push_event(
                0,
                m,
                0,
                TimedEvent {
                    duration: num_rational::Ratio::new(3, 8),
                    dots: 1,
                    kind: EventKind::Note(NoteData::new(Pitch::new(DiatonicStep::C, 0, 4))),
                    articulations: Default::default(),
                    dynamic: None,
                    tie_to_next: false,
                    slur: Default::default(),
                },
            );
            doc.push_event(
                0,
                m,
                0,
                TimedEvent {
                    duration: num_rational::Ratio::new(3, 8),
                    dots: 1,
                    kind: EventKind::Note(NoteData::new(Pitch::new(DiatonicStep::G, 0, 4))),
                    articulations: Default::default(),
                    dynamic: None,
                    tie_to_next: false,
                    slur: Default::default(),
                },
            );
        }

        let tl = compile_score_timeline(&doc, 0);
        assert_eq!(tl.segments.len(), 2);
        assert!((tl.segments[0].bpm - 60.0).abs() < 1e-6);
        assert!((tl.segments[1].bpm - 120.0).abs() < 1e-6);
        assert!((tl.segments[0].beat_unit_quarters - 1.5).abs() < 1e-6);

        let clock = Arc::new(engine::SharedClock::default());
        clock.metronome.store(true, Ordering::Relaxed);
        let mut kernel = engine::AudioKernel::new(22_050, clock.clone());
        kernel.start_timeline(tl);
        let mut rendered_samples = 0usize;
        for _ in 0..200 {
            kernel.render_block(1024);
            rendered_samples += 1024;
            if !clock.snapshot().is_playing {
                break;
            }
        }
        let rendered_sec = rendered_samples as f64 / 22_050.0;
        // Bar 0 (6/8 at 60 BPM = 3.0s) + Bar 1 (6/8 at 120 BPM = 1.5s) + brief tail (~0.08s) < 5.0s.
        assert!(
            rendered_sec > 4.2 && rendered_sec < 5.2,
            "expected mid-score BPM change to finish near ~4.6s, got {rendered_sec:.2}s"
        );
        // In 6/8, each bar has 2 dotted-quarter clicks: [downbeat, upbeat].
        assert_eq!(kernel.click_events.len(), 4);
        assert!(kernel.click_events[0].1);
        assert!(!kernel.click_events[1].1);
        assert!(kernel.click_events[2].1);
        assert!(!kernel.click_events[3].1);
        assert!((kernel.click_events[2].0 - 3.0).abs() < 0.05);
    }

    #[test]
    fn full_and_partial_chord_ties_do_not_retrigger_on_playback() {
        use tacet_ir::{
            DiatonicStep, EventKind, KeySignature, NoteData, Pitch, ScoreMetadata, TimeSignature,
            TimedEvent,
        };

        let mut doc = ScoreDocument::new(ScoreMetadata {
            title: "Chord Ties".to_owned(),
            composer: String::new(),
            initial_key: KeySignature::new(0),
            initial_time: TimeSignature::new(4, 4),
            initial_tempo_bpm: 100,
        });
        doc.add_part("p1", "Piano", tacet_ir::Clef::Treble);
        doc.alloc_measure(0);
        doc.alloc_measure(0);
        let c4 = Pitch::new(DiatonicStep::C, 0, 4);
        let e4 = Pitch::new(DiatonicStep::E, 0, 4);
        let g4 = Pitch::new(DiatonicStep::G, 0, 4);

        // Bar 0: C-E-G whole chord with C4 and G4 tied, E4 NOT tied (partial inner-voice tie).
        doc.push_event(
            0,
            0,
            0,
            TimedEvent {
                duration: num_rational::Ratio::new(1, 1),
                dots: 0,
                kind: EventKind::Chord(vec![
                    NoteData::with_tie(c4, true),
                    NoteData::with_tie(e4, false),
                    NoteData::with_tie(g4, true),
                ]),
                articulations: Default::default(),
                dynamic: None,
                tie_to_next: true,
                slur: Default::default(),
            },
        );
        // Bar 1: Same C-E-G chord. C4 and G4 sustain; only E4 re-triggers!
        doc.push_event(
            0,
            1,
            0,
            TimedEvent {
                duration: num_rational::Ratio::new(1, 1),
                dots: 0,
                kind: EventKind::Chord(vec![
                    NoteData::new(c4),
                    NoteData::new(e4),
                    NoteData::new(g4),
                ]),
                articulations: Default::default(),
                dynamic: None,
                tie_to_next: false,
                slur: Default::default(),
            },
        );

        let tl = compile_score_timeline(&doc, 0);
        assert_eq!(
            tl.events.len(),
            4,
            "expected 3 notes on bar 0 + only untied E4 on bar 1"
        );
        let c4_ev = tl.events.iter().find(|e| e.midi == 60).unwrap();
        let g4_ev = tl.events.iter().find(|e| e.midi == 67).unwrap();
        assert!(c4_ev.duration_beats > 7.5, "C4 should sustain 2 full bars");
        assert!(g4_ev.duration_beats > 7.5, "G4 should sustain 2 full bars");
    }
}
