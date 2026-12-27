use num_rational::Ratio;

use crate::model::{
    AnchoredChordSymbol, ArticulationSet, DynamicMark, LyricToken, ScoreDocument, ScoreMetadata,
    SlurRole, TimedEvent,
};
use crate::pitch::{DiatonicStep, Pitch};
use crate::theory::{Clef, KeySignature, TimeSignature};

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
}
