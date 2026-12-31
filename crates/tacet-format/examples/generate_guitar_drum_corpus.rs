//! Reproducible generator for the 23 Public-Domain / CC0 Guitar TAB, Alternate-Tuning,
//! Technique Lead, 4-String Bass TAB, Drum Kit & 4-Piece Band Ground-Truth works (`129..=151`).
//!
//! Run via:
//! `cargo run -p tacet-format --example generate_guitar_drum_corpus`

use std::fs;
use std::path::PathBuf;

use num_rational::Ratio;
use tacet_format::{export_gp, export_gp5, export_musicxml};
use tacet_ir::{
    standard_guitar_chord_fretboard, AnchoredChordSymbol, ArticulationSet, Clef, EventKind,
    FretPosition, GuitarHarmonicKind, GuitarSlideKind, GuitarTechnique, KeySignature,
    MeasureAttributes, NoteData, OrnamentSet, Pitch, ScoreDocument, ScoreMetadata, SlurRole,
    SpannerKind, TimeSignature, TimedEvent, Voice, BASS_4_STRING_TUNING_MIDI,
    DADGAD_GUITAR_TUNING_MIDI, DROP_D_GUITAR_TUNING_MIDI, STANDARD_GUITAR_TUNING_MIDI,
};

fn make_doc(title: &str, composer: &str, fifths: i8, num: u8, den: u8, bpm: u16) -> ScoreDocument {
    ScoreDocument::new(ScoreMetadata {
        title: title.to_owned(),
        composer: composer.to_owned(),
        initial_key: KeySignature::new(fifths),
        initial_time: TimeSignature::new(num, den),
        initial_tempo_bpm: bpm,
    })
}

#[allow(clippy::too_many_arguments)]
fn tab_note(
    key: KeySignature,
    tuning: &[u8],
    capo: u8,
    string: u8,
    fret: u8,
    denom: u32,
    dots: u8,
    tech: GuitarTechnique,
) -> TimedEvent {
    let p = FretPosition::new(string, fret).pitch_in_key_with_tuning(key, tuning, capo);
    let mut nd = NoteData::with_fret(p, string, fret, false);
    nd.technique = tech;
    let mut ev = TimedEvent::note(p, denom, dots);
    ev.kind = EventKind::Note(nd);
    ev
}

fn tab_chord(
    key: KeySignature,
    tuning: &[u8],
    capo: u8,
    notes: &[(u8, u8, GuitarTechnique)],
    denom: u32,
    dots: u8,
) -> TimedEvent {
    let mut nds = Vec::with_capacity(notes.len());
    for &(s, f, tech) in notes {
        let p = FretPosition::new(s, f).pitch_in_key_with_tuning(key, tuning, capo);
        let mut nd = NoteData::with_fret(p, s, f, false);
        nd.technique = tech;
        nds.push(nd);
    }
    let first_p = nds[0].pitch;
    let mut ev = TimedEvent::note(first_p, denom, dots);
    ev.kind = if nds.len() == 1 {
        EventKind::Note(nds.pop().unwrap())
    } else {
        EventKind::Chord(nds)
    };
    ev
}

fn drum_hit(midis: &[u8], denom: u32, dots: u8, accent: bool) -> TimedEvent {
    let key = KeySignature::new(0);
    let mut nds: Vec<NoteData> = midis
        .iter()
        .map(|&m| NoteData::new(Pitch::from_midi_with_key(m, key)))
        .collect();
    let mut ev = if nds.is_empty() {
        TimedEvent::rest(denom, dots)
    } else {
        let mut e = TimedEvent::note(nds[0].pitch, denom, dots);
        e.kind = if nds.len() == 1 {
            EventKind::Note(nds.pop().unwrap())
        } else {
            EventKind::Chord(nds)
        };
        e
    };
    if accent {
        ev.articulations |= ArticulationSet::ACCENT;
    }
    ev
}

fn attach_chord(doc: &mut ScoreDocument, p_idx: usize, m_idx: usize, beat: Ratio<u32>, sym: &str) {
    let ac = match standard_guitar_chord_fretboard(sym) {
        Some(fb) => {
            doc.parts[p_idx].show_chord_diagrams = true;
            AnchoredChordSymbol::with_fretboard(beat, sym, fb)
        }
        None => AnchoredChordSymbol::new(beat, sym),
    };
    doc.parts[p_idx].measures[m_idx].chords.push(ac);
}

/// 129: Francisco Tárrega — Lágrima (Prelude in E Major, 16 bars, 3/4)
fn build_129_tarrega_lagrima() -> ScoreDocument {
    let key = KeySignature::new(4);
    let tuning = &STANDARD_GUITAR_TUNING_MIDI;
    let mut doc = make_doc("Lágrima (Prelude)", "Francisco Tárrega", 4, 3, 4, 72);
    let p = doc.add_part("gtr", "Classical Guitar", Clef::Tab);
    doc.parts[p].gm_program = Some(24);
    let t0 = GuitarTechnique::default();

    // Classic E-major 3/4 Lágrima melody over open B (string 2 fret 0) & bass
    let pattern: [[(u8, u8); 2]; 16] = [
        [(6, 0), (1, 4)],  // m1: E2+G#4
        [(5, 0), (1, 5)],  // m2: A2+A4
        [(6, 0), (1, 7)],  // m3: E2+B4
        [(5, 2), (1, 7)],  // m4: B2+B4
        [(6, 0), (1, 12)], // m5: E2+E5
        [(5, 0), (1, 9)],  // m6: A2+C#5
        [(5, 2), (1, 7)],  // m7: B2+B4
        [(6, 0), (1, 4)],  // m8: E2+G#4
        [(6, 0), (1, 4)],  // m9: repeat phrase
        [(5, 0), (1, 5)],  // m10
        [(6, 4), (1, 7)],  // m11: G#2+B4
        [(5, 4), (1, 9)],  // m12: C#3+C#5
        [(5, 2), (1, 7)],  // m13: B2+B4
        [(5, 2), (1, 6)],  // m14: B2+A#4
        [(5, 2), (1, 2)],  // m15: B2+F#4
        [(6, 0), (1, 0)],  // m16: E2+E4 cadence
    ];
    for (m_idx, pair) in pattern.iter().enumerate() {
        doc.alloc_measure(p);
        if m_idx == 0 {
            doc.parts[p].measures[m_idx].repeat.start = true;
        }
        if m_idx == 7 || m_idx == 15 {
            doc.parts[p].measures[m_idx].repeat.end = true;
        }
        // 3 quarter-note beats: [bass+melody], open B (2:0), melody upper neighbor/repeat
        doc.push_event(
            p,
            m_idx,
            0,
            tab_chord(
                key,
                tuning,
                0,
                &[(pair[0].0, pair[0].1, t0), (pair[1].0, pair[1].1, t0)],
                4,
                0,
            ),
        );
        doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, 2, 0, 4, 0, t0));
        doc.push_event(
            p,
            m_idx,
            0,
            tab_note(key, tuning, 0, pair[1].0, pair[1].1, 4, 0, t0),
        );
    }
    doc
}

/// 130: Francisco Tárrega — Adelita (Mazurka in E minor, 16 bars, 3/4, GP5)
fn build_130_tarrega_adelita() -> ScoreDocument {
    let key = KeySignature::new(1);
    let tuning = &STANDARD_GUITAR_TUNING_MIDI;
    let mut doc = make_doc("Adelita (Mazurka)", "Francisco Tárrega", 1, 3, 4, 84);
    let p = doc.add_part("gtr", "Classical Guitar", Clef::Tab);
    doc.parts[p].gm_program = Some(24);
    let t0 = GuitarTechnique::default();
    let slide_dn = GuitarTechnique {
        slide: Some(GuitarSlideKind::LegatoDown),
        ..Default::default()
    };
    let hp = GuitarTechnique {
        hammer_pull: true,
        ..Default::default()
    };

    let motifs: [(u8, u8, u8, u8); 16] = [
        (6, 0, 12, 11),
        (5, 2, 10, 8),
        (6, 0, 7, 5),
        (5, 2, 7, 7),
        (6, 0, 12, 10),
        (5, 0, 8, 7),
        (5, 2, 7, 5),
        (6, 0, 3, 0),
        (6, 0, 7, 8),
        (5, 0, 10, 8),
        (4, 0, 7, 5),
        (6, 3, 7, 3),
        (5, 3, 5, 3),
        (5, 2, 2, 3),
        (5, 2, 2, 0),
        (6, 0, 0, 0),
    ];
    for (m_idx, &(bs, bf, f1, f2)) in motifs.iter().enumerate() {
        doc.alloc_measure(p);
        if m_idx == 0 {
            doc.parts[p].measures[m_idx].repeat.start = true;
        }
        if m_idx == 7 || m_idx == 15 {
            doc.parts[p].measures[m_idx].repeat.end = true;
        }
        let tech1 = if f1 > f2 + 1 {
            slide_dn
        } else if f1 != f2 {
            hp
        } else {
            t0
        };
        let mut e0 = tab_chord(key, tuning, 0, &[(bs, bf, t0), (1, f1, tech1)], 4, 0);
        if tech1.hammer_pull {
            e0.slur = SlurRole::Start;
        }
        let mut e1 = tab_note(key, tuning, 0, 1, f2, 4, 0, t0);
        if tech1.hammer_pull {
            e1.slur = SlurRole::End;
        }
        let e2 = tab_chord(key, tuning, 0, &[(2, 0, t0), (3, 0, t0)], 4, 0);
        doc.push_event(p, m_idx, 0, e0);
        doc.push_event(p, m_idx, 0, e1);
        doc.push_event(p, m_idx, 0, e2);
    }
    doc
}

/// 131: Francisco Tárrega — Estudio in E minor (16 bars, 3/4, two-voice arpeggio, GP7)
fn build_131_tarrega_estudio_em() -> ScoreDocument {
    let key = KeySignature::new(1);
    let tuning = &STANDARD_GUITAR_TUNING_MIDI;
    let mut doc = make_doc("Estudio in E minor", "Francisco Tárrega", 1, 3, 4, 96);
    let p = doc.add_part("gtr", "Classical Guitar", Clef::Tab);
    doc.parts[p].gm_program = Some(24);
    let t0 = GuitarTechnique::default();

    let bass_notes: [(u8, u8, u8); 16] = [
        (6, 0, 0),
        (6, 0, 0),
        (5, 0, 1),
        (5, 0, 1),
        (5, 2, 0),
        (5, 2, 0),
        (6, 0, 0),
        (6, 0, 0),
        (6, 3, 0),
        (4, 0, 3),
        (6, 3, 0),
        (5, 3, 1),
        (5, 0, 1),
        (5, 2, 0),
        (5, 2, 4),
        (6, 0, 0),
    ];
    for (m_idx, &(bs, bf, b_fret)) in bass_notes.iter().enumerate() {
        doc.alloc_measure(p);
        doc.parts[p].measures[m_idx]
            .voices
            .push(Voice { events: Vec::new() });
        // Voice 0: six 8th notes (treble arpeggio)
        let arp = [
            (3, 0),
            (2, b_fret),
            (1, 0),
            (2, b_fret),
            (3, 0),
            (2, b_fret),
        ];
        for &(s, f) in &arp {
            doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, s, f, 8, 0, t0));
        }
        // Voice 1: dotted half bass pedal
        doc.push_event(p, m_idx, 1, tab_note(key, tuning, 0, bs, bf, 2, 1, t0));
    }
    doc
}

/// 132: J.S. Bach — Bourrée in E minor, BWV 996 (16 bars, 4/4, two-voice lute TAB, MusicXML)
fn build_132_bach_bourree() -> ScoreDocument {
    let key = KeySignature::new(1);
    let tuning = &STANDARD_GUITAR_TUNING_MIDI;
    let mut doc = make_doc("Bourrée in E minor, BWV 996", "J.S. Bach", 1, 4, 4, 126);
    let p = doc.add_part("lute", "Lute / Guitar", Clef::Tab);
    doc.parts[p].gm_program = Some(24);
    let t0 = GuitarTechnique::default();

    let v0_bars: [[(u8, u8); 4]; 16] = [
        [(1, 3), (1, 2), (1, 0), (2, 4)],
        [(1, 0), (1, 2), (1, 3), (1, 2)],
        [(1, 0), (2, 3), (2, 1), (2, 0)],
        [(2, 1), (2, 0), (3, 2), (3, 0)],
        [(1, 0), (1, 2), (1, 3), (1, 5)],
        [(1, 7), (1, 5), (1, 3), (1, 2)],
        [(1, 3), (1, 2), (1, 0), (2, 3)],
        [(1, 2), (1, 0), (2, 4), (2, 0)],
        [(1, 7), (1, 5), (1, 3), (1, 2)],
        [(1, 3), (1, 5), (1, 7), (1, 5)],
        [(1, 3), (1, 2), (1, 0), (2, 3)],
        [(2, 1), (2, 0), (3, 2), (2, 0)],
        [(1, 0), (2, 4), (1, 0), (1, 2)],
        [(1, 3), (1, 2), (1, 0), (2, 4)],
        [(1, 0), (2, 3), (2, 1), (2, 0)],
        [(2, 0), (3, 0), (2, 0), (1, 0)],
    ];
    let v1_bars: [[(u8, u8); 2]; 16] = [
        [(6, 0), (5, 2)],
        [(5, 3), (5, 0)],
        [(4, 0), (6, 3)],
        [(5, 3), (5, 2)],
        [(6, 0), (5, 2)],
        [(5, 3), (4, 0)],
        [(6, 3), (5, 0)],
        [(5, 2), (5, 2)],
        [(6, 3), (4, 0)],
        [(6, 0), (5, 0)],
        [(5, 2), (6, 0)],
        [(5, 0), (5, 2)],
        [(6, 0), (5, 2)],
        [(5, 3), (5, 0)],
        [(5, 2), (5, 2)],
        [(6, 0), (6, 0)],
    ];
    for m_idx in 0..16 {
        doc.alloc_measure(p);
        doc.parts[p].measures[m_idx]
            .voices
            .push(Voice { events: Vec::new() });
        for &(s, f) in &v0_bars[m_idx] {
            doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, s, f, 4, 0, t0));
        }
        for &(s, f) in &v1_bars[m_idx] {
            doc.push_event(p, m_idx, 1, tab_note(key, tuning, 0, s, f, 2, 0, t0));
        }
    }
    doc
}

/// 133: J.S. Bach — Prelude in D minor, BWV 999 (16 bars, 3/4, broken-chord lute arpeggios, GP5)
fn build_133_bach_prelude_bwv999() -> ScoreDocument {
    let key = KeySignature::new(-1);
    let tuning = &STANDARD_GUITAR_TUNING_MIDI;
    let mut doc = make_doc("Prelude in D minor, BWV 999", "J.S. Bach", -1, 3, 4, 92);
    let p = doc.add_part("lute", "Lute / Guitar", Clef::Tab);
    doc.parts[p].gm_program = Some(24);
    let t0 = GuitarTechnique::default();

    let chords: [[(u8, u8); 3]; 16] = [
        [(4, 0), (3, 2), (2, 3)],
        [(4, 0), (3, 2), (1, 1)],
        [(4, 0), (3, 3), (2, 3)],
        [(4, 0), (3, 2), (2, 2)],
        [(4, 0), (3, 2), (2, 3)],
        [(5, 3), (3, 0), (2, 1)],
        [(5, 1), (3, 3), (2, 3)],
        [(5, 0), (3, 2), (2, 2)],
        [(4, 0), (3, 2), (2, 3)],
        [(6, 3), (3, 0), (2, 3)],
        [(5, 3), (3, 0), (1, 0)],
        [(6, 1), (3, 2), (1, 1)],
        [(5, 1), (3, 3), (1, 1)],
        [(5, 0), (3, 2), (1, 0)],
        [(5, 0), (3, 0), (2, 2)],
        [(4, 0), (3, 2), (2, 3)],
    ];
    for (m_idx, tri) in chords.iter().enumerate() {
        doc.alloc_measure(p);
        let seq = [tri[0], tri[1], tri[2], tri[1], tri[2], tri[1]];
        for &(s, f) in &seq {
            doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, s, f, 8, 0, t0));
        }
    }
    doc
}

/// 134: Fernando Sor — Study in B minor, Op. 35 No. 22 (16 bars, 3/4, two-voice, MusicXML)
fn build_134_sor_op35_n22() -> ScoreDocument {
    let key = KeySignature::new(2);
    let tuning = &STANDARD_GUITAR_TUNING_MIDI;
    let mut doc = make_doc(
        "Study in B minor, Op. 35 No. 22",
        "Fernando Sor",
        2,
        3,
        4,
        88,
    );
    let p = doc.add_part("gtr", "Classical Guitar", Clef::Tab);
    doc.parts[p].gm_program = Some(24);
    let t0 = GuitarTechnique::default();

    let shapes: [(u8, u8, u8, u8, u8); 16] = [
        (5, 2, 4, 3, 2),
        (5, 2, 4, 3, 2),
        (6, 2, 3, 2, 2),
        (5, 2, 4, 3, 2),
        (5, 0, 2, 2, 0),
        (4, 0, 2, 3, 2),
        (6, 3, 0, 3, 3),
        (6, 2, 3, 2, 2),
        (5, 2, 4, 3, 2),
        (6, 0, 0, 0, 0),
        (5, 0, 2, 2, 0),
        (4, 0, 2, 3, 2),
        (6, 3, 0, 0, 3),
        (6, 0, 0, 0, 0),
        (6, 2, 3, 2, 2),
        (5, 2, 4, 3, 2),
    ];
    for (m_idx, &(bs, bf, g3, b2, e1)) in shapes.iter().enumerate() {
        doc.alloc_measure(p);
        doc.parts[p].measures[m_idx]
            .voices
            .push(Voice { events: Vec::new() });
        let arp = [(3, g3), (2, b2), (1, e1), (2, b2), (3, g3), (2, b2)];
        for &(s, f) in &arp {
            doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, s, f, 8, 0, t0));
        }
        doc.push_event(p, m_idx, 1, tab_note(key, tuning, 0, bs, bf, 2, 1, t0));
    }
    doc
}

/// 135: Fernando Sor — Andante in C Major, Op. 60 No. 1 (16 bars, 3/4, GP7)
fn build_135_sor_op60_n1() -> ScoreDocument {
    let key = KeySignature::new(0);
    let tuning = &STANDARD_GUITAR_TUNING_MIDI;
    let mut doc = make_doc(
        "Andante in C Major, Op. 60 No. 1",
        "Fernando Sor",
        0,
        3,
        4,
        86,
    );
    let p = doc.add_part("gtr", "Classical Guitar", Clef::Tab);
    doc.parts[p].gm_program = Some(24);
    let t0 = GuitarTechnique::default();

    let bars: [[(u8, u8, u8, u8); 3]; 16] = [
        [(5, 3, 1, 0), (3, 0, 2, 1), (1, 0, 2, 1)],
        [(4, 0, 1, 1), (3, 2, 2, 3), (1, 1, 2, 3)],
        [(6, 3, 1, 3), (3, 0, 2, 0), (1, 1, 2, 0)],
        [(5, 3, 1, 0), (3, 0, 2, 1), (1, 0, 2, 1)],
        [(5, 0, 1, 0), (3, 2, 2, 1), (1, 0, 2, 1)],
        [(4, 0, 1, 1), (3, 2, 2, 3), (1, 1, 2, 3)],
        [(6, 3, 2, 3), (3, 0, 2, 0), (1, 1, 2, 0)],
        [(5, 3, 2, 1), (3, 0, 2, 1), (3, 0, 2, 1)],
        [(6, 3, 1, 3), (3, 0, 2, 0), (1, 3, 2, 0)],
        [(5, 3, 1, 0), (3, 0, 2, 1), (1, 3, 2, 1)],
        [(4, 3, 1, 1), (3, 2, 2, 1), (1, 1, 2, 1)],
        [(5, 3, 1, 0), (3, 0, 2, 1), (1, 0, 2, 1)],
        [(4, 0, 1, 1), (3, 2, 2, 3), (1, 0, 2, 1)],
        [(6, 3, 1, 1), (3, 0, 2, 0), (1, 1, 2, 0)],
        [(6, 3, 2, 3), (3, 0, 2, 0), (2, 0, 3, 0)],
        [(5, 3, 2, 1), (3, 0, 1, 0), (5, 3, 2, 1)],
    ];
    for (m_idx, bar) in bars.iter().enumerate() {
        doc.alloc_measure(p);
        for &(s1, f1, s2, f2) in bar {
            doc.push_event(
                p,
                m_idx,
                0,
                tab_chord(key, tuning, 0, &[(s1, f1, t0), (s2, f2, t0)], 4, 0),
            );
        }
    }
    doc
}

/// 136: Matteo Carcassi — Estudio in A Major, Op. 60 No. 3 (12 bars, 3/4, arpeggio, MusicXML)
fn build_136_carcassi_op60_n3() -> ScoreDocument {
    let key = KeySignature::new(3);
    let tuning = &STANDARD_GUITAR_TUNING_MIDI;
    let mut doc = make_doc(
        "Estudio in A Major, Op. 60 No. 3",
        "Matteo Carcassi",
        3,
        3,
        4,
        96,
    );
    let p = doc.add_part("gtr", "Classical Guitar", Clef::Tab);
    doc.parts[p].gm_program = Some(24);
    let t0 = GuitarTechnique::default();

    let prog: [(u8, u8, u8, u8, u8); 12] = [
        (5, 0, 2, 2, 0),
        (4, 0, 2, 3, 2),
        (6, 0, 1, 0, 0),
        (5, 0, 2, 2, 0),
        (6, 2, 2, 2, 2),
        (5, 2, 4, 3, 2),
        (6, 0, 1, 0, 0),
        (5, 0, 2, 2, 0),
        (4, 0, 2, 3, 2),
        (5, 0, 2, 2, 0),
        (6, 0, 1, 3, 0),
        (5, 0, 2, 2, 0),
    ];
    for (m_idx, &(bs, bf, g3, b2, e1)) in prog.iter().enumerate() {
        doc.alloc_measure(p);
        let seq = [(bs, bf), (3, g3), (2, b2), (1, e1), (2, b2), (3, g3)];
        for &(s, f) in &seq {
            doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, s, f, 8, 0, t0));
        }
    }
    doc
}

/// 137: Matteo Carcassi — Estudio in A minor, Op. 60 No. 7 (12 bars, 4/4, GP5)
fn build_137_carcassi_op60_n7() -> ScoreDocument {
    let key = KeySignature::new(0);
    let tuning = &STANDARD_GUITAR_TUNING_MIDI;
    let mut doc = make_doc(
        "Estudio in A minor, Op. 60 No. 7",
        "Matteo Carcassi",
        0,
        4,
        4,
        108,
    );
    let p = doc.add_part("gtr", "Classical Guitar", Clef::Tab);
    doc.parts[p].gm_program = Some(24);
    let t0 = GuitarTechnique::default();

    let bass_seq: [(u8, u8, u8, u8); 12] = [
        (5, 0, 2, 1),
        (5, 3, 2, 1),
        (4, 0, 2, 3),
        (6, 0, 3, 1),
        (5, 0, 2, 1),
        (4, 2, 2, 0),
        (4, 3, 2, 1),
        (6, 0, 3, 1),
        (5, 0, 1, 0),
        (4, 0, 1, 1),
        (6, 0, 1, 0),
        (5, 0, 2, 1),
    ];
    for (m_idx, &(bs, bf, ts, tf)) in bass_seq.iter().enumerate() {
        doc.alloc_measure(p);
        for b in 0..4 {
            let s = if b % 2 == 0 { bs } else { ts };
            let f = if b % 2 == 0 { bf } else { tf };
            doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, s, f, 8, 0, t0));
            doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, 1, 0, 8, 0, t0));
        }
    }
    doc
}

/// 138: Mauro Giuliani — Allegro in A minor, Op. 50 No. 13 (12 bars, 4/4, MusicXML)
fn build_138_giuliani_op50_n13() -> ScoreDocument {
    let key = KeySignature::new(0);
    let tuning = &STANDARD_GUITAR_TUNING_MIDI;
    let mut doc = make_doc(
        "Allegro in A minor, Op. 50 No. 13",
        "Mauro Giuliani",
        0,
        4,
        4,
        124,
    );
    let p = doc.add_part("gtr", "Classical Guitar", Clef::Tab);
    doc.parts[p].gm_program = Some(24);
    let t0 = GuitarTechnique::default();

    let runs: [[(u8, u8); 8]; 12] = [
        [
            (5, 0),
            (3, 2),
            (2, 1),
            (1, 0),
            (1, 1),
            (1, 0),
            (2, 3),
            (2, 1),
        ],
        [
            (6, 0),
            (3, 1),
            (2, 0),
            (1, 0),
            (1, 4),
            (1, 0),
            (2, 3),
            (2, 0),
        ],
        [
            (5, 0),
            (3, 2),
            (2, 1),
            (1, 0),
            (1, 5),
            (1, 3),
            (1, 1),
            (1, 0),
        ],
        [
            (4, 0),
            (3, 2),
            (2, 3),
            (1, 1),
            (1, 0),
            (2, 3),
            (2, 1),
            (2, 0),
        ],
        [
            (5, 3),
            (3, 0),
            (2, 1),
            (1, 0),
            (1, 3),
            (1, 1),
            (1, 0),
            (2, 3),
        ],
        [
            (6, 3),
            (3, 0),
            (2, 0),
            (1, 3),
            (1, 1),
            (1, 0),
            (2, 3),
            (2, 0),
        ],
        [
            (5, 0),
            (3, 2),
            (2, 1),
            (1, 0),
            (2, 3),
            (2, 1),
            (2, 0),
            (3, 2),
        ],
        [
            (6, 0),
            (4, 2),
            (3, 1),
            (2, 0),
            (1, 0),
            (2, 0),
            (3, 1),
            (4, 2),
        ],
        [
            (5, 0),
            (2, 1),
            (1, 0),
            (1, 5),
            (1, 3),
            (1, 1),
            (1, 0),
            (2, 1),
        ],
        [
            (4, 0),
            (2, 3),
            (1, 1),
            (1, 5),
            (1, 3),
            (1, 1),
            (1, 0),
            (2, 3),
        ],
        [
            (6, 0),
            (3, 1),
            (2, 0),
            (1, 4),
            (1, 0),
            (2, 3),
            (2, 0),
            (3, 1),
        ],
        [
            (5, 0),
            (3, 2),
            (2, 1),
            (1, 0),
            (2, 1),
            (3, 2),
            (4, 2),
            (5, 0),
        ],
    ];
    for (m_idx, bar) in runs.iter().enumerate() {
        doc.alloc_measure(p);
        for &(s, f) in bar {
            doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, s, f, 8, 0, t0));
        }
    }
    doc
}

/// 139: Dionisio Aguado — Lesson in A minor (12 bars, 3/4, with chord frames, GP7)
fn build_139_aguado_lesson_am() -> ScoreDocument {
    let key = KeySignature::new(0);
    let tuning = &STANDARD_GUITAR_TUNING_MIDI;
    let mut doc = make_doc("Lesson in A minor", "Dionisio Aguado", 0, 3, 4, 90);
    let p = doc.add_part("gtr", "Classical Guitar", Clef::Tab);
    doc.parts[p].gm_program = Some(24);
    let t0 = GuitarTechnique::default();

    let chords = [
        "Am", "Dm", "E7", "Am", "C", "G7", "C", "E7", "Am", "Dm", "E7", "Am",
    ];
    let arp_shapes: [(u8, u8, u8, u8, u8); 12] = [
        (5, 0, 2, 1, 0),
        (4, 0, 2, 3, 1),
        (6, 0, 1, 0, 0),
        (5, 0, 2, 1, 0),
        (5, 3, 0, 1, 0),
        (6, 3, 0, 0, 1),
        (5, 3, 0, 1, 0),
        (6, 0, 1, 3, 0),
        (5, 0, 2, 1, 0),
        (4, 0, 2, 3, 1),
        (6, 0, 1, 0, 0),
        (5, 0, 2, 1, 0),
    ];
    for (m_idx, &(bs, bf, g3, b2, e1)) in arp_shapes.iter().enumerate() {
        doc.alloc_measure(p);
        attach_chord(&mut doc, p, m_idx, Ratio::new(0, 1), chords[m_idx]);
        let seq = [(bs, bf), (3, g3), (2, b2), (1, e1), (2, b2), (3, g3)];
        for &(s, f) in &seq {
            doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, s, f, 8, 0, t0));
        }
    }
    doc
}

/// 140: Gaspar Sanz — Canarios in D Major (12 bars, 6/8, baroque dance TAB, GP5)
fn build_140_sanz_canarios() -> ScoreDocument {
    let key = KeySignature::new(2);
    let tuning = &STANDARD_GUITAR_TUNING_MIDI;
    let mut doc = make_doc("Canarios (6/8)", "Gaspar Sanz", 2, 6, 8, 132);
    let p = doc.add_part("gtr", "Baroque Guitar", Clef::Tab);
    doc.parts[p].gm_program = Some(24);
    let t0 = GuitarTechnique::default();

    let bars: [[(u8, u8); 6]; 12] = [
        [(4, 0), (1, 2), (1, 3), (1, 5), (1, 3), (1, 2)],
        [(6, 3), (1, 3), (1, 2), (1, 0), (2, 3), (2, 2)],
        [(5, 0), (2, 2), (2, 3), (1, 0), (1, 2), (1, 0)],
        [(4, 0), (2, 3), (3, 2), (4, 0), (3, 2), (2, 3)],
        [(4, 0), (1, 2), (1, 5), (1, 7), (1, 5), (1, 2)],
        [(6, 3), (1, 3), (1, 5), (1, 3), (1, 2), (1, 0)],
        [(5, 0), (1, 0), (2, 3), (2, 2), (2, 3), (1, 0)],
        [(4, 0), (1, 2), (2, 3), (3, 2), (2, 3), (1, 2)],
        [(4, 0), (1, 5), (1, 3), (1, 2), (1, 0), (2, 3)],
        [(6, 3), (1, 3), (1, 2), (1, 0), (2, 3), (1, 0)],
        [(5, 0), (1, 2), (1, 0), (2, 3), (2, 2), (1, 0)],
        [(4, 0), (3, 2), (2, 3), (1, 2), (2, 3), (1, 2)],
    ];
    for (m_idx, bar) in bars.iter().enumerate() {
        doc.alloc_measure(p);
        if m_idx == 0 {
            doc.parts[p].measures[m_idx].repeat.start = true;
        }
        if m_idx == 11 {
            doc.parts[p].measures[m_idx].repeat.end = true;
        }
        for &(s, f) in bar {
            doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, s, f, 8, 0, t0));
        }
    }
    doc
}

/// 141: Traditional — Greensleeves (Capo III, Chord Fretboard Diagrams, 6/8, 16 bars, GP7)
fn build_141_greensleeves_capo3() -> ScoreDocument {
    let key = KeySignature::new(0);
    let tuning = &STANDARD_GUITAR_TUNING_MIDI;
    let capo = 3u8;
    let mut doc = make_doc(
        "Greensleeves (Capo III)",
        "Traditional (Public Domain)",
        0,
        6,
        8,
        100,
    );
    let p = doc.add_part("gtr", "Acoustic Guitar (Capo III)", Clef::Tab);
    doc.parts[p].capo_fret = capo;
    doc.parts[p].show_chord_diagrams = true;
    doc.parts[p].gm_program = Some(25);
    let t0 = GuitarTechnique::default();

    let chords = [
        "Am", "G", "F", "E7", "Am", "G", "E7", "Am", "C", "G", "F", "E7", "C", "G", "E7", "Am",
    ];
    let melody: [[(u8, u8); 6]; 16] = [
        [(5, 0), (2, 1), (1, 0), (1, 3), (1, 5), (1, 3)],
        [(6, 3), (1, 3), (1, 0), (2, 3), (2, 0), (2, 3)],
        [(4, 3), (2, 1), (1, 0), (2, 1), (3, 2), (2, 1)],
        [(6, 0), (2, 0), (3, 1), (3, 2), (2, 0), (3, 1)],
        [(5, 0), (2, 1), (1, 0), (1, 3), (1, 5), (1, 3)],
        [(6, 3), (1, 3), (1, 0), (2, 3), (2, 0), (2, 3)],
        [(6, 0), (2, 1), (2, 0), (3, 2), (3, 1), (3, 2)],
        [(5, 0), (3, 2), (2, 1), (3, 2), (4, 2), (5, 0)],
        [(5, 3), (1, 3), (1, 3), (1, 1), (1, 0), (2, 3)],
        [(6, 3), (1, 3), (1, 0), (2, 3), (2, 0), (2, 3)],
        [(4, 3), (2, 1), (1, 0), (2, 1), (3, 2), (2, 1)],
        [(6, 0), (2, 0), (3, 1), (3, 2), (2, 0), (3, 1)],
        [(5, 3), (1, 3), (1, 3), (1, 1), (1, 0), (2, 3)],
        [(6, 3), (1, 3), (1, 0), (2, 3), (2, 0), (2, 3)],
        [(6, 0), (2, 1), (2, 0), (3, 2), (3, 1), (3, 2)],
        [(5, 0), (3, 2), (2, 1), (1, 0), (2, 1), (5, 0)],
    ];
    for (m_idx, bar) in melody.iter().enumerate() {
        doc.alloc_measure(p);
        attach_chord(&mut doc, p, m_idx, Ratio::new(0, 1), chords[m_idx]);
        for &(s, f) in bar {
            doc.push_event(p, m_idx, 0, tab_note(key, tuning, capo, s, f, 8, 0, t0));
        }
    }
    doc
}

/// 142: CC0 — Drop-D Celtic Fingerstyle Air (12 bars, 4/4, Drop-D tuning + H/P + diagrams, GP5)
fn build_142_drop_d_celtic() -> ScoreDocument {
    let key = KeySignature::new(2);
    let tuning = &DROP_D_GUITAR_TUNING_MIDI;
    let mut doc = make_doc("Drop-D Celtic Air", "Tacet Corpus (CC0)", 2, 4, 4, 96);
    let p = doc.add_part("gtr", "Drop-D Acoustic", Clef::Tab);
    doc.parts[p].string_tuning = Some(tuning.to_vec());
    doc.parts[p].show_chord_diagrams = true;
    doc.parts[p].gm_program = Some(25);
    let t0 = GuitarTechnique::default();
    let hp = GuitarTechnique {
        hammer_pull: true,
        ..Default::default()
    };

    let chords = ["D", "G", "D", "A", "D", "Bm", "G", "A7", "D", "G", "A", "D"];
    for (m_idx, &ch) in chords.iter().enumerate() {
        doc.alloc_measure(p);
        attach_chord(&mut doc, p, m_idx, Ratio::new(0, 1), ch);
        let bass = match ch {
            "D" => (6, 0),
            "G" => (6, 5),
            "A" | "A7" => (5, 0),
            "Bm" => (5, 2),
            _ => (6, 0),
        };
        doc.push_event(
            p,
            m_idx,
            0,
            tab_note(key, tuning, 0, bass.0, bass.1, 8, 0, t0),
        );
        doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, 4, 0, 8, 0, t0));
        let mut e2 = tab_note(key, tuning, 0, 3, 2, 8, 0, hp);
        e2.slur = SlurRole::Start;
        let mut e3 = tab_note(key, tuning, 0, 3, 4, 8, 0, t0);
        e3.slur = SlurRole::End;
        doc.push_event(p, m_idx, 0, e2);
        doc.push_event(p, m_idx, 0, e3);
        doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, 2, 3, 8, 0, t0));
        let mut e5 = tab_note(key, tuning, 0, 1, 2, 8, 0, hp);
        e5.slur = SlurRole::Start;
        let mut e6 = tab_note(key, tuning, 0, 1, 0, 8, 0, t0);
        e6.slur = SlurRole::End;
        doc.push_event(p, m_idx, 0, e5);
        doc.push_event(p, m_idx, 0, e6);
        doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, 2, 3, 8, 0, t0));
    }
    doc
}

/// 143: CC0 — DADGAD Modal Air (12 bars, 3/4, DADGAD tuning + harmonics + slides, GP7)
fn build_143_dadgad_modal() -> ScoreDocument {
    let key = KeySignature::new(2);
    let tuning = &DADGAD_GUITAR_TUNING_MIDI;
    let mut doc = make_doc("DADGAD Modal Air", "Tacet Corpus (CC0)", 2, 3, 4, 88);
    let p = doc.add_part("gtr", "DADGAD Guitar", Clef::Tab);
    doc.parts[p].string_tuning = Some(tuning.to_vec());
    doc.parts[p].gm_program = Some(25);
    let t0 = GuitarTechnique::default();
    let harm = GuitarTechnique {
        harmonic: Some(GuitarHarmonicKind::Natural),
        ..Default::default()
    };
    let sl_up = GuitarTechnique {
        slide: Some(GuitarSlideKind::LegatoUp),
        ..Default::default()
    };

    for m_idx in 0..12 {
        doc.alloc_measure(p);
        if m_idx % 4 == 3 {
            // Natural harmonic chime bar (<12> and <7>)
            doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, 6, 0, 4, 0, t0));
            doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, 1, 12, 4, 0, harm));
            doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, 2, 7, 4, 0, harm));
        } else {
            let f_hi = [2u8, 4, 5, 7][m_idx % 4];
            doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, 6, 0, 4, 0, t0));
            doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, 3, f_hi, 4, 0, sl_up));
            doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, 3, f_hi + 2, 4, 0, t0));
        }
    }
    doc
}

/// 144: CC0 — 12-Bar Blues Bends & Slides Lead in A (12 bars, 4/4, GP5)
fn build_144_blues_bends_slides() -> ScoreDocument {
    let key = KeySignature::new(0);
    let tuning = &STANDARD_GUITAR_TUNING_MIDI;
    let mut doc = make_doc(
        "Blues Bends & Slides Lead",
        "Tacet Corpus (CC0)",
        0,
        4,
        4,
        96,
    );
    let p = doc.add_part("lead", "Electric Lead Guitar", Clef::Tab);
    doc.parts[p].show_chord_diagrams = true;
    doc.parts[p].gm_program = Some(29);

    let t0 = GuitarTechnique::default();
    let bend_half = GuitarTechnique {
        bend_quarter_tones: 2,
        ..Default::default()
    };
    let bend_full = GuitarTechnique {
        bend_quarter_tones: 4,
        ..Default::default()
    };
    let bend_rel = GuitarTechnique {
        bend_quarter_tones: 4,
        bend_release: true,
        ..Default::default()
    };
    let sl_up = GuitarTechnique {
        slide: Some(GuitarSlideKind::ShiftUp),
        ..Default::default()
    };
    let sl_dn = GuitarTechnique {
        slide: Some(GuitarSlideKind::ShiftDown),
        ..Default::default()
    };
    let hp = GuitarTechnique {
        hammer_pull: true,
        ..Default::default()
    };

    let chords = [
        "A7", "D7", "A7", "A7", "D7", "D7", "A7", "A7", "E7", "D7", "A7", "E7",
    ];
    for (m_idx, &ch) in chords.iter().enumerate() {
        doc.alloc_measure(p);
        attach_chord(&mut doc, p, m_idx, Ratio::new(0, 1), ch);
        match m_idx % 4 {
            0 => {
                doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, 3, 7, 4, 0, bend_full));
                doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, 2, 5, 4, 0, t0));
                doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, 2, 8, 4, 0, bend_rel));
                doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, 2, 5, 4, 0, t0));
            }
            1 => {
                let mut e0 = tab_note(key, tuning, 0, 3, 5, 4, 0, hp);
                e0.slur = SlurRole::Start;
                let mut e1 = tab_note(key, tuning, 0, 3, 7, 4, 0, t0);
                e1.slur = SlurRole::End;
                doc.push_event(p, m_idx, 0, e0);
                doc.push_event(p, m_idx, 0, e1);
                doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, 3, 7, 4, 0, sl_up));
                doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, 3, 9, 4, 0, t0));
            }
            2 => {
                doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, 1, 8, 4, 0, bend_half));
                doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, 1, 5, 4, 0, t0));
                doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, 2, 8, 4, 0, sl_dn));
                doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, 2, 5, 4, 0, t0));
            }
            _ => {
                doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, 4, 7, 4, 0, t0));
                doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, 3, 7, 4, 0, bend_full));
                doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, 2, 8, 4, 0, bend_rel));
                doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, 1, 5, 4, 0, t0));
            }
        }
    }
    doc
}

/// 145: CC0 — Palm Mute & Harmonics Rock Riff (12 bars, 4/4, Drop-D, GP7)
fn build_145_palm_mute_harmonics() -> ScoreDocument {
    let key = KeySignature::new(-1);
    let tuning = &DROP_D_GUITAR_TUNING_MIDI;
    let mut doc = make_doc(
        "Palm Mute & Harmonics Riff",
        "Tacet Corpus (CC0)",
        -1,
        4,
        4,
        132,
    );
    let p = doc.add_part("rhythm", "Overdriven Guitar (Drop-D)", Clef::Tab);
    doc.parts[p].string_tuning = Some(tuning.to_vec());
    doc.parts[p].gm_program = Some(30);

    let t0 = GuitarTechnique::default();
    let pm = GuitarTechnique {
        palm_mute: true,
        ..Default::default()
    };
    let dead = GuitarTechnique {
        dead_note: true,
        ..Default::default()
    };
    let nharm = GuitarTechnique {
        harmonic: Some(GuitarHarmonicKind::Natural),
        ..Default::default()
    };
    let aharm = GuitarTechnique {
        harmonic: Some(GuitarHarmonicKind::Artificial),
        ..Default::default()
    };

    for m_idx in 0..12 {
        let mid = doc.alloc_measure(p);
        if m_idx % 2 == 0 {
            // Chugging PM 8ths + dead note + power chord accent
            doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, 6, 0, 8, 0, pm));
            doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, 6, 0, 8, 0, pm));
            doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, 6, 0, 8, 0, dead));
            let f = [3u8, 5, 7, 8, 10, 12][(m_idx / 2) % 6];
            doc.push_event(
                p,
                m_idx,
                0,
                tab_chord(key, tuning, 0, &[(6, f, t0), (5, f, t0)], 8, 0),
            );
            doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, 6, 0, 8, 0, pm));
            doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, 6, 0, 8, 0, pm));
            doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, 6, 0, 8, 0, dead));
            doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, 4, 7, 8, 0, aharm));
            doc.add_spanner(
                SpannerKind::PalmMute,
                p,
                mid,
                Ratio::new(0, 1),
                mid,
                Ratio::new(1, 4),
                false,
            );
        } else {
            doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, 3, 12, 4, 0, nharm));
            doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, 2, 7, 4, 0, nharm));
            doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, 3, 5, 4, 0, nharm));
            doc.push_event(
                p,
                m_idx,
                0,
                tab_chord(key, tuning, 0, &[(6, 0, t0), (5, 0, t0), (4, 0, t0)], 4, 0),
            );
        }
    }
    doc
}

/// 146: J.S. Bach — Cello Suite No. 1 Prelude (BWV 1007) arranged for 4-String Bass TAB (16 bars, MusicXML)
fn build_146_bach_cello_bass_tab() -> ScoreDocument {
    let key = KeySignature::new(1);
    let tuning = &BASS_4_STRING_TUNING_MIDI;
    let mut doc = make_doc(
        "Cello Suite No. 1 Prelude (4-Str Bass)",
        "J.S. Bach",
        1,
        4,
        4,
        86,
    );
    let p = doc.add_part("bass", "4-String Bass", Clef::Tab);
    doc.parts[p].string_tuning = Some(tuning.to_vec());
    doc.parts[p].gm_program = Some(33);
    let t0 = GuitarTechnique::default();

    // 4-string bass: S1=G2(43), S2=D2(38), S3=A1(33), S4=E1(28)
    let shapes: [[(u8, u8); 8]; 16] = [
        [
            (4, 3),
            (2, 0),
            (1, 4),
            (1, 2),
            (1, 4),
            (2, 0),
            (1, 4),
            (2, 0),
        ],
        [
            (4, 3),
            (2, 2),
            (1, 5),
            (1, 4),
            (1, 5),
            (2, 2),
            (1, 5),
            (2, 2),
        ],
        [
            (4, 3),
            (2, 4),
            (1, 5),
            (1, 4),
            (1, 5),
            (2, 4),
            (1, 5),
            (2, 4),
        ],
        [
            (4, 3),
            (1, 0),
            (1, 4),
            (1, 2),
            (1, 4),
            (1, 0),
            (1, 4),
            (1, 0),
        ],
        [
            (4, 3),
            (2, 2),
            (1, 4),
            (1, 2),
            (1, 0),
            (2, 4),
            (2, 2),
            (2, 0),
        ],
        [
            (4, 3),
            (2, 4),
            (1, 2),
            (1, 0),
            (2, 4),
            (2, 2),
            (2, 0),
            (3, 4),
        ],
        [
            (4, 3),
            (2, 2),
            (1, 0),
            (2, 4),
            (2, 2),
            (2, 0),
            (3, 4),
            (3, 2),
        ],
        [
            (3, 0),
            (2, 2),
            (1, 0),
            (2, 4),
            (2, 2),
            (2, 0),
            (3, 2),
            (3, 0),
        ],
        [
            (3, 2),
            (2, 0),
            (1, 2),
            (1, 0),
            (1, 2),
            (2, 0),
            (1, 2),
            (2, 0),
        ],
        [
            (3, 3),
            (2, 2),
            (1, 0),
            (2, 4),
            (2, 2),
            (2, 0),
            (3, 3),
            (3, 2),
        ],
        [
            (3, 5),
            (2, 4),
            (1, 2),
            (1, 0),
            (1, 2),
            (2, 4),
            (1, 2),
            (2, 4),
        ],
        [
            (4, 3),
            (2, 0),
            (1, 4),
            (1, 2),
            (1, 0),
            (2, 4),
            (2, 2),
            (2, 0),
        ],
        [
            (3, 0),
            (2, 2),
            (1, 2),
            (1, 0),
            (1, 2),
            (2, 2),
            (1, 2),
            (2, 2),
        ],
        [
            (3, 2),
            (2, 4),
            (1, 4),
            (1, 2),
            (1, 4),
            (2, 4),
            (1, 4),
            (2, 4),
        ],
        [
            (3, 5),
            (2, 4),
            (1, 2),
            (1, 4),
            (1, 5),
            (1, 4),
            (1, 2),
            (1, 0),
        ],
        [
            (4, 3),
            (2, 0),
            (1, 0),
            (1, 4),
            (1, 2),
            (1, 0),
            (2, 0),
            (4, 3),
        ],
    ];
    for (m_idx, bar) in shapes.iter().enumerate() {
        doc.alloc_measure(p);
        for &(s, f) in bar {
            doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, s, f, 8, 0, t0));
        }
    }
    doc
}

/// 147: CC0 — Funk Slap & Dead-Note 4-String Bass Groove (12 bars, 4/4, GP5)
fn build_147_funk_slap_bass() -> ScoreDocument {
    let key = KeySignature::new(0);
    let tuning = &BASS_4_STRING_TUNING_MIDI;
    let mut doc = make_doc(
        "Funk Slap 4-String Bass",
        "Tacet Corpus (CC0)",
        0,
        4,
        4,
        108,
    );
    let p = doc.add_part("bass", "Slap Bass (4-Str)", Clef::Tab);
    doc.parts[p].string_tuning = Some(tuning.to_vec());
    doc.parts[p].gm_program = Some(36);

    let t0 = GuitarTechnique::default();
    let dead = GuitarTechnique {
        dead_note: true,
        ..Default::default()
    };
    let sl = GuitarTechnique {
        slide: Some(GuitarSlideKind::LegatoUp),
        ..Default::default()
    };
    let hp = GuitarTechnique {
        hammer_pull: true,
        ..Default::default()
    };

    for m_idx in 0..12 {
        doc.alloc_measure(p);
        let root_f = [0u8, 0, 3, 5][m_idx % 4];
        doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, 4, root_f, 8, 0, t0));
        doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, 4, root_f, 8, 0, dead));
        doc.push_event(
            p,
            m_idx,
            0,
            tab_note(key, tuning, 0, 2, root_f + 2, 8, 0, t0),
        );
        doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, 3, root_f, 8, 0, dead));
        let mut e4 = tab_note(key, tuning, 0, 3, 5, 8, 0, hp);
        e4.slur = SlurRole::Start;
        let mut e5 = tab_note(key, tuning, 0, 3, 7, 8, 0, t0);
        e5.slur = SlurRole::End;
        doc.push_event(p, m_idx, 0, e4);
        doc.push_event(p, m_idx, 0, e5);
        doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, 1, 7, 8, 0, sl));
        doc.push_event(p, m_idx, 0, tab_note(key, tuning, 0, 1, 9, 8, 0, t0));
    }
    doc
}

/// 148: CC0 — Rock/Pop Halftime Drum Kit Etude (12 bars, 4/4, MusicXML)
fn build_148_rock_drum_kit() -> ScoreDocument {
    let mut doc = make_doc(
        "Rock/Pop Halftime Drum Kit",
        "Tacet Corpus (CC0)",
        0,
        4,
        4,
        114,
    );
    let p = doc.add_part("drums", "Drum Kit", Clef::Percussion);
    doc.parts[p].midi_channel = Some(9);

    for m_idx in 0..12 {
        doc.alloc_measure(p);
        if m_idx % 4 == 3 {
            // Tom fill bar + crash on next bar
            let hits: [&[u8]; 8] = [
                &[36, 42],
                &[42],
                &[38, 42],
                &[42],
                &[48],
                &[48],
                &[45],
                &[41],
            ];
            for (i, h) in hits.iter().enumerate() {
                doc.push_event(p, m_idx, 0, drum_hit(h, 8, 0, i == 2));
            }
        } else {
            let b1: &[u8] = if m_idx % 4 == 0 { &[36, 49] } else { &[36, 42] };
            let hits: [&[u8]; 8] = [
                b1,
                &[42],
                &[38, 42],
                &[42],
                &[36, 42],
                &[36, 42],
                &[38, 42],
                &[46],
            ];
            for (i, h) in hits.iter().enumerate() {
                doc.push_event(p, m_idx, 0, drum_hit(h, 8, 0, i == 2 || i == 6));
            }
        }
    }
    doc
}

/// 149: CC0 — Jazz Ride & 6/8 Afro-Cuban Drum Kit (12 bars, 4/4 -> 6/8, GP5)
fn build_149_jazz_afro_drum_kit() -> ScoreDocument {
    let mut doc = make_doc(
        "Jazz & 6/8 Afro-Cuban Drums",
        "Tacet Corpus (CC0)",
        0,
        4,
        4,
        136,
    );
    let p = doc.add_part("drums", "Jazz Drum Kit", Clef::Percussion);
    doc.parts[p].midi_channel = Some(9);

    for m_idx in 0..12 {
        doc.alloc_measure(p);
        if m_idx < 6 {
            // 4/4 jazz ride + hi-hat foot (44) on 2 & 4 + snare/kick comping
            let hits: [(&[u8], u32); 6] = [
                (&[36, 51], 4),
                (&[44, 51], 8),
                (&[51], 8),
                (&[38, 51], 4),
                (&[44, 51], 8),
                (&[36, 51], 8),
            ];
            for (h, den) in hits {
                doc.push_event(p, m_idx, 0, drum_hit(h, den, 0, false));
            }
        } else {
            if m_idx == 6 {
                doc.parts[p].measures[m_idx].attributes_change = Some(MeasureAttributes {
                    clef: None,
                    key: None,
                    time: Some(TimeSignature::new(6, 8)),
                    tempo_bpm: None,
                });
            }
            // 6/8 Afro-Cuban bell/ride + toms + kick
            let hits: [&[u8]; 6] = [&[36, 51], &[48], &[51], &[38, 51], &[45], &[36, 46]];
            for h in hits {
                doc.push_event(p, m_idx, 0, drum_hit(h, 8, 0, false));
            }
        }
    }
    doc
}

/// 150: CC0 — Funk Linear & Ghost-Note Drum Kit (12 bars, 4/4, GP7)
fn build_150_funk_linear_drums() -> ScoreDocument {
    let mut doc = make_doc("Funk Linear Drum Kit", "Tacet Corpus (CC0)", 0, 4, 4, 102);
    let p = doc.add_part("drums", "Funk Drum Kit", Clef::Percussion);
    doc.parts[p].midi_channel = Some(9);

    for m_idx in 0..12 {
        doc.alloc_measure(p);
        let pat: [&[u8]; 16] = if m_idx % 4 == 3 {
            [
                &[36, 42],
                &[42],
                &[36],
                &[38],
                &[38, 42],
                &[42],
                &[36],
                &[48],
                &[48],
                &[45],
                &[45],
                &[41],
                &[38],
                &[36],
                &[41],
                &[49],
            ]
        } else {
            [
                &[36, 42],
                &[42],
                &[38],
                &[42],
                &[38, 42],
                &[36],
                &[42],
                &[38],
                &[42],
                &[38],
                &[36, 42],
                &[42],
                &[38, 42],
                &[42],
                &[36],
                &[46],
            ]
        };
        for (i, h) in pat.iter().enumerate() {
            doc.push_event(p, m_idx, 0, drum_hit(h, 16, 0, i == 4 || i == 12));
        }
    }
    doc
}

/// 151: CC0 — 4-Piece Band Arrangement (Lead Guitar + Rhythm Guitar + 4-Str Bass + Drum Kit, 12 bars, GP7)
fn build_151_full_band() -> ScoreDocument {
    let key = KeySignature::new(0);
    let gtr_tun = &STANDARD_GUITAR_TUNING_MIDI;
    let bass_tun = &BASS_4_STRING_TUNING_MIDI;
    let mut doc = make_doc(
        "Full Band Rock Arrangement",
        "Tacet Corpus (CC0)",
        0,
        4,
        4,
        120,
    );

    let p_lead = doc.add_part("lead", "Lead Guitar", Clef::Tab);
    doc.parts[p_lead].gm_program = Some(29);
    let p_rhythm = doc.add_part("rhythm", "Rhythm Guitar", Clef::Tab);
    doc.parts[p_rhythm].show_chord_diagrams = true;
    doc.parts[p_rhythm].gm_program = Some(27);
    let p_bass = doc.add_part("bass", "4-String Bass", Clef::Tab);
    doc.parts[p_bass].string_tuning = Some(bass_tun.to_vec());
    doc.parts[p_bass].gm_program = Some(33);
    let p_drums = doc.add_part("drums", "Drum Kit", Clef::Percussion);
    doc.parts[p_drums].midi_channel = Some(9);

    let t0 = GuitarTechnique::default();
    let bend = GuitarTechnique {
        bend_quarter_tones: 4,
        ..Default::default()
    };
    let sl = GuitarTechnique {
        slide: Some(GuitarSlideKind::LegatoUp),
        ..Default::default()
    };
    let pm = GuitarTechnique {
        palm_mute: true,
        ..Default::default()
    };
    let harm = GuitarTechnique {
        harmonic: Some(GuitarHarmonicKind::Natural),
        ..Default::default()
    };

    let prog = [
        "Am", "F", "C", "G", "Am", "F", "C", "E7", "Am", "Dm", "G", "Am",
    ];
    let bass_roots: [(u8, u8); 12] = [
        (3, 0),
        (4, 1),
        (3, 3),
        (4, 3),
        (3, 0),
        (4, 1),
        (3, 3),
        (4, 0),
        (3, 0),
        (2, 0),
        (4, 3),
        (3, 0),
    ];
    let rhythm_roots: [(u8, u8); 12] = [
        (5, 0),
        (6, 1),
        (5, 3),
        (6, 3),
        (5, 0),
        (6, 1),
        (5, 3),
        (6, 0),
        (5, 0),
        (4, 0),
        (6, 3),
        (5, 0),
    ];

    for m_idx in 0..12 {
        for p in [p_lead, p_rhythm, p_bass, p_drums] {
            doc.alloc_measure(p);
        }
        if m_idx == 0 {
            doc.parts[p_lead].measures[m_idx].rehearsal_mark = Some("A".to_owned());
        } else if m_idx == 4 {
            doc.parts[p_lead].measures[m_idx].rehearsal_mark = Some("B".to_owned());
        } else if m_idx == 8 {
            doc.parts[p_lead].measures[m_idx].rehearsal_mark = Some("C".to_owned());
        }

        // Lead Guitar
        doc.push_event(
            p_lead,
            m_idx,
            0,
            tab_note(key, gtr_tun, 0, 2, 8, 4, 0, bend),
        );
        doc.push_event(p_lead, m_idx, 0, tab_note(key, gtr_tun, 0, 1, 5, 4, 0, sl));
        doc.push_event(p_lead, m_idx, 0, tab_note(key, gtr_tun, 0, 1, 8, 4, 0, t0));
        doc.push_event(
            p_lead,
            m_idx,
            0,
            tab_note(
                key,
                gtr_tun,
                0,
                1,
                12,
                4,
                0,
                if m_idx % 4 == 3 { harm } else { t0 },
            ),
        );

        // Rhythm Guitar with Chord Diagrams + Palm Mute
        attach_chord(&mut doc, p_rhythm, m_idx, Ratio::new(0, 1), prog[m_idx]);
        let (rs, rf) = rhythm_roots[m_idx];
        for b in 0..4 {
            let tech = if b >= 2 { pm } else { t0 };
            doc.push_event(
                p_rhythm,
                m_idx,
                0,
                tab_note(key, gtr_tun, 0, rs, rf, 4, 0, tech),
            );
        }

        // 4-String Bass
        let (bs, bf) = bass_roots[m_idx];
        for _ in 0..4 {
            doc.push_event(
                p_bass,
                m_idx,
                0,
                tab_note(key, bass_tun, 0, bs, bf, 4, 0, t0),
            );
        }

        // Drum Kit
        let drum_bar: [&[u8]; 4] = [&[36, 42], &[38, 42], &[36, 42], &[38, 46]];
        for (i, h) in drum_bar.iter().enumerate() {
            doc.push_event(p_drums, m_idx, 0, drum_hit(h, 4, 0, i == 1 || i == 3));
        }
    }
    doc
}

fn main() {
    let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/ground_truth");
    fs::create_dir_all(&out_dir).expect("create tests/ground_truth");

    let specs: Vec<(&str, &str, ScoreDocument)> = vec![
        (
            "129_tarrega_lagrima_prelude_tab.musicxml",
            "musicxml",
            build_129_tarrega_lagrima(),
        ),
        (
            "130_tarrega_adelita_mazurka_tab.gp5",
            "gp5",
            build_130_tarrega_adelita(),
        ),
        (
            "131_tarrega_estudio_e_minor_tab.gp",
            "gp",
            build_131_tarrega_estudio_em(),
        ),
        (
            "132_bach_bourree_bwv996_lute_tab.musicxml",
            "musicxml",
            build_132_bach_bourree(),
        ),
        (
            "133_bach_prelude_bwv999_d_minor_tab.gp5",
            "gp5",
            build_133_bach_prelude_bwv999(),
        ),
        (
            "134_sor_study_op35_no22_b_minor_tab.musicxml",
            "musicxml",
            build_134_sor_op35_n22(),
        ),
        (
            "135_sor_andante_op60_no1_tab.gp",
            "gp",
            build_135_sor_op60_n1(),
        ),
        (
            "136_carcassi_estudio_op60_no3_a_major_tab.musicxml",
            "musicxml",
            build_136_carcassi_op60_n3(),
        ),
        (
            "137_carcassi_estudio_op60_no7_a_minor_tab.gp5",
            "gp5",
            build_137_carcassi_op60_n7(),
        ),
        (
            "138_giuliani_allegro_op50_no13_tab.musicxml",
            "musicxml",
            build_138_giuliani_op50_n13(),
        ),
        (
            "139_aguado_lesson_a_minor_tab.gp",
            "gp",
            build_139_aguado_lesson_am(),
        ),
        (
            "140_sanz_canarios_6_8_tab.gp5",
            "gp5",
            build_140_sanz_canarios(),
        ),
        (
            "141_greensleeves_capo3_chord_frames.gp",
            "gp",
            build_141_greensleeves_capo3(),
        ),
        (
            "142_drop_d_celtic_fingerstyle_tab.gp5",
            "gp5",
            build_142_drop_d_celtic(),
        ),
        (
            "143_dadgad_modal_air_tab.gp",
            "gp",
            build_143_dadgad_modal(),
        ),
        (
            "144_blues_bends_slides_lead_tab.gp5",
            "gp5",
            build_144_blues_bends_slides(),
        ),
        (
            "145_palm_mute_harmonics_riff_tab.gp",
            "gp",
            build_145_palm_mute_harmonics(),
        ),
        (
            "146_bach_cello_suite1_4str_bass_tab.musicxml",
            "musicxml",
            build_146_bach_cello_bass_tab(),
        ),
        (
            "147_funk_slap_deadnote_4str_bass.gp5",
            "gp5",
            build_147_funk_slap_bass(),
        ),
        (
            "148_rock_pop_halftime_drum_kit.musicxml",
            "musicxml",
            build_148_rock_drum_kit(),
        ),
        (
            "149_jazz_swing_6_8_afro_drum_kit.gp5",
            "gp5",
            build_149_jazz_afro_drum_kit(),
        ),
        (
            "150_funk_linear_ghost_drum_kit.gp",
            "gp",
            build_150_funk_linear_drums(),
        ),
        (
            "151_full_band_lead_rhythm_bass_drums.gp",
            "gp",
            build_151_full_band(),
        ),
    ];

    for (fname, fmt, doc) in specs {
        let bytes = match fmt {
            "musicxml" => export_musicxml(&doc).into_bytes(),
            "gp5" => export_gp5(&doc),
            "gp" => export_gp(&doc).expect("export_gp"),
            _ => unreachable!(),
        };
        let path = out_dir.join(fname);
        fs::write(&path, &bytes).expect("write ground truth file");
        println!("Generated {fname} ({} bytes)", bytes.len());
    }
    let _ = OrnamentSet::empty();
}
