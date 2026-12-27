//! Canonical score intermediate representation (IR), transactions, and undo history for Tacet.

pub mod duration;
pub mod model;
pub mod pitch;
pub mod samples;
pub mod theory;
pub mod transaction;

pub const IR_SCHEMA_VERSION: u32 = 1;

pub use duration::{
    decompose_duration, decompose_tuplet, duration_from_denom_and_dots, duration_to_quarters,
    eighth, format_duration_token, half, parse_duration_token, quarter, sixteenth,
    split_duration_into_standard_atoms, thirty_second, tuplet_duration, whole, MusicalDuration,
};
pub use model::{
    AnchoredChordSymbol, ArticulationSet, DynamicMark, EventId, EventKind, GraceNote, LyricToken,
    Measure, MeasureAttributes, MeasureId, MeasureRepeat, NavigationMark, NoteData, OrnamentSet,
    Part, ScoreDocument, ScoreMetadata, ScoreSpanner, SlurRole, SpannerKind, TimedEvent, Voice,
};
pub use pitch::{DiatonicStep, IrError, Pitch};
pub use theory::{transpose_chord_symbol, Clef, KeySignature, TimeSignature};
pub use transaction::{
    DirtySummary, DocumentHistory, EditOrigin, ScoreOp, ScoreTransaction, VoiceEventSpec,
};

#[cfg(test)]
mod tests {
    use super::*;
    use num_rational::Ratio;

    #[test]
    fn pitch_midi_and_canonical_roundtrip() {
        let middle_c = Pitch::new(DiatonicStep::C, 0, 4);
        assert_eq!(middle_c.to_midi(), 60);
        assert_eq!(middle_c.to_canonical_string(), "c4");
        assert_eq!(Pitch::from_canonical_str("C4").unwrap(), middle_c);

        let f_sharp = Pitch::from_canonical_str("f#4").unwrap();
        assert_eq!(f_sharp.to_midi(), 66);
        assert_eq!(f_sharp.to_canonical_string(), "f#4");

        let b_flat = Pitch::from_canonical_str("bb3").unwrap();
        assert_eq!(b_flat.to_midi(), 58);
        assert_eq!(b_flat.to_canonical_string(), "bb3");
    }

    #[test]
    fn pitch_staff_positions_match_treble_and_bass() {
        assert_eq!(
            Pitch::new(DiatonicStep::E, 0, 4).staff_position(Clef::Treble),
            0
        );
        assert_eq!(
            Pitch::new(DiatonicStep::G, 0, 4).staff_position(Clef::Treble),
            2
        );
        assert_eq!(
            Pitch::new(DiatonicStep::B, 0, 4).staff_position(Clef::Treble),
            4
        );
        assert_eq!(
            Pitch::new(DiatonicStep::F, 0, 5).staff_position(Clef::Treble),
            8
        );
        assert_eq!(
            Pitch::new(DiatonicStep::C, 0, 4).staff_position(Clef::Treble),
            -2
        );

        assert_eq!(
            Pitch::new(DiatonicStep::G, 0, 2).staff_position(Clef::Bass),
            0
        );
        assert_eq!(
            Pitch::new(DiatonicStep::D, 0, 3).staff_position(Clef::Bass),
            4
        );
        assert_eq!(
            Pitch::new(DiatonicStep::F, 0, 3).staff_position(Clef::Bass),
            6
        );
        assert_eq!(
            Pitch::new(DiatonicStep::A, 0, 3).staff_position(Clef::Bass),
            8
        );
    }

    #[test]
    fn nearest_fourth_relative_pitch_resolution() {
        let g4 = Pitch::new(DiatonicStep::G, 0, 4);
        // G4 -> C is +3 diatonic steps up (C5)
        assert_eq!(
            Pitch::resolve_relative(g4, DiatonicStep::C, 0, 0),
            Pitch::new(DiatonicStep::C, 0, 5)
        );
        // E4 -> C is -2 diatonic steps down (C4)
        let e4 = Pitch::new(DiatonicStep::E, 0, 4);
        assert_eq!(
            Pitch::resolve_relative(e4, DiatonicStep::C, 0, 0),
            Pitch::new(DiatonicStep::C, 0, 4)
        );
        // E4 -> C' shifts up to C5
        assert_eq!(
            Pitch::resolve_relative(e4, DiatonicStep::C, 0, 1),
            Pitch::new(DiatonicStep::C, 0, 5)
        );
        // C4 -> G goes down a fourth to G3
        let c4 = Pitch::new(DiatonicStep::C, 0, 4);
        assert_eq!(
            Pitch::resolve_relative(c4, DiatonicStep::G, 0, 0),
            Pitch::new(DiatonicStep::G, 0, 3)
        );
    }

    #[test]
    fn rational_duration_helpers_and_decomposition() {
        let dotted_quarter = duration_from_denom_and_dots(4, 1);
        assert_eq!(dotted_quarter, Ratio::new(3, 8));
        assert_eq!(decompose_duration(dotted_quarter), Some((4, 1)));
        assert!((duration_to_quarters(dotted_quarter) - 1.5).abs() < 1e-9);

        let (parsed, dots) = parse_duration_token("8.").unwrap();
        assert_eq!(parsed, Ratio::new(3, 16));
        assert_eq!(dots, 1);
        assert_eq!(format_duration_token(parsed, dots), "8.");

        let (triplet, _) = parse_duration_token("1/12").unwrap();
        assert_eq!(triplet * 3, Ratio::new(1, 4));
    }

    #[test]
    fn key_signature_accidentals_and_movable_do_roundtrip() {
        let g_maj = KeySignature::from_name("G").unwrap();
        assert_eq!(g_maj.fifths, 1);
        assert_eq!(g_maj.default_alter_for_step(DiatonicStep::F), 1);
        assert_eq!(g_maj.default_alter_for_step(DiatonicStep::C), 0);

        // In G major: degree 1 = G4, degree 7 = F#5, degree #4 = C#5
        let do_1 = g_maj.pitch_from_movable_do(1, 0, 0);
        assert_eq!(do_1, Pitch::new(DiatonicStep::G, 0, 4));
        assert_eq!(g_maj.movable_do_from_pitch(do_1), (1, 0, 0));

        let ti_7 = g_maj.pitch_from_movable_do(7, 0, 0);
        assert_eq!(ti_7, Pitch::new(DiatonicStep::F, 1, 5));
        assert_eq!(g_maj.movable_do_from_pitch(ti_7), (7, 0, 0));

        let fi_sharp_4 = g_maj.pitch_from_movable_do(4, 0, 1);
        assert_eq!(fi_sharp_4, Pitch::new(DiatonicStep::C, 1, 5));
        assert_eq!(g_maj.movable_do_from_pitch(fi_sharp_4), (4, 0, 1));

        let bb_maj = KeySignature::from_name("Bb").unwrap();
        assert_eq!(bb_maj.fifths, -2);
        assert_eq!(bb_maj.default_alter_for_step(DiatonicStep::B), -1);
        assert_eq!(bb_maj.default_alter_for_step(DiatonicStep::E), -1);
        let bb_do = bb_maj.pitch_from_movable_do(1, 0, 0);
        assert_eq!(bb_do, Pitch::new(DiatonicStep::B, -1, 3));
        assert_eq!(bb_maj.movable_do_from_pitch(bb_do), (1, 0, 0));
    }

    #[test]
    fn sample_scores_satisfy_meter_durations() {
        let blank = ScoreDocument::sample_blank_lead_sheet();
        assert_eq!(blank.measure_count(), 4);
        for m_idx in 0..4 {
            assert_eq!(blank.measure_voice_duration(0, m_idx, 0), Ratio::new(1, 1));
        }

        let ode = ScoreDocument::sample_ode_to_joy();
        assert_eq!(ode.measure_count(), 8);
        for m_idx in 0..8 {
            assert_eq!(ode.measure_voice_duration(0, m_idx, 0), Ratio::new(1, 1));
        }

        let autumn = ScoreDocument::sample_autumn_leaves_etude();
        assert_eq!(autumn.measure_count(), 8);
        for m_idx in 0..8 {
            assert_eq!(autumn.measure_voice_duration(0, m_idx, 0), Ratio::new(1, 1));
        }

        let minuet = ScoreDocument::sample_minuet_two_part();
        assert_eq!(minuet.parts.len(), 2);
        assert_eq!(minuet.measure_count(), 4);
        for p_idx in 0..2 {
            for m_idx in 0..4 {
                assert_eq!(
                    minuet.measure_voice_duration(p_idx, m_idx, 0),
                    Ratio::new(3, 4)
                );
            }
        }
    }

    #[test]
    fn transaction_preserves_unprojected_metadata_and_supports_undo_redo() {
        let mut doc = ScoreDocument::sample_ode_to_joy();
        let mut history = DocumentHistory::default();

        let m0 = doc.parts[0].measures[0].id;
        let orig_ids = doc.parts[0].measures[0].voices[0].events.clone();
        assert_eq!(doc.events[orig_ids[0]].dynamic, Some(DynamicMark::MF));
        assert!(doc.events[orig_ids[3]]
            .articulations
            .contains(ArticulationSet::TENUTO));

        // Patch pitches via a simplified lens (articulations = None, dynamic = None)
        let specs: Vec<VoiceEventSpec> = orig_ids
            .iter()
            .enumerate()
            .map(|(i, &id)| {
                let mut ev = VoiceEventSpec::simple(
                    Some(id),
                    quarter(),
                    0,
                    EventKind::Note(NoteData::new(Pitch::new(
                        DiatonicStep::from_euclid(i as i32),
                        0,
                        4,
                    ))),
                );
                ev.tie_to_next = Some(false);
                ev
            })
            .collect();

        let tx = ScoreTransaction::new(
            "Simple lens rewrite",
            EditOrigin::DialectBuffer,
            vec![ScoreOp::PatchMeasureVoice {
                measure: m0,
                voice_idx: 0,
                specs,
            }],
        );
        let dirty = history.apply(&mut doc, tx).unwrap();
        assert!(dirty.dirty_measure_indices.contains(&0));

        // EventIds survived and unprojected MF + TENUTO remained intact!
        assert_eq!(doc.parts[0].measures[0].voices[0].events, orig_ids);
        assert_eq!(doc.events[orig_ids[0]].dynamic, Some(DynamicMark::MF));
        assert!(doc.events[orig_ids[3]]
            .articulations
            .contains(ArticulationSet::TENUTO));
        assert_eq!(
            doc.events[orig_ids[0]].kind.primary_pitch(),
            Some(Pitch::new(DiatonicStep::C, 0, 4))
        );

        // Undo restores E4 cleanly
        assert!(history.undo(&mut doc).is_some());
        assert_eq!(
            doc.events[orig_ids[0]].kind.primary_pitch(),
            Some(Pitch::new(DiatonicStep::E, 0, 4))
        );

        // Redo reapplies C4 cleanly with exact same EventId
        assert!(history.redo(&mut doc).is_some());
        assert_eq!(
            doc.events[orig_ids[0]].kind.primary_pitch(),
            Some(Pitch::new(DiatonicStep::C, 0, 4))
        );
    }

    #[test]
    fn append_and_delete_measure_undo_cleanly() {
        let mut doc = ScoreDocument::sample_minuet_two_part();
        let mut history = DocumentHistory::default();
        assert_eq!(doc.measure_count(), 4);

        history
            .apply(
                &mut doc,
                ScoreTransaction::new(
                    "Append measure",
                    EditOrigin::CanvasInteraction,
                    vec![ScoreOp::AppendEmptyMeasure],
                ),
            )
            .unwrap();
        assert_eq!(doc.measure_count(), 5);
        assert_eq!(doc.parts[0].measures.len(), 5);
        assert_eq!(doc.parts[1].measures.len(), 5);

        history.undo(&mut doc);
        assert_eq!(doc.measure_count(), 4);
    }

    #[test]
    fn previous_ending_pitch_skips_rests() {
        let doc = ScoreDocument::sample_autumn_leaves_etude();
        // Measure 0 ends on G4; measure 1 starts after it.
        assert_eq!(
            doc.previous_ending_pitch(0, 1, 0),
            Some(Pitch::new(DiatonicStep::G, 0, 4))
        );
        assert_eq!(doc.previous_ending_pitch(0, 0, 0), None);
    }

    #[test]
    fn smart_transposition_updates_key_enharmonics_and_slash_chords() {
        let mut doc = ScoreDocument::sample_autumn_leaves_etude();
        doc.parts[0].measures[0].chords = vec![AnchoredChordSymbol {
            beat_offset: Ratio::new(0, 1),
            text: "Cmaj7/G".to_owned(),
        }];
        let mut hist = DocumentHistory::default();
        let m_count = doc.measure_count();
        hist.apply(
            &mut doc,
            ScoreTransaction::new(
                "Transpose -4",
                EditOrigin::System,
                vec![ScoreOp::TransposeRange {
                    start_measure: 0,
                    end_measure_exclusive: m_count,
                    semitones: -4,
                    target_key: Some(KeySignature::new(-3)),
                    update_key_signature: true,
                }],
            ),
        )
        .expect("transpose");
        assert_eq!(doc.meta.initial_key, KeySignature::new(-3));
        assert_eq!(doc.parts[0].measures[0].chords[0].text, "Abmaj7/Eb");
        assert_eq!(transpose_chord_symbol("Cmaj7/G", -2, true), "Bbmaj7/F");

        assert!(hist.undo(&mut doc).is_some());
        assert_eq!(doc.meta.initial_key, KeySignature::new(1));
        assert_eq!(doc.parts[0].measures[0].chords[0].text, "Cmaj7/G");
    }

    #[test]
    fn pickup_measure_renumbering_skips_bar_zero() {
        let mut doc = ScoreDocument::sample_ode_to_joy();
        let m0 = doc.parts[0].measures[0].id;
        let mut hist = DocumentHistory::default();
        hist.apply(
            &mut doc,
            ScoreTransaction::new(
                "Pickup",
                EditOrigin::System,
                vec![ScoreOp::SetMeasurePickup {
                    measure: m0,
                    is_pickup: true,
                }],
            ),
        )
        .expect("pickup");
        assert!(doc.parts[0].measures[0].is_pickup);
        assert_eq!(doc.parts[0].measures[0].number, 0);
        assert_eq!(doc.parts[0].measures[1].number, 1);
    }

    #[test]
    fn extract_part_and_rehearsal_mark_undo_work() {
        let mut doc = ScoreDocument::sample_minuet_two_part();
        let m0 = doc.parts[0].measures[0].id;
        let mut hist = DocumentHistory::default();
        hist.apply(
            &mut doc,
            ScoreTransaction::new(
                "Rehearsal A",
                EditOrigin::CanvasInteraction,
                vec![ScoreOp::SetRehearsalMark {
                    measure: m0,
                    mark: Some("A".to_owned()),
                }],
            ),
        )
        .expect("rehearsal mark");
        assert_eq!(
            doc.parts[0].measures[0].rehearsal_mark.as_deref(),
            Some("A")
        );
        assert_eq!(
            doc.parts[1].measures[0].rehearsal_mark.as_deref(),
            Some("A")
        );
        doc.add_spanner(
            SpannerKind::Pedal,
            1,
            doc.parts[1].measures[0].id,
            Ratio::new(0, 1),
            doc.parts[1].measures[1].id,
            Ratio::new(1, 1),
            false,
        );
        let extracted = doc.extract_part(1).expect("extract part 1");
        assert_eq!(extracted.parts.len(), 1);
        assert_eq!(extracted.spanners.len(), 1);
        assert_eq!(extracted.spanners[0].part_idx, 0);
        assert_eq!(
            extracted.parts[0].measures[0].rehearsal_mark.as_deref(),
            Some("A")
        );

        assert!(hist.undo(&mut doc).is_some());
        assert_eq!(doc.parts[0].measures[0].rehearsal_mark, None);
    }
}
