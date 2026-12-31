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
    standard_guitar_chord_fretboard, AnchoredChordSymbol, ArticulationSet, ChordFretboard,
    DynamicMark, EventId, EventKind, GraceNote, GuitarBrushDirection, GuitarHarmonicKind,
    GuitarSlideKind, GuitarTechnique, LyricToken, Measure, MeasureAttributes, MeasureId,
    MeasureRepeat, NavigationMark, NoteData, OrnamentSet, Part, ScoreDocument, ScoreMetadata,
    ScoreSpanner, SlurRole, SpannerKind, TimedEvent, Voice,
};
pub use pitch::{DiatonicStep, IrError, Pitch};
pub use theory::{
    drum_notation_spec, drum_pitch_for_staff_position, drum_pitch_from_unpitched_display,
    resolve_guitar_tab_frets, resolve_guitar_tab_frets_for_tuning, transpose_chord_symbol, Clef,
    DrumHeadStyle, DrumNotationSpec, FretPosition, KeySignature, TimeSignature,
    BASS_4_STRING_TUNING_MIDI, BASS_5_STRING_TUNING_MIDI, DADGAD_GUITAR_TUNING_MIDI,
    DROP_D_GUITAR_TUNING_MIDI, EB_STANDARD_GUITAR_TUNING_MIDI, OPEN_G_GUITAR_TUNING_MIDI,
    SEVEN_STRING_GUITAR_TUNING_MIDI, STANDARD_GUITAR_TUNING_MIDI, UKULELE_4_STRING_TUNING_MIDI,
};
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
        doc.parts[0].measures[0].chords =
            vec![AnchoredChordSymbol::new(Ratio::new(0, 1), "Cmaj7/G")];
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

    #[test]
    fn reorder_remove_part_and_delete_measure_maintain_spanner_invariants() {
        let mut doc = ScoreDocument::sample_minuet_two_part();
        let mut hist = DocumentHistory::default();

        // Add a 3rd part so we can verify forward & backward part index remapping.
        hist.apply(
            &mut doc,
            ScoreTransaction::new(
                "Add part 3",
                EditOrigin::CanvasInteraction,
                vec![ScoreOp::AddPart {
                    id: "p3".to_owned(),
                    name: "Cello".to_owned(),
                    clef: Clef::Bass,
                }],
            ),
        )
        .unwrap();
        assert_eq!(doc.parts.len(), 3);

        // Attach spanners on parts 0, 1, and 2 across M1..M2 and on the last measure.
        let p0_m0 = doc.parts[0].measures[0].id;
        let p0_m1 = doc.parts[0].measures[1].id;
        let p1_m0 = doc.parts[1].measures[0].id;
        let p1_m1 = doc.parts[1].measures[1].id;
        let p2_m0 = doc.parts[2].measures[0].id;
        let p2_last = doc.parts[2].measures.last().unwrap().id;

        hist.apply(
            &mut doc,
            ScoreTransaction::new(
                "Add spanners",
                EditOrigin::CanvasInteraction,
                vec![
                    ScoreOp::AddSpanner(ScoreSpanner {
                        id: 0,
                        kind: SpannerKind::HairpinCrescendo,
                        part_idx: 0,
                        start_measure: p0_m0,
                        start_beat: Ratio::new(0, 1),
                        end_measure: p0_m1,
                        end_beat: Ratio::new(3, 4),
                        written_ottava: false,
                    }),
                    ScoreOp::AddSpanner(ScoreSpanner {
                        id: 0,
                        kind: SpannerKind::Pedal,
                        part_idx: 1,
                        start_measure: p1_m0,
                        start_beat: Ratio::new(0, 1),
                        end_measure: p1_m1,
                        end_beat: Ratio::new(3, 4),
                        written_ottava: false,
                    }),
                    ScoreOp::AddSpanner(ScoreSpanner {
                        id: 0,
                        kind: SpannerKind::OttavaUp,
                        part_idx: 2,
                        start_measure: p2_m0,
                        start_beat: Ratio::new(0, 1),
                        end_measure: p2_last,
                        end_beat: Ratio::new(3, 4),
                        written_ottava: true,
                    }),
                ],
            ),
        )
        .unwrap();
        assert_eq!(doc.spanners.len(), 3);

        // Reorder part 0 -> 2: part indices remap (0->2, 1->0, 2->1).
        hist.apply(
            &mut doc,
            ScoreTransaction::new(
                "Move p0 to end",
                EditOrigin::CanvasInteraction,
                vec![ScoreOp::ReorderPart {
                    from_idx: 0,
                    to_idx: 2,
                }],
            ),
        )
        .unwrap();
        assert_eq!(doc.spanners[0].part_idx, 2);
        assert_eq!(doc.spanners[1].part_idx, 0);
        assert_eq!(doc.spanners[2].part_idx, 1);

        // Reorder part 2 -> 0: restores exact original part indices (0, 1, 2).
        hist.apply(
            &mut doc,
            ScoreTransaction::new(
                "Move p2 back to 0",
                EditOrigin::CanvasInteraction,
                vec![ScoreOp::ReorderPart {
                    from_idx: 2,
                    to_idx: 0,
                }],
            ),
        )
        .unwrap();
        assert_eq!(doc.spanners[0].part_idx, 0);
        assert_eq!(doc.spanners[1].part_idx, 1);
        assert_eq!(doc.spanners[2].part_idx, 2);

        // DeleteLastMeasure prunes the spanner anchored on `p2_last`.
        hist.apply(
            &mut doc,
            ScoreTransaction::new(
                "Delete last measure",
                EditOrigin::CanvasInteraction,
                vec![ScoreOp::DeleteLastMeasure],
            ),
        )
        .unwrap();
        assert_eq!(doc.spanners.len(), 2);

        // RemovePart(0) prunes part 0's spanner and shifts part 1's spanner down to part_idx 0!
        hist.apply(
            &mut doc,
            ScoreTransaction::new(
                "Remove part 0",
                EditOrigin::CanvasInteraction,
                vec![ScoreOp::RemovePart { part_idx: 0 }],
            ),
        )
        .unwrap();
        assert_eq!(doc.spanners.len(), 1);
        assert_eq!(doc.spanners[0].part_idx, 0);
        assert_eq!(doc.spanners[0].kind, SpannerKind::Pedal);

        // DeleteMeasureAt(0) removes the remaining spanner anchored at measure 0.
        hist.apply(
            &mut doc,
            ScoreTransaction::new(
                "Delete M0",
                EditOrigin::CanvasInteraction,
                vec![ScoreOp::DeleteMeasureAt(0)],
            ),
        )
        .unwrap();
        assert!(doc.spanners.is_empty());

        // Undo restores everything cleanly.
        hist.undo(&mut doc).unwrap();
        assert_eq!(doc.spanners.len(), 1);
    }

    #[test]
    fn coalesced_history_patch_at_and_content_fingerprint_sensitivity() {
        let mut doc = ScoreDocument::sample_blank_lead_sheet();
        let mut hist = DocumentHistory::default();
        let orig_fp = doc.content_fingerprint();
        let orig_struct = doc.structural_layout_digest();
        let orig_m0 = doc.measure_content_digest(0);

        // Consecutive coalesced edits with the same key collapse into 1 Undo entry.
        let key = Some(42u64);
        let mk_tx = |step: DiatonicStep| {
            ScoreTransaction::new(
                "Type note",
                EditOrigin::DialectBuffer,
                vec![ScoreOp::PatchMeasureVoiceAt {
                    part_idx: 0,
                    measure_idx: 0,
                    voice_idx: 0,
                    specs: vec![VoiceEventSpec::simple(
                        None,
                        quarter(),
                        0,
                        EventKind::Note(NoteData::new(Pitch::new(step, 0, 4))),
                    )],
                }],
            )
        };
        hist.apply_coalesced(&mut doc, mk_tx(DiatonicStep::C), key)
            .unwrap();
        let fp_c = doc.content_fingerprint();
        assert_ne!(fp_c, orig_fp);
        assert_ne!(doc.measure_content_digest(0), orig_m0);
        assert_eq!(doc.structural_layout_digest(), orig_struct);

        hist.apply_coalesced(&mut doc, mk_tx(DiatonicStep::D), key)
            .unwrap();
        hist.apply_coalesced(&mut doc, mk_tx(DiatonicStep::E), key)
            .unwrap();
        assert_eq!(
            hist.undo_len(),
            1,
            "coalesced keystrokes must share 1 undo entry"
        );
        let fp_e = doc.content_fingerprint();
        assert_ne!(fp_e, fp_c);

        // Breaking coalescing forces the next edit onto a separate undo entry.
        hist.break_coalescing();
        hist.apply_coalesced(&mut doc, mk_tx(DiatonicStep::F), key)
            .unwrap();
        assert_eq!(hist.undo_len(), 2);

        // Single undo steps back to E4, second undo steps all the way back to original clean state.
        hist.undo(&mut doc).unwrap();
        assert_eq!(doc.content_fingerprint(), fp_e);
        hist.undo(&mut doc).unwrap();
        assert_eq!(doc.content_fingerprint(), orig_fp);

        // Verify additional ScoreOp variants affect content_fingerprint & roll back on error.
        let m0 = doc.parts[0].measures[0].id;
        let ev0 = doc.parts[0].measures[0].voices[0].events[0];
        let mut chord_doc = doc.clone();
        hist.apply(
            &mut chord_doc,
            ScoreTransaction::new(
                "Rich metadata & part ops",
                EditOrigin::CanvasInteraction,
                vec![
                    ScoreOp::MutatePitch {
                        measure: m0,
                        event: ev0,
                        note_idx: 0,
                        new_pitch: Pitch::new(DiatonicStep::G, 1, 4),
                    },
                    ScoreOp::ToggleTie {
                        measure: m0,
                        event: ev0,
                    },
                    ScoreOp::ToggleNoteTie {
                        measure: m0,
                        event: ev0,
                        note_idx: 0,
                    },
                    ScoreOp::ToggleDot {
                        measure: m0,
                        event: ev0,
                    },
                    ScoreOp::ToggleArticulation {
                        measure: m0,
                        event: ev0,
                        flag: ArticulationSet::ACCENT,
                    },
                    ScoreOp::ToggleOrnament {
                        measure: m0,
                        event: ev0,
                        flag: OrnamentSet::TRILL,
                    },
                    ScoreOp::SetGraceNotes {
                        measure: m0,
                        event: ev0,
                        grace_notes: vec![GraceNote::appoggiatura(Pitch::new(
                            DiatonicStep::A,
                            0,
                            4,
                        ))],
                    },
                    ScoreOp::SetDynamic {
                        measure: m0,
                        event: ev0,
                        dynamic: Some(DynamicMark::F),
                    },
                    ScoreOp::SetChordSymbols {
                        measure: m0,
                        chords: vec![AnchoredChordSymbol::new(Ratio::new(0, 1), "G#m7")],
                    },
                    ScoreOp::SetVerseLyrics {
                        measure: m0,
                        verse: 2,
                        lyrics: vec![LyricToken::new(0, "la", false, 2)],
                    },
                    ScoreOp::ToggleMeasureNavigation {
                        measure: m0,
                        mark: NavigationMark::Segno,
                    },
                    ScoreOp::SetPartClef {
                        part_idx: 0,
                        clef: Clef::Alto,
                    },
                    ScoreOp::SetPartInstrument {
                        part_idx: 0,
                        midi_channel: Some(3),
                        gm_program: Some(40),
                    },
                    ScoreOp::SetPartMixer {
                        part_idx: 0,
                        muted: true,
                        solo: false,
                        volume: 92,
                        pan: 48,
                    },
                    ScoreOp::RenamePart {
                        part_idx: 0,
                        name: "Viola".to_owned(),
                    },
                ],
            ),
        )
        .unwrap();
        assert_ne!(chord_doc.content_fingerprint(), orig_fp);
        assert_ne!(chord_doc.structural_layout_digest(), orig_struct);

        // Atomic rollback check: invalid second op leaves doc completely unchanged!
        let fp_before_err = chord_doc.content_fingerprint();
        let err = hist.apply(
            &mut chord_doc,
            ScoreTransaction::new(
                "Partial invalid tx",
                EditOrigin::CanvasInteraction,
                vec![
                    ScoreOp::RenamePart {
                        part_idx: 0,
                        name: "ShouldRollback".to_owned(),
                    },
                    ScoreOp::PatchMeasureVoiceAt {
                        part_idx: 99,
                        measure_idx: 0,
                        voice_idx: 0,
                        specs: Vec::new(),
                    },
                ],
            ),
        );
        assert!(err.is_err());
        assert_eq!(chord_doc.content_fingerprint(), fp_before_err);
        assert_eq!(chord_doc.parts[0].name, "Viola");
    }

    #[test]
    fn from_staff_position_roundtrips_clefs_and_keys_and_chromatic_spelling_is_musical() {
        let g_maj = KeySignature::new(1); // F#
        let bb_maj = KeySignature::new(-2); // Bb, Eb
        let c_maj = KeySignature::new(0);

        for clef in [Clef::Treble, Clef::Bass, Clef::Alto] {
            for pos in -6..=14 {
                let p = Pitch::from_staff_position(pos, clef, g_maj);
                assert_eq!(p.staff_position(clef), pos);
                assert_eq!(p.alter, g_maj.default_alter_for_step(p.step));
            }
        }
        // Treble space 1 (pos=1) in G major must resolve to F#4; pos=4 in Bb major must be Bb4.
        assert_eq!(
            Pitch::from_staff_position(1, Clef::Treble, g_maj),
            Pitch::new(DiatonicStep::F, 1, 4)
        );
        assert_eq!(
            Pitch::from_staff_position(4, Clef::Treble, bb_maj),
            Pitch::new(DiatonicStep::B, -1, 4)
        );

        // Chromatic transposition: ascending uses sharps, descending uses flats in C major.
        let f4 = Pitch::new(DiatonicStep::F, 0, 4);
        assert_eq!(
            f4.transpose_chromatic(1, c_maj),
            Pitch::new(DiatonicStep::F, 1, 4)
        );
        let g4 = Pitch::new(DiatonicStep::G, 0, 4);
        assert_eq!(
            g4.transpose_chromatic(-1, c_maj),
            Pitch::new(DiatonicStep::G, -1, 4)
        );
        // In Bb major (flat key), chromatic step up from F4 spells Gb4.
        assert_eq!(
            f4.transpose_chromatic(1, bb_maj),
            Pitch::new(DiatonicStep::G, -1, 4)
        );
    }

    #[test]
    fn untouched_placeholder_rest_measure_detects_clean_vs_annotated_bars() {
        let mut blank = ScoreDocument::sample_blank_lead_sheet();
        assert!(blank.is_untouched_placeholder_rest_measure(0, 0, 0));
        assert!(blank.is_untouched_placeholder_rest_measure(0, 3, 0));

        // Adding a chord symbol or changing to pickup disqualifies placeholder status.
        blank.parts[0].measures[0]
            .chords
            .push(AnchoredChordSymbol::new(Ratio::new(0, 1), "Cmaj7"));
        assert!(!blank.is_untouched_placeholder_rest_measure(0, 0, 0));

        blank.parts[0].measures[1].is_pickup = true;
        assert!(!blank.is_untouched_placeholder_rest_measure(0, 1, 0));

        // Non-rest score bar is never a placeholder.
        let ode = ScoreDocument::sample_ode_to_joy();
        assert!(!ode.is_untouched_placeholder_rest_measure(0, 0, 0));
    }

    #[test]
    fn tab_fret_solver_drum_specs_and_new_samples_behave_cleanly() {
        assert_eq!(Clef::Treble.next().next().next(), Clef::Percussion);
        assert_eq!(Clef::Percussion.next(), Clef::Tab);
        assert_eq!(Clef::Tab.next(), Clef::Treble);
        assert_eq!(Clef::from_name("percussion"), Some(Clef::Percussion));
        assert_eq!(Clef::from_name("TAB"), Some(Clef::Tab));
        assert!(Clef::Percussion.suppresses_key_and_accidentals());
        assert!(Clef::Tab.suppresses_key_and_accidentals());
        assert_eq!(Clef::Tab.staff_line_count(), 6);
        assert_eq!(Clef::Percussion.staff_line_count(), 5);

        // Explicit string:fret is preserved (E4 on string 2 fret 5 vs open string 1 fret 0).
        let e4 = Pitch::new(DiatonicStep::E, 0, 4);
        let explicit = vec![NoteData::with_fret(e4, 2, 5, false)];
        let solved = resolve_guitar_tab_frets(&explicit);
        assert_eq!(solved, vec![FretPosition::new(2, 5)]);

        // Simultaneous E-minor guitar chord resolves onto distinct strings with non-negative frets.
        let em_chord = vec![
            NoteData::new(Pitch::new(DiatonicStep::E, 0, 2)),
            NoteData::new(Pitch::new(DiatonicStep::B, 0, 2)),
            NoteData::new(Pitch::new(DiatonicStep::E, 0, 3)),
            NoteData::new(Pitch::new(DiatonicStep::G, 0, 3)),
            NoteData::new(Pitch::new(DiatonicStep::B, 0, 3)),
            NoteData::new(Pitch::new(DiatonicStep::E, 0, 4)),
        ];
        let solved_em = resolve_guitar_tab_frets(&em_chord);
        assert_eq!(solved_em.len(), 6);
        let unique_strings: std::collections::HashSet<u8> =
            solved_em.iter().map(|f| f.string).collect();
        assert_eq!(unique_strings.len(), 6);
        for (n, fp) in em_chord.iter().zip(&solved_em) {
            assert_eq!(fp.to_midi_standard(), n.pitch.to_midi());
        }

        // GM Drum kit specs & round-trip via unpitched display coordinates.
        let bd_spec = drum_notation_spec(36);
        assert_eq!(bd_spec.staff_pos, 1);
        assert_eq!(bd_spec.head_style, DrumHeadStyle::Normal);
        let hh_spec = drum_notation_spec(42);
        assert_eq!(hh_spec.staff_pos, 9);
        assert_eq!(hh_spec.head_style, DrumHeadStyle::Cross);
        let oh_spec = drum_notation_spec(46);
        assert_eq!(oh_spec.staff_pos, 9);
        assert_eq!(oh_spec.head_style, DrumHeadStyle::CircleCross);
        assert_eq!(
            drum_pitch_from_unpitched_display(
                oh_spec.display_step,
                oh_spec.display_octave,
                Some("circle-x")
            )
            .to_midi(),
            46
        );
        let cr_spec = drum_notation_spec(49);
        assert_eq!(cr_spec.staff_pos, 10);
        assert_eq!(cr_spec.head_style, DrumHeadStyle::Cross);

        // New built-in sample scores are structurally valid and route audio channels properly.
        let tab_doc = ScoreDocument::sample_acoustic_guitar_tab();
        assert_eq!(tab_doc.parts[0].initial_clef, Clef::Tab);
        assert_eq!(tab_doc.parts[0].effective_gm_program(), 24);
        assert_eq!(tab_doc.measure_count(), 8);

        let mut drum_doc = ScoreDocument::sample_drum_kit_groove();
        assert_eq!(drum_doc.parts[0].initial_clef, Clef::Percussion);
        assert_eq!(drum_doc.parts[0].effective_midi_channel(0), 9);
        assert_eq!(drum_doc.measure_count(), 8);

        // Transposing a percussion score must never shift GM drum MIDI numbers!
        let before_fp = drum_doc.content_fingerprint();
        let mut hist = DocumentHistory::default();
        hist.apply(
            &mut drum_doc,
            ScoreTransaction::new(
                "Transpose band",
                EditOrigin::CanvasInteraction,
                vec![ScoreOp::TransposeRange {
                    start_measure: 0,
                    end_measure_exclusive: 8,
                    semitones: 2,
                    target_key: None,
                    update_key_signature: false,
                }],
            ),
        )
        .unwrap();
        assert_eq!(drum_doc.content_fingerprint(), before_fp);
    }
}
