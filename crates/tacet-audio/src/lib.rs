//! Lock-free real-time acoustic piano / SoundFont audio engine, MIDI bridge, and playback clock.

pub mod engine;
pub mod midi;
pub mod recorder;
pub mod scheduler;
pub(crate) mod spsc;
pub mod synth;
pub mod wav;

/// Default synthesis sample rate fallback for headless environments.
pub const DEFAULT_SAMPLE_RATE: u32 = 44_100;

pub use engine::{AudioEngine, PlaybackSnapshot};
pub use midi::{MidiInputBridge, MidiOutputBridge};
pub use recorder::MidiRecorder;
pub use scheduler::{
    compile_score_timeline, expand_playback_measure_order, CompiledTimeline, ScheduledControlEvent,
    ScheduledMidiEvent, TimelineSegment,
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
                    ornaments: Default::default(),
                    grace_notes: Vec::new(),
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
                    ornaments: Default::default(),
                    grace_notes: Vec::new(),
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
                ornaments: Default::default(),
                grace_notes: Vec::new(),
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
                ornaments: Default::default(),
                grace_notes: Vec::new(),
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

    #[test]
    fn p1_hairpin_pedal_ornaments_grace_and_dc_ds_coda_work() {
        use tacet_ir::{
            DiatonicStep, EventKind, GraceNote, KeySignature, NavigationMark, NoteData,
            OrnamentSet, Pitch, ScoreMetadata, SpannerKind, TimeSignature, TimedEvent,
        };

        // 1. Hairpin crescendo ramps velocity upward, Pedal extends sustain, Ornament & Grace emit notes.
        let mut doc = ScoreDocument::new(ScoreMetadata {
            title: "P1 Audio".to_owned(),
            composer: String::new(),
            initial_key: KeySignature::new(0),
            initial_time: TimeSignature::new(4, 4),
            initial_tempo_bpm: 120,
        });
        doc.add_part("p1", "Piano", tacet_ir::Clef::Treble);
        let m0 = doc.alloc_measure(0);
        let m1 = doc.alloc_measure(0);
        doc.add_spanner(
            SpannerKind::HairpinCrescendo,
            0,
            m0,
            num_rational::Ratio::new(0, 1),
            m0,
            num_rational::Ratio::new(3, 4),
            false,
        );
        doc.add_spanner(
            SpannerKind::Pedal,
            0,
            m1,
            num_rational::Ratio::new(0, 1),
            m1,
            num_rational::Ratio::new(1, 1),
            false,
        );
        for i in 0..4 {
            let mut ev = TimedEvent::note(Pitch::new(DiatonicStep::C, 0, 4), 4, 0);
            if i == 0 {
                ev.grace_notes = vec![GraceNote::acciaccatura(Pitch::new(DiatonicStep::D, 0, 4))];
            }
            doc.push_event(0, 0, 0, ev);
        }
        let mut trill_ev = TimedEvent {
            duration: num_rational::Ratio::new(1, 1),
            dots: 0,
            kind: EventKind::Note(NoteData::new(Pitch::new(DiatonicStep::G, 0, 4))),
            articulations: Default::default(),
            ornaments: OrnamentSet::TRILL,
            grace_notes: Vec::new(),
            dynamic: None,
            tie_to_next: false,
            slur: Default::default(),
        };
        trill_ev.ornaments = OrnamentSet::TRILL;
        doc.push_event(0, 1, 0, trill_ev);

        let tl = compile_score_timeline(&doc, 0);
        let c4s: Vec<_> = tl.events.iter().filter(|e| e.midi == 60).collect();
        assert!(c4s.len() >= 4);
        assert!(
            c4s.last().unwrap().velocity > c4s.first().unwrap().velocity,
            "crescendo hairpin must raise velocity across span"
        );
        assert!(
            tl.events.iter().any(|e| e.midi == 62),
            "grace note D4 should be scheduled"
        );
        assert!(
            tl.events.iter().filter(|e| e.midi == 69).count() >= 2,
            "trill on G4 should alternate with A4"
        );

        // 2. D.S. al Coda playback expansion: [0, 1(Segno), 2(ToCoda), 3(DS al Coda), 1, 2(ToCoda -> jump), 4(Coda)]
        let mut nav_doc = ScoreDocument::sample_ode_to_joy();
        nav_doc.parts[0].measures[1]
            .navigation
            .push(NavigationMark::Segno);
        nav_doc.parts[0].measures[2]
            .navigation
            .push(NavigationMark::ToCoda);
        nav_doc.parts[0].measures[3]
            .navigation
            .push(NavigationMark::DsAlCoda);
        nav_doc.parts[0].measures[4]
            .navigation
            .push(NavigationMark::Coda);
        let order = expand_playback_measure_order(&nav_doc, 0);
        assert_eq!(order, vec![0, 1, 2, 3, 1, 2, 4, 5, 6, 7]);
    }

    #[test]
    fn per_part_midi_channel_gm_program_cc64_and_midi_out_graceful_fallback() {
        use tacet_ir::{DiatonicStep, Pitch, SpannerKind, TimedEvent};

        let mut doc = ScoreDocument::sample_minuet_two_part();
        doc.parts[0].midi_channel = Some(2);
        doc.parts[0].gm_program = Some(40); // Violin
        doc.parts[1].midi_channel = Some(4);
        doc.parts[1].gm_program = Some(42); // Cello
        let m0 = doc.parts[0].measures[0].id;
        doc.add_spanner(
            SpannerKind::Pedal,
            0,
            m0,
            num_rational::Ratio::new(0, 1),
            m0,
            num_rational::Ratio::new(3, 4),
            false,
        );
        doc.push_event(
            0,
            0,
            0,
            TimedEvent::note(Pitch::new(DiatonicStep::A, 0, 4), 4, 0),
        );

        let tl = compile_score_timeline(&doc, 0);
        assert!(tl.events.iter().any(|e| e.channel == 2 && e.program == 40));
        assert!(tl.events.iter().any(|e| e.channel == 4 && e.program == 42));
        assert!(tl
            .control_events
            .iter()
            .any(|c| c.channel == 2 && c.controller == 64 && c.value == 127));
        assert!(tl
            .control_events
            .iter()
            .any(|c| c.channel == 2 && c.controller == 64 && c.value == 0));

        // Disconnected MidiOutputBridge must be a silent no-op on headless CI.
        let mut out = MidiOutputBridge::new_disconnected();
        assert!(!out.is_connected());
        out.send_program_change(2, 40);
        out.send_cc(2, 64, 127);
        out.send_note_on(2, 69, 96);
        out.send_note_off(2, 69);
        out.all_notes_off();
        out.disconnect();
    }

    #[test]
    fn part_mute_solo_filtering_and_midi_recorder_quantize_chord_and_tie() {
        let mut doc = ScoreDocument::sample_minuet_two_part();
        doc.parts[0].muted = true;
        let tl_muted = compile_score_timeline(&doc, 0);
        let p0_ch = doc.parts[0].effective_midi_channel(0);
        assert!(
            tl_muted.events.iter().all(|e| e.channel != p0_ch),
            "muted part 0 must be excluded when no part is soloed"
        );
        doc.parts[0].solo = true;
        let tl_solo = compile_score_timeline(&doc, 0);
        assert!(
            tl_solo.events.iter().all(|e| e.channel == p0_ch),
            "soloed part 0 must silence non-solo part 1"
        );

        let mut rec = MidiRecorder::default();
        rec.start(0, 16);
        // Simultaneous chord at beat 1.0 (rest at beat 0..1), plus a note crossing bar 1->2 (3.5..5.0)
        rec.record_note_on(1.01, 60);
        rec.record_note_on(1.02, 64);
        rec.record_note_off(2.0, 60);
        rec.record_note_off(2.0, 64);
        rec.record_note_on(3.5, 67);
        rec.record_note_off(5.0, 67);
        let mut rec_doc = ScoreDocument::sample_ode_to_joy();
        let tx = rec
            .stop_and_build_transaction(5.0, &rec_doc, 0, 0)
            .expect("midi recording tx");
        let mut hist = tacet_ir::DocumentHistory::default();
        hist.apply(&mut rec_doc, tx).expect("apply recording tx");
        let m0_evs = &rec_doc.parts[0].measures[0].voices[0].events;
        assert!(matches!(
            rec_doc.events[m0_evs[0]].kind,
            tacet_ir::EventKind::Rest
        ));
        assert!(matches!(
            rec_doc.events[m0_evs[1]].kind,
            tacet_ir::EventKind::Chord(_)
        ));
        let last_m0 = &rec_doc.events[*m0_evs.last().unwrap()];
        assert!(
            last_m0.tie_to_next,
            "note crossing barline must be tied across measure 1 -> 2"
        );
    }
}
