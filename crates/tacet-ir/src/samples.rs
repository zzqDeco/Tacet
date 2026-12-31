use num_rational::Ratio;

use crate::duration::duration_from_denom_and_dots;
use crate::model::{
    AnchoredChordSymbol, ArticulationSet, DynamicMark, EventKind, LyricToken, NoteData,
    OrnamentSet, ScoreDocument, ScoreMetadata, SlurRole, SpannerKind, TimedEvent,
};
use crate::pitch::{DiatonicStep, Pitch};
use crate::theory::{Clef, FretPosition, KeySignature, TimeSignature};

fn p(step: DiatonicStep, alter: i8, oct: i8) -> Pitch {
    Pitch::new(step, alter, oct)
}

impl ScoreDocument {
    /// Clean 4-measure blank C-major lead sheet ready for immediate composition.
    pub fn sample_blank_lead_sheet() -> Self {
        let mut doc = ScoreDocument::new(ScoreMetadata {
            title: "Untitled Score".to_owned(),
            composer: "Tacet Studio".to_owned(),
            initial_key: KeySignature::new(0),
            initial_time: TimeSignature::new(4, 4),
            initial_tempo_bpm: 120,
        });
        let part = doc.add_part("lead", "Lead", Clef::Treble);
        for m_idx in 0..4 {
            doc.alloc_measure(part);
            doc.push_event(part, m_idx, 0, TimedEvent::rest(1, 0));
        }
        doc
    }

    /// Sample 1: 8-measure C-major Lead Sheet ("Ode to Joy") with chords, lyrics, dynamics, and articulations.
    pub fn sample_ode_to_joy() -> Self {
        use DiatonicStep::*;
        let mut doc = ScoreDocument::new(ScoreMetadata {
            title: "Ode to Joy".to_owned(),
            composer: "L. van Beethoven (Lead Sheet)".to_owned(),
            initial_key: KeySignature::new(0),
            initial_time: TimeSignature::new(4, 4),
            initial_tempo_bpm: 116,
        });
        let part = doc.add_part("melody", "Melody", Clef::Treble);

        type MeasureSpec = (
            Vec<(Pitch, u32, u8)>,
            Vec<(u32, u32, &'static str)>,
            Vec<&'static str>,
        );
        let measures_data: Vec<MeasureSpec> = vec![
            (
                vec![
                    (p(E, 0, 4), 4, 0),
                    (p(E, 0, 4), 4, 0),
                    (p(F, 0, 4), 4, 0),
                    (p(G, 0, 4), 4, 0),
                ],
                vec![(0, 1, "C")],
                vec!["Joy-", "ful,", "joy-", "ful,"],
            ),
            (
                vec![
                    (p(G, 0, 4), 4, 0),
                    (p(F, 0, 4), 4, 0),
                    (p(E, 0, 4), 4, 0),
                    (p(D, 0, 4), 4, 0),
                ],
                vec![(0, 1, "G7")],
                vec!["we", "a-", "dore", "Thee,"],
            ),
            (
                vec![
                    (p(C, 0, 4), 4, 0),
                    (p(C, 0, 4), 4, 0),
                    (p(D, 0, 4), 4, 0),
                    (p(E, 0, 4), 4, 0),
                ],
                vec![(0, 1, "C")],
                vec!["God", "of", "glo-", "ry,"],
            ),
            (
                vec![(p(E, 0, 4), 4, 1), (p(D, 0, 4), 8, 0), (p(D, 0, 4), 2, 0)],
                vec![(0, 1, "G")],
                vec!["Lord", "of", "love;"],
            ),
            (
                vec![
                    (p(E, 0, 4), 4, 0),
                    (p(E, 0, 4), 4, 0),
                    (p(F, 0, 4), 4, 0),
                    (p(G, 0, 4), 4, 0),
                ],
                vec![(0, 1, "C"), (1, 2, "Am")],
                vec!["Hearts", "un-", "fold", "like"],
            ),
            (
                vec![
                    (p(G, 0, 4), 4, 0),
                    (p(F, 0, 4), 4, 0),
                    (p(E, 0, 4), 4, 0),
                    (p(D, 0, 4), 4, 0),
                ],
                vec![(0, 1, "Dm7"), (1, 2, "G7")],
                vec!["flow'rs", "be-", "fore", "Thee,"],
            ),
            (
                vec![
                    (p(C, 0, 4), 4, 0),
                    (p(C, 0, 4), 4, 0),
                    (p(D, 0, 4), 4, 0),
                    (p(E, 0, 4), 4, 0),
                ],
                vec![(0, 1, "C"), (1, 2, "F")],
                vec!["O-", "p'ning", "to", "the"],
            ),
            (
                vec![(p(D, 0, 4), 4, 1), (p(C, 0, 4), 8, 0), (p(C, 0, 4), 2, 0)],
                vec![(0, 1, "G7"), (1, 2, "C")],
                vec!["sun", "a-", "bove."],
            ),
        ];

        for (m_idx, (notes, chords, lyrics)) in measures_data.into_iter().enumerate() {
            doc.alloc_measure(part);
            for (e_idx, (pitch, denom, dots)) in notes.into_iter().enumerate() {
                let mut ev = TimedEvent::note(pitch, denom, dots);
                if m_idx == 0 && e_idx == 0 {
                    ev.dynamic = Some(DynamicMark::MF);
                }
                if m_idx == 4 && e_idx == 0 {
                    ev.dynamic = Some(DynamicMark::F);
                }
                if m_idx == 0 && e_idx == 3 {
                    ev.articulations |= ArticulationSet::TENUTO;
                }
                doc.push_event(part, m_idx, 0, ev);
            }
            doc.parts[part].measures[m_idx].chords = chords
                .into_iter()
                .map(|(n, d, text)| AnchoredChordSymbol {
                    beat_offset: Ratio::new(n, d),
                    text: text.to_owned(),
                })
                .collect();
            doc.parts[part].measures[m_idx].lyrics = lyrics
                .into_iter()
                .enumerate()
                .map(|(event_index, raw)| {
                    let hyphenated = raw.ends_with('-');
                    let text = raw.trim_end_matches('-').to_owned();
                    LyricToken {
                        event_index,
                        text,
                        hyphenated,
                        verse: 1,
                    }
                })
                .collect();
        }
        doc
    }

    /// Sample 2: 8-measure G-major Jazz Lead Sheet ("Autumn Leaves Etude") with beamed eighths,
    /// ties, accidentals, slurs, and ii-V-I-IV jazz chord changes.
    pub fn sample_autumn_leaves_etude() -> Self {
        use DiatonicStep::*;
        let mut doc = ScoreDocument::new(ScoreMetadata {
            title: "Autumn Leaves Etude".to_owned(),
            composer: "Tacet Jazz Workshop".to_owned(),
            initial_key: KeySignature::new(1), // G major / E minor (F#)
            initial_time: TimeSignature::new(4, 4),
            initial_tempo_bpm: 124,
        });
        let part = doc.add_part("lead", "Lead", Clef::Treble);

        // Measure 1: pickup-like phrase into Am7
        doc.alloc_measure(part);
        doc.push_event(part, 0, 0, TimedEvent::rest(4, 0));
        let mut m1_e = TimedEvent::note(p(E, 0, 4), 4, 0);
        m1_e.dynamic = Some(DynamicMark::MP);
        m1_e.slur = SlurRole::Start;
        doc.push_event(part, 0, 0, m1_e);
        doc.push_event(part, 0, 0, TimedEvent::note(p(F, 1, 4), 4, 0));
        let mut m1_g = TimedEvent::note(p(G, 0, 4), 4, 0);
        m1_g.slur = SlurRole::End;
        doc.push_event(part, 0, 0, m1_g);

        // Measure 2: Am7 — c5 half tied + eighth run
        doc.alloc_measure(part);
        let mut m2_c = TimedEvent::note(p(C, 0, 5), 2, 0);
        m2_c.set_all_ties(true);
        doc.push_event(part, 1, 0, m2_c);
        doc.push_event(part, 1, 0, TimedEvent::note(p(C, 0, 5), 8, 0));
        doc.push_event(part, 1, 0, TimedEvent::note(p(B, 0, 4), 8, 0));
        doc.push_event(part, 1, 0, TimedEvent::note(p(A, 0, 4), 8, 0));
        doc.push_event(part, 1, 0, TimedEvent::note(p(G, 0, 4), 8, 0));
        doc.parts[part].measures[1].chords = vec![AnchoredChordSymbol {
            beat_offset: Ratio::new(0, 1),
            text: "Am7".to_owned(),
        }];

        // Measure 3: D7 — F#4 -> A4 -> C5 -> B4
        doc.alloc_measure(part);
        doc.push_event(part, 2, 0, TimedEvent::note(p(F, 1, 4), 4, 0));
        doc.push_event(part, 2, 0, TimedEvent::note(p(A, 0, 4), 8, 0));
        doc.push_event(part, 2, 0, TimedEvent::note(p(C, 0, 5), 8, 0));
        doc.push_event(part, 2, 0, TimedEvent::note(p(B, 0, 4), 2, 0));
        doc.parts[part].measures[2].chords = vec![AnchoredChordSymbol {
            beat_offset: Ratio::new(0, 1),
            text: "D7".to_owned(),
        }];

        // Measure 4: Gmaj7 — B4 dotted half + rest
        doc.alloc_measure(part);
        doc.push_event(part, 3, 0, TimedEvent::note(p(B, 0, 4), 2, 1));
        doc.push_event(part, 3, 0, TimedEvent::note(p(E, 0, 4), 8, 0));
        doc.push_event(part, 3, 0, TimedEvent::note(p(G, 0, 4), 8, 0));
        doc.parts[part].measures[3].chords = vec![AnchoredChordSymbol {
            beat_offset: Ratio::new(0, 1),
            text: "Gmaj7".to_owned(),
        }];

        // Measure 5: Cmaj7
        doc.alloc_measure(part);
        doc.push_event(part, 4, 0, TimedEvent::note(p(A, 0, 4), 2, 0));
        doc.push_event(part, 4, 0, TimedEvent::note(p(G, 0, 4), 8, 0));
        doc.push_event(part, 4, 0, TimedEvent::note(p(F, 1, 4), 8, 0));
        doc.push_event(part, 4, 0, TimedEvent::note(p(E, 0, 4), 4, 0));
        doc.parts[part].measures[4].chords = vec![AnchoredChordSymbol {
            beat_offset: Ratio::new(0, 1),
            text: "Cmaj7".to_owned(),
        }];

        // Measure 6: F#m7b5
        doc.alloc_measure(part);
        doc.push_event(part, 5, 0, TimedEvent::note(p(A, 0, 4), 4, 0));
        doc.push_event(part, 5, 0, TimedEvent::note(p(G, 0, 4), 4, 0));
        doc.push_event(part, 5, 0, TimedEvent::note(p(F, 1, 4), 4, 0));
        doc.push_event(part, 5, 0, TimedEvent::note(p(E, 0, 4), 4, 0));
        doc.parts[part].measures[5].chords = vec![AnchoredChordSymbol {
            beat_offset: Ratio::new(0, 1),
            text: "F#m7b5".to_owned(),
        }];

        // Measure 7: B7 (explicit D# accidental!)
        doc.alloc_measure(part);
        doc.push_event(part, 6, 0, TimedEvent::note(p(F, 1, 4), 4, 0));
        doc.push_event(part, 6, 0, TimedEvent::note(p(D, 1, 4), 4, 0));
        doc.push_event(part, 6, 0, TimedEvent::note(p(F, 1, 4), 8, 0));
        doc.push_event(part, 6, 0, TimedEvent::note(p(A, 0, 4), 8, 0));
        doc.push_event(part, 6, 0, TimedEvent::note(p(G, 0, 4), 4, 0));
        doc.parts[part].measures[6].chords = vec![AnchoredChordSymbol {
            beat_offset: Ratio::new(0, 1),
            text: "B7".to_owned(),
        }];

        // Measure 8: Em7 resolution
        doc.alloc_measure(part);
        let mut m8_e = TimedEvent::note(p(E, 0, 4), 1, 0);
        m8_e.articulations |= ArticulationSet::FERMATA;
        doc.push_event(part, 7, 0, m8_e);
        doc.parts[part].measures[7].chords = vec![AnchoredChordSymbol {
            beat_offset: Ratio::new(0, 1),
            text: "Em7".to_owned(),
        }];

        doc
    }

    /// Sample 3: Two-part Grand Staff Minuet in G major (`3/4`, Treble + Bass clefs).
    pub fn sample_minuet_two_part() -> Self {
        use DiatonicStep::*;
        let mut doc = ScoreDocument::new(ScoreMetadata {
            title: "Minuet in G (BWV Anh. 114)".to_owned(),
            composer: "C. Petzold / J. S. Bach".to_owned(),
            initial_key: KeySignature::new(1), // G major
            initial_time: TimeSignature::new(3, 4),
            initial_tempo_bpm: 118,
        });
        let rh = doc.add_part("rh", "Piano RH", Clef::Treble);
        let lh = doc.add_part("lh", "Piano LH", Clef::Bass);

        let rh_measures: Vec<Vec<(Pitch, u32, u8)>> = vec![
            vec![
                (p(D, 0, 5), 4, 0),
                (p(G, 0, 4), 8, 0),
                (p(A, 0, 4), 8, 0),
                (p(B, 0, 4), 8, 0),
                (p(C, 0, 5), 8, 0),
            ],
            vec![(p(D, 0, 5), 4, 0), (p(G, 0, 4), 4, 0), (p(G, 0, 4), 4, 0)],
            vec![
                (p(E, 0, 5), 4, 0),
                (p(C, 0, 5), 8, 0),
                (p(D, 0, 5), 8, 0),
                (p(E, 0, 5), 8, 0),
                (p(F, 1, 5), 8, 0),
            ],
            vec![(p(G, 0, 5), 4, 0), (p(G, 0, 4), 4, 0), (p(G, 0, 4), 4, 0)],
        ];

        let lh_measures: Vec<Vec<(Pitch, u32, u8)>> = vec![
            vec![(p(G, 0, 3), 2, 0), (p(A, 0, 3), 4, 0)],
            vec![(p(B, 0, 3), 2, 1)],
            vec![(p(C, 0, 4), 2, 1)],
            vec![(p(B, 0, 3), 2, 0), (p(G, 0, 3), 4, 0)],
        ];

        for (m_idx, (rh_notes, lh_notes)) in rh_measures.into_iter().zip(lh_measures).enumerate() {
            doc.alloc_measure(rh);
            doc.alloc_measure(lh);
            for (pitch, denom, dots) in rh_notes {
                doc.push_event(rh, m_idx, 0, TimedEvent::note(pitch, denom, dots));
            }
            for (pitch, denom, dots) in lh_notes {
                doc.push_event(lh, m_idx, 0, TimedEvent::note(pitch, denom, dots));
            }
        }
        doc
    }

    /// Sample 4: 8-measure 6-String Acoustic Guitar Tablature ("Spanish Romance Study (TAB)")
    /// in E minor / G major (`9/8`, `Clef::Tab`, Nylon Guitar GM 24) showcasing explicit string/fret
    /// fingerings across all 6 strings, compound `[3+3+3]` beamed eighth-note arpeggios, multi-string
    /// chords, and per-string ties across a system break.
    pub fn sample_acoustic_guitar_tab() -> Self {
        let key = KeySignature::new(1); // G major / E minor
        let mut doc = ScoreDocument::new(ScoreMetadata {
            title: "Spanish Romance Study (TAB)".to_owned(),
            composer: "Tacet Guitar Workshop".to_owned(),
            initial_key: key,
            initial_time: TimeSignature::new(9, 8),
            initial_tempo_bpm: 132,
        });
        let part = doc.add_part("guitar", "Acoustic Guitar", Clef::Tab);
        doc.parts[part].gm_program = Some(24); // Acoustic Guitar (nylon)

        let fret_note = |s: u8, f: u8, tie: bool| -> NoteData {
            let fp = FretPosition::new(s, f);
            NoteData::with_fret(fp.pitch_in_key(key), s, f, tie)
        };
        let make_ev = |notes: Vec<NoteData>, denom: u32, dots: u8, tie: bool| -> TimedEvent {
            let kind = if notes.is_empty() {
                EventKind::Rest
            } else if notes.len() == 1 {
                EventKind::Note(notes[0])
            } else {
                EventKind::Chord(notes)
            };
            let mut ev = TimedEvent {
                duration: duration_from_denom_and_dots(denom, dots),
                dots,
                kind,
                articulations: ArticulationSet::empty(),
                ornaments: OrnamentSet::empty(),
                grace_notes: Vec::new(),
                dynamic: None,
                tie_to_next: false,
                slur: SlurRole::None,
            };
            if tie {
                ev.set_all_ties(true);
            }
            ev
        };

        // 8 bars of authentic 9/8 (`[3 + 3 + 3]` beamed eighth arpeggios + tied 6-string Em cadence).
        type BarSpec = (&'static str, Vec<(Vec<(u8, u8)>, u32, u8, bool)>);
        let bars: Vec<BarSpec> = vec![
            // M1: Em — bass E2 (6:0) + high B4 (1:7), arpeggiating strings 1-2-3 in 9/8
            (
                "Em",
                vec![
                    (vec![(6, 0), (1, 7)], 8, 0, false),
                    (vec![(2, 0)], 8, 0, false),
                    (vec![(3, 0)], 8, 0, false),
                    (vec![(1, 7)], 8, 0, false),
                    (vec![(2, 0)], 8, 0, false),
                    (vec![(3, 0)], 8, 0, false),
                    (vec![(1, 7)], 8, 0, false),
                    (vec![(2, 0)], 8, 0, false),
                    (vec![(3, 0)], 8, 0, false),
                ],
            ),
            // M2: Em — descending melody 1:7 -> 1:5 -> 1:3 on compound beats 1, 2, 3
            (
                "Em",
                vec![
                    (vec![(6, 0), (1, 7)], 8, 0, false),
                    (vec![(2, 0)], 8, 0, false),
                    (vec![(3, 0)], 8, 0, false),
                    (vec![(1, 5)], 8, 0, false),
                    (vec![(2, 0)], 8, 0, false),
                    (vec![(3, 0)], 8, 0, false),
                    (vec![(1, 3)], 8, 0, false),
                    (vec![(2, 0)], 8, 0, false),
                    (vec![(3, 0)], 8, 0, false),
                ],
            ),
            // M3: Em — descending 1:3 -> 1:2 -> 1:0
            (
                "Em",
                vec![
                    (vec![(6, 0), (1, 3)], 8, 0, false),
                    (vec![(2, 0)], 8, 0, false),
                    (vec![(3, 0)], 8, 0, false),
                    (vec![(1, 2)], 8, 0, false),
                    (vec![(2, 0)], 8, 0, false),
                    (vec![(3, 0)], 8, 0, false),
                    (vec![(1, 0)], 8, 0, false),
                    (vec![(2, 0)], 8, 0, false),
                    (vec![(3, 0)], 8, 0, false),
                ],
            ),
            // M4: Em — climbing 1:0 -> 1:3 -> 1:7
            (
                "Em",
                vec![
                    (vec![(6, 0), (1, 0)], 8, 0, false),
                    (vec![(2, 0)], 8, 0, false),
                    (vec![(3, 0)], 8, 0, false),
                    (vec![(1, 3)], 8, 0, false),
                    (vec![(2, 0)], 8, 0, false),
                    (vec![(3, 0)], 8, 0, false),
                    (vec![(1, 7)], 8, 0, false),
                    (vec![(2, 0)], 8, 0, false),
                    (vec![(3, 0)], 8, 0, false),
                ],
            ),
            // M5: Em — high 12th-fret climax 1:12 -> 1:10 -> 1:8 (double-digit frets)
            (
                "Em",
                vec![
                    (vec![(6, 0), (1, 12)], 8, 0, false),
                    (vec![(2, 0)], 8, 0, false),
                    (vec![(3, 0)], 8, 0, false),
                    (vec![(1, 10)], 8, 0, false),
                    (vec![(2, 0)], 8, 0, false),
                    (vec![(3, 0)], 8, 0, false),
                    (vec![(1, 8)], 8, 0, false),
                    (vec![(2, 0)], 8, 0, false),
                    (vec![(3, 0)], 8, 0, false),
                ],
            ),
            // M6: Am — barre V position 5:0 + 1:8 -> 1:7 -> 1:5
            (
                "Am",
                vec![
                    (vec![(5, 0), (1, 8)], 8, 0, false),
                    (vec![(2, 5)], 8, 0, false),
                    (vec![(3, 5)], 8, 0, false),
                    (vec![(1, 7)], 8, 0, false),
                    (vec![(2, 5)], 8, 0, false),
                    (vec![(3, 5)], 8, 0, false),
                    (vec![(1, 5)], 8, 0, false),
                    (vec![(2, 5)], 8, 0, false),
                    (vec![(3, 5)], 8, 0, false),
                ],
            ),
            // M7: B7 arpeggio (6/8) -> tied 6-string Em dotted-quarter chord (3/8) = 9/8
            (
                "B7",
                vec![
                    (vec![(5, 2), (4, 1), (1, 2)], 8, 0, false),
                    (vec![(2, 0)], 8, 0, false),
                    (vec![(3, 2)], 8, 0, false),
                    (vec![(1, 5)], 8, 0, false),
                    (vec![(2, 0)], 8, 0, false),
                    (vec![(3, 2)], 8, 0, false),
                    (
                        vec![(6, 0), (5, 2), (4, 2), (3, 0), (2, 0), (1, 0)],
                        4,
                        1,
                        true,
                    ),
                ],
            ),
            // M8: Tied 6-string Em arrival (dotted half = 6/8) + dotted-quarter rest (3/8) = 9/8
            (
                "Em",
                vec![
                    (
                        vec![(6, 0), (5, 2), (4, 2), (3, 0), (2, 0), (1, 0)],
                        2,
                        1,
                        false,
                    ),
                    (vec![], 4, 1, false),
                ],
            ),
        ];

        for (m_idx, (chord_lbl, evs)) in bars.into_iter().enumerate() {
            doc.alloc_measure(part);
            doc.parts[part].measures[m_idx].chords = vec![AnchoredChordSymbol {
                beat_offset: Ratio::new(0, 1),
                text: chord_lbl.to_owned(),
            }];
            for (e_idx, (pairs, denom, dots, tie)) in evs.into_iter().enumerate() {
                let notes: Vec<NoteData> = pairs
                    .into_iter()
                    .map(|(s, f)| fret_note(s, f, tie))
                    .collect();
                let mut ev = make_ev(notes, denom, dots, tie);
                if m_idx == 0 && e_idx == 0 {
                    ev.dynamic = Some(DynamicMark::MP);
                } else if m_idx == 4 && e_idx == 0 {
                    ev.dynamic = Some(DynamicMark::MF);
                } else if m_idx == 7 && e_idx == 0 {
                    ev.dynamic = Some(DynamicMark::F);
                }
                doc.push_event(part, m_idx, 0, ev);
            }
        }
        doc
    }

    /// Sample 5: 8-measure Drum Kit Groove ("Studio Rock & Funk Groove") using `Clef::Percussion`
    /// on MIDI Channel 9 with SMuFL drumheads (`×` closed hi-hat/crash/ride, `⊗` open hi-hat,
    /// standard oval kick/snare/toms), beamed 8th/16th patterns, and a crescendo tom fill.
    pub fn sample_drum_kit_groove() -> Self {
        use DiatonicStep::*;
        let mut doc = ScoreDocument::new(ScoreMetadata {
            title: "Studio Rock & Funk Groove".to_owned(),
            composer: "Tacet Rhythm Lab".to_owned(),
            initial_key: KeySignature::new(0),
            initial_time: TimeSignature::new(4, 4),
            initial_tempo_bpm: 108,
        });
        let part = doc.add_part("drums", "Drum Kit", Clef::Percussion);
        doc.parts[part].midi_channel = Some(9);

        let bd = p(C, 0, 2); // 36 Kick
        let sn = p(D, 0, 2); // 38 Snare
        let lt = p(F, 0, 2); // 41 Low Floor Tom
        let hh = p(F, 1, 2); // 42 Closed Hi-Hat
        let mt = p(A, 0, 2); // 45 Mid Tom
        let oh = p(B, -1, 2); // 46 Open Hi-Hat
        let ht = p(C, 0, 3); // 48 High Tom
        let cr = p(C, 1, 3); // 49 Crash Cymbal
        let rd = p(D, 1, 3); // 51 Ride Cymbal

        let hit = |pitches: &[Pitch], denom: u32, accent: bool| -> TimedEvent {
            let kind = if pitches.len() == 1 {
                EventKind::Note(NoteData::new(pitches[0]))
            } else {
                EventKind::Chord(pitches.iter().copied().map(NoteData::new).collect())
            };
            let mut ev = TimedEvent {
                duration: duration_from_denom_and_dots(denom, 0),
                dots: 0,
                kind,
                articulations: if accent {
                    ArticulationSet::ACCENT
                } else {
                    ArticulationSet::empty()
                },
                ornaments: OrnamentSet::empty(),
                grace_notes: Vec::new(),
                dynamic: None,
                tie_to_next: false,
                slur: SlurRole::None,
            };
            let _ = &mut ev;
            ev
        };

        // Allocate 8 measures
        for _ in 0..8 {
            doc.alloc_measure(part);
        }

        // M1: Crash + Kick entry -> straight 8th hi-hat rock groove
        let m1 = [
            hit(&[bd, cr], 8, true),
            hit(&[hh], 8, false),
            hit(&[sn, hh], 8, true),
            hit(&[hh], 8, false),
            hit(&[bd, hh], 8, false),
            hit(&[bd, hh], 8, false),
            hit(&[sn, hh], 8, true),
            hit(&[hh], 8, false),
        ];
        for (i, mut ev) in m1.into_iter().enumerate() {
            if i == 0 {
                ev.dynamic = Some(DynamicMark::MF);
            }
            doc.push_event(part, 0, 0, ev);
        }

        // M2: Open hi-hat bark (`oh`) on the & of 4
        let m2 = [
            hit(&[bd, hh], 8, false),
            hit(&[hh], 8, false),
            hit(&[sn, hh], 8, true),
            hit(&[hh], 8, false),
            hit(&[bd, hh], 8, false),
            hit(&[hh], 8, false),
            hit(&[sn, hh], 8, true),
            hit(&[oh], 8, false),
        ];
        for ev in m2 {
            doc.push_event(part, 1, 0, ev);
        }

        // M3: Syncopated funk groove with 16th-note ghost snare
        let m3 = [
            hit(&[bd, hh], 8, false),
            hit(&[hh], 8, false),
            hit(&[sn, hh], 8, true),
            hit(&[hh], 16, false),
            hit(&[sn], 16, false),
            hit(&[bd, hh], 8, false),
            hit(&[bd, hh], 8, false),
            hit(&[sn, hh], 8, true),
            hit(&[hh], 8, false),
        ];
        for ev in m3 {
            doc.push_event(part, 2, 0, ev);
        }

        // M4: Descending 16th-note High -> Mid -> Low Tom fill into Ride bridge!
        let m4 = [
            hit(&[bd, hh], 8, false),
            hit(&[hh], 8, false),
            hit(&[sn, hh], 8, true),
            hit(&[hh], 8, false),
            hit(&[ht], 16, false),
            hit(&[ht], 16, false),
            hit(&[mt], 16, false),
            hit(&[mt], 16, false),
            hit(&[lt], 16, false),
            hit(&[lt], 16, false),
            hit(&[sn], 16, true),
            hit(&[sn], 16, true),
        ];
        for ev in m4 {
            doc.push_event(part, 3, 0, ev);
        }

        // M5 & M6: Ride cymbal (`rd`) chorus pattern
        for m_idx in [4usize, 5usize] {
            let lead_cym = if m_idx == 4 { cr } else { rd };
            let bar = [
                hit(&[bd, lead_cym], 8, m_idx == 4),
                hit(&[rd], 8, false),
                hit(&[sn, rd], 8, true),
                hit(&[rd], 8, false),
                hit(&[bd, rd], 8, false),
                hit(&[bd, rd], 8, false),
                hit(&[sn, rd], 8, true),
                hit(&[rd], 8, false),
            ];
            for (i, mut ev) in bar.into_iter().enumerate() {
                if m_idx == 4 && i == 0 {
                    ev.dynamic = Some(DynamicMark::F);
                }
                doc.push_event(part, m_idx, 0, ev);
            }
        }

        // M7: Driving build with snare + floor tom unison hits
        let m7 = [
            hit(&[bd, rd], 8, false),
            hit(&[rd], 8, false),
            hit(&[sn, rd], 8, true),
            hit(&[rd], 8, false),
            hit(&[sn, lt], 8, true),
            hit(&[sn, lt], 8, true),
            hit(&[sn, lt], 8, true),
            hit(&[sn, lt], 8, true),
        ];
        for ev in m7 {
            doc.push_event(part, 6, 0, ev);
        }

        // M8: Big crash + kick cadence + rest
        let mut m8_0 = hit(&[bd, cr], 4, true);
        m8_0.dynamic = Some(DynamicMark::FF);
        doc.push_event(part, 7, 0, m8_0);
        doc.push_event(part, 7, 0, TimedEvent::rest(4, 0));
        doc.push_event(part, 7, 0, hit(&[bd, cr], 2, true));

        // Crescendo hairpin across the M4 tom fill!
        let m4_id = doc.parts[part].measures[3].id;
        doc.add_spanner(
            SpannerKind::HairpinCrescendo,
            part,
            m4_id,
            Ratio::new(1, 2),
            m4_id,
            Ratio::new(1, 1),
            false,
        );

        doc
    }
}
