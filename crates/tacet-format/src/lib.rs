//! Canonical `.tacet` format persistence and external notation codecs (ABC).

pub mod abc;
pub mod canonical;
pub mod guitar_pro;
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
pub use guitar_pro::{export_gp, export_gp5, import_guitar_pro};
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

    #[test]
    fn guitar_techniques_tunings_capo_and_chord_diagrams_roundtrip_tacet_and_musicxml() {
        use num_rational::Ratio;
        use tacet_ir::{
            standard_guitar_chord_fretboard, AnchoredChordSymbol, Clef, EventKind, FretPosition,
            GuitarHarmonicKind, GuitarSlideKind, GuitarTechnique, KeySignature, NoteData,
            ScoreMetadata, SlurRole, SpannerKind, TimeSignature, TimedEvent,
            BASS_4_STRING_TUNING_MIDI, DROP_D_GUITAR_TUNING_MIDI,
        };

        let mut doc = ScoreDocument::new(ScoreMetadata {
            title: "Guitar Techniques Roundtrip".to_owned(),
            composer: "Tacet".to_owned(),
            initial_key: KeySignature::new(0),
            initial_time: TimeSignature::new(4, 4),
            initial_tempo_bpm: 112,
        });
        let p_gtr = doc.add_part("gtr", "Lead Guitar", Clef::Tab);
        doc.parts[p_gtr].string_tuning = Some(DROP_D_GUITAR_TUNING_MIDI.to_vec());
        doc.parts[p_gtr].capo_fret = 2;
        doc.parts[p_gtr].show_chord_diagrams = true;
        let m0 = doc.alloc_measure(p_gtr);

        let fb_am = standard_guitar_chord_fretboard("Am").expect("Am diagram");
        doc.parts[p_gtr].measures[0].chords = vec![AnchoredChordSymbol::with_fretboard(
            Ratio::new(0, 1),
            "Am",
            fb_am.clone(),
        )];

        let key = KeySignature::new(0);
        let mk = |s: u8, f: u8, tech: GuitarTechnique| {
            let p = FretPosition::new(s, f).pitch_in_key_with_tuning(
                key,
                &DROP_D_GUITAR_TUNING_MIDI,
                2,
            );
            let mut nd = NoteData::with_fret(p, s, f, false);
            nd.technique = tech;
            nd
        };

        let mut ev0 = TimedEvent::note(Pitch::new(DiatonicStep::E, 0, 4), 4, 0);
        ev0.kind = EventKind::Note(mk(
            2,
            8,
            GuitarTechnique {
                bend_quarter_tones: 4,
                bend_release: true,
                ..Default::default()
            },
        ));
        let mut ev1 = TimedEvent::note(Pitch::new(DiatonicStep::E, 0, 4), 4, 0);
        ev1.kind = EventKind::Note(mk(
            1,
            12,
            GuitarTechnique {
                harmonic: Some(GuitarHarmonicKind::Natural),
                ..Default::default()
            },
        ));
        let mut ev2 = TimedEvent::note(Pitch::new(DiatonicStep::E, 0, 4), 4, 0);
        ev2.kind = EventKind::Note(mk(
            3,
            5,
            GuitarTechnique {
                slide: Some(GuitarSlideKind::LegatoUp),
                hammer_pull: true,
                ..Default::default()
            },
        ));
        ev2.slur = SlurRole::Start;
        let mut ev3 = TimedEvent::note(Pitch::new(DiatonicStep::E, 0, 4), 4, 0);
        ev3.kind = EventKind::Note(mk(
            6,
            0,
            GuitarTechnique {
                dead_note: true,
                palm_mute: true,
                ..Default::default()
            },
        ));
        ev3.slur = SlurRole::End;
        for ev in [ev0, ev1, ev2, ev3] {
            doc.push_event(p_gtr, 0, 0, ev);
        }
        doc.add_spanner(
            SpannerKind::PalmMute,
            p_gtr,
            m0,
            Ratio::new(0, 1),
            m0,
            Ratio::new(1, 1),
            false,
        );

        let p_bass = doc.add_part("bass", "Electric Bass", Clef::Tab);
        doc.parts[p_bass].string_tuning = Some(BASS_4_STRING_TUNING_MIDI.to_vec());
        doc.alloc_measure(p_bass);
        let bp =
            FretPosition::new(4, 0).pitch_in_key_with_tuning(key, &BASS_4_STRING_TUNING_MIDI, 0);
        let mut bev = TimedEvent::note(bp, 1, 0);
        bev.kind = EventKind::Note(NoteData::with_fret(bp, 4, 0, false));
        doc.push_event(p_bass, 0, 0, bev);

        // 1. Canonical `.tacet` round-trip
        let txt = to_tacet_string(&doc).expect("serialize .tacet");
        let rt = from_tacet_str(&txt).expect("parse .tacet");
        assert_eq!(
            rt.parts[0].string_tuning.as_deref(),
            Some(&DROP_D_GUITAR_TUNING_MIDI[..])
        );
        assert_eq!(rt.parts[0].capo_fret, 2);
        assert!(rt.parts[0].show_chord_diagrams);
        assert_eq!(
            rt.parts[0].measures[0].chords[0].fretboard,
            Some(fb_am.clone())
        );
        assert_eq!(
            rt.parts[1].string_tuning.as_deref(),
            Some(&BASS_4_STRING_TUNING_MIDI[..])
        );
        assert_eq!(rt.spanners.len(), 1);
        assert_eq!(rt.spanners[0].kind, SpannerKind::PalmMute);
        let rt_evs = &rt.parts[0].measures[0].voices[0].events;
        if let EventKind::Note(n0) = &rt.events[rt_evs[0]].kind {
            assert_eq!(n0.technique.bend_quarter_tones, 4);
            assert!(n0.technique.bend_release);
        } else {
            panic!("expected note 0");
        }
        if let EventKind::Note(n1) = &rt.events[rt_evs[1]].kind {
            assert_eq!(n1.technique.harmonic, Some(GuitarHarmonicKind::Natural));
        } else {
            panic!("expected note 1");
        }
        if let EventKind::Note(n2) = &rt.events[rt_evs[2]].kind {
            assert_eq!(n2.technique.slide, Some(GuitarSlideKind::LegatoUp));
            assert!(n2.technique.hammer_pull);
        } else {
            panic!("expected note 2");
        }
        if let EventKind::Note(n3) = &rt.events[rt_evs[3]].kind {
            assert!(n3.technique.dead_note);
            assert!(n3.technique.palm_mute);
        } else {
            panic!("expected note 3");
        }

        // 2. MusicXML 4.0 round-trip
        let xml = export_musicxml(&doc);
        assert!(xml.contains("<capo>2</capo>"));
        assert!(xml.contains("<staff-lines>4</staff-lines>"));
        assert!(xml.contains("<bend-alter>2</bend-alter>"));
        assert!(xml.contains("<release/>"));
        assert!(xml.contains("<harmonic><natural/></harmonic>"));
        assert!(xml.contains("<frame-strings>6</frame-strings>"));
        let xrt = import_musicxml(&xml).expect("re-import MusicXML");
        assert_eq!(xrt.parts[0].capo_fret, 2);
        assert_eq!(
            xrt.parts[0].string_tuning.as_deref(),
            Some(&DROP_D_GUITAR_TUNING_MIDI[..])
        );
        assert_eq!(
            xrt.parts[1].string_tuning.as_deref(),
            Some(&BASS_4_STRING_TUNING_MIDI[..])
        );
        assert_eq!(xrt.parts[0].measures[0].chords[0].fretboard, Some(fb_am));
        let xevs = &xrt.parts[0].measures[0].voices[0].events;
        if let EventKind::Note(n0) = &xrt.events[xevs[0]].kind {
            assert_eq!(n0.technique.bend_quarter_tones, 4);
            assert!(n0.technique.bend_release);
        } else {
            panic!("expected xml note 0");
        }
        if let EventKind::Note(n1) = &xrt.events[xevs[1]].kind {
            assert_eq!(n1.technique.harmonic, Some(GuitarHarmonicKind::Natural));
        } else {
            panic!("expected xml note 1");
        }
        if let EventKind::Note(n3) = &xrt.events[xevs[3]].kind {
            assert!(n3.technique.dead_note);
            assert!(n3.technique.palm_mute);
        } else {
            panic!("expected xml note 3");
        }
        assert!(xrt
            .spanners
            .iter()
            .any(|sp| sp.kind == SpannerKind::PalmMute));
    }

    #[test]
    fn guitar_pro_gp7_gp5_gp4_gp3_multitrack_techniques_and_negative_bounds() {
        use num_rational::Ratio;
        use tacet_ir::{
            standard_guitar_chord_fretboard, AnchoredChordSymbol, Clef, EventKind, FretPosition,
            GuitarHarmonicKind, GuitarSlideKind, GuitarTechnique, KeySignature, NoteData,
            ScoreMetadata, TimeSignature, TimedEvent, BASS_4_STRING_TUNING_MIDI,
            DROP_D_GUITAR_TUNING_MIDI,
        };

        let mut doc = ScoreDocument::new(ScoreMetadata {
            title: "GP Full-Band Fixture".to_owned(),
            composer: "Tacet QA".to_owned(),
            initial_key: KeySignature::new(0),
            initial_time: TimeSignature::new(4, 4),
            initial_tempo_bpm: 118,
        });
        let p_gtr = doc.add_part("gtr", "Lead Guitar", Clef::Tab);
        doc.parts[p_gtr].string_tuning = Some(DROP_D_GUITAR_TUNING_MIDI.to_vec());
        doc.parts[p_gtr].capo_fret = 2;
        doc.parts[p_gtr].show_chord_diagrams = true;
        doc.parts[p_gtr].gm_program = Some(29);
        doc.alloc_measure(p_gtr);

        let fb_am = standard_guitar_chord_fretboard("Am").expect("Am");
        doc.parts[p_gtr].measures[0].chords = vec![AnchoredChordSymbol::with_fretboard(
            Ratio::new(0, 1),
            "Am",
            fb_am.clone(),
        )];
        let key = KeySignature::new(0);
        let mk_gtr = |s: u8, f: u8, tech: GuitarTechnique| {
            let p = FretPosition::new(s, f).pitch_in_key_with_tuning(
                key,
                &DROP_D_GUITAR_TUNING_MIDI,
                2,
            );
            let mut nd = NoteData::with_fret(p, s, f, false);
            nd.technique = tech;
            let mut ev = TimedEvent::note(p, 4, 0);
            ev.kind = EventKind::Note(nd);
            ev
        };
        doc.push_event(
            p_gtr,
            0,
            0,
            mk_gtr(
                2,
                8,
                GuitarTechnique {
                    bend_quarter_tones: 4,
                    bend_release: true,
                    ..Default::default()
                },
            ),
        );
        doc.push_event(
            p_gtr,
            0,
            0,
            mk_gtr(
                1,
                12,
                GuitarTechnique {
                    harmonic: Some(GuitarHarmonicKind::Natural),
                    ..Default::default()
                },
            ),
        );
        doc.push_event(
            p_gtr,
            0,
            0,
            mk_gtr(
                3,
                5,
                GuitarTechnique {
                    slide: Some(GuitarSlideKind::LegatoUp),
                    hammer_pull: true,
                    ..Default::default()
                },
            ),
        );
        doc.push_event(
            p_gtr,
            0,
            0,
            mk_gtr(
                6,
                0,
                GuitarTechnique {
                    dead_note: true,
                    palm_mute: true,
                    ..Default::default()
                },
            ),
        );

        let p_bass = doc.add_part("bass", "4-Str Bass", Clef::Tab);
        doc.parts[p_bass].string_tuning = Some(BASS_4_STRING_TUNING_MIDI.to_vec());
        doc.parts[p_bass].gm_program = Some(33);
        doc.alloc_measure(p_bass);
        let bp =
            FretPosition::new(4, 3).pitch_in_key_with_tuning(key, &BASS_4_STRING_TUNING_MIDI, 0);
        let mut bev = TimedEvent::note(bp, 1, 0);
        bev.kind = EventKind::Note(NoteData::with_fret(bp, 4, 3, false));
        doc.push_event(p_bass, 0, 0, bev);

        let p_drums = doc.add_part("drums", "Drum Kit", Clef::Percussion);
        doc.parts[p_drums].midi_channel = Some(9);
        doc.alloc_measure(p_drums);
        for drum_midi in [36u8, 38, 42, 46] {
            doc.push_event(
                p_drums,
                0,
                0,
                TimedEvent::note(Pitch::from_midi_with_key(drum_midi, key), 4, 0),
            );
        }

        // 1. GP7/GP8 `.gp` (PKZIP + Content/score.gpif) round-trip
        let gp_zip = export_gp(&doc).expect("export .gp");
        assert_eq!(&gp_zip[0..4], b"PK\x03\x04");
        let rt_gp = import_guitar_pro(&gp_zip).expect("import .gp");
        assert_eq!(rt_gp.meta.title, "GP Full-Band Fixture");
        assert_eq!(rt_gp.parts.len(), 3);
        assert_eq!(rt_gp.parts[0].initial_clef, Clef::Tab);
        assert_eq!(rt_gp.parts[0].capo_fret, 2);
        assert_eq!(
            rt_gp.parts[0].string_tuning.as_deref(),
            Some(&DROP_D_GUITAR_TUNING_MIDI[..])
        );
        assert_eq!(
            rt_gp.parts[0].measures[0].chords[0].fretboard,
            Some(fb_am.clone())
        );
        assert_eq!(
            rt_gp.parts[1].string_tuning.as_deref(),
            Some(&BASS_4_STRING_TUNING_MIDI[..])
        );
        assert_eq!(rt_gp.parts[2].initial_clef, Clef::Percussion);
        assert_eq!(rt_gp.parts[2].midi_channel, Some(9));
        let gp_e0 = &rt_gp.events[rt_gp.parts[0].measures[0].voices[0].events[0]];
        if let EventKind::Note(n) = &gp_e0.kind {
            assert_eq!(n.technique.bend_quarter_tones, 4);
            assert!(n.technique.bend_release);
        } else {
            panic!("expected GP7 bend note");
        }
        let gp_e3 = &rt_gp.events[rt_gp.parts[0].measures[0].voices[0].events[3]];
        if let EventKind::Note(n) = &gp_e3.kind {
            assert!(n.technique.dead_note && n.technique.palm_mute);
        } else {
            panic!("expected GP7 dead+pm note");
        }

        // 2. Binary GP5.10 `.gp5` round-trip
        let gp5_bytes = export_gp5(&doc);
        let rt_gp5 = import_guitar_pro(&gp5_bytes).expect("import .gp5");
        assert_eq!(rt_gp5.meta.title, "GP Full-Band Fixture");
        assert_eq!(rt_gp5.parts.len(), 3);
        assert_eq!(rt_gp5.parts[0].capo_fret, 2);
        assert_eq!(
            rt_gp5.parts[0].string_tuning.as_deref(),
            Some(&DROP_D_GUITAR_TUNING_MIDI[..])
        );
        assert_eq!(rt_gp5.parts[0].measures[0].chords[0].fretboard, Some(fb_am));
        assert_eq!(
            rt_gp5.parts[1].string_tuning.as_deref(),
            Some(&BASS_4_STRING_TUNING_MIDI[..])
        );
        assert_eq!(rt_gp5.parts[2].initial_clef, Clef::Percussion);
        let g5_e1 = &rt_gp5.events[rt_gp5.parts[0].measures[0].voices[0].events[1]];
        if let EventKind::Note(n) = &g5_e1.kind {
            assert_eq!(n.technique.harmonic, Some(GuitarHarmonicKind::Natural));
        } else {
            panic!("expected GP5 harmonic note");
        }

        // 3. Minimal valid GP3 & GP4 binary headers parse cleanly
        let build_minimal_gp3_or_gp4 = |ver: &str, is_gp4: bool| -> Vec<u8> {
            let mut b = Vec::new();
            let vb = ver.as_bytes();
            b.push(vb.len() as u8);
            b.extend_from_slice(vb);
            b.extend(std::iter::repeat_n(0u8, 30 - vb.len()));
            // 8 strings (title..instructions)
            for idx in 0..8 {
                let s = if idx == 0 { "Legacy GP" } else { "" };
                b.extend_from_slice(&((s.len() + 1) as i32).to_le_bytes());
                b.push(s.len() as u8);
                b.extend_from_slice(s.as_bytes());
            }
            b.extend_from_slice(&0i32.to_le_bytes()); // notices
            b.push(0); // triplet feel
            if is_gp4 {
                b.extend_from_slice(&0i32.to_le_bytes()); // lyric track
                for _ in 0..5 {
                    b.extend_from_slice(&1i32.to_le_bytes());
                    b.extend_from_slice(&0i32.to_le_bytes());
                }
            }
            b.extend_from_slice(&120i32.to_le_bytes()); // tempo
            b.extend_from_slice(&0i32.to_le_bytes()); // key
            if is_gp4 {
                b.push(0); // octave
            }
            for _ in 0..64 {
                b.extend_from_slice(&25i32.to_le_bytes());
                b.extend_from_slice(&[13, 8, 0, 0, 0, 0, 0, 0]);
            }
            b.extend_from_slice(&1i32.to_le_bytes()); // 1 measure
            b.extend_from_slice(&1i32.to_le_bytes()); // 1 track
                                                      // Measure 0 header: 4/4
            b.push(0x03);
            b.push(4);
            b.push(4);
            // Track 0 header
            b.push(0x00);
            let tn = b"Guitar";
            b.push(tn.len() as u8);
            b.extend_from_slice(tn);
            b.extend(std::iter::repeat_n(0u8, 40 - tn.len()));
            b.extend_from_slice(&6i32.to_le_bytes());
            for midi in [64i32, 59, 55, 50, 45, 40, 40] {
                b.extend_from_slice(&midi.to_le_bytes());
            }
            b.extend_from_slice(&1i32.to_le_bytes());
            b.extend_from_slice(&1i32.to_le_bytes());
            b.extend_from_slice(&2i32.to_le_bytes());
            b.extend_from_slice(&24i32.to_le_bytes());
            b.extend_from_slice(&0i32.to_le_bytes());
            b.extend_from_slice(&[0u8; 4]);
            // Measure 0, Track 0: 1 whole note on string 1 fret 5
            b.extend_from_slice(&1i32.to_le_bytes()); // 1 beat
            b.push(0x00); // bflags
            b.push((-2i8) as u8); // whole
            b.push(1u8 << 6); // string 1
            b.push(0x20); // nflags (type + fret)
            b.push(1); // normal
            b.push(5); // fret 5
            b
        };
        for (ver, is_gp4) in [
            ("FICHIER GUITAR PRO v3.00", false),
            ("FICHIER GUITAR PRO v4.06", true),
        ] {
            let parsed = import_guitar_pro(&build_minimal_gp3_or_gp4(ver, is_gp4))
                .unwrap_or_else(|e| panic!("import {ver} failed: {e}"));
            assert_eq!(parsed.meta.title, "Legacy GP");
            assert_eq!(parsed.measure_count(), 1);
            let ev0 = &parsed.events[parsed.parts[0].measures[0].voices[0].events[0]];
            if let EventKind::Note(n) = &ev0.kind {
                assert_eq!(n.fretted, Some(FretPosition::new(1, 5)));
            } else {
                panic!("expected fretted note from {ver}");
            }
        }

        // 4. Negative / truncated / malformed Guitar Pro inputs return clean errors without panicking
        assert!(import_guitar_pro(b"").is_err());
        assert!(import_guitar_pro(b"not a guitar pro file").is_err());
        assert!(import_guitar_pro(&gp5_bytes[..40]).is_err());
        assert!(import_guitar_pro(&gp_zip[..16]).is_err());
    }

    #[test]
    fn v011_mixer_and_advanced_guitar_drum_techniques_roundtrip_all_formats() {
        use tacet_ir::{
            Clef, EventKind, GuitarBrushDirection, GuitarTechnique, KeySignature, NoteData,
            ScoreMetadata, SpannerKind, TimeSignature, TimedEvent,
        };

        let mut doc = ScoreDocument::new(ScoreMetadata {
            title: "Advanced Techniques & Mixer".to_owned(),
            composer: "Tacet QA".to_owned(),
            initial_key: KeySignature::new(0),
            initial_time: TimeSignature::new(4, 4),
            initial_tempo_bpm: 118,
        });
        let p_tab = doc.add_part("g1", "Lead Guitar", Clef::Tab);
        doc.parts[p_tab].gm_program = Some(29);
        doc.parts[p_tab].volume = 84;
        doc.parts[p_tab].pan = 32;
        let m0 = doc.alloc_measure(p_tab);

        let mut n_vib = NoteData::with_fret(Pitch::new(DiatonicStep::E, 0, 5), 1, 12, false);
        n_vib.technique = GuitarTechnique {
            vibrato: true,
            ..Default::default()
        };
        let mut n_tap = NoteData::with_fret(Pitch::new(DiatonicStep::G, 0, 5), 1, 15, false);
        n_tap.technique = GuitarTechnique {
            tap: true,
            let_ring: true,
            ..Default::default()
        };
        let mut n_ghost = NoteData::with_fret(Pitch::new(DiatonicStep::B, 0, 4), 2, 12, false);
        n_ghost.technique = GuitarTechnique {
            ghost_note: true,
            ..Default::default()
        };
        let mut c1 = NoteData::with_fret(Pitch::new(DiatonicStep::E, 0, 3), 6, 0, false);
        c1.technique.brush = Some(GuitarBrushDirection::Down);
        let mut c2 = NoteData::with_fret(Pitch::new(DiatonicStep::B, 0, 3), 5, 2, false);
        c2.technique.brush = Some(GuitarBrushDirection::Down);

        doc.push_event(
            p_tab,
            0,
            0,
            TimedEvent {
                duration: num_rational::Ratio::new(1, 4),
                dots: 0,
                kind: EventKind::Note(n_vib),
                articulations: Default::default(),
                ornaments: Default::default(),
                grace_notes: Vec::new(),
                dynamic: None,
                tie_to_next: false,
                slur: Default::default(),
            },
        );
        doc.push_event(
            p_tab,
            0,
            0,
            TimedEvent {
                duration: num_rational::Ratio::new(1, 4),
                dots: 0,
                kind: EventKind::Note(n_tap),
                articulations: Default::default(),
                ornaments: Default::default(),
                grace_notes: Vec::new(),
                dynamic: None,
                tie_to_next: false,
                slur: Default::default(),
            },
        );
        doc.push_event(
            p_tab,
            0,
            0,
            TimedEvent {
                duration: num_rational::Ratio::new(1, 4),
                dots: 0,
                kind: EventKind::Note(n_ghost),
                articulations: Default::default(),
                ornaments: Default::default(),
                grace_notes: Vec::new(),
                dynamic: None,
                tie_to_next: false,
                slur: Default::default(),
            },
        );
        doc.push_event(
            p_tab,
            0,
            0,
            TimedEvent {
                duration: num_rational::Ratio::new(1, 4),
                dots: 0,
                kind: EventKind::Chord(vec![c1, c2]),
                articulations: Default::default(),
                ornaments: Default::default(),
                grace_notes: Vec::new(),
                dynamic: None,
                tie_to_next: false,
                slur: Default::default(),
            },
        );
        doc.add_spanner(
            SpannerKind::LetRing,
            p_tab,
            m0,
            num_rational::Ratio::new(1, 4),
            m0,
            num_rational::Ratio::new(1, 2),
            false,
        );

        let p_drum = doc.add_part("d1", "Drums", Clef::Percussion);
        doc.parts[p_drum].midi_channel = Some(9);
        doc.alloc_measure(p_drum);
        let mut snare_ghost = NoteData::new(Pitch::from_midi_with_key(38, KeySignature::new(0)));
        snare_ghost.technique.ghost_note = true;
        doc.push_event(
            p_drum,
            0,
            0,
            TimedEvent {
                duration: num_rational::Ratio::new(1, 1),
                dots: 0,
                kind: EventKind::Note(snare_ghost),
                articulations: Default::default(),
                ornaments: Default::default(),
                grace_notes: Vec::new(),
                dynamic: None,
                tie_to_next: false,
                slur: Default::default(),
            },
        );

        // 1. Canonical `.tacet` round-trip
        let tacet_txt = to_tacet_string(&doc).expect("export .tacet");
        assert!(tacet_txt.contains("volume = 84"));
        assert!(tacet_txt.contains("pan = 32"));
        assert!(tacet_txt.contains("|vib"));
        assert!(tacet_txt.contains("|tap;lr"));
        assert!(tacet_txt.contains("|gh"));
        assert!(tacet_txt.contains("|bd"));
        let rt_tacet = from_tacet_str(&tacet_txt).expect("import .tacet");
        assert_eq!(rt_tacet.parts[0].volume, 84);
        assert_eq!(rt_tacet.parts[0].pan, 32);
        assert_eq!(rt_tacet.spanners.len(), 1);
        assert_eq!(rt_tacet.spanners[0].kind, SpannerKind::LetRing);
        let tc_e0 = &rt_tacet.events[rt_tacet.parts[0].measures[0].voices[0].events[0]];
        let tc_e1 = &rt_tacet.events[rt_tacet.parts[0].measures[0].voices[0].events[1]];
        let tc_e2 = &rt_tacet.events[rt_tacet.parts[0].measures[0].voices[0].events[2]];
        let tc_e3 = &rt_tacet.events[rt_tacet.parts[0].measures[0].voices[0].events[3]];
        let tc_drum = &rt_tacet.events[rt_tacet.parts[1].measures[0].voices[0].events[0]];
        assert!(matches!(&tc_e0.kind, EventKind::Note(n) if n.technique.vibrato));
        assert!(
            matches!(&tc_e1.kind, EventKind::Note(n) if n.technique.tap && n.technique.let_ring)
        );
        assert!(matches!(&tc_e2.kind, EventKind::Note(n) if n.technique.ghost_note));
        assert!(
            matches!(&tc_e3.kind, EventKind::Chord(ns) if ns.iter().all(|n| n.technique.brush == Some(GuitarBrushDirection::Down)))
        );
        assert!(matches!(&tc_drum.kind, EventKind::Note(n) if n.technique.ghost_note));

        // Regression: `bd` / `bu` brush tokens must never be shadowed by `b<u8>` / `br<u8>` bend prefixes.
        let combo_tacet = r#"
[score]
version = 1
title = "Brush Bend Combo"
key = "C"
time = "4/4"
tempo = 120

[[part]]
id = "g1"
name = "Guitar"
clef = "tab"

[part.measures."0001"]
voices = ["e4:1:0|b4;bd/2 e4:1:0|br2;bu/2"]
"#;
        let combo_doc = from_tacet_str(combo_tacet).expect("parse brush+bend combo .tacet");
        let combo_evs = &combo_doc.parts[0].measures[0].voices[0].events;
        assert!(matches!(
            &combo_doc.events[combo_evs[0]].kind,
            EventKind::Note(n)
                if n.technique.bend_quarter_tones == 4
                    && !n.technique.bend_release
                    && n.technique.brush == Some(GuitarBrushDirection::Down)
        ));
        assert!(matches!(
            &combo_doc.events[combo_evs[1]].kind,
            EventKind::Note(n)
                if n.technique.bend_quarter_tones == 2
                    && n.technique.bend_release
                    && n.technique.brush == Some(GuitarBrushDirection::Up)
        ));

        // 2. MusicXML 4.0 round-trip
        let xml = export_musicxml(&doc);
        assert!(xml.contains("<volume>"));
        assert!(xml.contains("<pan>"));
        assert!(xml.contains("<wavy-line"));
        assert!(xml.contains("<tap>T</tap>"));
        assert!(xml.contains(r#"parentheses="yes""#));
        assert!(xml.contains(r#"<arpeggiate direction="down"/>"#));
        let rt_xml = import_musicxml(&xml).expect("import MusicXML");
        assert!((rt_xml.parts[0].volume as i16 - 84).abs() <= 1);
        assert!((rt_xml.parts[0].pan as i16 - 32).abs() <= 1);
        assert!(rt_xml
            .spanners
            .iter()
            .any(|s| s.kind == SpannerKind::LetRing));
        let xm_e0 = &rt_xml.events[rt_xml.parts[0].measures[0].voices[0].events[0]];
        let xm_e1 = &rt_xml.events[rt_xml.parts[0].measures[0].voices[0].events[1]];
        let xm_e2 = &rt_xml.events[rt_xml.parts[0].measures[0].voices[0].events[2]];
        let xm_e3 = &rt_xml.events[rt_xml.parts[0].measures[0].voices[0].events[3]];
        let xm_drum = &rt_xml.events[rt_xml.parts[1].measures[0].voices[0].events[0]];
        assert!(matches!(&xm_e0.kind, EventKind::Note(n) if n.technique.vibrato));
        assert!(
            matches!(&xm_e1.kind, EventKind::Note(n) if n.technique.tap && n.technique.let_ring)
        );
        assert!(matches!(&xm_e2.kind, EventKind::Note(n) if n.technique.ghost_note));
        assert!(
            matches!(&xm_e3.kind, EventKind::Chord(ns) if ns[0].technique.brush == Some(GuitarBrushDirection::Down))
        );
        assert!(matches!(&xm_drum.kind, EventKind::Note(n) if n.technique.ghost_note));

        // 3. MIDI CC 7 & CC 10 presence
        let mid = export_midi(&doc);
        assert!(mid.windows(3).any(|w| w == [0xB0, 7, 84]));
        assert!(mid.windows(3).any(|w| w == [0xB0, 10, 32]));

        // 4. GP7/GP8 `.gp` round-trip
        let gp_bytes = export_gp(&doc).expect("export .gp");
        let rt_gp = import_guitar_pro(&gp_bytes).expect("import .gp");
        assert_eq!(rt_gp.parts[0].volume, 84);
        assert_eq!(rt_gp.parts[0].pan, 32);
        let gp0 = &rt_gp.events[rt_gp.parts[0].measures[0].voices[0].events[0]];
        let gp1 = &rt_gp.events[rt_gp.parts[0].measures[0].voices[0].events[1]];
        let gp2 = &rt_gp.events[rt_gp.parts[0].measures[0].voices[0].events[2]];
        let gp3 = &rt_gp.events[rt_gp.parts[0].measures[0].voices[0].events[3]];
        let gp_d = &rt_gp.events[rt_gp.parts[1].measures[0].voices[0].events[0]];
        assert!(matches!(&gp0.kind, EventKind::Note(n) if n.technique.vibrato));
        assert!(matches!(&gp1.kind, EventKind::Note(n) if n.technique.tap && n.technique.let_ring));
        assert!(matches!(&gp2.kind, EventKind::Note(n) if n.technique.ghost_note));
        assert!(
            matches!(&gp3.kind, EventKind::Chord(ns) if ns[0].technique.brush == Some(GuitarBrushDirection::Down))
        );
        assert!(matches!(&gp_d.kind, EventKind::Note(n) if n.technique.ghost_note));

        // 5. GP5.10 `.gp5` round-trip
        let gp5_bytes = export_gp5(&doc);
        let rt_gp5 = import_guitar_pro(&gp5_bytes).expect("import .gp5");
        assert!((rt_gp5.parts[0].volume as i16 - 84).abs() <= 5);
        assert!((rt_gp5.parts[0].pan as i16 - 32).abs() <= 5);
        let g5_0 = &rt_gp5.events[rt_gp5.parts[0].measures[0].voices[0].events[0]];
        let g5_1 = &rt_gp5.events[rt_gp5.parts[0].measures[0].voices[0].events[1]];
        let g5_2 = &rt_gp5.events[rt_gp5.parts[0].measures[0].voices[0].events[2]];
        let g5_3 = &rt_gp5.events[rt_gp5.parts[0].measures[0].voices[0].events[3]];
        let g5_d = &rt_gp5.events[rt_gp5.parts[1].measures[0].voices[0].events[0]];
        assert!(matches!(&g5_0.kind, EventKind::Note(n) if n.technique.vibrato));
        assert!(
            matches!(&g5_1.kind, EventKind::Note(n) if n.technique.tap && n.technique.let_ring)
        );
        assert!(matches!(&g5_2.kind, EventKind::Note(n) if n.technique.ghost_note));
        assert!(
            matches!(&g5_3.kind, EventKind::Chord(ns) if ns[0].technique.brush == Some(GuitarBrushDirection::Down))
        );
        assert!(matches!(&g5_d.kind, EventKind::Note(n) if n.technique.ghost_note));
    }
}
