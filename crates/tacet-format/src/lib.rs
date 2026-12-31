//! Canonical `.tacet` format persistence and external notation codecs (ABC).

pub mod abc;
pub mod canonical;
pub mod midi;
pub mod musicxml;
pub mod mxl_zip;

use thiserror::Error;

/// Format version tag for `.tacet` documents.
pub const TACET_FORMAT_VERSION: u32 = 1;

/// Error returned while reading or writing notation formats.
#[derive(Debug, Error)]
pub enum FormatError {
    #[error("format serialization failed: {0}")]
    Serialize(String),
    #[error("format parse failed: {0}")]
    Parse(String),
}

pub use abc::{export_abc, import_abc};
pub use canonical::{from_tacet_str, to_tacet_string};
pub use midi::{export_midi, import_midi};
pub use musicxml::{export_musicxml, export_mxl, import_musicxml, import_mxl};

#[cfg(test)]
mod tests {
    use super::*;
    use tacet_ir::{DiatonicStep, DynamicMark, Pitch, ScoreDocument};

    fn assert_scores_equivalent(a: &ScoreDocument, b: &ScoreDocument) {
        assert_eq!(a.meta, b.meta);
        assert_eq!(a.parts.len(), b.parts.len());
        for (pa, pb) in a.parts.iter().zip(&b.parts) {
            assert_eq!(pa.id, pb.id);
            assert_eq!(pa.name, pb.name);
            assert_eq!(pa.initial_clef, pb.initial_clef);
            assert_eq!(pa.measures.len(), pb.measures.len());
            for (ma, mb) in pa.measures.iter().zip(&pb.measures) {
                assert_eq!(ma.number, mb.number);
                assert_eq!(ma.attributes_change, mb.attributes_change);
                assert_eq!(ma.repeat, mb.repeat);
                assert_eq!(ma.chords, mb.chords);
                assert_eq!(ma.lyrics, mb.lyrics);
                assert_eq!(ma.voices.len(), mb.voices.len());
                for (va, vb) in ma.voices.iter().zip(&mb.voices) {
                    assert_eq!(va.events.len(), vb.events.len());
                    for (&ea, &eb) in va.events.iter().zip(&vb.events) {
                        assert_eq!(a.events[ea], b.events[eb]);
                    }
                }
            }
        }
    }

    #[test]
    fn canonical_tacet_roundtrip_all_samples() {
        for sample in [
            ScoreDocument::sample_ode_to_joy(),
            ScoreDocument::sample_autumn_leaves_etude(),
            ScoreDocument::sample_minuet_two_part(),
        ] {
            let text = to_tacet_string(&sample).expect("serialize .tacet");
            assert!(text.contains("version = 1"));
            let decoded = from_tacet_str(&text).expect("deserialize .tacet");
            assert_scores_equivalent(&sample, &decoded);
        }
    }

    #[test]
    fn canonical_tacet_preserves_dynamics_articulations_and_slurs() {
        let autumn = ScoreDocument::sample_autumn_leaves_etude();
        let text = to_tacet_string(&autumn).unwrap();
        assert!(text.contains("@mp"));
        assert!(text.contains("!f"));
        let decoded = from_tacet_str(&text).unwrap();
        let m0_ev1 = decoded.parts[0].measures[0].voices[0].events[1];
        assert_eq!(decoded.events[m0_ev1].dynamic, Some(DynamicMark::MP));
    }

    #[test]
    fn abc_export_and_reimport_preserves_pitches_chords_and_rhythm() {
        let ode = ScoreDocument::sample_ode_to_joy();
        let abc_text = export_abc(&ode);
        assert!(abc_text.contains("T:Ode to Joy"));
        assert!(abc_text.contains("K:C"));
        assert!(abc_text.contains("\"C\""));

        let imported = import_abc(&abc_text).expect("import ABC");
        assert_eq!(imported.meta.title, "Ode to Joy");
        assert_eq!(imported.measure_count(), 8);
        let first_id = imported.parts[0].measures[0].voices[0].events[0];
        assert_eq!(
            imported.events[first_id].kind.primary_pitch(),
            Some(Pitch::new(DiatonicStep::E, 0, 4))
        );
        assert_eq!(imported.parts[0].measures[0].chords[0].text, "C");
    }

    #[test]
    fn abc_import_handles_key_signature_accidentals_and_octaves() {
        let abc = "\
X:1
T:Scale Test
M:4/4
L:1/4
K:G
\"G\"G A B c | ^c d e f | g2 z2 |
";
        let doc = import_abc(abc).expect("parse ABC");
        assert_eq!(doc.meta.initial_key.fifths, 1);
        assert_eq!(doc.measure_count(), 3);
        let m1_events = &doc.parts[0].measures[1].voices[0].events;
        // ^c is C#5, f in G major is F#5
        assert_eq!(
            doc.events[m1_events[0]].kind.primary_pitch(),
            Some(Pitch::new(DiatonicStep::C, 1, 5))
        );
        assert_eq!(
            doc.events[m1_events[3]].kind.primary_pitch(),
            Some(Pitch::new(DiatonicStep::F, 1, 5))
        );
    }

    #[test]
    fn musicxml_and_mxl_roundtrip_preserve_structure_chords_and_lyrics() {
        for sample in [
            ScoreDocument::sample_ode_to_joy(),
            ScoreDocument::sample_autumn_leaves_etude(),
            ScoreDocument::sample_minuet_two_part(),
        ] {
            let xml = export_musicxml(&sample);
            assert!(xml.contains("<score-partwise"));
            let imported = import_musicxml(&xml).expect("import MusicXML");
            assert_eq!(imported.meta.title, sample.meta.title);
            assert_eq!(imported.parts.len(), sample.parts.len());
            assert_eq!(imported.measure_count(), sample.measure_count());

            let mxl = export_mxl(&sample).expect("export MXL");
            let from_zip = import_mxl(&mxl).expect("import MXL");
            assert_eq!(from_zip.meta.title, sample.meta.title);
            assert_eq!(from_zip.measure_count(), sample.measure_count());
        }
    }

    #[test]
    fn midi_export_and_quantized_import_roundtrip_samples() {
        let ode = ScoreDocument::sample_ode_to_joy();
        let mid = export_midi(&ode);
        assert_eq!(&mid[0..4], b"MThd");
        let imported = import_midi(&mid).expect("import MIDI");
        assert_eq!(imported.meta.title, "Ode to Joy");
        assert_eq!(imported.parts.len(), 1);
        assert_eq!(imported.measure_count(), 8);
        let ev0 = imported.parts[0].measures[0].voices[0].events[0];
        assert_eq!(
            imported.events[ev0].kind.primary_pitch(),
            Some(Pitch::new(DiatonicStep::E, 0, 4))
        );
    }

    #[test]
    fn partial_chord_ties_roundtrip_tacet_and_musicxml() {
        use tacet_ir::{
            Clef, EventKind, KeySignature, NoteData, ScoreMetadata, TimeSignature, TimedEvent,
        };
        let mut doc = ScoreDocument::new(ScoreMetadata {
            title: "Partial Ties".to_owned(),
            composer: String::new(),
            initial_key: KeySignature::new(0),
            initial_time: TimeSignature::new(4, 4),
            initial_tempo_bpm: 100,
        });
        doc.add_part("p1", "Piano", Clef::Treble);
        doc.alloc_measure(0);
        doc.alloc_measure(0);
        let c4 = Pitch::new(DiatonicStep::C, 0, 4);
        let e4 = Pitch::new(DiatonicStep::E, 0, 4);
        let g4 = Pitch::new(DiatonicStep::G, 0, 4);
        for (m, (tc, te, tg)) in [(0, (true, false, true)), (1, (false, false, false))] {
            doc.push_event(
                0,
                m,
                0,
                TimedEvent {
                    duration: num_rational::Ratio::new(1, 1),
                    dots: 0,
                    kind: EventKind::Chord(vec![
                        NoteData::with_tie(c4, tc),
                        NoteData::with_tie(e4, te),
                        NoteData::with_tie(g4, tg),
                    ]),
                    articulations: Default::default(),
                    ornaments: Default::default(),
                    grace_notes: Vec::new(),
                    dynamic: None,
                    tie_to_next: tc || te || tg,
                    slur: Default::default(),
                },
            );
        }

        let tacet_txt = to_tacet_string(&doc).expect("export .tacet");
        assert!(tacet_txt.contains("{c4~,e4,g4~}/1"));
        let rt_tacet = from_tacet_str(&tacet_txt).expect("import .tacet");
        let ev0 = rt_tacet.events[rt_tacet.parts[0].measures[0].voices[0].events[0]].clone();
        assert!(ev0.is_note_tied(0));
        assert!(!ev0.is_note_tied(1));
        assert!(ev0.is_note_tied(2));

        let xml = export_musicxml(&doc);
        let rt_xml = import_musicxml(&xml).expect("import musicxml");
        let xev0 = rt_xml.events[rt_xml.parts[0].measures[0].voices[0].events[0]].clone();
        assert!(xev0.is_note_tied(0));
        assert!(!xev0.is_note_tied(1));
        assert!(xev0.is_note_tied(2));
    }

    #[test]
    fn p1_spanners_ornaments_grace_pickup_nav_and_multiverse_roundtrip() {
        use tacet_ir::{
            Clef, GraceNote, KeySignature, LyricToken, NavigationMark, OrnamentSet, ScoreMetadata,
            SpannerKind, TimeSignature, TimedEvent,
        };
        let mut doc = ScoreDocument::new(ScoreMetadata {
            title: "P1 Roundtrip".to_owned(),
            composer: "Tester".to_owned(),
            initial_key: KeySignature::new(0),
            initial_time: TimeSignature::new(4, 4),
            initial_tempo_bpm: 108,
        });
        doc.add_part("p1", "Piano", Clef::Treble);
        let m0 = doc.alloc_measure(0);
        let m1 = doc.alloc_measure(0);
        doc.parts[0].measures[0].is_pickup = true;
        doc.parts[0].measures[0]
            .navigation
            .push(NavigationMark::Segno);
        doc.parts[0].measures[1]
            .navigation
            .push(NavigationMark::DcAlFine);
        doc.renumber_measures();

        let mut e0 = TimedEvent::note(Pitch::new(DiatonicStep::G, 0, 4), 4, 0);
        e0.ornaments = OrnamentSet::TRILL | OrnamentSet::MORDENT;
        e0.grace_notes = vec![GraceNote::acciaccatura(Pitch::new(DiatonicStep::A, 0, 4))];
        doc.push_event(0, 0, 0, e0);
        doc.parts[0].measures[0]
            .lyrics
            .push(LyricToken::new(0, "One", false, 1));
        doc.parts[0].measures[0]
            .lyrics
            .push(LyricToken::new(0, "Two", false, 2));

        let e1 = TimedEvent::note(Pitch::new(DiatonicStep::C, 0, 5), 1, 0);
        doc.push_event(0, 1, 0, e1);
        doc.add_spanner(
            SpannerKind::HairpinCrescendo,
            0,
            m0,
            num_rational::Ratio::new(0, 1),
            m1,
            num_rational::Ratio::new(1, 1),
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

        let txt = to_tacet_string(&doc).expect("to .tacet");
        let rt = from_tacet_str(&txt).expect("from .tacet");
        assert!(rt.parts[0].measures[0].is_pickup);
        assert_eq!(rt.parts[0].measures[0].number, 0);
        assert_eq!(rt.parts[0].measures[1].number, 1);
        assert_eq!(rt.parts[0].measures[0].lyrics.len(), 2);
        assert_eq!(rt.parts[0].measures[0].lyrics[1].verse, 2);
        assert_eq!(rt.spanners.len(), 2);
        let ev0_rt = &rt.events[rt.parts[0].measures[0].voices[0].events[0]];
        assert!(ev0_rt.ornaments.contains(OrnamentSet::TRILL));
        assert_eq!(ev0_rt.grace_notes.len(), 1);

        let xml = export_musicxml(&doc);
        let xrt = import_musicxml(&xml).expect("from musicxml");
        assert!(xrt.parts[0].measures[0].is_pickup);
        assert_eq!(xrt.parts[0].measures[0].lyrics.len(), 2);
        assert_eq!(xrt.parts[0].measures[0].lyrics[1].verse, 2);
        assert_eq!(xrt.spanners.len(), 2);
        let xev0 = &xrt.events[xrt.parts[0].measures[0].voices[0].events[0]];
        assert!(xev0.ornaments.contains(OrnamentSet::TRILL));
        assert_eq!(xev0.grace_notes.len(), 1);
    }

    #[test]
    fn part_midi_channel_gm_program_and_cc64_pedal_roundtrip() {
        use tacet_ir::{Clef, DiatonicStep, Pitch, SpannerKind, TimedEvent};

        let mut doc = ScoreDocument::sample_minuet_two_part();
        doc.parts[0].midi_channel = Some(2);
        doc.parts[0].gm_program = Some(40); // Violin
        doc.parts[1].midi_channel = Some(5);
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
        // Ensure a valid note on part 0
        if doc.parts[0].measures[0].voices[0].events.is_empty() {
            doc.push_event(
                0,
                0,
                0,
                TimedEvent::note(Pitch::new(DiatonicStep::G, 0, 4), 4, 0),
            );
        }
        let _ = Clef::Treble;

        let tacet_txt = to_tacet_string(&doc).expect("to .tacet");
        let rt = from_tacet_str(&tacet_txt).expect("from .tacet");
        assert_eq!(rt.parts[0].midi_channel, Some(2));
        assert_eq!(rt.parts[0].gm_program, Some(40));
        assert_eq!(rt.parts[1].midi_channel, Some(5));
        assert_eq!(rt.parts[1].gm_program, Some(42));

        let mid = export_midi(&rt);
        // Track 1 Program Change: 0xC2, 40; Track 2 Program Change: 0xC5, 42
        assert!(
            mid.windows(2).any(|w| w == [0xC2, 40]),
            "exported MIDI must contain Program Change ch2 -> 40"
        );
        assert!(
            mid.windows(2).any(|w| w == [0xC5, 42]),
            "exported MIDI must contain Program Change ch5 -> 42"
        );
        // CC64 sustain pedal on/off on channel 2
        assert!(
            mid.windows(3).any(|w| w == [0xB2, 64, 127]),
            "exported MIDI must contain CC64 ON on ch2"
        );
        assert!(
            mid.windows(3).any(|w| w == [0xB2, 64, 0]),
            "exported MIDI must contain CC64 OFF on ch2"
        );
    }

    #[test]
    fn rehearsal_mark_tremolo_and_glissando_roundtrip_tacet_and_musicxml() {
        use tacet_ir::{DiatonicStep, OrnamentSet, Pitch, TimedEvent};

        let mut doc = ScoreDocument::sample_ode_to_joy();
        doc.parts[0].measures[0].rehearsal_mark = Some("A".to_owned());
        let ev0_id = doc.parts[0].measures[0].voices[0].events[0];
        if let Some(ev) = doc.events.get_mut(ev0_id) {
            ev.ornaments |= OrnamentSet::TREMOLO_2 | OrnamentSet::GLISSANDO;
        }
        let _ = TimedEvent::note(Pitch::new(DiatonicStep::C, 0, 4), 4, 0);

        let txt = to_tacet_string(&doc).expect("to .tacet");
        let rt = from_tacet_str(&txt).expect("from .tacet");
        assert_eq!(rt.parts[0].measures[0].rehearsal_mark.as_deref(), Some("A"));
        let ev0_rt = &rt.events[rt.parts[0].measures[0].voices[0].events[0]];
        assert!(ev0_rt.ornaments.contains(OrnamentSet::TREMOLO_2));
        assert!(ev0_rt.ornaments.contains(OrnamentSet::GLISSANDO));

        let xml = export_musicxml(&rt);
        let xrt = import_musicxml(&xml).expect("from musicxml");
        assert_eq!(
            xrt.parts[0].measures[0].rehearsal_mark.as_deref(),
            Some("A")
        );
        let xev0 = &xrt.events[xrt.parts[0].measures[0].voices[0].events[0]];
        assert!(xev0.ornaments.contains(OrnamentSet::TREMOLO_2));
        assert!(xev0.ornaments.contains(OrnamentSet::GLISSANDO));
    }

    #[test]
    fn real_world_musescore_musicxml_and_multitrack_midi_import() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<score-partwise version="4.0">
  <work><work-title>Chamber Fixture</work-title></work>
  <part-list>
    <score-part id="P1">
      <part-name>Violin</part-name>
      <midi-instrument id="P1-I1"><midi-channel>3</midi-channel><midi-program>41</midi-program></midi-instrument>
    </score-part>
  </part-list>
  <part id="P1">
    <measure number="1">
      <attributes>
        <divisions>4</divisions>
        <key><fifths>1</fifths></key>
        <time><beats>4</beats><beat-type>4</beat-type></time>
        <clef><sign>G</sign><line>2</line></clef>
      </attributes>
      <sound tempo="128"/>
      <note><pitch><step>G</step><octave>4</octave></pitch><duration>8</duration><voice>1</voice><type>half</type></note>
      <note><pitch><step>B</step><octave>4</octave></pitch><duration>8</duration><voice>1</voice><type>half</type></note>
      <backup><duration>16</duration></backup>
      <note><pitch><step>D</step><octave>4</octave></pitch><duration>16</duration><voice>2</voice><type>whole</type></note>
    </measure>
    <measure number="2">
      <sound tempo="96"/>
      <note><pitch><step>C</step><octave>5</octave></pitch><duration>16</duration><voice>1</voice><type>whole</type></note>
    </measure>
  </part>
</score-partwise>"#;
        let doc = import_musicxml(xml).expect("import chamber musicxml");
        assert_eq!(doc.meta.title, "Chamber Fixture");
        assert_eq!(doc.meta.initial_tempo_bpm, 128);
        assert_eq!(doc.parts[0].midi_channel, Some(2));
        assert_eq!(doc.parts[0].gm_program, Some(40));
        assert_eq!(doc.parts[0].measures[0].voices.len(), 2);
        assert_eq!(
            doc.parts[0].measures[1]
                .attributes_change
                .and_then(|a| a.tempo_bpm),
            Some(96)
        );

        // Multi-track MIDI export -> import preserves per-track channel & GM program!
        let mid = export_midi(&doc);
        let mrt = import_midi(&mid).expect("import multitrack midi");
        assert_eq!(mrt.parts[0].midi_channel, Some(2));
        assert_eq!(mrt.parts[0].gm_program, Some(40));
    }

    #[test]
    fn mxl_and_midi_negative_bounds_and_malformed_inputs_return_clean_errors() {
        // 1. MXL decompression bomb: 33 MiB of zeros compresses to ~33 KiB via deflate,
        //    but `extract_mxl_musicxml` must abort at the 32 MiB ceiling without OOMing.
        let bomb_xml = " ".repeat(33 * 1024 * 1024);
        let bomb_mxl = mxl_zip::write_mxl_archive(&bomb_xml).expect("write bomb mxl");
        assert!(
            bomb_mxl.len() < 128 * 1024,
            "expected highly compressed deflate payload, got {} bytes",
            bomb_mxl.len()
        );
        let bomb_err = import_mxl(&bomb_mxl).unwrap_err();
        assert!(
            bomb_err.to_string().contains("maximum uncompressed size"),
            "unexpected mxl bomb error: {bomb_err}"
        );

        // 2. Truncated / invalid MXL headers and missing MusicXML rootfile.
        assert!(import_mxl(b"short").is_err());
        assert!(import_mxl(&[0u8; 64]).is_err());
        // Tamper `score.musicxml` (second central directory header) compression method to 99.
        let mut bad_method = export_mxl(&ScoreDocument::sample_ode_to_joy()).unwrap();
        let cd_pos = bad_method
            .windows(4)
            .rposition(|w| w == 0x0201_4b50u32.to_le_bytes())
            .expect("score.musicxml central directory header");
        bad_method[cd_pos + 10] = 99;
        bad_method[cd_pos + 11] = 0;
        let method_err = import_mxl(&bad_method).unwrap_err();
        assert!(method_err
            .to_string()
            .contains("unsupported ZIP compression method"));

        // 3. MIDI absurd tick span (> 8,192 measures) must return clean Parse error without OOM!
        let mut huge_mid = Vec::new();
        huge_mid.extend_from_slice(b"MThd");
        huge_mid.extend_from_slice(&6u32.to_be_bytes());
        huge_mid.extend_from_slice(&[0, 0, 0, 1, 0, 96]); // format 0, 1 track, 96 tpqn
        let mut trk = Vec::new();
        // NoteOn at tick 0
        trk.extend_from_slice(&[0x00, 0x90, 60, 100]);
        // NoteOff after 4-byte max VLQ delta (0x0FFFFFFF ticks = ~699,050 measures at 96 tpqn!)
        trk.extend_from_slice(&[0xFF, 0xFF, 0xFF, 0x7F, 0x80, 60, 0]);
        trk.extend_from_slice(&[0x00, 0xFF, 0x2F, 0x00]);
        huge_mid.extend_from_slice(b"MTrk");
        huge_mid.extend_from_slice(&(trk.len() as u32).to_be_bytes());
        huge_mid.extend_from_slice(&trk);
        let span_err = import_midi(&huge_mid).unwrap_err();
        assert!(
            span_err.to_string().contains("exceeds maximum limit"),
            "unexpected midi span error: {span_err}"
        );

        // 4. MIDI SMPTE division rejection, truncated MTrk, and overlong (>4-byte) VLQ rejection.
        let mut smpte = Vec::new();
        smpte.extend_from_slice(b"MThd");
        smpte.extend_from_slice(&6u32.to_be_bytes());
        smpte.extend_from_slice(&[0, 0, 0, 1, 0xE7, 0x28]); // negative SMPTE division
        assert!(import_midi(&smpte).is_err());

        let mut trunc = Vec::new();
        trunc.extend_from_slice(b"MThd");
        trunc.extend_from_slice(&6u32.to_be_bytes());
        trunc.extend_from_slice(&[0, 0, 0, 1, 0, 96]);
        trunc.extend_from_slice(b"MTrk");
        trunc.extend_from_slice(&999u32.to_be_bytes());
        trunc.extend_from_slice(&[0, 0]);
        assert!(import_midi(&trunc).is_err());

        let mut overlong_vlq = Vec::new();
        overlong_vlq.extend_from_slice(b"MThd");
        overlong_vlq.extend_from_slice(&6u32.to_be_bytes());
        overlong_vlq.extend_from_slice(&[0, 0, 0, 1, 0, 96]);
        let bad_trk = [0x81u8, 0x81, 0x81, 0x81, 0x00, 0xFF, 0x2F, 0x00];
        overlong_vlq.extend_from_slice(b"MTrk");
        overlong_vlq.extend_from_slice(&(bad_trk.len() as u32).to_be_bytes());
        overlong_vlq.extend_from_slice(&bad_trk);
        assert!(import_midi(&overlong_vlq).is_err());

        // 5. Empty-track MIDI produces a clean 1-bar rest score without panicking.
        let mut empty_mid = Vec::new();
        empty_mid.extend_from_slice(b"MThd");
        empty_mid.extend_from_slice(&6u32.to_be_bytes());
        empty_mid.extend_from_slice(&[0, 0, 0, 1, 0, 96]);
        let empty_trk = [0x00u8, 0xFF, 0x2F, 0x00];
        empty_mid.extend_from_slice(b"MTrk");
        empty_mid.extend_from_slice(&(empty_trk.len() as u32).to_be_bytes());
        empty_mid.extend_from_slice(&empty_trk);
        let empty_doc = import_midi(&empty_mid).expect("empty midi fallback");
        assert_eq!(empty_doc.measure_count(), 1);

        // 6. Malformed MusicXML & `.tacet` TOML negative inputs return clean errors.
        assert!(import_musicxml("<score-partwise><unclosed>").is_err());
        assert!(import_musicxml("<not-musicxml/>").is_err());
        assert!(from_tacet_str("not valid = = toml [[[").is_err());
    }

    #[test]
    fn rit_accel_and_grand_staff_pedal_roundtrip_across_tacet_musicxml_and_midi() {
        use tacet_ir::{
            Clef, DiatonicStep, KeySignature, Pitch, ScoreMetadata, SpannerKind, TimeSignature,
            TimedEvent,
        };

        let mut doc = ScoreDocument::new(ScoreMetadata {
            title: "Tempo & Grand Pedal".to_owned(),
            composer: String::new(),
            initial_key: KeySignature::new(0),
            initial_time: TimeSignature::new(4, 4),
            initial_tempo_bpm: 140,
        });
        doc.add_part("rh", "Right Hand", Clef::Treble);
        doc.add_part("lh", "Left Hand", Clef::Bass);
        let rh_m0 = doc.alloc_measure(0);
        let rh_m1 = doc.alloc_measure(0);
        let lh_m0 = doc.alloc_measure(1);
        let _lh_m1 = doc.alloc_measure(1);

        for m in 0..2 {
            doc.push_event(
                0,
                m,
                0,
                TimedEvent::note(Pitch::new(DiatonicStep::E, 0, 5), 1, 0),
            );
            doc.push_event(
                1,
                m,
                0,
                TimedEvent::note(Pitch::new(DiatonicStep::C, 0, 3), 1, 0),
            );
        }
        doc.add_spanner(
            SpannerKind::Ritardando,
            0,
            rh_m0,
            num_rational::Ratio::new(0, 1),
            rh_m0,
            num_rational::Ratio::new(1, 1),
            false,
        );
        doc.add_spanner(
            SpannerKind::Accelerando,
            0,
            rh_m1,
            num_rational::Ratio::new(0, 1),
            rh_m1,
            num_rational::Ratio::new(1, 1),
            false,
        );
        doc.add_spanner(
            SpannerKind::Pedal,
            1,
            lh_m0,
            num_rational::Ratio::new(0, 1),
            lh_m0,
            num_rational::Ratio::new(1, 1),
            false,
        );

        // 1. `.tacet` roundtrip
        let tacet_txt = to_tacet_string(&doc).expect("to .tacet");
        let rt = from_tacet_str(&tacet_txt).expect("from .tacet");
        assert!(rt
            .spanners
            .iter()
            .any(|s| s.kind == SpannerKind::Ritardando));
        assert!(rt
            .spanners
            .iter()
            .any(|s| s.kind == SpannerKind::Accelerando));

        // 2. MusicXML roundtrip
        let xml = export_musicxml(&doc);
        assert!(xml.contains("rit.") && xml.contains("accel."));
        let xrt = import_musicxml(&xml).expect("from musicxml");
        assert!(xrt
            .spanners
            .iter()
            .any(|s| s.kind == SpannerKind::Ritardando));
        assert!(xrt
            .spanners
            .iter()
            .any(|s| s.kind == SpannerKind::Accelerando));

        // 3. MIDI export emits stepped tempo meta events (0xFF 0x51 0x03) AND CC64 on BOTH ch 0 (RH) and ch 1 (LH)
        let mid = export_midi(&doc);
        let tempo_event_count = mid.windows(3).filter(|w| *w == [0xFF, 0x51, 0x03]).count();
        assert!(
            tempo_event_count >= 5,
            "expected stepped rit./accel. MIDI tempo meta events, got {tempo_event_count}"
        );
        assert!(
            mid.windows(3).any(|w| w == [0xB0, 64, 127]),
            "Grand Staff RH channel 0 must also receive CC64=127 in exported MIDI"
        );
        assert!(
            mid.windows(3).any(|w| w == [0xB1, 64, 127]),
            "Grand Staff LH channel 1 must receive CC64=127 in exported MIDI"
        );
    }

    #[test]
    fn guitar_tab_and_drum_kit_roundtrip_tacet_musicxml_and_midi() {
        use tacet_ir::{Clef, FretPosition};

        let tab_doc = ScoreDocument::sample_acoustic_guitar_tab();
        let drum_doc = ScoreDocument::sample_drum_kit_groove();

        // 1. Canonical `.tacet` lossless round-trip (clefs + explicit string:fret metadata).
        for sample in [&tab_doc, &drum_doc] {
            let txt = to_tacet_string(sample).expect("serialize .tacet");
            let rt = from_tacet_str(&txt).expect("deserialize .tacet");
            assert_scores_equivalent(sample, &rt);
        }
        let tab_txt = to_tacet_string(&tab_doc).unwrap();
        assert!(tab_txt.contains(r#"clef = "tab""#));
        assert!(tab_txt.contains(":6:0") && tab_txt.contains(":1:7"));
        let drum_txt = to_tacet_string(&drum_doc).unwrap();
        assert!(drum_txt.contains(r#"clef = "percussion""#));

        // 2. MusicXML 4.0 round-trip: TAB `<sign>TAB</sign>`, `<staff-lines>6</staff-lines>`, `<technical><string><fret>`.
        let tab_xml = export_musicxml(&tab_doc);
        assert!(tab_xml.contains("<sign>TAB</sign>"));
        assert!(tab_xml.contains("<staff-lines>6</staff-lines>"));
        assert!(tab_xml.contains("<technical><string>1</string><fret>12</fret></technical>"));
        let tab_rt = import_musicxml(&tab_xml).expect("import TAB MusicXML");
        assert_eq!(tab_rt.parts[0].initial_clef, Clef::Tab);
        assert_eq!(tab_rt.measure_count(), 8);
        let m4_ev0 = tab_rt.parts[0].measures[4].voices[0].events[0];
        match &tab_rt.events[m4_ev0].kind {
            tacet_ir::EventKind::Chord(notes) => {
                assert!(
                    notes
                        .iter()
                        .any(|n| n.fretted == Some(FretPosition::new(1, 12))
                            && n.pitch.to_midi() == 76),
                    "expected fretted note 1:12 in M5 beat 1 chord after MusicXML roundtrip, got {notes:?}"
                );
            }
            other => {
                panic!("expected fretted chord with 1:12 after MusicXML roundtrip, got {other:?}")
            }
        }
        let m4_ev3 = tab_rt.parts[0].measures[4].voices[0].events[3];
        match &tab_rt.events[m4_ev3].kind {
            tacet_ir::EventKind::Note(n) => {
                assert_eq!(n.fretted, Some(FretPosition::new(1, 10)));
                assert_eq!(n.pitch.to_midi(), 74);
            }
            other => panic!("expected fretted note 1:10 after MusicXML roundtrip, got {other:?}"),
        }

        // 3. MusicXML 4.0 round-trip: Percussion `<sign>percussion</sign>`, `<unpitched>`, `<notehead>x/circle-x</notehead>`, `<midi-channel>10</midi-channel>`.
        let drum_xml = export_musicxml(&drum_doc);
        assert!(drum_xml.contains("<sign>percussion</sign>"));
        assert!(drum_xml.contains("<midi-channel>10</midi-channel>"));
        assert!(drum_xml.contains("<unpitched>"));
        assert!(drum_xml.contains("<notehead>x</notehead>"));
        assert!(drum_xml.contains("<notehead>circle-x</notehead>"));
        let drum_rt = import_musicxml(&drum_xml).expect("import Percussion MusicXML");
        assert_eq!(drum_rt.parts[0].initial_clef, Clef::Percussion);
        assert_eq!(drum_rt.parts[0].effective_midi_channel(0), 9);
        assert_eq!(drum_rt.measure_count(), 8);
        // Verify Open Hi-Hat (`oh`, MIDI 46) survives `<unpitched>G5 + circle-x` round-trip!
        let m1_last = *drum_rt.parts[0].measures[1].voices[0]
            .events
            .last()
            .unwrap();
        assert_eq!(
            drum_rt.events[m1_last]
                .kind
                .primary_pitch()
                .map(|p| p.to_midi()),
            Some(46),
            "open hi-hat (MIDI 46) must round-trip via <unpitched> + <notehead>circle-x</notehead>"
        );

        // 4. Standard MIDI export + re-import detects channel 9 as `Clef::Percussion`.
        let drum_mid = export_midi(&drum_doc);
        assert!(
            drum_mid
                .windows(3)
                .any(|w| w == [0x99, 36, 88] || w[0] == 0x99),
            "exported drum MIDI must emit note-on messages on channel 9 (0x99)"
        );
        let drum_mid_rt = import_midi(&drum_mid).expect("re-import drum MIDI");
        assert_eq!(drum_mid_rt.parts[0].initial_clef, Clef::Percussion);
        assert_eq!(drum_mid_rt.parts[0].midi_channel, Some(9));
    }
}
