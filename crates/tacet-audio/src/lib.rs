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

    /// Synthesizes a minimal standards-compliant SoundFont 2.01 (`.sf2`) RIFF buffer in memory
    /// containing a continuously looped 440 Hz sine wave with crisp 15 ms damper release.
    fn build_minimal_test_sf2() -> Vec<u8> {
        fn chunk(tag: &[u8; 4], payload: &[u8]) -> Vec<u8> {
            let mut out = Vec::with_capacity(8 + payload.len() + 1);
            out.extend_from_slice(tag);
            out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            out.extend_from_slice(payload);
            if payload.len() % 2 == 1 {
                out.push(0);
            }
            out
        }
        fn list(kind: &[u8; 4], children: &[Vec<u8>]) -> Vec<u8> {
            let mut body = Vec::new();
            body.extend_from_slice(kind);
            for c in children {
                body.extend_from_slice(c);
            }
            chunk(b"LIST", &body)
        }
        fn fixed_name(s: &str) -> [u8; 20] {
            let mut buf = [0u8; 20];
            let bytes = s.as_bytes();
            let n = bytes.len().min(19);
            buf[..n].copy_from_slice(&bytes[..n]);
            buf
        }

        // 1. INFO list
        let info = list(
            b"INFO",
            &[
                chunk(b"ifil", &[2, 0, 1, 0]),
                chunk(b"isng", b"EMU8000\0"),
                chunk(b"INAM", b"TacetSineTest\0"),
            ],
        );

        // 2. sdta list: 1000-sample 440 Hz sine wave + 46 zero guard samples (SF2 §7.10)
        let mut smpl = Vec::with_capacity(1046 * 2);
        for i in 0..1000 {
            let t = (i as f32) / 44_100.0;
            let sample = ((std::f32::consts::TAU * 440.0 * t).sin() * 24_000.0) as i16;
            smpl.extend_from_slice(&sample.to_le_bytes());
        }
        for _ in 0..46 {
            smpl.extend_from_slice(&0i16.to_le_bytes());
        }
        let sdta = list(b"sdta", &[chunk(b"smpl", &smpl)]);

        // 3. pdta list
        let mut phdr = Vec::new();
        // Preset 0 (Bank 0, Program 0) -> bag 0
        phdr.extend_from_slice(&fixed_name("Sine"));
        phdr.extend_from_slice(&0u16.to_le_bytes()); // preset
        phdr.extend_from_slice(&0u16.to_le_bytes()); // bank
        phdr.extend_from_slice(&0u16.to_le_bytes()); // bag_ndx
        phdr.extend_from_slice(&[0u8; 12]); // library/genre/morphology
                                            // EOP sentinel -> bag 1
        phdr.extend_from_slice(&fixed_name("EOP"));
        phdr.extend_from_slice(&0u16.to_le_bytes());
        phdr.extend_from_slice(&0u16.to_le_bytes());
        phdr.extend_from_slice(&1u16.to_le_bytes());
        phdr.extend_from_slice(&[0u8; 12]);

        let mut pbag = Vec::new();
        pbag.extend_from_slice(&0u16.to_le_bytes());
        pbag.extend_from_slice(&0u16.to_le_bytes());
        pbag.extend_from_slice(&1u16.to_le_bytes());
        pbag.extend_from_slice(&0u16.to_le_bytes());

        let pmod = vec![0u8; 10]; // sentinel modulator

        let mut pgen = Vec::new();
        pgen.extend_from_slice(&41u16.to_le_bytes()); // instrument generator
        pgen.extend_from_slice(&0u16.to_le_bytes()); // inst index 0
        pgen.extend_from_slice(&0u32.to_le_bytes()); // sentinel

        let mut inst = Vec::new();
        inst.extend_from_slice(&fixed_name("SineInst"));
        inst.extend_from_slice(&0u16.to_le_bytes());
        inst.extend_from_slice(&fixed_name("EOI"));
        inst.extend_from_slice(&1u16.to_le_bytes());

        let mut ibag = Vec::new();
        ibag.extend_from_slice(&0u16.to_le_bytes());
        ibag.extend_from_slice(&0u16.to_le_bytes());
        ibag.extend_from_slice(&3u16.to_le_bytes());
        ibag.extend_from_slice(&0u16.to_le_bytes());

        let imod = vec![0u8; 10]; // sentinel modulator

        let mut igen = Vec::new();
        igen.extend_from_slice(&54u16.to_le_bytes()); // sampleModes = 1 (continuous loop)
        igen.extend_from_slice(&1u16.to_le_bytes());
        igen.extend_from_slice(&38u16.to_le_bytes()); // releaseVolEnv = -7200 timecents (~15ms)
        igen.extend_from_slice(&(-7200i16).to_le_bytes());
        igen.extend_from_slice(&53u16.to_le_bytes()); // sampleID = 0 (must be last in zone)
        igen.extend_from_slice(&0u16.to_le_bytes());
        igen.extend_from_slice(&0u32.to_le_bytes()); // sentinel

        let mut shdr = Vec::new();
        shdr.extend_from_slice(&fixed_name("Sine440"));
        shdr.extend_from_slice(&0u32.to_le_bytes()); // start
        shdr.extend_from_slice(&1000u32.to_le_bytes()); // end
        shdr.extend_from_slice(&100u32.to_le_bytes()); // start_loop
        shdr.extend_from_slice(&900u32.to_le_bytes()); // end_loop
        shdr.extend_from_slice(&44_100u32.to_le_bytes()); // sample_rate
        shdr.push(69u8); // original_pitch = A4
        shdr.push(0u8); // pitch_correction
        shdr.extend_from_slice(&0u16.to_le_bytes()); // sample_link
        shdr.extend_from_slice(&1u16.to_le_bytes()); // monoSample
                                                     // EOS sentinel (46 bytes)
        shdr.extend_from_slice(&fixed_name("EOS"));
        shdr.extend_from_slice(&[0u8; 26]);

        let pdta = list(
            b"pdta",
            &[
                chunk(b"phdr", &phdr),
                chunk(b"pbag", &pbag),
                chunk(b"pmod", &pmod),
                chunk(b"pgen", &pgen),
                chunk(b"inst", &inst),
                chunk(b"ibag", &ibag),
                chunk(b"imod", &imod),
                chunk(b"igen", &igen),
                chunk(b"shdr", &shdr),
            ],
        );

        let mut sfbk = Vec::new();
        sfbk.extend_from_slice(b"sfbk");
        sfbk.extend_from_slice(&info);
        sfbk.extend_from_slice(&sdta);
        sfbk.extend_from_slice(&pdta);
        chunk(b"RIFF", &sfbk)
    }

    #[test]
    fn soundfont_synth_renders_audio_and_preview_note_auto_releases_to_silence() {
        let sf2 = build_minimal_test_sf2();

        // 1. Direct ActiveSynth::SoundFont rendering + program/CC64 control changes.
        let mut synth =
            ActiveSynth::from_soundfont_bytes(&sf2, 44_100).expect("load minimal test sf2");
        synth.program_change(0, 0);
        synth.control_change(0, 64, 127);
        synth.note_on_ch(0, 69, 110, 0.2);
        let mut left = vec![0.0f32; 1024];
        let mut right = vec![0.0f32; 1024];
        synth.render(&mut left, &mut right);
        let peak = left
            .iter()
            .chain(&right)
            .fold(0.0f32, |acc, &s| acc.max(s.abs()));
        assert!(
            peak > 0.05,
            "expected audible SoundFont PCM energy, got {peak}"
        );
        synth.control_change(0, 64, 0);
        synth.all_notes_off();

        // 2. Regression test for P1 hanging-note bug: AudioKernel PreviewNote on a continuously
        //    looped SoundFont voice MUST automatically send note_off_ch after duration_sec!
        let clock = std::sync::Arc::new(crate::engine::SharedClock::default());
        let mut kernel = crate::engine::AudioKernel::new(44_100, clock);
        kernel.synth =
            ActiveSynth::from_soundfont_bytes(&sf2, 44_100).expect("load sf2 into kernel");
        kernel.trigger_preview_note(0, 0, 69, 110, 0.12);

        let (l0, r0) = kernel.render_block(1024);
        let active_peak = l0.iter().chain(r0).fold(0.0f32, |acc, &s| acc.max(s.abs()));
        assert!(
            active_peak > 0.05,
            "expected active SoundFont preview signal, got {active_peak}"
        );

        // Render ~1.9s (82 blocks × 1024 frames) so both the 0.12s note duration AND rustysynth's
        // built-in reverb tail decay completely to silence after our automatic `note_off_ch`.
        let mut tail_peak = 0.0f32;
        for step in 0..82 {
            let (l, r) = kernel.render_block(1024);
            if step == 81 {
                tail_peak = l.iter().chain(r).fold(0.0f32, |acc, &s| acc.max(s.abs()));
            }
        }
        assert!(
            tail_peak < 1e-3,
            "SoundFont PreviewNote must auto-release to silence after duration_sec, got peak={tail_peak}"
        );

        // 3. AudioEngine::load_soundfont_checked parses off-RT and rejects malformed bytes cleanly.
        let engine = AudioEngine::new_headless();
        assert!(!engine.has_stream_error());
        assert!(engine.load_soundfont_checked(&sf2).is_ok());
        assert!(engine.load_soundfont_checked(b"not-a-valid-sf2").is_err());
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
}
