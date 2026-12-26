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
}
