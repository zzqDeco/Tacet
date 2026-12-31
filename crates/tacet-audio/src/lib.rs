//! Lock-free real-time acoustic piano / unified TSP v1 external synthesizer audio engine,
//! MIDI bridge, and playback clock.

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
    compile_score_timeline, compile_score_timeline_with_options, expand_playback_measure_order,
    CompiledTimeline, PlaybackOptions, ScheduledControlEvent, ScheduledMidiEvent, TimelineSegment,
};
pub use synth::{ActiveSynth, BuiltinPianoSynth, ExternalSynthSpec, SynthBackend};
pub use wav::{render_score_to_wav, render_score_to_wav_with_env};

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

    #[test]
    fn custom_looped_synth_backend_preview_note_auto_releases_to_silence() {
        /// Mock continuously looped backend (simulating a SoundFont/AU/WASM voice that holds
        /// indefinitely until `note_off_ch` arrives).
        struct ContinuousSineBackend {
            active: bool,
            ch: u8,
            midi: u8,
            phase: f32,
        }
        impl SynthBackend for ContinuousSineBackend {
            fn note_on_ch(&mut self, _: u16, ch: u8, midi: u8, _: u8, _: f32) {
                self.active = true;
                self.ch = ch;
                self.midi = midi;
            }
            fn note_off_ch(&mut self, _: u16, ch: u8, midi: u8) {
                if self.active && self.ch == ch && self.midi == midi {
                    self.active = false;
                }
            }
            fn program_change(&mut self, _: u16, _: u8, _: u8) {}
            fn control_change(&mut self, _: u16, _: u8, _: u8, _: u8) {}
            fn all_notes_off(&mut self) {
                self.active = false;
            }
            fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
                for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                    if self.active {
                        self.phase = (self.phase + std::f32::consts::TAU * 440.0 / 44_100.0)
                            % std::f32::consts::TAU;
                        let s = self.phase.sin() * 0.5;
                        *l = s;
                        *r = s;
                    } else {
                        *l = 0.0;
                        *r = 0.0;
                    }
                }
            }
        }

        let clock = std::sync::Arc::new(crate::engine::SharedClock::default());
        let mut kernel = crate::engine::AudioKernel::new(44_100, clock);
        kernel.synth = ActiveSynth::from_custom(Box::new(ContinuousSineBackend {
            active: false,
            ch: 0,
            midi: 0,
            phase: 0.0,
        }));
        kernel.trigger_preview_note(0, 0, 69, 110, 0.12);

        let (l0, r0) = kernel.render_block(1024);
        let active_peak = l0.iter().chain(r0).fold(0.0f32, |acc, &s| acc.max(s.abs()));
        assert!(
            active_peak > 0.1,
            "expected active custom backend signal, got {active_peak}"
        );

        let mut tail_peak = 0.0f32;
        for step in 0..10 {
            let (l, r) = kernel.render_block(1024);
            if step == 9 {
                tail_peak = l.iter().chain(r).fold(0.0f32, |acc, &s| acc.max(s.abs()));
            }
        }
        assert!(
            tail_peak < 1e-5,
            "custom SynthBackend PreviewNote must auto-release via note_off_ch, got {tail_peak}"
        );

        // Headless engine rejects missing executable cleanly without panicking.
        let engine = AudioEngine::new_headless();
        assert!(!engine.has_stream_error());
        let bad_spec = ExternalSynthSpec {
            executable: std::path::PathBuf::from("/nonexistent/tacet-adapter-missing"),
            adapter_id: "missing".to_owned(),
            target: None,
        };
        assert!(engine.load_external_synth(&bad_spec).is_err());
        engine.reset_builtin_piano();
    }

    #[test]
    fn grand_staff_couples_pedal_dynamics_and_voicing_without_cross_instrument_leakage() {
        use tacet_ir::{
            Clef, DiatonicStep, DynamicMark, EventKind, KeySignature, NoteData, Pitch,
            ScoreMetadata, SpannerKind, TimeSignature, TimedEvent,
        };

        // 1. Two-part Piano Grand Staff (Treble GM 0 + Bass GM 0):
        //    Pedal is authored ONLY on Part 1 (Bass); `@mp` is authored ONLY on Part 0 (Treble).
        let mut doc = ScoreDocument::new(ScoreMetadata {
            title: "Grand Staff Coupling".to_owned(),
            composer: String::new(),
            initial_key: KeySignature::new(0),
            initial_time: TimeSignature::new(4, 4),
            initial_tempo_bpm: 120,
        });
        doc.add_part("rh", "Right Hand", Clef::Treble);
        doc.add_part("lh", "Left Hand", Clef::Bass);
        let _rh_m0 = doc.alloc_measure(0);
        let lh_m0 = doc.alloc_measure(1);

        // RH beat 0: `@mp` chord {C5, E5, G5} eighth note, then rest.
        let mut rh_chord = TimedEvent {
            duration: num_rational::Ratio::new(1, 8),
            dots: 0,
            kind: EventKind::Chord(vec![
                NoteData::new(Pitch::new(DiatonicStep::C, 0, 5)),
                NoteData::new(Pitch::new(DiatonicStep::E, 0, 5)),
                NoteData::new(Pitch::new(DiatonicStep::G, 0, 5)),
            ]),
            articulations: Default::default(),
            ornaments: Default::default(),
            grace_notes: Vec::new(),
            dynamic: Some(DynamicMark::MP),
            tie_to_next: false,
            slur: Default::default(),
        };
        rh_chord.dynamic = Some(DynamicMark::MP);
        doc.push_event(0, 0, 0, rh_chord);
        doc.push_event(0, 0, 0, TimedEvent::rest(8, 0));
        doc.push_event(
            0,
            0,
            0,
            TimedEvent::note(Pitch::new(DiatonicStep::A, 0, 5), 4, 0),
        );
        doc.push_event(
            0,
            0,
            0,
            TimedEvent::note(Pitch::new(DiatonicStep::B, 0, 5), 2, 0),
        );

        // LH: no dynamic mark; bass root C2 + mid-register G3 eighth notes.
        doc.push_event(
            1,
            0,
            0,
            TimedEvent::note(Pitch::new(DiatonicStep::C, 0, 2), 8, 0),
        );
        doc.push_event(
            1,
            0,
            0,
            TimedEvent::note(Pitch::new(DiatonicStep::G, 0, 3), 8, 0),
        );
        doc.push_event(
            1,
            0,
            0,
            TimedEvent::note(Pitch::new(DiatonicStep::C, 0, 3), 4, 0),
        );
        doc.push_event(
            1,
            0,
            0,
            TimedEvent::note(Pitch::new(DiatonicStep::E, 0, 3), 2, 0),
        );

        // Back-to-back split pedal ONLY on LH: [0/1..1/2] and [1/2..7/8].
        doc.add_spanner(
            SpannerKind::Pedal,
            1,
            lh_m0,
            num_rational::Ratio::new(0, 1),
            lh_m0,
            num_rational::Ratio::new(1, 2),
            false,
        );
        doc.add_spanner(
            SpannerKind::Pedal,
            1,
            lh_m0,
            num_rational::Ratio::new(1, 2),
            lh_m0,
            num_rational::Ratio::new(7, 8),
            false,
        );

        let tl = compile_score_timeline(&doc, 0);

        // RH eighth chord at beat 0 MUST inherit LH's pedal sustain up to beat 2.0!
        let rh_g5 = tl
            .events
            .iter()
            .find(|e| e.channel == 0 && e.midi == 79)
            .expect("RH G5");
        let rh_c5 = tl
            .events
            .iter()
            .find(|e| e.channel == 0 && e.midi == 72)
            .expect("RH C5");
        let rh_b5 = tl
            .events
            .iter()
            .find(|e| e.channel == 0 && e.midi == 83)
            .expect("RH B5 at beat 2.0");
        let lh_g3 = tl
            .events
            .iter()
            .find(|e| e.channel == 1 && e.midi == 55)
            .expect("LH G3");

        assert!(
            (rh_g5.duration_beats - 2.0).abs() < 1e-4,
            "RH note must be sustained by LH Grand Staff pedal to beat 2.0, got {}",
            rh_g5.duration_beats
        );
        // RH B5 at beat 2.0 must catch the SECOND pedal [1/2..7/8] (ending at beat 3.5 -> dur 1.5, or base 1.88 >= 1.5)!
        assert!(rh_b5.duration_beats >= 1.5);
        // Top melody note G5 must be voiced louder than inner chord note C5 and LH accompaniment G3.
        assert!(
            rh_g5.velocity > rh_c5.velocity,
            "top chord note ({}) must exceed inner note ({})",
            rh_g5.velocity,
            rh_c5.velocity
        );
        assert!(
            rh_g5.velocity > lh_g3.velocity,
            "RH @mp melody ({}) must exceed LH accompaniment ({}) via shared dynamic + hand balance",
            rh_g5.velocity,
            lh_g3.velocity
        );
        assert!(
            lh_g3.velocity < DynamicMark::MP.default_velocity(),
            "LH must inherit RH @mp (74) and attenuate below it, got {}",
            lh_g3.velocity
        );

        // Both ch 0 and ch 1 must receive CC64=127 & CC64=0, with CC64=0 strictly before CC64=127 at beat 2.0.
        let ch0_beat2: Vec<u8> = tl
            .control_events
            .iter()
            .filter(|c| c.channel == 0 && c.controller == 64 && (c.beat - 2.0).abs() < 1e-6)
            .map(|c| c.value)
            .collect();
        assert_eq!(ch0_beat2, vec![0, 127]);

        // 2. Non-piano duo (Violin GM 40 + Cello GM 42) must NOT cross-couple pedal.
        doc.parts[0].gm_program = Some(40);
        doc.parts[1].gm_program = Some(42);
        let tl_strings = compile_score_timeline(&doc, 0);
        let vln_g5 = tl_strings
            .events
            .iter()
            .find(|e| e.channel == 0 && e.midi == 79)
            .expect("Violin G5");
        assert!(
            vln_g5.duration_beats < 0.6,
            "Violin must NOT inherit Cello pedal, got dur {}",
            vln_g5.duration_beats
        );
        assert!(
            !tl_strings
                .control_events
                .iter()
                .any(|c| c.channel == 0 && c.controller == 64),
            "Violin channel 0 must not receive Cello's CC64"
        );
    }

    #[test]
    fn builtin_piano_synth_isolates_channels_honors_cc64_and_handles_dense_stealing() {
        let mut synth = BuiltinPianoSynth::new(44_100);

        // 1. Overlapping middle C on ch 0 (RH) and ch 1 (LH): releasing ch 1 must NOT cut off ch 0!
        synth.note_on_ch(0, 60, 100, 1.5);
        let mut l = vec![0.0f32; 1024];
        let mut r = vec![0.0f32; 1024];
        synth.render(&mut l, &mut r);
        synth.note_on_ch(1, 64, 90, 1.5);
        synth.note_off_ch(1, 60); // wrong channel for C4 -> must leave ch 0 C4 singing!
        for _ in 0..12 {
            synth.render(&mut l, &mut r);
        }
        let sustained_peak = l.iter().chain(&r).fold(0.0f32, |a, &b| a.max(b.abs()));
        assert!(
            sustained_peak > 0.02,
            "releasing ch 1 must not cut off ch 0's sustained note, got peak={sustained_peak}"
        );

        // 2. Live CC64 sustain holds note past note_off_ch until CC64=0.
        let mut ped_synth = BuiltinPianoSynth::new(44_100);
        ped_synth.control_change(0, 64, 127);
        ped_synth.note_on_ch(0, 69, 105, 0.10);
        ped_synth.note_off_ch(0, 69);
        for _ in 0..15 {
            ped_synth.render(&mut l, &mut r);
        }
        let held_peak = l.iter().chain(&r).fold(0.0f32, |a, &b| a.max(b.abs()));
        assert!(
            held_peak > 0.02,
            "CC64=127 must hold note past note_off_ch, got peak={held_peak}"
        );
        ped_synth.control_change(0, 64, 0);
        for _ in 0..30 {
            ped_synth.render(&mut l, &mut r);
        }
        let released_peak = l.iter().chain(&r).fold(0.0f32, |a, &b| a.max(b.abs()));
        assert!(
            released_peak < 1e-4,
            "CC64=0 must release held note cleanly to silence, got peak={released_peak}"
        );

        // 3. Saturating 56 notes (>48 voices) produces finite bounded audio and decays cleanly.
        let mut dense = BuiltinPianoSynth::new(44_100);
        for i in 0..56u8 {
            dense.note_on_ch(i % 2, 36 + (i % 48), 95, 0.15);
            dense.render(&mut l[..128], &mut r[..128]);
        }
        dense.render(&mut l, &mut r);
        assert!(l.iter().chain(&r).all(|s| s.is_finite() && s.abs() <= 1.0));
        dense.all_notes_off();
        for _ in 0..35 {
            dense.render(&mut l, &mut r);
        }
        let dense_tail = l.iter().chain(&r).fold(0.0f32, |a, &b| a.max(b.abs()));
        assert!(
            dense_tail < 1e-4,
            "dense tail must decay < 1e-4, got {dense_tail}"
        );
    }

    #[test]
    fn continuous_ritardando_and_accelerando_ramp_tempo_smoothly() {
        use std::sync::Arc;
        use tacet_ir::{
            Clef, DiatonicStep, KeySignature, Pitch, ScoreMetadata, SpannerKind, TimeSignature,
            TimedEvent,
        };

        let mut doc = ScoreDocument::new(ScoreMetadata {
            title: "Rit Curve".to_owned(),
            composer: String::new(),
            initial_key: KeySignature::new(0),
            initial_time: TimeSignature::new(4, 4),
            initial_tempo_bpm: 120,
        });
        doc.add_part("p1", "Piano", Clef::Treble);
        let m0 = doc.alloc_measure(0);
        let m1 = doc.alloc_measure(0);
        for m in 0..2 {
            for _ in 0..4 {
                doc.push_event(
                    0,
                    m,
                    0,
                    TimedEvent::note(Pitch::new(DiatonicStep::C, 0, 4), 4, 0),
                );
            }
        }
        doc.add_spanner(
            SpannerKind::Ritardando,
            0,
            m0,
            num_rational::Ratio::new(0, 1),
            m1,
            num_rational::Ratio::new(1, 1),
            false,
        );

        let tl = compile_score_timeline(&doc, 0);
        assert!(tl.segments[0].bpm > tl.segments[0].end_bpm);
        assert!(tl.segments[1].bpm > tl.segments[1].end_bpm);
        assert!(
            tl.bpm_at_timeline_beat(7.5) < 95.0,
            "expected rit. near end to drop below 95 BPM, got {}",
            tl.bpm_at_timeline_beat(7.5)
        );

        let clock = Arc::new(engine::SharedClock::default());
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
        // Flat 120 BPM for 8 beats = 4.0s; with 28% rit. across 2 bars, total must exceed 4.4s.
        assert!(
            rendered_sec > 4.4 && rendered_sec < 5.6,
            "expected rit. playback duration between 4.4s and 5.6s, got {rendered_sec:.2}s"
        );
    }

    #[test]
    fn pedaled_same_pitch_restrike_releases_cleanly_without_mid_note_chop() {
        use std::sync::{Arc, Mutex};
        use tacet_ir::{
            Clef, DiatonicStep, KeySignature, Pitch, ScoreMetadata, SpannerKind, TimeSignature,
            TimedEvent,
        };

        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        enum EvKind {
            On,
            Off,
        }

        type EventLog = Arc<Mutex<Vec<(u64, EvKind, u8, u8)>>>;

        struct RecordingSynth {
            sample_cursor: u64,
            log: EventLog,
        }

        impl SynthBackend for RecordingSynth {
            fn note_on_ch(
                &mut self,
                frame_offset: u16,
                channel: u8,
                midi: u8,
                _velocity: u8,
                _duration_sec: f32,
            ) {
                self.log.lock().unwrap().push((
                    self.sample_cursor + frame_offset as u64,
                    EvKind::On,
                    channel,
                    midi,
                ));
            }
            fn note_off_ch(&mut self, frame_offset: u16, channel: u8, midi: u8) {
                self.log.lock().unwrap().push((
                    self.sample_cursor + frame_offset as u64,
                    EvKind::Off,
                    channel,
                    midi,
                ));
            }
            fn program_change(&mut self, _: u16, _: u8, _: u8) {}
            fn control_change(&mut self, _: u16, _: u8, _: u8, _: u8) {}
            fn all_notes_off(&mut self) {}
            fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
                left.fill(0.0);
                right.fill(0.0);
                self.sample_cursor += left.len().min(right.len()) as u64;
            }
        }

        // 1. Build a 4/4 pedaled [0/1..7/8] bar where E5 (MIDI 76) is struck at beat 0.75 and again at beat 3.0.
        let mut doc = ScoreDocument::new(ScoreMetadata {
            title: "Pedal Restrike".to_owned(),
            composer: String::new(),
            initial_key: KeySignature::new(2),
            initial_time: TimeSignature::new(4, 4),
            initial_tempo_bpm: 120,
        });
        doc.add_part("rh", "Piano", Clef::Treble);
        let m0 = doc.alloc_measure(0);
        doc.push_event(
            0,
            0,
            0,
            TimedEvent::note(Pitch::new(DiatonicStep::F, 1, 5), 8, 1),
        );
        doc.push_event(
            0,
            0,
            0,
            TimedEvent::note(Pitch::new(DiatonicStep::E, 0, 5), 16, 0),
        );
        doc.push_event(
            0,
            0,
            0,
            TimedEvent::note(Pitch::new(DiatonicStep::D, 0, 5), 2, 0),
        );
        doc.push_event(
            0,
            0,
            0,
            TimedEvent::note(Pitch::new(DiatonicStep::E, 0, 5), 4, 0),
        );
        doc.add_spanner(
            SpannerKind::Pedal,
            0,
            m0,
            num_rational::Ratio::new(0, 1),
            m0,
            num_rational::Ratio::new(7, 8),
            false,
        );

        let tl = compile_score_timeline(&doc, 0);
        let e5s: Vec<_> = tl.events.iter().filter(|e| e.midi == 76).collect();
        assert_eq!(e5s.len(), 2, "expected two E5 strikes");
        assert!(
            e5s[0].start_beat + e5s[0].duration_beats <= e5s[1].start_beat,
            "first E5 must end before beat-4 E5 restrike ({} + {} <= {})",
            e5s[0].start_beat,
            e5s[0].duration_beats,
            e5s[1].start_beat
        );
        assert!(
            e5s[1].duration_beats > 0.9,
            "beat-4 E5 must keep full duration > 0.9 beats, got {}",
            e5s[1].duration_beats
        );

        // 2. Drive AudioKernel on the compiled timeline and verify no NoteOff(E5) fires mid-beat-4.
        let sr = 24_000u32;
        let samples_per_beat = sr as f64 / 2.0; // 120 BPM = 2 beats/sec
        let log = Arc::new(Mutex::new(Vec::new()));
        let clock = Arc::new(engine::SharedClock::default());
        let mut kernel = engine::AudioKernel::new(sr, clock.clone());
        kernel.set_synth_for_test(ActiveSynth::from_custom(Box::new(RecordingSynth {
            sample_cursor: 0,
            log: Arc::clone(&log),
        })));
        kernel.start_timeline(tl);
        for _ in 0..260 {
            kernel.render_block(256);
            if !clock.snapshot().is_playing {
                break;
            }
        }
        let e5_events: Vec<(f64, EvKind)> = log
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, _, ch, midi)| *ch == 0 && *midi == 76)
            .map(|(s, k, _, _)| (*s as f64 / samples_per_beat, *k))
            .collect();
        assert_eq!(
            e5_events.iter().map(|(_, k)| *k).collect::<Vec<_>>(),
            vec![EvKind::On, EvKind::Off, EvKind::On, EvKind::Off],
            "expected strictly alternating On/Off pairs for E5, got {e5_events:?}"
        );
        assert!(
            !e5_events
                .iter()
                .any(|(b, k)| *k == EvKind::Off && *b > 3.01 && *b < 3.90),
            "beat-4 E5 was chopped mid-note: {e5_events:?}"
        );

        // 3. Defense-in-depth: even if a synthetic timeline feeds overlapping same-pitch notes
        //    directly into AudioKernel, kernel must flush NoteOff before the restrike and never
        //    fire the stale NoteOff at beat 3.5 mid-note.
        let mut overlap_tl = compile_score_timeline(&doc, 0);
        for ev in &mut overlap_tl.events {
            if ev.midi == 76 && ev.start_beat < 1.0 {
                ev.duration_beats = 2.75; // Deliberately ends at beat 3.5 inside beat-4 E5!
            }
        }
        log.lock().unwrap().clear();
        let mut kernel2 = engine::AudioKernel::new(sr, clock.clone());
        kernel2.set_synth_for_test(ActiveSynth::from_custom(Box::new(RecordingSynth {
            sample_cursor: 0,
            log: Arc::clone(&log),
        })));
        kernel2.start_timeline(overlap_tl);
        for _ in 0..260 {
            kernel2.render_block(256);
            if !clock.snapshot().is_playing {
                break;
            }
        }
        let overlap_e5: Vec<(f64, EvKind)> = log
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, _, ch, midi)| *ch == 0 && *midi == 76)
            .map(|(s, k, _, _)| (*s as f64 / samples_per_beat, *k))
            .collect();
        assert_eq!(
            overlap_e5.iter().map(|(_, k)| *k).collect::<Vec<_>>(),
            vec![EvKind::On, EvKind::Off, EvKind::On, EvKind::Off],
            "AudioKernel must replace active_note_offs on same-pitch restrike: {overlap_e5:?}"
        );
        assert!(
            !overlap_e5
                .iter()
                .any(|(b, k)| *k == EvKind::Off && *b > 3.05 && *b < 3.90),
            "stale NoteOff at beat 3.5 chopped beat-4 E5: {overlap_e5:?}"
        );
    }

    #[test]
    fn count_in_ab_loop_and_live_playback_speed_work_lock_free() {
        use std::sync::Arc;
        let doc = ScoreDocument::sample_ode_to_joy(); // 8 bars of 4/4 @ 120 BPM
        let tl = compile_score_timeline_with_options(
            &doc,
            PlaybackOptions {
                start_measure_idx: 1,
                end_measure_inclusive: Some(2), // 2-bar A–B excerpt (M2..=M3 = 8 beats)
                count_in: true,                 // +1 bar count-in (4 beats)
            },
        );
        assert!(tl.segments[0].is_count_in);
        assert!((tl.loop_start_tl_beat - 4.0).abs() < 1e-6);
        assert!((tl.total_beats - 12.0).abs() < 1e-6);
        assert!((tl.start_beat - 4.0).abs() < 1e-6);
        // During count-in (timeline beat 1.5), score cursor stays parked at M2 start (beat 4.0).
        assert!((tl.score_beat_for_timeline_beat(1.5) - 4.0).abs() < 1e-6);
        // Immediately after count-in (timeline beat 5.0), score cursor advances to beat 5.0.
        assert!((tl.score_beat_for_timeline_beat(5.0) - 5.0).abs() < 1e-6);

        let sr = 24_000u32;
        let clock = Arc::new(engine::SharedClock::default());
        clock
            .loop_enabled
            .store(true, std::sync::atomic::Ordering::Relaxed);
        // Metronome intentionally OFF: count-in must STILL emit 4 preparation clicks!
        let mut kernel = engine::AudioKernel::new(sr, clock.clone());
        kernel.start_timeline(tl.clone());

        // Advance through 1 bar of count-in (~2.0s @ 120 BPM = 48_000 frames)
        for _ in 0..185 {
            kernel.render_block(256);
        }
        assert_eq!(
            kernel.click_events.len(),
            4,
            "count-in bar must emit 4 woodblock clicks even with metronome off, got {:?}",
            kernel.click_events
        );
        assert!(
            kernel.click_events[0].1,
            "first count-in click must be downbeat"
        );
        assert!(
            (clock.snapshot().current_quarter_beat - 4.0).abs() < 0.15,
            "cursor must park at bar start during count-in"
        );

        // Advance across 2 full A–B loop wraps (24+ beats @ 120 BPM -> ~12.5s = 300_000 frames).
        for _ in 0..1200 {
            kernel.render_block(256);
        }
        assert!(
            clock.snapshot().is_playing,
            "A–B loop playback must remain playing continuously across loop wraps"
        );
        // Because metronome is off and loop wrap skips count-in, click count must STILL be 4!
        assert_eq!(
            kernel.click_events.len(),
            4,
            "loop wrap-around must skip repeating the initial count-in bar"
        );

        // Verify live speed multiplier (0.5x takes ~2x frames to finish non-looped playback vs 1.5x).
        let run_frames_at_speed = |speed: f64| -> usize {
            let clk = Arc::new(engine::SharedClock::default());
            clk.set_playback_speed(speed);
            let mut k = engine::AudioKernel::new(sr, clk.clone());
            k.start_timeline(compile_score_timeline_with_options(
                &doc,
                PlaybackOptions {
                    start_measure_idx: 0,
                    end_measure_inclusive: Some(0), // 1 bar = 4 beats
                    count_in: false,
                },
            ));
            let mut blocks = 0usize;
            while clk.snapshot().is_playing && blocks < 5000 {
                k.render_block(256);
                blocks += 1;
            }
            blocks
        };
        let blocks_half = run_frames_at_speed(0.5);
        let blocks_fast = run_frames_at_speed(1.5);
        let ratio = (blocks_half as f64) / (blocks_fast as f64);
        assert!(
            (2.8..=3.2).contains(&ratio),
            "expected ~3.0x duration ratio between 0.5x and 1.5x speed, got {ratio:.2} ({blocks_half} vs {blocks_fast})"
        );
    }

    #[test]
    fn guitar_techniques_audio_harmonics_dead_notes_palm_mute_and_pitch_bend() {
        use tacet_ir::{
            Clef, EventKind, FretPosition, GuitarHarmonicKind, GuitarSlideKind, GuitarTechnique,
            KeySignature, NoteData, ScoreMetadata, TimeSignature, TimedEvent,
        };

        let mut doc = ScoreDocument::new(ScoreMetadata {
            title: "Guitar Tech Audio".to_owned(),
            composer: String::new(),
            initial_key: KeySignature::new(0),
            initial_time: TimeSignature::new(4, 4),
            initial_tempo_bpm: 120,
        });
        let p = doc.add_part("g", "Guitar", Clef::Tab);
        doc.alloc_measure(p);
        let key = KeySignature::new(0);
        let mk = |s: u8, f: u8, tech: GuitarTechnique| {
            let pitch = FretPosition::new(s, f).pitch_in_key(key);
            let mut nd = NoteData::with_fret(pitch, s, f, false);
            nd.technique = tech;
            let mut ev = TimedEvent::note(pitch, 4, 0);
            ev.kind = EventKind::Note(nd);
            ev
        };

        // Beat 0: Dead note (`X`) -> ultra-short percussive gate (`<= 0.08` beats)
        doc.push_event(
            p,
            0,
            0,
            mk(
                6,
                0,
                GuitarTechnique {
                    dead_note: true,
                    ..Default::default()
                },
            ),
        );
        // Beat 1: Natural harmonic at 12th fret (`1:12` = MIDI 76 -> harmonic +12 => MIDI 88!)
        doc.push_event(
            p,
            0,
            0,
            mk(
                1,
                12,
                GuitarTechnique {
                    harmonic: Some(GuitarHarmonicKind::Natural),
                    ..Default::default()
                },
            ),
        );
        // Beat 2: Full-step bend (`bend_quarter_tones = 4` -> +2.0 semitones)
        doc.push_event(
            p,
            0,
            0,
            mk(
                2,
                8,
                GuitarTechnique {
                    bend_quarter_tones: 4,
                    ..Default::default()
                },
            ),
        );
        // Beat 3: Palm mute + slide down
        doc.push_event(
            p,
            0,
            0,
            mk(
                3,
                7,
                GuitarTechnique {
                    palm_mute: true,
                    slide: Some(GuitarSlideKind::LegatoDown),
                    ..Default::default()
                },
            ),
        );

        let tl = compile_score_timeline(&doc, 0);
        assert_eq!(tl.events.len(), 4);
        assert!(tl.events[0].duration_beats <= 0.08 && tl.events[0].palm_muted);
        assert_eq!(tl.events[1].midi, 88);
        assert!(tl.events[1].harmonic_pure);
        assert!((tl.events[2].glide_semitones - 2.0).abs() < 1e-4);
        assert!(tl.events[3].palm_muted && tl.events[3].duration_beats < 0.50);
        assert!(tl.events[3].glide_semitones < 0.0);

        // Verify pitch bend physically raises waveform frequency over time in BuiltinPianoSynth.
        let sr = 44_100u32;
        let mut synth = BuiltinPianoSynth::new(sr);
        synth.note_on_articulated(0, 64, 110, 0.5, 4.0, false, 0.05, false, false, false);
        let mut l = vec![0.0f32; 22_050];
        let mut r = vec![0.0f32; 22_050];
        synth.render(&mut l, &mut r);
        let zcr = |slice: &[f32]| -> usize {
            slice
                .windows(2)
                .filter(|w| (w[0] <= 0.0 && w[1] > 0.0) || (w[0] >= 0.0 && w[1] < 0.0))
                .count()
        };
        let early_zc = zcr(&l[400..4400]);
        let late_zc = zcr(&l[16_000..20_000]);
        assert!(
            late_zc > early_zc + 10,
            "upward pitch bend must raise zero-crossing frequency (early={early_zc}, late={late_zc})"
        );
    }

    #[test]
    fn v011_guitar_bass_dsp_mixer_cc_live_hotswap_and_tsp_pitch_bend() {
        use std::sync::{Arc, Mutex};
        use tacet_ir::{
            Clef, EventKind, FretPosition, GuitarBrushDirection, KeySignature, NoteData,
            ScoreMetadata, TimeSignature, TimedEvent,
        };

        // 1. Built-in DSP timbres (Nylon, Steel, Clean, Overdrive, Bass) + CC 7 volume + CC 10 pan
        let sr = 44_100u32;
        let render_prog = |prog: u8, midi: u8, vol: u8, pan: u8| -> (f32, f32) {
            let mut s = BuiltinPianoSynth::new(sr);
            s.program_change(0, prog);
            s.control_change(0, 7, vol);
            s.control_change(0, 10, pan);
            s.note_on_ch(0, midi, 110, 0.4);
            let mut l = vec![0.0f32; 8192];
            let mut r = vec![0.0f32; 8192];
            s.render(&mut l, &mut r);
            let rms =
                |buf: &[f32]| (buf.iter().map(|v| v * v).sum::<f32>() / buf.len() as f32).sqrt();
            (rms(&l), rms(&r))
        };
        for &(prog, midi) in &[(24u8, 64u8), (25, 64), (27, 64), (29, 52), (33, 40)] {
            let (rl, rr) = render_prog(prog, midi, 100, 64);
            assert!(
                rl > 0.01 && rr > 0.01,
                "GM program {prog} must render audible stereo signal (L={rl}, R={rr})"
            );
        }
        let (vol_full_l, _) = render_prog(29, 52, 100, 64);
        let (vol_half_l, _) = render_prog(29, 52, 50, 64);
        assert!(
            vol_full_l > vol_half_l * 1.6,
            "CC 7 volume must scale synth amplitude (full={vol_full_l}, half={vol_half_l})"
        );
        let (pan_l_l, pan_l_r) = render_prog(25, 64, 100, 10);
        let (pan_r_l, pan_r_r) = render_prog(25, 64, 100, 118);
        assert!(
            pan_l_l > pan_l_r * 3.0,
            "hard-left pan must favor L channel"
        );
        assert!(
            pan_r_r > pan_r_l * 3.0,
            "hard-right pan must favor R channel"
        );

        // 2. Ghost velocity, Let Ring sustain, Brush Down vs Up stagger, and Vibrato propagation
        let mut doc = ScoreDocument::new(ScoreMetadata {
            title: "v0.11 Audio Check".to_owned(),
            composer: String::new(),
            initial_key: KeySignature::new(0),
            initial_time: TimeSignature::new(4, 4),
            initial_tempo_bpm: 120,
        });
        let p0 = doc.add_part("g1", "Lead", Clef::Tab);
        doc.parts[p0].gm_program = Some(29);
        doc.parts[p0].volume = 80;
        doc.parts[p0].pan = 32;
        doc.alloc_measure(p0);
        let key = KeySignature::new(0);

        let mut ghost_n =
            NoteData::with_fret(FretPosition::new(1, 5).pitch_in_key(key), 1, 5, false);
        ghost_n.technique.ghost_note = true;
        let mut lr_vib_n =
            NoteData::with_fret(FretPosition::new(1, 12).pitch_in_key(key), 1, 12, false);
        lr_vib_n.technique.let_ring = true;
        lr_vib_n.technique.vibrato = true;
        let mut bend_n =
            NoteData::with_fret(FretPosition::new(2, 8).pitch_in_key(key), 2, 8, false);
        bend_n.technique.bend_quarter_tones = 4;
        bend_n.technique.bend_release = true;

        let mut b_low = NoteData::with_fret(FretPosition::new(6, 0).pitch_in_key(key), 6, 0, false);
        b_low.technique.brush = Some(GuitarBrushDirection::Up);
        let mut b_high =
            NoteData::with_fret(FretPosition::new(1, 0).pitch_in_key(key), 1, 0, false);
        b_high.technique.brush = Some(GuitarBrushDirection::Up);

        for kind in [
            EventKind::Note(ghost_n),
            EventKind::Note(lr_vib_n),
            EventKind::Note(bend_n),
            EventKind::Chord(vec![b_low, b_high]),
        ] {
            let mut ev =
                TimedEvent::note(tacet_ir::Pitch::new(tacet_ir::DiatonicStep::E, 0, 4), 4, 0);
            ev.kind = kind;
            doc.push_event(p0, 0, 0, ev);
        }

        let p1 = doc.add_part("b1", "Bass", Clef::Tab);
        doc.parts[p1].gm_program = Some(33);
        doc.alloc_measure(p1);
        doc.push_event(
            p1,
            0,
            0,
            TimedEvent::note(tacet_ir::Pitch::new(tacet_ir::DiatonicStep::E, 0, 2), 1, 0),
        );

        let tl = compile_score_timeline(&doc, 0);
        assert!(tl
            .control_events
            .iter()
            .any(|c| c.channel == 0 && c.controller == 7 && c.value == 80));
        assert!(tl
            .control_events
            .iter()
            .any(|c| c.channel == 0 && c.controller == 10 && c.value == 32));
        let ch0_evs: Vec<_> = tl.events.iter().filter(|e| e.channel == 0).collect();
        assert!(ch0_evs[0].velocity <= 50, "ghost note must soften velocity");
        assert!(ch0_evs[1].duration_beats > 1.5 && ch0_evs[1].vibrato);
        // Upstroke brush strikes higher MIDI note BEFORE lower MIDI note!
        let brush_evs: Vec<_> = ch0_evs.iter().filter(|e| e.start_beat >= 2.99).collect();
        assert_eq!(brush_evs.len(), 2);
        assert!(
            brush_evs[0].midi > brush_evs[1].midi
                && brush_evs[1].start_beat > brush_evs[0].start_beat
        );

        // 3. TSP Pitch Bend dispatch + Reset to 8192 + Live Mixer Hot-Swap
        struct BendSpy {
            bends: Arc<Mutex<Vec<(u8, u16)>>>,
            ccs: Arc<Mutex<Vec<(u8, u8, u8)>>>,
        }
        impl synth::SynthBackend for BendSpy {
            fn note_on_ch(&mut self, _: u16, _: u8, _: u8, _: u8, _: f32) {}
            fn note_off_ch(&mut self, _: u16, _: u8, _: u8) {}
            fn program_change(&mut self, _: u16, _: u8, _: u8) {}
            fn control_change(&mut self, _: u16, ch: u8, cc: u8, val: u8) {
                self.ccs.lock().unwrap().push((ch, cc, val));
            }
            fn pitch_bend(&mut self, _: u16, ch: u8, val: u16) {
                self.bends.lock().unwrap().push((ch, val));
            }
            fn all_notes_off(&mut self) {}
            fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
                l.fill(0.0);
                r.fill(0.0);
            }
        }
        let bends = Arc::new(Mutex::new(Vec::new()));
        let ccs = Arc::new(Mutex::new(Vec::new()));
        let clock = Arc::new(engine::SharedClock::default());
        let mut kernel = engine::AudioKernel::new(24_000, clock.clone());
        kernel.set_synth_for_test(synth::ActiveSynth::from_custom(Box::new(BendSpy {
            bends: bends.clone(),
            ccs: ccs.clone(),
        })));
        kernel.start_timeline(tl);
        // Advance halfway through bar 1 then hot-swap with Part 1 muted and Part 0 volume=55
        for _ in 0..80 {
            kernel.render_block(256);
        }
        let beat_before = clock.snapshot().current_quarter_beat;
        assert!(beat_before > 1.0);
        doc.parts[p1].muted = true;
        doc.parts[p0].volume = 55;
        let next_tl = compile_score_timeline(&doc, 0);
        kernel.hot_swap_timeline_boxed(Box::new(next_tl));
        assert!(ccs.lock().unwrap().contains(&(0, 7, 55)));
        // Finish the bar (including beat 2 bend+release)
        for _ in 0..220 {
            kernel.render_block(256);
        }
        let captured = bends.lock().unwrap().clone();
        assert!(
            captured.iter().any(|&(ch, v)| ch == 0 && v > 12_000),
            "pitch bend glide must dispatch elevated 14-bit pitch bend values, got {captured:?}"
        );
        assert_eq!(
            captured.last().copied(),
            Some((0, 8192)),
            "pitch bend must cleanly return to center 8192"
        );
    }
}
