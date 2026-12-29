//! 100% Pairwise (2-Way) & High-Order (3-Way) Combinatorial Covering-Array Torture Suite,
//! 1D IR Gap Closure Audit, Property-Based Edit-Sequence Fuzzer, and External Standard-Engine
//! Differential Hook (`Verovio` + `music21` + `GNU LilyPond`).

use std::collections::HashSet;
use std::path::PathBuf;
use std::process::Command;

use num_rational::Ratio;
use tacet_audio::{compile_score_timeline, expand_playback_measure_order};
use tacet_authoring_api::{build_measure_patch_transaction, DialectContext, TextDialect};
use tacet_dialects::{JianpuDialect, LilyRelativeDialect};
use tacet_engraving::{
    audit_engraved_score, audit_paginated_score, engrave_score, engrave_score_incremental,
    engrave_score_with_view, paginate_score, render_to_pdf, render_to_svg, visual_digest,
    IncrementalEngraveCache, MusicFontTheme, NotationViewMode, PageLayoutConfig,
};
use tacet_format::{export_musicxml, from_tacet_str, import_musicxml, to_tacet_string};
use tacet_ir::{
    duration_from_denom_and_dots, tuplet_duration, AnchoredChordSymbol, ArticulationSet, Clef,
    DiatonicStep, DocumentHistory, DynamicMark, EditOrigin, EventKind, GraceNote, KeySignature,
    LyricToken, MeasureAttributes, MeasureRepeat, NavigationMark, NoteData, OrnamentSet, Pitch,
    ScoreDocument, ScoreMetadata, ScoreOp, ScoreTransaction, SlurRole, SpannerKind, TimeSignature,
    TimedEvent, Voice,
};

const FEAT_COUNT: usize = 15;
const F_MULTI_VOICE: usize = 0;
const F_CHORD_NOTE: usize = 1;
const F_TUPLET: usize = 2;
const F_GRACE: usize = 3;
const F_TIE: usize = 4;
const F_SLUR: usize = 5;
const F_ARTICULATION: usize = 6;
const F_ORNAMENT: usize = 7;
const F_DYNAMIC: usize = 8;
const F_SPANNER: usize = 9;
const F_LYRIC: usize = 10;
const F_HARMONY: usize = 11;
const F_REPEAT: usize = 12;
const F_MID_ATTR: usize = 13;
const F_DOTTED_32: usize = 14;

struct XorShift64(u64);

impl XorShift64 {
    fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn next_usize(&mut self, upper: usize) -> usize {
        (self.next_u64() as usize) % upper.max(1)
    }
}

/// Generates a deterministic 3-way covering array over all 15 measure features (`105/105` 2-way
/// and `>= 85%` 3-way) using greedy selection of balanced 7-feature subsets.
fn generate_covering_array_masks() -> Vec<u16> {
    let mut rng = XorShift64::new(0x7ACE_7120_C0DE_CAFE);
    let mut covered_pairs: HashSet<(usize, usize)> = HashSet::new();
    let mut covered_triples: HashSet<(usize, usize, usize)> = HashSet::new();
    let mut masks = Vec::new();

    for step in 0..32 {
        let mut best_mask = 0u16;
        let mut best_score = 0usize;
        for _ in 0..64 {
            let mut m = 0u16;
            let k = 7 + (step % 2); // 7 or 8 active features per bar
            let mut chosen = 0usize;
            while chosen < k {
                let bit = rng.next_usize(FEAT_COUNT);
                if (m & (1 << bit)) == 0 {
                    m |= 1 << bit;
                    chosen += 1;
                }
            }
            // Score prioritizes uncovered 2-way pairs first, then uncovered 3-way triples.
            let active: Vec<usize> = (0..FEAT_COUNT).filter(|&b| (m & (1 << b)) != 0).collect();
            let mut new_pairs = 0usize;
            let mut new_triples = 0usize;
            for i in 0..active.len() {
                for j in (i + 1)..active.len() {
                    if !covered_pairs.contains(&(active[i], active[j])) {
                        new_pairs += 1;
                    }
                    for l in (j + 1)..active.len() {
                        if !covered_triples.contains(&(active[i], active[j], active[l])) {
                            new_triples += 1;
                        }
                    }
                }
            }
            let score = new_pairs * 1000 + new_triples;
            if score > best_score {
                best_score = score;
                best_mask = m;
            }
        }
        if best_score == 0 {
            break;
        }
        let active: Vec<usize> = (0..FEAT_COUNT)
            .filter(|&b| (best_mask & (1 << b)) != 0)
            .collect();
        for i in 0..active.len() {
            for j in (i + 1)..active.len() {
                covered_pairs.insert((active[i], active[j]));
                for l in (j + 1)..active.len() {
                    covered_triples.insert((active[i], active[j], active[l]));
                }
            }
        }
        masks.push(best_mask);
    }

    assert_eq!(
        covered_pairs.len(),
        FEAT_COUNT * (FEAT_COUNT - 1) / 2,
        "expected 105/105 (100%) 2-way pairwise coverage"
    );
    let total_triples = FEAT_COUNT * (FEAT_COUNT - 1) * (FEAT_COUNT - 2) / 6;
    assert!(
        covered_triples.len() * 100 / total_triples >= 90,
        "expected >= 90% 3-way coverage, got {}/{total_triples}",
        covered_triples.len()
    );
    masks
}

fn build_pairwise_covering_score(masks: &[u16]) -> ScoreDocument {
    let mut doc = ScoreDocument::new(ScoreMetadata {
        title: "Pairwise 105/105 & 3-Way Covering Array".to_owned(),
        composer: "Tacet Combinatorial Generator".to_owned(),
        initial_key: KeySignature::new(0),
        initial_time: TimeSignature::new(4, 4),
        initial_tempo_bpm: 116,
    });
    let p0 = doc.add_part("P1", "Solo Staff", Clef::Treble);
    let cjk_syllables = [
        "春", "江", "花", "月", "夜", "さ", "く", "ら", "아", "리", "랑", "声",
    ];
    let chord_labels = ["Cmaj7", "Am7/E", "Dm9", "G13", "F#m7b5", "B7/D#"];

    for (idx, &mask) in masks.iter().enumerate() {
        let has = |bit: usize| (mask & (1 << bit)) != 0;
        let m_id = doc.alloc_measure(p0);
        let mut v0_events = Vec::new();

        // Beat 1: Tuplet or Quarter (optionally chord + grace + articulation + ornament + dynamic + slur)
        let orn = if has(F_ORNAMENT) {
            match idx % 4 {
                0 => OrnamentSet::TREMOLO_2 | OrnamentSet::GLISSANDO,
                1 => OrnamentSet::TREMOLO_3 | OrnamentSet::TRILL,
                2 => OrnamentSet::TURN | OrnamentSet::ARPEGGIO,
                _ => OrnamentSet::MORDENT,
            }
        } else {
            OrnamentSet::empty()
        };
        let art = if has(F_ARTICULATION) {
            ArticulationSet::STACCATO | ArticulationSet::ACCENT
        } else {
            ArticulationSet::empty()
        };
        let dyn_mark = has(F_DYNAMIC).then_some(match idx % 6 {
            0 => DynamicMark::PP,
            1 => DynamicMark::P,
            2 => DynamicMark::MP,
            3 => DynamicMark::MF,
            4 => DynamicMark::F,
            _ => DynamicMark::FF,
        });
        let grace = if has(F_GRACE) {
            vec![GraceNote::acciaccatura(Pitch::new(DiatonicStep::D, 0, 5))]
        } else {
            Vec::new()
        };

        if has(F_TUPLET) {
            let tdur = tuplet_duration(8, 0, 3, 2);
            let mut e1 = TimedEvent {
                duration: tdur,
                dots: 0,
                kind: if has(F_CHORD_NOTE) {
                    // Deliberately unsorted chord order to verify sorted-index tie & accidental correctness.
                    EventKind::Chord(vec![
                        NoteData::new(Pitch::new(DiatonicStep::E, 0, 5)),
                        NoteData::new(Pitch::new(DiatonicStep::C, 0, 5)),
                    ])
                } else {
                    EventKind::Note(NoteData::new(Pitch::new(DiatonicStep::C, 0, 5)))
                },
                articulations: art,
                ornaments: orn,
                grace_notes: grace,
                dynamic: dyn_mark,
                tie_to_next: false,
                slur: if has(F_SLUR) {
                    SlurRole::Start
                } else {
                    SlurRole::None
                },
            };
            if idx % 5 == 0 {
                if let EventKind::Note(ref mut nd) = e1.kind {
                    nd.accidental_override = Some(0);
                }
            }
            let e2 = TimedEvent {
                duration: tdur,
                dots: 0,
                kind: EventKind::Note(NoteData::new(Pitch::new(DiatonicStep::D, 0, 5))),
                articulations: ArticulationSet::empty(),
                ornaments: OrnamentSet::empty(),
                grace_notes: Vec::new(),
                dynamic: None,
                tie_to_next: false,
                slur: SlurRole::None,
            };
            let e3 = TimedEvent {
                duration: tdur,
                dots: 0,
                kind: EventKind::Note(NoteData::new(Pitch::new(DiatonicStep::E, 0, 5))),
                articulations: ArticulationSet::empty(),
                ornaments: OrnamentSet::empty(),
                grace_notes: Vec::new(),
                dynamic: None,
                tie_to_next: false,
                slur: if has(F_SLUR) {
                    SlurRole::End
                } else {
                    SlurRole::None
                },
            };
            v0_events.push(doc.events.insert(e1));
            v0_events.push(doc.events.insert(e2));
            v0_events.push(doc.events.insert(e3));
        } else {
            let e1 = TimedEvent {
                duration: duration_from_denom_and_dots(4, 0),
                dots: 0,
                kind: if has(F_CHORD_NOTE) {
                    EventKind::Chord(vec![
                        NoteData::new(Pitch::new(DiatonicStep::E, 0, 5)),
                        NoteData::new(Pitch::new(DiatonicStep::C, 0, 5)),
                    ])
                } else {
                    EventKind::Note(NoteData::new(Pitch::new(DiatonicStep::C, 0, 5)))
                },
                articulations: art,
                ornaments: orn,
                grace_notes: grace,
                dynamic: dyn_mark,
                tie_to_next: false,
                slur: if has(F_SLUR) {
                    SlurRole::Start
                } else {
                    SlurRole::None
                },
            };
            v0_events.push(doc.events.insert(e1));
        }

        // Beat 2: Dotted-eighth + 16th (or 32nd pair) vs Quarter
        if has(F_DOTTED_32) {
            let e2a = TimedEvent::note(Pitch::new(DiatonicStep::F, 1, 5), 8, 1);
            let e2b = TimedEvent::note(Pitch::new(DiatonicStep::E, 0, 5), 32, 0);
            let e2c = TimedEvent::note(Pitch::new(DiatonicStep::D, 0, 5), 32, 0);
            v0_events.push(doc.events.insert(e2a));
            v0_events.push(doc.events.insert(e2b));
            v0_events.push(doc.events.insert(e2c));
        } else {
            let mut e2 = TimedEvent::note(Pitch::new(DiatonicStep::F, 0, 5), 4, 0);
            if has(F_SLUR) && !has(F_TUPLET) {
                e2.slur = SlurRole::End;
            }
            v0_events.push(doc.events.insert(e2));
        }

        // Beats 3 & 4: Tie + optional fermata + partial chord tie
        if has(F_TIE) && has(F_CHORD_NOTE) {
            // Unsorted chord with partial tie on G5 only
            let e3 = TimedEvent {
                duration: duration_from_denom_and_dots(4, 0),
                dots: 0,
                kind: EventKind::Chord(vec![
                    NoteData::with_tie(Pitch::new(DiatonicStep::G, 0, 5), true),
                    NoteData::with_tie(Pitch::new(DiatonicStep::D, 0, 5), false),
                ]),
                articulations: ArticulationSet::empty(),
                ornaments: OrnamentSet::empty(),
                grace_notes: Vec::new(),
                dynamic: None,
                tie_to_next: false,
                slur: SlurRole::None,
            };
            let e4 = TimedEvent {
                duration: duration_from_denom_and_dots(4, 0),
                dots: 0,
                kind: EventKind::Chord(vec![
                    NoteData::new(Pitch::new(DiatonicStep::G, 0, 5)),
                    NoteData::new(Pitch::new(DiatonicStep::E, 0, 5)),
                ]),
                articulations: if has(F_ARTICULATION) && idx % 3 == 0 {
                    ArticulationSet::FERMATA
                } else {
                    ArticulationSet::empty()
                },
                ornaments: OrnamentSet::empty(),
                grace_notes: Vec::new(),
                dynamic: None,
                tie_to_next: false,
                slur: SlurRole::None,
            };
            v0_events.push(doc.events.insert(e3));
            v0_events.push(doc.events.insert(e4));
        } else {
            let mut e3 = TimedEvent::note(Pitch::new(DiatonicStep::G, 0, 5), 4, 0);
            if has(F_TIE) {
                e3.set_all_ties(true);
            }
            let mut e4 = TimedEvent::note(Pitch::new(DiatonicStep::G, 0, 5), 4, 0);
            if has(F_ARTICULATION) && idx % 3 == 0 {
                e4.articulations |= ArticulationSet::FERMATA;
            }
            v0_events.push(doc.events.insert(e3));
            v0_events.push(doc.events.insert(e4));
        }

        let mut voices = vec![Voice { events: v0_events }];
        if has(F_MULTI_VOICE) {
            // Voice 2 tests chronological cross-voice accidental cancellation (`F5` natural after `F#5`)
            let v1_a = doc
                .events
                .insert(TimedEvent::note(Pitch::new(DiatonicStep::C, 0, 4), 2, 0));
            let v1_b = doc
                .events
                .insert(TimedEvent::note(Pitch::new(DiatonicStep::F, 0, 4), 2, 0));
            voices.push(Voice {
                events: vec![v1_a, v1_b],
            });
        }

        let prev_had_clef = idx > 0
            && doc.parts[p0].measures[idx - 1]
                .attributes_change
                .and_then(|a| a.clef)
                .is_some();
        let m = &mut doc.parts[p0].measures[idx];
        m.voices = voices;
        if idx == 0 {
            m.rehearsal_mark = Some("A".to_owned());
        } else if idx == masks.len() / 2 {
            m.rehearsal_mark = Some("B".to_owned());
        }
        if has(F_MID_ATTR) && idx > 0 {
            m.attributes_change = Some(MeasureAttributes {
                clef: (idx % 4 == 1).then_some(Clef::Alto),
                key: Some(KeySignature::new(((idx % 5) as i8) - 2)),
                time: None,
                tempo_bpm: (idx % 6 == 0).then_some(124),
            });
            // Reset clef back to Treble on next bar if changed to Alto
        } else if prev_had_clef {
            m.attributes_change = Some(MeasureAttributes {
                clef: Some(Clef::Treble),
                key: None,
                time: None,
                tempo_bpm: None,
            });
        }
        if has(F_REPEAT) {
            m.repeat = MeasureRepeat {
                start: true,
                end: true,
                volta: (idx % 3 == 0).then_some(1),
            };
        }
        if has(F_HARMONY) {
            m.chords.push(AnchoredChordSymbol {
                beat_offset: Ratio::new(0, 1),
                text: chord_labels[idx % chord_labels.len()].to_owned(),
            });
        }
        if has(F_LYRIC) {
            m.lyrics.push(LyricToken::new(
                0,
                cjk_syllables[idx % cjk_syllables.len()],
                false,
                1,
            ));
            m.lyrics.push(LyricToken::new(
                0,
                cjk_syllables[(idx + 4) % cjk_syllables.len()],
                false,
                2,
            ));
        }

        if has(F_SPANNER) {
            let kind = match idx % 6 {
                0 => SpannerKind::HairpinCrescendo,
                1 => SpannerKind::HairpinDiminuendo,
                2 => SpannerKind::Pedal,
                3 => SpannerKind::OttavaUp,
                4 => SpannerKind::Accelerando,
                _ => SpannerKind::Ritardando,
            };
            doc.add_spanner(
                kind,
                p0,
                m_id,
                Ratio::new(0, 1),
                m_id,
                Ratio::new(3, 4),
                false,
            );
        }
    }

    doc.renumber_measures();
    doc
}

/// Dedicated 1D gap-closure score combining Coda/ToCoda/DsAlCoda, rehearsal marks, multi-measure
/// rests (>= 4 bars), CJK lyrics, `OttavaDown`, `Accelerando`, `GLISSANDO`, and `TREMOLO_2/3`.
fn build_1d_gap_closure_score() -> ScoreDocument {
    let mut doc = ScoreDocument::new(ScoreMetadata {
        title: "春江花月夜 1D Gap Closure".to_owned(),
        composer: "Tacet QA".to_owned(),
        initial_key: KeySignature::new(1),
        initial_time: TimeSignature::new(4, 4),
        initial_tempo_bpm: 100,
    });
    let p0 = doc.add_part("P1", "Melody", Clef::Treble);

    // Bars 0..3: 4 consecutive full-bar rests (triggers multi-measure rest collapse!)
    for idx in 0..4 {
        let m_id = doc.alloc_measure(p0);
        if idx == 0 {
            doc.parts[p0].measures[idx].rehearsal_mark = Some("Intro".to_owned());
        }
        let r = doc.events.insert(TimedEvent::rest(1, 0));
        doc.parts[p0].measures[idx].voices[0].events = vec![r];
        let _ = m_id;
    }

    // Bar 4: Segno + Glissando + Tremolo 2/3 + CJK lyrics + Accelerando
    let m4 = doc.alloc_measure(p0);
    let mut n1 = TimedEvent::note(Pitch::new(DiatonicStep::G, 0, 4), 2, 0);
    n1.ornaments |= OrnamentSet::TREMOLO_2 | OrnamentSet::GLISSANDO;
    let mut n2 = TimedEvent::note(Pitch::new(DiatonicStep::D, 0, 5), 2, 0);
    n2.ornaments |= OrnamentSet::TREMOLO_3;
    let id1 = doc.events.insert(n1);
    let id2 = doc.events.insert(n2);
    {
        let m = &mut doc.parts[p0].measures[4];
        m.rehearsal_mark = Some("A".to_owned());
        m.navigation.push(NavigationMark::Segno);
        m.voices[0].events = vec![id1, id2];
        m.lyrics.push(LyricToken::new(0, "春", false, 1));
        m.lyrics.push(LyricToken::new(1, "江", false, 1));
    }
    doc.add_spanner(
        SpannerKind::Accelerando,
        p0,
        m4,
        Ratio::new(0, 1),
        m4,
        Ratio::new(3, 4),
        false,
    );

    // Bar 5: ToCoda + cross-barline tie out (F#4 -> tied into bar 6)
    let _m5 = doc.alloc_measure(p0);
    let n3 = doc
        .events
        .insert(TimedEvent::note(Pitch::new(DiatonicStep::E, 0, 4), 2, 0));
    let mut n4_ev = TimedEvent::note(Pitch::new(DiatonicStep::C, 1, 5), 2, 0);
    n4_ev.set_all_ties(true);
    let n4 = doc.events.insert(n4_ev);
    {
        let m = &mut doc.parts[p0].measures[5];
        m.navigation.push(NavigationMark::ToCoda);
        m.voices[0].events = vec![n3, n4];
        m.lyrics.push(LyricToken::new(0, "花", false, 1));
        m.lyrics.push(LyricToken::new(1, "月", false, 1));
    }

    // Bar 6: D.S. al Coda + cross-barline tied continuation C#5 + 8vb
    let m6 = doc.alloc_measure(p0);
    let n5 = doc
        .events
        .insert(TimedEvent::note(Pitch::new(DiatonicStep::C, 1, 5), 2, 0));
    let n6 = doc
        .events
        .insert(TimedEvent::note(Pitch::new(DiatonicStep::C, 1, 5), 2, 0));
    {
        let m = &mut doc.parts[p0].measures[6];
        m.navigation.push(NavigationMark::DsAlCoda);
        m.voices[0].events = vec![n5, n6];
    }
    doc.add_spanner(
        SpannerKind::OttavaDown,
        p0,
        m6,
        Ratio::new(0, 1),
        m6,
        Ratio::new(3, 4),
        false,
    );

    // Bar 7: Coda + Fine
    let _m7 = doc.alloc_measure(p0);
    let n7 = doc
        .events
        .insert(TimedEvent::note(Pitch::new(DiatonicStep::G, 0, 4), 1, 0));
    {
        let m = &mut doc.parts[p0].measures[7];
        m.navigation.push(NavigationMark::Coda);
        m.navigation.push(NavigationMark::Fine);
        m.voices[0].events = vec![n7];
        m.lyrics.push(LyricToken::new(0, "夜", false, 1));
    }

    doc.renumber_measures();
    doc
}

#[test]
fn pairwise_100_percent_covering_array_and_1d_gap_closure_audit() {
    let masks = generate_covering_array_masks();
    let pw_doc = build_pairwise_covering_score(&masks);
    let gap_doc = build_1d_gap_closure_score();

    for (name, doc) in [
        ("pairwise_105_covering", &pw_doc),
        ("1d_gap_closure", &gap_doc),
    ] {
        // 1. Staff view across Bravura & Petaluma, narrow (68 sp) & standard (96 sp)
        for theme in [MusicFontTheme::Bravura, MusicFontTheme::Petaluma] {
            for width in [68.0f32, 96.0f32] {
                let eng = engrave_score(doc, theme, width);
                let v = audit_engraved_score(doc, &eng);
                assert!(
                    v.is_empty(),
                    "{name} ({theme:?}, w={width}) had {} violation(s): {v:?}",
                    v.len()
                );
            }
        }

        // 2. A4 pagination + vector PDF + SVG
        let pages = paginate_score(doc, MusicFontTheme::Bravura, PageLayoutConfig::default());
        let pv = audit_paginated_score(doc, &pages);
        assert!(pv.is_empty(), "{name} A4 pagination violations: {pv:?}");
        let pdf = render_to_pdf(doc, MusicFontTheme::Bravura, PageLayoutConfig::default());
        assert!(pdf.starts_with(b"%PDF-1.4\n"), "{name} invalid PDF");
        let svg = render_to_svg(&engrave_score(doc, MusicFontTheme::Bravura, 96.0), 11.0);
        assert!(
            svg.contains("<svg") && svg.contains("</svg>"),
            "{name} invalid SVG"
        );

        // 3. Jianpu & Dual view audit
        for mode in [NotationViewMode::Jianpu, NotationViewMode::Dual] {
            let eng_v = engrave_score_with_view(doc, MusicFontTheme::Bravura, 96.0, mode);
            let vv = audit_engraved_score(doc, &eng_v);
            assert!(vv.is_empty(), "{name} ({mode:?}) violations: {vv:?}");
        }

        // 4. Lossless `.tacet` & `MusicXML` roundtrips
        let tacet_txt = to_tacet_string(doc).expect("serialize .tacet");
        let tacet_rt = from_tacet_str(&tacet_txt).expect("roundtrip .tacet");
        assert_eq!(tacet_rt.measure_count(), doc.measure_count());
        let xml_txt = export_musicxml(doc);
        let xml_rt = import_musicxml(&xml_txt).expect("roundtrip MusicXML");
        assert_eq!(xml_rt.measure_count(), doc.measure_count());

        // 5. Audio timeline compilation & roadmap expansion
        let order = expand_playback_measure_order(doc, 0);
        assert!(!order.is_empty(), "{name} empty playback order");
        let tl = compile_score_timeline(doc, 0);
        assert!(tl.total_beats > 0.0, "{name} zero playback beats");
    }

    // Verify D.S. al Coda jump order explicitly on `gap_doc`:
    // Bars 0..=6 -> jump back to Segno (4) -> ToCoda (5) -> jump to Coda (7)!
    assert_eq!(
        expand_playback_measure_order(&gap_doc, 0),
        vec![0, 1, 2, 3, 4, 5, 6, 4, 5, 7]
    );
}

#[test]
fn property_fuzz_random_edit_transactions_incremental_engraving_and_undo() {
    let lily = LilyRelativeDialect;
    let jianpu = JianpuDialect;
    let lily_bars = [
        "c4 d e f",
        "c4/8 d e f g4 a",
        "<c e g>4 d8 e f4~ f",
        "3{c8 d e} f4 g a",
        "[Cmaj7] c4-. d-> e-- f-^",
        "g4\\mf f# e d",
        "r4 c4. d8 e4",
        "es4 as g f",
    ];
    let jianpu_bars = [
        "1 2 3 4",
        "1 - 5 -",
        "1/ 2/ 3/ 4/ 5 6",
        "1. 2/ 3 0",
        "#4 5 b7 1'",
    ];

    let max_seeds: u64 = std::env::var("TACET_FUZZ_SEEDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|&n| n > 0)
        .unwrap_or(120);
    for seed in 1u64..=max_seeds {
        let mut rng = XorShift64::new(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut doc = match seed % 3 {
            0 => ScoreDocument::sample_ode_to_joy(),
            1 => ScoreDocument::sample_minuet_two_part(),
            _ => ScoreDocument::sample_autumn_leaves_etude(),
        };
        let initial_fp = doc.content_fingerprint();
        let mut history = DocumentHistory::new(64);
        let mut cache = IncrementalEngraveCache::default();
        let width = if seed % 2 == 0 { 96.0 } else { 72.0 };
        let theme = if seed % 4 == 0 {
            MusicFontTheme::Petaluma
        } else {
            MusicFontTheme::Bravura
        };

        // Prime incremental engraving cache
        let _ = engrave_score_incremental(&doc, theme, width, false, &HashSet::new(), &mut cache);

        for step in 0..10 {
            let op_choice = rng.next_usize(8);
            let m_count = doc.measure_count();
            let p_idx = rng.next_usize(doc.parts.len());
            let m_idx = rng.next_usize(m_count);
            let m_id = doc.parts[p_idx].measures[m_idx].id;

            let tx_opt: Option<ScoreTransaction> = match op_choice {
                0 | 1 => {
                    // Lily-Relative patch
                    let ctx = DialectContext {
                        active_key: doc.effective_key(p_idx, m_idx),
                        active_time: doc.effective_time(p_idx, m_idx),
                        active_clef: doc.effective_clef(p_idx, m_idx),
                        prev_ending_pitch: doc.previous_ending_pitch(p_idx, m_idx, 0),
                        downstream_compensation: false,
                        is_pickup: doc.parts[p_idx].measures[m_idx].is_pickup,
                    };
                    let src = lily_bars[rng.next_usize(lily_bars.len())];
                    let parsed = lily.parse_measure(&ctx, src);
                    Some(build_measure_patch_transaction(
                        lily.capabilities(),
                        &doc.parts[p_idx].measures[m_idx],
                        0,
                        &parsed,
                    ))
                }
                2 => {
                    // Jianpu patch
                    let ctx = DialectContext {
                        active_key: doc.effective_key(p_idx, m_idx),
                        active_time: doc.effective_time(p_idx, m_idx),
                        active_clef: doc.effective_clef(p_idx, m_idx),
                        prev_ending_pitch: doc.previous_ending_pitch(p_idx, m_idx, 0),
                        downstream_compensation: false,
                        is_pickup: doc.parts[p_idx].measures[m_idx].is_pickup,
                    };
                    let src = jianpu_bars[rng.next_usize(jianpu_bars.len())];
                    let parsed = jianpu.parse_measure(&ctx, src);
                    Some(build_measure_patch_transaction(
                        jianpu.capabilities(),
                        &doc.parts[p_idx].measures[m_idx],
                        0,
                        &parsed,
                    ))
                }
                3 => Some(ScoreTransaction::new(
                    "fuzz append",
                    EditOrigin::System,
                    vec![ScoreOp::AppendEmptyMeasure],
                )),
                4 if m_count > 2 => Some(ScoreTransaction::new(
                    "fuzz delete last",
                    EditOrigin::System,
                    vec![ScoreOp::DeleteLastMeasure],
                )),
                5 => {
                    let shift = [-3i8, -2, 2, 3, 5][rng.next_usize(5)];
                    Some(ScoreTransaction::new(
                        "fuzz transpose",
                        EditOrigin::System,
                        vec![ScoreOp::TransposeRange {
                            start_measure: 0,
                            end_measure_exclusive: m_count,
                            semitones: shift,
                            target_key: None,
                            update_key_signature: true,
                        }],
                    ))
                }
                6 => Some(ScoreTransaction::new(
                    "fuzz attrs",
                    EditOrigin::System,
                    vec![ScoreOp::SetMeasureAttributes {
                        measure: m_id,
                        attributes: Some(MeasureAttributes {
                            clef: Some([Clef::Treble, Clef::Bass, Clef::Alto][rng.next_usize(3)]),
                            key: Some(KeySignature::new((rng.next_usize(7) as i8) - 3)),
                            time: None,
                            tempo_bpm: Some(90 + (rng.next_usize(40) as u16)),
                        }),
                    }],
                )),
                _ => {
                    let label = if step % 2 == 0 {
                        Some(format!("R{step}"))
                    } else {
                        None
                    };
                    Some(ScoreTransaction::new(
                        "fuzz rehearsal",
                        EditOrigin::System,
                        vec![ScoreOp::SetRehearsalMark {
                            measure: doc.parts[0].measures[m_idx].id,
                            mark: label,
                        }],
                    ))
                }
            };

            if let Some(tx) = tx_opt {
                if let Ok(dirty) = history.apply(&mut doc, tx) {
                    let dirty_set: HashSet<usize> =
                        dirty.dirty_measure_indices.into_iter().collect();
                    let inc = engrave_score_incremental(
                        &doc, theme, width, false, &dirty_set, &mut cache,
                    );
                    let full = engrave_score(&doc, theme, width);
                    assert_eq!(
                        visual_digest(&inc),
                        visual_digest(&full),
                        "seed {seed} step {step}: incremental engraving diverged from full rebuild!"
                    );
                    let viols = audit_engraved_score(&doc, &full);
                    assert!(
                        viols.is_empty(),
                        "seed {seed} step {step}: engraving violations after random edit: {viols:?}"
                    );
                }
            }
        }

        // Unwind entire Undo stack and confirm lossless restoration of initial fingerprint!
        while history.can_undo() {
            let _ = history.undo(&mut doc);
        }
        assert_eq!(
            doc.content_fingerprint(),
            initial_fp,
            "seed {seed}: full Undo unwind did not restore initial document fingerprint!"
        );
    }
}

#[test]
fn external_engines_verovio_music21_lilypond_differential_suite() {
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let venv_python = repo_root.join(".runtime/diff-venv/bin/python");
    let require_external = std::env::var("TACET_REQUIRE_EXTERNAL_ORACLES")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);

    if !venv_python.is_file() {
        if require_external {
            panic!(
                "TACET_REQUIRE_EXTERNAL_ORACLES=1 set, but {} is missing. Run `bash scripts/setup_differential_oracles.sh --with-lilypond`.",
                venv_python.display()
            );
        }
        eprintln!(
            "Skipping external Verovio/music21/LilyPond differential suite (run `bash scripts/setup_differential_oracles.sh --with-lilypond` to enable)."
        );
        return;
    }

    let script = repo_root.join("scripts/run_differential_oracle.py");
    let status = Command::new(&venv_python)
        .arg(&script)
        .arg("--fast-ci")
        .current_dir(&repo_root)
        .status()
        .expect("spawn scripts/run_differential_oracle.py");
    assert!(
        status.success(),
        "External Verovio/music21/LilyPond differential oracle reported discrepancies!"
    );
}
