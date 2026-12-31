//! MusicXML 4.0 (`.musicxml`) and compressed `.mxl` bidirectional codec.

use std::fmt::Write as _;

use num_rational::Ratio;
use roxmltree::{Document, Node, ParsingOptions};
use tacet_ir::{
    decompose_duration, decompose_tuplet, drum_notation_spec, drum_pitch_from_unpitched_display,
    duration_from_denom_and_dots, resolve_guitar_tab_frets_for_tuning,
    split_duration_into_standard_atoms, AnchoredChordSymbol, ArticulationSet, ChordFretboard, Clef,
    DiatonicStep, DrumHeadStyle, DynamicMark, EventKind, FretPosition, GraceNote,
    GuitarBrushDirection, GuitarHarmonicKind, GuitarSlideKind, GuitarTechnique, KeySignature,
    LyricToken, MeasureAttributes, MeasureRepeat, NavigationMark, NoteData, OrnamentSet, Part,
    Pitch, ScoreDocument, ScoreMetadata, SlurRole, SpannerKind, TimeSignature, TimedEvent,
    BASS_4_STRING_TUNING_MIDI, BASS_5_STRING_TUNING_MIDI, SEVEN_STRING_GUITAR_TUNING_MIDI,
    STANDARD_GUITAR_TUNING_MIDI,
};

use crate::mxl_zip::{extract_mxl_musicxml, write_mxl_archive};
use crate::FormatError;

/// Base divisions per quarter note: cleanly divides 1/1..1/32, triplets (/3), and quintuplets (/5).
const BASE_DIVISIONS_PER_QUARTER: u64 = 960;

fn gcd_u64(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a.max(1)
}

fn lcm_u64(a: u64, b: u64) -> u64 {
    if a == 0 || b == 0 {
        return a.max(b).max(1);
    }
    let g = gcd_u64(a, b);
    (a / g).saturating_mul(b)
}

/// Computes an exact `<divisions>` value covering every rational duration in `doc` (including
/// septuplets `/7`, 256th/1024th notes, and Finale/Sibelius rounded triplets) without drift.
fn compute_exact_divisions(doc: &ScoreDocument) -> u32 {
    let mut div = BASE_DIVISIONS_PER_QUARTER;
    for ev in doc.events.values() {
        let q = ev.duration * Ratio::new(4, 1);
        let q_den = (*q.denom() as u64).max(1);
        let next = lcm_u64(div, q_den);
        if next <= 50_000_000 {
            div = next;
        }
    }
    div.min(u32::MAX as u64 / 4) as u32
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn duration_to_divs(dur: Ratio<u32>, divisions_per_quarter: u32) -> i64 {
    let whole_divs = (divisions_per_quarter as i64) * 4;
    let numer = *dur.numer() as i64;
    let denom = (*dur.denom() as i64).max(1);
    (numer * whole_divs + denom / 2) / denom
}

fn divs_to_duration(divs: u32, divisions: u32) -> (Ratio<u32>, u8) {
    let r = Ratio::new(divs.max(1), divisions.max(1) * 4);
    let dots = decompose_duration(r).map(|(_, d)| d).unwrap_or(0);
    (r, dots)
}

fn denom_to_xml_type(denom: u32) -> &'static str {
    match denom {
        1 => "whole",
        2 => "half",
        4 => "quarter",
        8 => "eighth",
        16 => "16th",
        32 => "32nd",
        _ => "quarter",
    }
}

fn xml_type_to_denom(s: &str) -> u32 {
    match s.trim() {
        "whole" => 1,
        "half" => 2,
        "quarter" => 4,
        "eighth" => 8,
        "16th" => 16,
        "32nd" => 32,
        _ => 4,
    }
}

fn write_pitch_xml(out: &mut String, pitch: Pitch) {
    let _ = writeln!(out, "        <pitch>");
    let _ = writeln!(out, "          <step>{}</step>", pitch.step.as_upper_char());
    if pitch.alter != 0 {
        let _ = writeln!(out, "          <alter>{}</alter>", pitch.alter);
    }
    let _ = writeln!(out, "          <octave>{}</octave>", pitch.octave);
    let _ = writeln!(out, "        </pitch>");
}

fn write_unpitched_xml(out: &mut String, step: DiatonicStep, octave: i8) {
    let _ = writeln!(out, "        <unpitched>");
    let _ = writeln!(
        out,
        "          <display-step>{}</display-step>",
        step.as_upper_char()
    );
    let _ = writeln!(out, "          <display-octave>{octave}</display-octave>");
    let _ = writeln!(out, "        </unpitched>");
}

fn write_clef_xml(out: &mut String, clef: Clef, part: &Part, is_first_measure: bool) {
    let (sign, line) = match clef {
        Clef::Treble => ("G", 2),
        Clef::Bass => ("F", 4),
        Clef::Alto => ("C", 3),
        Clef::Percussion => ("percussion", 2),
        Clef::Tab => ("TAB", 5),
    };
    let _ = writeln!(out, "        <clef>");
    let _ = writeln!(out, "          <sign>{sign}</sign>");
    let _ = writeln!(out, "          <line>{line}</line>");
    let _ = writeln!(out, "        </clef>");
    if clef == Clef::Tab {
        let tuning = part.effective_string_tuning();
        let n_str = tuning.len();
        let _ = writeln!(out, "        <staff-details>");
        let _ = writeln!(out, "          <staff-lines>{n_str}</staff-lines>");
        // MusicXML line 1 = bottom (lowest string N), line N = top (highest string 1).
        for (line_idx, &midi) in tuning.iter().rev().enumerate() {
            let p = Pitch::from_midi_with_key(midi, KeySignature::new(0));
            let _ = writeln!(out, r#"          <staff-tuning line="{}">"#, line_idx + 1);
            let _ = writeln!(
                out,
                "            <tuning-step>{}</tuning-step>",
                p.step.as_upper_char()
            );
            if p.alter != 0 {
                let _ = writeln!(out, "            <tuning-alter>{}</tuning-alter>", p.alter);
            }
            let _ = writeln!(
                out,
                "            <tuning-octave>{}</tuning-octave>",
                p.octave
            );
            let _ = writeln!(out, "          </staff-tuning>");
        }
        if part.capo_fret > 0 {
            let _ = writeln!(out, "          <capo>{}</capo>", part.capo_fret);
        }
        let _ = writeln!(out, "        </staff-details>");
    } else if is_first_measure && clef == Clef::Percussion {
        if let Some(lines) = part.staff_lines_override {
            let _ = writeln!(out, "        <staff-details>");
            let _ = writeln!(out, "          <staff-lines>{lines}</staff-lines>");
            let _ = writeln!(out, "        </staff-details>");
        }
    }
}

/// Exports a `ScoreDocument` as a MusicXML 4.0 `<score-partwise>` document.
pub fn export_musicxml(doc: &ScoreDocument) -> String {
    let divisions_per_quarter = compute_exact_divisions(doc);
    let mut out = String::with_capacity(16 * 1024);
    let _ = writeln!(out, r#"<?xml version="1.0" encoding="UTF-8"?>"#);
    let _ = writeln!(
        out,
        r#"<!DOCTYPE score-partwise PUBLIC "-//Recordare//DTD MusicXML 4.0 Partwise//EN" "http://www.musicxml.org/dtds/partwise.dtd">"#
    );
    let _ = writeln!(out, r#"<score-partwise version="4.0">"#);
    let _ = writeln!(
        out,
        "  <work><work-title>{}</work-title></work>",
        xml_escape(&doc.meta.title)
    );
    if !doc.meta.composer.is_empty() {
        let _ = writeln!(
            out,
            r#"  <identification><creator type="composer">{}</creator></identification>"#,
            xml_escape(&doc.meta.composer)
        );
    }
    let _ = writeln!(out, "  <part-list>");
    for (p_idx, part) in doc.parts.iter().enumerate() {
        let pid = format!("P{}", p_idx + 1);
        let eff_ch = part.effective_midi_channel(p_idx);
        let is_perc = eff_ch == 9 || part.initial_clef == Clef::Percussion;
        let has_mixer = part.volume != 100 || part.pan != 64;
        if is_perc || has_mixer {
            let _ = writeln!(out, r#"    <score-part id="{pid}">"#);
            let _ = writeln!(
                out,
                "      <part-name>{}</part-name>",
                xml_escape(&part.name)
            );
            let xml_ch = if is_perc { 10 } else { eff_ch + 1 };
            let xml_prog = if is_perc {
                1
            } else {
                part.effective_gm_program().saturating_add(1).min(128)
            };
            let _ = write!(
                out,
                r#"      <midi-instrument id="{pid}-I1"><midi-channel>{xml_ch}</midi-channel><midi-program>{xml_prog}</midi-program>"#
            );
            if part.volume != 100 {
                let vol_pct = (f32::from(part.volume) / 127.0) * 100.0;
                let _ = write!(out, "<volume>{vol_pct:.1}</volume>");
            }
            if part.pan != 64 {
                let pan_deg = ((f32::from(part.pan) - 64.0) / 64.0) * 90.0;
                let _ = write!(out, "<pan>{pan_deg:.1}</pan>");
            }
            let _ = writeln!(out, "</midi-instrument>");
            let _ = writeln!(out, "    </score-part>");
        } else {
            let _ = writeln!(
                out,
                r#"    <score-part id="{pid}"><part-name>{}</part-name></score-part>"#,
                xml_escape(&part.name)
            );
        }
    }
    let _ = writeln!(out, "  </part-list>");

    for (p_idx, part) in doc.parts.iter().enumerate() {
        let pid = format!("P{}", p_idx + 1);
        let _ = writeln!(out, r#"  <part id="{pid}">"#);
        let mut active_tie_stops: Vec<std::collections::HashSet<u8>> = vec![Default::default(); 8];

        for (m_idx, measure) in part.measures.iter().enumerate() {
            let implicit_attr = if measure.is_pickup {
                r#" implicit="yes""#
            } else {
                ""
            };
            let _ = writeln!(
                out,
                r#"    <measure number="{}"{implicit_attr}>"#,
                measure.number
            );

            if measure.repeat.start || measure.repeat.volta.is_some() {
                let _ = writeln!(out, r#"      <barline location="left">"#);
                if measure.repeat.start {
                    let _ = writeln!(out, r#"        <bar-style>heavy-light</bar-style>"#);
                    let _ = writeln!(out, r#"        <repeat direction="forward"/>"#);
                }
                if let Some(v) = measure.repeat.volta {
                    let _ = writeln!(out, r#"        <ending number="{v}" type="start"/>"#);
                }
                let _ = writeln!(out, "      </barline>");
            }

            let attrs_chg = measure.attributes_change.unwrap_or_default();
            if m_idx == 0
                || attrs_chg.clef.is_some()
                || attrs_chg.key.is_some()
                || attrs_chg.time.is_some()
            {
                let _ = writeln!(out, "      <attributes>");
                if m_idx == 0 {
                    let _ = writeln!(
                        out,
                        "        <divisions>{divisions_per_quarter}</divisions>"
                    );
                }
                if m_idx == 0 || attrs_chg.key.is_some() {
                    let k = attrs_chg.key.unwrap_or(doc.meta.initial_key);
                    let _ = writeln!(out, "        <key><fifths>{}</fifths></key>", k.fifths);
                }
                if m_idx == 0 || attrs_chg.time.is_some() {
                    let ts = attrs_chg.time.unwrap_or(doc.meta.initial_time);
                    let _ = writeln!(
                        out,
                        "        <time><beats>{}</beats><beat-type>{}</beat-type></time>",
                        ts.num, ts.den
                    );
                }
                if m_idx == 0 || attrs_chg.clef.is_some() {
                    write_clef_xml(
                        &mut out,
                        attrs_chg.clef.unwrap_or(part.initial_clef),
                        part,
                        m_idx == 0,
                    );
                }
                if m_idx == 0 && part.transposition_semitones != 0 {
                    let semi = part.transposition_semitones;
                    let oct_chg = semi / 12;
                    let rem = semi % 12;
                    let diatonic: i8 = match rem {
                        0 => 0,
                        -1 => -1,
                        -2 => -1,
                        -3 => -2,
                        -4 => -2,
                        -5 => -3,
                        -6 => -4,
                        -7 => -4,
                        -8 => -5,
                        -9 => -5,
                        -10 => -6,
                        -11 => -6,
                        1 => 1,
                        2 => 1,
                        3 => 2,
                        4 => 2,
                        5 => 3,
                        6 => 4,
                        7 => 4,
                        8 => 5,
                        9 => 5,
                        10 => 6,
                        11 => 6,
                        _ => 0,
                    };
                    let _ = writeln!(out, "        <transpose>");
                    let _ = writeln!(out, "          <diatonic>{diatonic}</diatonic>");
                    let _ = writeln!(out, "          <chromatic>{rem}</chromatic>");
                    if oct_chg != 0 {
                        let _ = writeln!(out, "          <octave-change>{oct_chg}</octave-change>");
                    }
                    let _ = writeln!(out, "        </transpose>");
                }
                let _ = writeln!(out, "      </attributes>");
            }

            if let Some(reh) = &measure.rehearsal_mark {
                let _ = writeln!(
                    out,
                    "      <direction placement=\"above\"><direction-type><rehearsal>{}</rehearsal></direction-type></direction>",
                    xml_escape(reh)
                );
            }

            if m_idx == 0 || attrs_chg.tempo_bpm.is_some() {
                let bpm = attrs_chg.tempo_bpm.unwrap_or(doc.meta.initial_tempo_bpm);
                let _ = writeln!(out, r#"      <sound tempo="{bpm}"/>"#);
            }

            // Export measure-level navigation marks (Segno, Coda, Fine, D.C./D.S.).
            for &nav in &measure.navigation {
                match nav {
                    NavigationMark::Segno => {
                        let _ = writeln!(
                            out,
                            r#"      <direction placement="above"><direction-type><segno/></direction-type><sound segno="S"/></direction>"#
                        );
                    }
                    NavigationMark::Coda => {
                        let _ = writeln!(
                            out,
                            r#"      <direction placement="above"><direction-type><coda/></direction-type><sound coda="C"/></direction>"#
                        );
                    }
                    NavigationMark::Fine => {
                        let _ = writeln!(
                            out,
                            r#"      <direction placement="above"><direction-type><words>Fine</words></direction-type><sound fine="yes"/></direction>"#
                        );
                    }
                    NavigationMark::DcAlFine => {
                        let _ = writeln!(
                            out,
                            r#"      <direction placement="above"><direction-type><words>D.C. al Fine</words></direction-type><sound dacapo="yes"/></direction>"#
                        );
                    }
                    NavigationMark::DcAlCoda => {
                        let _ = writeln!(
                            out,
                            r#"      <direction placement="above"><direction-type><words>D.C. al Coda</words></direction-type><sound dacapo="yes"/></direction>"#
                        );
                    }
                    NavigationMark::DsAlFine => {
                        let _ = writeln!(
                            out,
                            r#"      <direction placement="above"><direction-type><words>D.S. al Fine</words></direction-type><sound dalsegno="S"/></direction>"#
                        );
                    }
                    NavigationMark::DsAlCoda => {
                        let _ = writeln!(
                            out,
                            r#"      <direction placement="above"><direction-type><words>D.S. al Coda</words></direction-type><sound dalsegno="S"/></direction>"#
                        );
                    }
                    NavigationMark::ToCoda => {
                        let _ = writeln!(
                            out,
                            r#"      <direction placement="above"><direction-type><words>To Coda</words></direction-type><sound tocoda="C"/></direction>"#
                        );
                    }
                }
            }

            // Export spanner starts anchored at this measure.
            for sp in doc.spanners.iter().filter(|s| s.part_idx == p_idx) {
                if sp.start_measure == measure.id {
                    match sp.kind {
                        SpannerKind::HairpinCrescendo => {
                            let _ = writeln!(
                                out,
                                r#"      <direction placement="below"><direction-type><wedge type="crescendo"/></direction-type></direction>"#
                            );
                        }
                        SpannerKind::HairpinDiminuendo => {
                            let _ = writeln!(
                                out,
                                r#"      <direction placement="below"><direction-type><wedge type="diminuendo"/></direction-type></direction>"#
                            );
                        }
                        SpannerKind::Pedal => {
                            let _ = writeln!(
                                out,
                                r#"      <direction placement="below"><direction-type><pedal type="start" line="yes"/></direction-type></direction>"#
                            );
                        }
                        SpannerKind::OttavaUp => {
                            let _ = writeln!(
                                out,
                                r#"      <direction placement="above"><direction-type><octave-shift type="down" size="8"/></direction-type></direction>"#
                            );
                        }
                        SpannerKind::OttavaDown => {
                            let _ = writeln!(
                                out,
                                r#"      <direction placement="below"><direction-type><octave-shift type="up" size="8"/></direction-type></direction>"#
                            );
                        }
                        SpannerKind::Ritardando => {
                            let _ = writeln!(
                                out,
                                r#"      <direction placement="above"><direction-type><words font-style="italic" font-weight="bold">rit.</words></direction-type><direction-type><dashes type="start" number="1"/></direction-type></direction>"#
                            );
                        }
                        SpannerKind::Accelerando => {
                            let _ = writeln!(
                                out,
                                r#"      <direction placement="above"><direction-type><words font-style="italic" font-weight="bold">accel.</words></direction-type><direction-type><dashes type="start" number="1"/></direction-type></direction>"#
                            );
                        }
                        SpannerKind::PalmMute => {
                            let _ = writeln!(
                                out,
                                r#"      <direction placement="above"><direction-type><words font-style="italic" font-weight="bold">P.M.</words></direction-type><direction-type><dashes type="start" number="2"/></direction-type></direction>"#
                            );
                        }
                        SpannerKind::LetRing => {
                            let _ = writeln!(
                                out,
                                r#"      <direction placement="above"><direction-type><words font-style="italic">let ring</words></direction-type><direction-type><dashes type="start" number="3"/></direction-type></direction>"#
                            );
                        }
                    }
                }
            }

            // Chronological staff-wide accidental visibility pre-pass for `<accidental>` export,
            // matching standard CMN (Verovio / Gould) and `tacet-engraving`.
            let eff_clef = doc.effective_clef(p_idx, m_idx);
            let mut shown_acc: std::collections::HashMap<(usize, usize, usize), i8> =
                std::collections::HashMap::new();
            if !eff_clef.suppresses_key_and_accidentals() {
                let eff_key = doc.effective_key(p_idx, m_idx);
                let mut bar_notes: Vec<(Ratio<u32>, usize, usize, usize, NoteData, bool)> =
                    Vec::new();
                for (v_idx, voice) in measure.voices.iter().enumerate() {
                    let mut off = Ratio::new(0, 1);
                    for (e_idx, &ev_id) in voice.events.iter().enumerate() {
                        let Some(ev) = doc.events.get(ev_id) else {
                            continue;
                        };
                        match &ev.kind {
                            EventKind::Rest => {}
                            EventKind::Note(n) => {
                                bar_notes.push((off, v_idx, e_idx, 0, *n, ev.is_note_tied(0)));
                            }
                            EventKind::Chord(notes) => {
                                for (orig_idx, n) in notes.iter().copied().enumerate() {
                                    bar_notes.push((
                                        off,
                                        v_idx,
                                        e_idx,
                                        orig_idx,
                                        n,
                                        ev.is_note_tied(orig_idx),
                                    ));
                                }
                            }
                        }
                        off += ev.duration;
                    }
                }
                bar_notes.sort_by(|a, b| {
                    a.0.cmp(&b.0)
                        .then_with(|| a.1.cmp(&b.1))
                        .then_with(|| a.2.cmp(&b.2))
                        .then_with(|| a.3.cmp(&b.3))
                });
                let mut active_acc: std::collections::HashMap<(DiatonicStep, i8), i8> =
                    std::collections::HashMap::new();
                let mut active_ties: std::collections::HashSet<(usize, u8)> = active_tie_stops
                    .iter()
                    .enumerate()
                    .flat_map(|(vi, s)| s.iter().map(move |&m| (vi, m)))
                    .collect();
                for (_off, v_idx, e_idx, orig_idx, note_data, tied_out) in bar_notes {
                    let p = note_data.pitch;
                    let midi = p.to_midi();
                    let was_tied_in = active_ties.remove(&(v_idx, midi));
                    if let Some(forced) = note_data.accidental_override {
                        active_acc.insert((p.step, p.octave), forced);
                        shown_acc.insert((v_idx, e_idx, orig_idx), forced);
                    } else if !was_tied_in {
                        let expected = active_acc
                            .get(&(p.step, p.octave))
                            .copied()
                            .unwrap_or_else(|| eff_key.default_alter_for_step(p.step));
                        if p.alter != expected {
                            active_acc.insert((p.step, p.octave), p.alter);
                            shown_acc.insert((v_idx, e_idx, orig_idx), p.alter);
                        }
                    }
                    if tied_out {
                        active_ties.insert((v_idx, midi));
                    }
                }
            }

            let mut voice_cursor_divs: i64 = 0;
            for (v_idx, voice) in measure.voices.iter().enumerate() {
                if v_idx > 0 && voice_cursor_divs > 0 {
                    let _ = writeln!(
                        out,
                        "      <backup><duration>{voice_cursor_divs}</duration></backup>"
                    );
                    voice_cursor_divs = 0;
                }
                while active_tie_stops.len() <= v_idx {
                    active_tie_stops.push(Default::default());
                }

                let mut offset = Ratio::new(0, 1);
                for (e_idx, &ev_id) in voice.events.iter().enumerate() {
                    let Some(ev) = doc.events.get(ev_id) else {
                        continue;
                    };
                    if v_idx == 0 {
                        for chord in &measure.chords {
                            if chord.beat_offset == offset {
                                let (root_step, root_alter, kind_str) =
                                    split_chord_symbol(&chord.text);
                                let _ = writeln!(out, "      <harmony>");
                                let _ = writeln!(out, "        <root>");
                                let _ =
                                    writeln!(out, "          <root-step>{root_step}</root-step>");
                                if root_alter != 0 {
                                    let _ = writeln!(
                                        out,
                                        "          <root-alter>{root_alter}</root-alter>"
                                    );
                                }
                                let _ = writeln!(out, "        </root>");
                                let _ = writeln!(
                                    out,
                                    r#"        <kind text="{}">{kind_str}</kind>"#,
                                    xml_escape(&chord.text)
                                );
                                if let Some(fb) = &chord.fretboard {
                                    let n_str = fb.string_frets.len().clamp(4, 8);
                                    let _ = writeln!(out, "        <frame>");
                                    let _ = writeln!(
                                        out,
                                        "          <frame-strings>{n_str}</frame-strings>"
                                    );
                                    let _ = writeln!(out, "          <frame-frets>4</frame-frets>");
                                    if fb.first_fret > 1 {
                                        let _ = writeln!(
                                            out,
                                            "          <first-fret>{}</first-fret>",
                                            fb.first_fret
                                        );
                                    }
                                    for (i, &fret_val) in
                                        fb.string_frets.iter().take(n_str).enumerate()
                                    {
                                        if fret_val >= 0 {
                                            let musicxml_str = n_str - i;
                                            let abs_fret = if fret_val == 0 {
                                                0
                                            } else {
                                                fb.first_fret.saturating_sub(1) + fret_val as u8
                                            };
                                            let _ = writeln!(
                                                out,
                                                "          <frame-note><string>{musicxml_str}</string><fret>{abs_fret}</fret></frame-note>"
                                            );
                                        }
                                    }
                                    let _ = writeln!(out, "        </frame>");
                                }
                                let _ = writeln!(out, "      </harmony>");
                            }
                        }
                    }

                    if let Some(d) = ev.dynamic {
                        let _ = writeln!(
                            out,
                            "      <direction><direction-type><dynamics><{}/></dynamics></direction-type></direction>",
                            d.as_str()
                        );
                    }

                    let divs = duration_to_divs(ev.duration, divisions_per_quarter).max(1);
                    let (base_denom, dots, tuplet_opt) =
                        if let Some((d, dt)) = decompose_duration(ev.duration) {
                            (d, dt, None)
                        } else if let Some((d, actual, normal)) = decompose_tuplet(ev.duration) {
                            (d, 0, Some((actual, normal)))
                        } else {
                            (4, ev.dots, None)
                        };
                    let xml_type = denom_to_xml_type(base_denom);
                    let prev_ties = std::mem::take(&mut active_tie_stops[v_idx]);
                    let mut next_ties = std::collections::HashSet::new();

                    for gr in &ev.grace_notes {
                        let slash_attr = if gr.slashed { r#" slash="yes""# } else { "" };
                        let _ = writeln!(out, "      <note>");
                        let _ = writeln!(out, "        <grace{slash_attr}/>");
                        write_pitch_xml(&mut out, gr.pitch);
                        let _ = writeln!(out, "        <voice>{}</voice>", v_idx + 1);
                        let _ = writeln!(out, "        <type>eighth</type>");
                        let _ = writeln!(out, "      </note>");
                    }

                    let mut emit_single_note =
                        |out: &mut String,
                         note_opt: Option<NoteData>,
                         resolved_fret: Option<FretPosition>,
                         note_idx: usize,
                         is_chord_cont: bool| {
                            let pitch_opt = note_opt.map(|n| n.pitch);
                            let note_tie_start = ev.is_note_tied(note_idx);
                            let note_tie_stop = pitch_opt
                                .map(|p| prev_ties.contains(&p.to_midi()))
                                .unwrap_or(false);
                            if note_tie_start {
                                if let Some(p) = pitch_opt {
                                    next_ties.insert(p.to_midi());
                                }
                            }
                            let part_is_percussion = part.initial_clef == Clef::Percussion
                                || part.effective_midi_channel(p_idx) == 9;
                            let drum_spec = if eff_clef == Clef::Percussion && part_is_percussion {
                                pitch_opt.map(|p| drum_notation_spec(p.to_midi()))
                            } else {
                                None
                            };
                            let _ = writeln!(out, "      <note>");
                            if is_chord_cont {
                                let _ = writeln!(out, "        <chord/>");
                            }
                            if let Some(spec) = drum_spec {
                                write_unpitched_xml(out, spec.display_step, spec.display_octave);
                            } else if let Some(pitch) = pitch_opt {
                                write_pitch_xml(out, pitch);
                            } else {
                                let _ = writeln!(out, "        <rest/>");
                            }
                            let _ = writeln!(out, "        <duration>{divs}</duration>");
                            if note_tie_stop {
                                let _ = writeln!(out, r#"        <tie type="stop"/>"#);
                            }
                            if note_tie_start {
                                let _ = writeln!(out, r#"        <tie type="start"/>"#);
                            }
                            let _ = writeln!(out, "        <voice>{}</voice>", v_idx + 1);
                            let _ = writeln!(out, "        <type>{xml_type}</type>");
                            for _ in 0..dots {
                                let _ = writeln!(out, "        <dot/>");
                            }
                            if let Some(&acc_alter) = shown_acc.get(&(v_idx, e_idx, note_idx)) {
                                let acc_str = match acc_alter {
                                    -2 => "flat-flat",
                                    -1 => "flat",
                                    0 => "natural",
                                    1 => "sharp",
                                    _ => "double-sharp",
                                };
                                let _ = writeln!(out, "        <accidental>{acc_str}</accidental>");
                            }
                            if let Some((actual, normal)) = tuplet_opt {
                                let _ = writeln!(
                                out,
                                "        <time-modification><actual-notes>{actual}</actual-notes><normal-notes>{normal}</normal-notes></time-modification>"
                            );
                            }
                            let ghost_attr = if note_opt.is_some_and(|nd| nd.technique.ghost_note) {
                                r#" parentheses="yes""#
                            } else {
                                ""
                            };
                            if let Some(spec) = drum_spec {
                                match spec.head_style {
                                    DrumHeadStyle::Normal => {
                                        if !ghost_attr.is_empty() {
                                            let _ = writeln!(
                                                out,
                                                "        <notehead{ghost_attr}>normal</notehead>"
                                            );
                                        }
                                    }
                                    DrumHeadStyle::Cross => {
                                        let _ = writeln!(
                                            out,
                                            "        <notehead{ghost_attr}>x</notehead>"
                                        );
                                    }
                                    DrumHeadStyle::CircleCross => {
                                        let _ = writeln!(
                                            out,
                                            "        <notehead{ghost_attr}>circle-x</notehead>"
                                        );
                                    }
                                    DrumHeadStyle::Diamond => {
                                        let _ = writeln!(
                                            out,
                                            "        <notehead{ghost_attr}>diamond</notehead>"
                                        );
                                    }
                                }
                            } else if let Some(nd) = note_opt {
                                if nd.technique.dead_note {
                                    let _ =
                                        writeln!(out, "        <notehead{ghost_attr}>x</notehead>");
                                } else if nd.technique.harmonic.is_some() {
                                    let _ = writeln!(
                                        out,
                                        "        <notehead{ghost_attr}>diamond</notehead>"
                                    );
                                } else if !ghost_attr.is_empty() {
                                    let _ = writeln!(
                                        out,
                                        "        <notehead{ghost_attr}>normal</notehead>"
                                    );
                                }
                            }
                            let tech = note_opt.map(|n| n.technique).unwrap_or_default();
                            let event_brush = if !is_chord_cont {
                                tech.brush.or_else(|| match &ev.kind {
                                    EventKind::Chord(ns) => {
                                        ns.iter().find_map(|n| n.technique.brush)
                                    }
                                    _ => None,
                                })
                            } else {
                                None
                            };
                            let fret_to_emit = note_opt.and_then(|n| n.fretted).or(resolved_fret);
                            let has_technical = fret_to_emit.is_some()
                                || tech.bend_quarter_tones > 0
                                || tech.harmonic.is_some()
                                || tech.hammer_pull
                                || tech.tap;
                            let has_notations = note_tie_stop
                                || note_tie_start
                                || has_technical
                                || tech.slide.is_some()
                                || tech.vibrato
                                || tech.let_ring
                                || event_brush.is_some()
                                || (!is_chord_cont
                                    && (ev.slur != SlurRole::None
                                        || !ev.articulations.is_empty()
                                        || !ev.ornaments.is_empty()));
                            if has_notations {
                                let _ = writeln!(out, "        <notations>");
                                if note_tie_stop {
                                    let _ = writeln!(out, r#"          <tied type="stop"/>"#);
                                }
                                if note_tie_start {
                                    let _ = writeln!(out, r#"          <tied type="start"/>"#);
                                }
                                if has_technical {
                                    let only_string_fret = tech.bend_quarter_tones == 0
                                        && tech.harmonic.is_none()
                                        && !tech.hammer_pull
                                        && !tech.tap;
                                    if only_string_fret {
                                        if let Some(fp) = fret_to_emit {
                                            let _ = writeln!(
                                                out,
                                                "          <technical><string>{}</string><fret>{}</fret></technical>",
                                                fp.string, fp.fret
                                            );
                                        }
                                    } else {
                                        let _ = writeln!(out, "          <technical>");
                                        if let Some(fp) = fret_to_emit {
                                            let _ = writeln!(
                                                out,
                                                "            <string>{}</string><fret>{}</fret>",
                                                fp.string, fp.fret
                                            );
                                        }
                                        if tech.bend_quarter_tones > 0 {
                                            let alter = (tech.bend_quarter_tones as f32) * 0.5;
                                            let _ = writeln!(out, "            <bend>");
                                            let _ = writeln!(
                                                out,
                                                "              <bend-alter>{alter}</bend-alter>"
                                            );
                                            if tech.bend_release {
                                                let _ = writeln!(out, "              <release/>");
                                            }
                                            let _ = writeln!(out, "            </bend>");
                                        }
                                        if let Some(hm) = tech.harmonic {
                                            match hm {
                                                GuitarHarmonicKind::Natural => {
                                                    let _ = writeln!(
                                                        out,
                                                        "            <harmonic><natural/></harmonic>"
                                                    );
                                                }
                                                GuitarHarmonicKind::Artificial => {
                                                    let _ = writeln!(
                                                        out,
                                                        "            <harmonic><artificial/></harmonic>"
                                                    );
                                                }
                                            }
                                        }
                                        if tech.hammer_pull {
                                            let _ = writeln!(
                                                out,
                                                r#"            <hammer-on type="start">H</hammer-on>"#
                                            );
                                        }
                                        if tech.tap {
                                            let _ = writeln!(out, "            <tap>T</tap>");
                                        }
                                        let _ = writeln!(out, "          </technical>");
                                    }
                                }
                                if tech.slide.is_some() {
                                    let _ = writeln!(
                                        out,
                                        r#"          <slide type="start" line-type="solid"/>"#
                                    );
                                }
                                if tech.let_ring {
                                    let _ = writeln!(
                                        out,
                                        r#"          <other-notation type="single">let-ring</other-notation>"#
                                    );
                                }
                                if is_chord_cont && tech.vibrato {
                                    let _ = writeln!(out, "          <ornaments>");
                                    let _ =
                                        writeln!(out, r#"            <wavy-line type="start"/>"#);
                                    let _ =
                                        writeln!(out, r#"            <wavy-line type="stop"/>"#);
                                    let _ = writeln!(out, "          </ornaments>");
                                }
                                if !is_chord_cont {
                                    match ev.slur {
                                        SlurRole::None => {}
                                        SlurRole::Start => {
                                            let _ =
                                                writeln!(out, r#"          <slur type="start"/>"#);
                                        }
                                        SlurRole::End => {
                                            let _ =
                                                writeln!(out, r#"          <slur type="stop"/>"#);
                                        }
                                        SlurRole::StartAndEnd => {
                                            let _ =
                                                writeln!(out, r#"          <slur type="stop"/>"#);
                                            let _ =
                                                writeln!(out, r#"          <slur type="start"/>"#);
                                        }
                                    }
                                    if ev.articulations.contains(ArticulationSet::STACCATO)
                                        || ev.articulations.contains(ArticulationSet::ACCENT)
                                        || ev.articulations.contains(ArticulationSet::TENUTO)
                                    {
                                        let _ = writeln!(out, "          <articulations>");
                                        if ev.articulations.contains(ArticulationSet::STACCATO) {
                                            let _ = writeln!(out, "            <staccato/>");
                                        }
                                        if ev.articulations.contains(ArticulationSet::ACCENT) {
                                            let _ = writeln!(out, "            <accent/>");
                                        }
                                        if ev.articulations.contains(ArticulationSet::TENUTO) {
                                            let _ = writeln!(out, "            <tenuto/>");
                                        }
                                        let _ = writeln!(out, "          </articulations>");
                                    }
                                    if ev.articulations.contains(ArticulationSet::FERMATA) {
                                        let _ = writeln!(out, "          <fermata/>");
                                    }
                                    if ev.ornaments.contains(OrnamentSet::TRILL)
                                        || ev.ornaments.contains(OrnamentSet::MORDENT)
                                        || ev.ornaments.contains(OrnamentSet::TURN)
                                        || ev.ornaments.contains(OrnamentSet::TREMOLO_1)
                                        || ev.ornaments.contains(OrnamentSet::TREMOLO_2)
                                        || ev.ornaments.contains(OrnamentSet::TREMOLO_3)
                                        || tech.vibrato
                                    {
                                        let _ = writeln!(out, "          <ornaments>");
                                        if ev.ornaments.contains(OrnamentSet::TRILL) {
                                            let _ = writeln!(out, "            <trill-mark/>");
                                        }
                                        if ev.ornaments.contains(OrnamentSet::MORDENT) {
                                            let _ = writeln!(out, "            <mordent/>");
                                        }
                                        if ev.ornaments.contains(OrnamentSet::TURN) {
                                            let _ = writeln!(out, "            <turn/>");
                                        }
                                        let trem_val = if ev
                                            .ornaments
                                            .contains(OrnamentSet::TREMOLO_3)
                                        {
                                            Some(3)
                                        } else if ev.ornaments.contains(OrnamentSet::TREMOLO_2) {
                                            Some(2)
                                        } else if ev.ornaments.contains(OrnamentSet::TREMOLO_1) {
                                            Some(1)
                                        } else {
                                            None
                                        };
                                        if let Some(tv) = trem_val {
                                            let _ = writeln!(
                                                out,
                                                "            <tremolo type=\"single\">{tv}</tremolo>"
                                            );
                                        }
                                        if tech.vibrato {
                                            let _ = writeln!(
                                                out,
                                                r#"            <wavy-line type="start"/>"#
                                            );
                                            let _ = writeln!(
                                                out,
                                                r#"            <wavy-line type="stop"/>"#
                                            );
                                        }
                                        let _ = writeln!(out, "          </ornaments>");
                                    }
                                    if let Some(dir) = event_brush {
                                        let d_str = match dir {
                                            GuitarBrushDirection::Down => "down",
                                            GuitarBrushDirection::Up => "up",
                                        };
                                        let _ = writeln!(
                                            out,
                                            r#"          <arpeggiate direction="{d_str}"/>"#
                                        );
                                    } else if ev.ornaments.contains(OrnamentSet::ARPEGGIO) {
                                        let _ = writeln!(out, "          <arpeggiate/>");
                                    }
                                    if ev.ornaments.contains(OrnamentSet::GLISSANDO) {
                                        let _ = writeln!(out, "          <glissando type=\"start\" line-type=\"wavy\"/>");
                                    }
                                }
                                let _ = writeln!(out, "        </notations>");
                            }
                            if !is_chord_cont && v_idx == 0 {
                                let mut verse_lyrics: Vec<_> = measure
                                    .lyrics
                                    .iter()
                                    .filter(|l| l.event_index == e_idx)
                                    .collect();
                                verse_lyrics.sort_by_key(|l| l.verse);
                                for lyr in verse_lyrics {
                                    let syll = if lyr.hyphenated { "begin" } else { "single" };
                                    let v_num = lyr.verse.max(1);
                                    let _ = writeln!(
                                        out,
                                        r#"        <lyric number="{v_num}"><syllabic>{syll}</syllabic><text>{}</text></lyric>"#,
                                        xml_escape(&lyr.text)
                                    );
                                }
                            }
                            if tech.palm_mute {
                                let _ = writeln!(out, "        <play><mute>palm</mute></play>");
                            }
                            let _ = writeln!(out, "      </note>");
                        };

                    match &ev.kind {
                        EventKind::Rest => emit_single_note(&mut out, None, None, 0, false),
                        EventKind::Note(n) => {
                            let resolved = if eff_clef == Clef::Tab {
                                resolve_guitar_tab_frets_for_tuning(
                                    &[*n],
                                    part.effective_string_tuning(),
                                    part.capo_fret,
                                )
                                .into_iter()
                                .next()
                            } else {
                                None
                            };
                            emit_single_note(&mut out, Some(*n), resolved, 0, false);
                        }
                        EventKind::Chord(notes) => {
                            let resolved = if eff_clef == Clef::Tab {
                                resolve_guitar_tab_frets_for_tuning(
                                    notes,
                                    part.effective_string_tuning(),
                                    part.capo_fret,
                                )
                            } else {
                                Vec::new()
                            };
                            for (i, n) in notes.iter().enumerate() {
                                emit_single_note(
                                    &mut out,
                                    Some(*n),
                                    resolved.get(i).copied(),
                                    i,
                                    i > 0,
                                );
                            }
                        }
                    }
                    active_tie_stops[v_idx] = next_ties;

                    voice_cursor_divs += divs;
                    offset += ev.duration;
                }
            }

            // Export spanner stops anchored at this measure.
            for sp in doc.spanners.iter().filter(|s| s.part_idx == p_idx) {
                if sp.end_measure == measure.id {
                    match sp.kind {
                        SpannerKind::HairpinCrescendo | SpannerKind::HairpinDiminuendo => {
                            let _ = writeln!(
                                out,
                                r#"      <direction placement="below"><direction-type><wedge type="stop"/></direction-type></direction>"#
                            );
                        }
                        SpannerKind::Pedal => {
                            let _ = writeln!(
                                out,
                                r#"      <direction placement="below"><direction-type><pedal type="stop"/></direction-type></direction>"#
                            );
                        }
                        SpannerKind::OttavaUp | SpannerKind::OttavaDown => {
                            let _ = writeln!(
                                out,
                                r#"      <direction><direction-type><octave-shift type="stop" size="8"/></direction-type></direction>"#
                            );
                        }
                        SpannerKind::Ritardando | SpannerKind::Accelerando => {
                            let _ = writeln!(
                                out,
                                r#"      <direction placement="above"><direction-type><dashes type="stop" number="1"/></direction-type></direction>"#
                            );
                        }
                        SpannerKind::PalmMute => {
                            let _ = writeln!(
                                out,
                                r#"      <direction placement="above"><direction-type><dashes type="stop" number="2"/></direction-type></direction>"#
                            );
                        }
                        SpannerKind::LetRing => {
                            let _ = writeln!(
                                out,
                                r#"      <direction placement="above"><direction-type><dashes type="stop" number="3"/></direction-type></direction>"#
                            );
                        }
                    }
                }
            }

            if measure.repeat.end || measure.repeat.volta.is_some() {
                let _ = writeln!(out, r#"      <barline location="right">"#);
                if let Some(v) = measure.repeat.volta {
                    let etype = if measure.repeat.end {
                        "stop"
                    } else {
                        "discontinue"
                    };
                    let _ = writeln!(out, r#"        <ending number="{v}" type="{etype}"/>"#);
                }
                if measure.repeat.end {
                    let _ = writeln!(out, r#"        <bar-style>light-heavy</bar-style>"#);
                    let _ = writeln!(out, r#"        <repeat direction="backward"/>"#);
                }
                let _ = writeln!(out, "      </barline>");
            }

            let _ = writeln!(out, "    </measure>");
        }
        let _ = writeln!(out, "  </part>");
    }

    let _ = writeln!(out, "</score-partwise>");
    out
}

/// Exports a `ScoreDocument` as a compressed `.mxl` ZIP archive.
pub fn export_mxl(doc: &ScoreDocument) -> Result<Vec<u8>, FormatError> {
    write_mxl_archive(&export_musicxml(doc))
}

/// Imports a compressed `.mxl` ZIP archive into a `ScoreDocument`.
pub fn import_mxl(bytes: &[u8]) -> Result<ScoreDocument, FormatError> {
    let xml = extract_mxl_musicxml(bytes)?;
    import_musicxml(&xml)
}

/// Imports a MusicXML `<score-partwise>` document (handles real-world `<!DOCTYPE>` headers safely).
pub fn import_musicxml(xml: &str) -> Result<ScoreDocument, FormatError> {
    let trimmed = xml.strip_prefix('\u{feff}').unwrap_or(xml);
    let parsed = Document::parse_with_options(
        trimmed,
        ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        },
    )
    .map_err(|e| FormatError::Parse(format!("MusicXML parse error: {e}")))?;

    let root = parsed.root_element();
    if !root.has_tag_name("score-partwise") {
        return Err(FormatError::Parse(
            "only <score-partwise> MusicXML documents are supported".to_owned(),
        ));
    }

    let title = root
        .children()
        .find(|n| n.has_tag_name("work"))
        .and_then(|w| child_text(w, "work-title"))
        .or_else(|| child_text(root, "movement-title"))
        .unwrap_or_else(|| "Imported MusicXML".to_owned());
    let composer = root
        .children()
        .find(|n| n.has_tag_name("identification"))
        .and_then(|id| {
            id.children()
                .find(|c| c.has_tag_name("creator") && c.attribute("type") == Some("composer"))
                .and_then(|c| c.text())
        })
        .unwrap_or("")
        .trim()
        .to_owned();

    let mut part_names: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    let mut part_midi_channels: std::collections::HashMap<String, u8> =
        std::collections::HashMap::new();
    let mut part_gm_programs: std::collections::HashMap<String, u8> =
        std::collections::HashMap::new();
    let mut part_volumes: std::collections::HashMap<String, u8> = std::collections::HashMap::new();
    let mut part_pans: std::collections::HashMap<String, u8> = std::collections::HashMap::new();
    if let Some(pl) = root.children().find(|n| n.has_tag_name("part-list")) {
        for sp in pl.children().filter(|n| n.has_tag_name("score-part")) {
            if let Some(id) = sp.attribute("id") {
                let name = child_text(sp, "part-name").unwrap_or_else(|| id.to_owned());
                part_names.insert(id.to_owned(), name);
                if let Some(mi) = sp.children().find(|n| n.has_tag_name("midi-instrument")) {
                    if let Some(ch) =
                        child_text(mi, "midi-channel").and_then(|s| s.trim().parse::<u8>().ok())
                    {
                        part_midi_channels.insert(id.to_owned(), ch.saturating_sub(1).min(15));
                    }
                    if let Some(prog) =
                        child_text(mi, "midi-program").and_then(|s| s.trim().parse::<u8>().ok())
                    {
                        part_gm_programs.insert(id.to_owned(), prog.saturating_sub(1).min(127));
                    }
                    if let Some(vol) =
                        child_text(mi, "volume").and_then(|s| s.trim().parse::<f32>().ok())
                    {
                        let v = ((vol.clamp(0.0, 100.0) / 100.0) * 127.0).round() as u8;
                        part_volumes.insert(id.to_owned(), v.min(127));
                    }
                    if let Some(pan) =
                        child_text(mi, "pan").and_then(|s| s.trim().parse::<f32>().ok())
                    {
                        let p = (((pan.clamp(-90.0, 90.0) / 90.0) * 64.0) + 64.0)
                            .round()
                            .clamp(0.0, 127.0) as u8;
                        part_pans.insert(id.to_owned(), p);
                    }
                }
            }
        }
    }

    let mut doc = ScoreDocument::new(ScoreMetadata {
        title,
        composer,
        initial_key: KeySignature::default(),
        initial_time: TimeSignature::default(),
        initial_tempo_bpm: 112,
    });
    let mut set_initial_meta = false;

    for (p_idx, part_node) in root
        .children()
        .filter(|n| n.has_tag_name("part"))
        .enumerate()
    {
        let pid = part_node.attribute("id").unwrap_or("P1").to_owned();
        let pname = part_names
            .get(&pid)
            .cloned()
            .unwrap_or_else(|| format!("Part {}", p_idx + 1));

        // Pre-scan `<staves>` and `<note><staff>` to split multi-staff parts (e.g. Piano Grand Staff
        // `<staves>2</staves>`) cleanly into consecutive Tacet `Part`s.
        let mut max_staves: usize = 1;
        for node in part_node.descendants() {
            if node.has_tag_name("staves") {
                if let Some(n) = node.text().and_then(|s| s.trim().parse::<usize>().ok()) {
                    max_staves = max_staves.max(n);
                }
            } else if node.has_tag_name("staff")
                && node
                    .parent()
                    .is_some_and(|par| par.has_tag_name("note") || par.has_tag_name("direction"))
            {
                if let Some(n) = node.text().and_then(|s| s.trim().parse::<usize>().ok()) {
                    max_staves = max_staves.max(n);
                }
            }
        }
        let staff_count = max_staves.clamp(1, 4);
        let mut staff_part_indices = Vec::with_capacity(staff_count);
        for s in 0..staff_count {
            let (s_id, s_name, default_clef, ch) = if s == 0 {
                (
                    pid.clone(),
                    pname.clone(),
                    Clef::Treble,
                    part_midi_channels.get(&pid).copied(),
                )
            } else {
                let suffix = if staff_count == 2 {
                    "LH".to_owned()
                } else {
                    format!("Staff {}", s + 1)
                };
                (
                    format!("{pid}-s{}", s + 1),
                    format!("{pname} {suffix}"),
                    Clef::Bass,
                    None, // distinct channel per hand prevents cross-hand note_off cutoff
                )
            };
            let idx = doc.add_part(s_id, s_name, default_clef);
            doc.parts[idx].midi_channel = ch;
            doc.parts[idx].gm_program = part_gm_programs.get(&pid).copied();
            if let Some(&vol) = part_volumes.get(&pid) {
                doc.parts[idx].volume = vol;
            }
            if let Some(&pan) = part_pans.get(&pid) {
                doc.parts[idx].pan = pan;
            }
            staff_part_indices.push(idx);
        }

        let mut set_staff_clef = vec![false; staff_count];
        let mut pending_next_clef: Vec<Option<Clef>> = vec![None; staff_count];
        let mut staff_tunings: Vec<Vec<u8>> =
            vec![STANDARD_GUITAR_TUNING_MIDI.to_vec(); staff_count];
        let mut staff_capos: Vec<u8> = vec![0; staff_count];
        let mut divisions: u32 = 4;
        let mut active_volta: Option<u8> = None;
        let mut open_wedge: Vec<Option<(SpannerKind, tacet_ir::MeasureId, Ratio<u32>)>> =
            vec![None; staff_count];
        let mut open_pedal: Vec<Option<(tacet_ir::MeasureId, Ratio<u32>)>> =
            vec![None; staff_count];
        let mut open_ottava: Vec<Option<(SpannerKind, tacet_ir::MeasureId, Ratio<u32>)>> =
            vec![None; staff_count];
        let mut open_tempo_span: Option<(SpannerKind, tacet_ir::MeasureId, Ratio<u32>)> = None;
        let mut open_palm_mute: Vec<Option<(tacet_ir::MeasureId, Ratio<u32>)>> =
            vec![None; staff_count];
        let mut open_let_ring: Vec<Option<(tacet_ir::MeasureId, Ratio<u32>)>> =
            vec![None; staff_count];

        for (m_idx, m_node) in part_node
            .children()
            .filter(|n| n.has_tag_name("measure"))
            .enumerate()
        {
            let implicit_pickup = m_node.attribute("implicit") == Some("yes");
            let parsed_num = m_node
                .attribute("number")
                .and_then(|s| s.parse::<u32>().ok());
            for &sp_idx in &staff_part_indices {
                doc.alloc_measure(sp_idx);
                if implicit_pickup || (m_idx == 0 && parsed_num == Some(0)) {
                    doc.parts[sp_idx].measures[m_idx].is_pickup = true;
                }
                if let Some(num) = parsed_num {
                    doc.parts[sp_idx].measures[m_idx].number = num;
                }
            }

            let mut m_attrs = vec![MeasureAttributes::default(); staff_count];
            for s in 0..staff_count {
                if let Some(clef) = pending_next_clef[s].take() {
                    if m_idx > 0 && clef != doc.effective_clef(staff_part_indices[s], m_idx) {
                        m_attrs[s].clef = Some(clef);
                    }
                }
            }
            let mut m_repeat = MeasureRepeat::default();
            if let Some(v) = active_volta {
                m_repeat.volta = Some(v);
            }

            let mut cursor_divs: i64 = 0;
            let mut max_cursor_divs: i64 = 0;
            let mut staff_has_notes = vec![false; staff_count];
            let mut voice_keys: Vec<Vec<String>> = vec![Vec::new(); staff_count];
            let mut voice_written_divs: Vec<Vec<i64>> = vec![Vec::new(); staff_count];
            let mut pending_dynamic_by_staff: Vec<Option<DynamicMark>> = vec![None; staff_count];
            let mut pending_graces: std::collections::HashMap<(usize, String), Vec<GraceNote>> =
                std::collections::HashMap::new();
            let mut last_event_by_staff_voice: std::collections::HashMap<
                (usize, String),
                tacet_ir::EventId,
            > = std::collections::HashMap::new();
            let mut last_event_by_staff: Vec<Option<tacet_ir::EventId>> = vec![None; staff_count];
            let mut last_non_chord_info: Option<(usize, i64, Ratio<u32>, u8, i64)> = None;
            let mut chord_event_by_staff: Vec<Option<tacet_ir::EventId>> = vec![None; staff_count];

            for child in m_node.children().filter(|n| n.is_element()) {
                match child.tag_name().name() {
                    "attributes" => {
                        if let Some(d) = child_text(child, "divisions")
                            .and_then(|s| s.trim().parse::<u32>().ok())
                            .filter(|&d| d > 0)
                        {
                            divisions = d;
                        }
                        for kn in child.children().filter(|n| n.has_tag_name("key")) {
                            if let Some(k) =
                                child_text(kn, "fifths").and_then(|s| s.trim().parse::<i8>().ok())
                            {
                                let ks = KeySignature::new(k);
                                if !set_initial_meta && m_idx == 0 {
                                    doc.meta.initial_key = ks;
                                } else if m_idx > 0 || (p_idx > 0 && ks != doc.meta.initial_key) {
                                    if let Some(num) = kn
                                        .attribute("number")
                                        .and_then(|s| s.trim().parse::<usize>().ok())
                                    {
                                        let s = num.saturating_sub(1).min(staff_count - 1);
                                        m_attrs[s].key = Some(ks);
                                    } else {
                                        for attr in &mut m_attrs {
                                            attr.key = Some(ks);
                                        }
                                    }
                                }
                            }
                        }
                        if let Some(tn) = child.children().find(|n| n.has_tag_name("time")) {
                            let beats = child_text(tn, "beats")
                                .map(|s| {
                                    let sum: u32 = s
                                        .split('+')
                                        .filter_map(|p| p.trim().parse::<u32>().ok())
                                        .sum();
                                    sum.clamp(1, 32) as u8
                                })
                                .filter(|&b| b > 0)
                                .unwrap_or(4);
                            let beat_type = child_text(tn, "beat-type")
                                .and_then(|s| s.trim().parse::<u8>().ok())
                                .filter(|&d| matches!(d, 1 | 2 | 4 | 8 | 16 | 32 | 64))
                                .unwrap_or(4);
                            let ts = if tn.children().any(|n| n.has_tag_name("senza-misura")) {
                                TimeSignature::new(4, 4)
                            } else {
                                TimeSignature::new(beats, beat_type)
                            };
                            if !set_initial_meta && m_idx == 0 {
                                doc.meta.initial_time = ts;
                            } else if m_idx > 0 {
                                for attr in &mut m_attrs {
                                    attr.time = Some(ts);
                                }
                            }
                        }
                        for cn in child.children().filter(|n| n.has_tag_name("clef")) {
                            let s_idx = cn
                                .attribute("number")
                                .and_then(|s| s.trim().parse::<usize>().ok())
                                .unwrap_or(1)
                                .saturating_sub(1)
                                .min(staff_count - 1);
                            let sign = child_text(cn, "sign").unwrap_or_else(|| "G".to_owned());
                            let clef = match sign.trim().to_ascii_lowercase().as_str() {
                                "f" => Clef::Bass,
                                "c" => Clef::Alto,
                                "percussion" => Clef::Percussion,
                                "tab" => Clef::Tab,
                                _ => Clef::Treble,
                            };
                            if !staff_has_notes[s_idx] {
                                if !set_staff_clef[s_idx] && m_idx == 0 {
                                    doc.parts[staff_part_indices[s_idx]].initial_clef = clef;
                                    if clef == Clef::Percussion {
                                        doc.parts[staff_part_indices[s_idx]]
                                            .midi_channel
                                            .get_or_insert(9);
                                    } else if clef == Clef::Tab {
                                        doc.parts[staff_part_indices[s_idx]]
                                            .gm_program
                                            .get_or_insert(24);
                                    }
                                    set_staff_clef[s_idx] = true;
                                } else if m_idx > 0 {
                                    m_attrs[s_idx].clef = Some(clef);
                                    pending_next_clef[s_idx] = None;
                                }
                            } else {
                                // Courtesy or mid-measure clef after notes on this staff:
                                // carry onto the following measure boundary.
                                pending_next_clef[s_idx] = Some(clef);
                            }
                        }
                        for sd in child.children().filter(|n| n.has_tag_name("staff-details")) {
                            let s_idx = sd
                                .attribute("number")
                                .and_then(|s| s.trim().parse::<usize>().ok())
                                .unwrap_or(1)
                                .saturating_sub(1)
                                .min(staff_count - 1);
                            let sp_idx = staff_part_indices[s_idx];
                            let parsed_lines = child_text(sd, "staff-lines")
                                .and_then(|s| s.trim().parse::<usize>().ok());
                            let mut parsed_tunings: Vec<(usize, u8)> = Vec::new();
                            for tn in sd.children().filter(|n| n.has_tag_name("staff-tuning")) {
                                if let Some(line) = tn
                                    .attribute("line")
                                    .and_then(|s| s.trim().parse::<usize>().ok())
                                    .filter(|&l| (1..=8).contains(&l))
                                {
                                    if let Some(step) = child_text(tn, "tuning-step")
                                        .and_then(|s| s.chars().next())
                                        .and_then(DiatonicStep::from_char)
                                    {
                                        let alter = child_text(tn, "tuning-alter")
                                            .and_then(|s| s.trim().parse::<i8>().ok())
                                            .unwrap_or(0);
                                        let oct = child_text(tn, "tuning-octave")
                                            .and_then(|s| s.trim().parse::<i8>().ok())
                                            .unwrap_or(3);
                                        parsed_tunings
                                            .push((line, Pitch::new(step, alter, oct).to_midi()));
                                    }
                                }
                            }
                            let eff_clef_here = doc.effective_clef(sp_idx, m_idx);
                            if eff_clef_here == Clef::Percussion {
                                if let Some(lines) = parsed_lines.filter(|&l| l == 1) {
                                    doc.parts[sp_idx].staff_lines_override = Some(lines as u8);
                                }
                            } else if eff_clef_here == Clef::Tab || !parsed_tunings.is_empty() {
                                let max_t_line =
                                    parsed_tunings.iter().map(|&(l, _)| l).max().unwrap_or(0);
                                let n_str = parsed_lines
                                    .unwrap_or(if max_t_line > 0 { max_t_line } else { 6 })
                                    .clamp(4, 8);
                                let mut tuning_vec: Vec<u8> = match n_str {
                                    4 => BASS_4_STRING_TUNING_MIDI.to_vec(),
                                    5 => BASS_5_STRING_TUNING_MIDI.to_vec(),
                                    7 => SEVEN_STRING_GUITAR_TUNING_MIDI.to_vec(),
                                    8 => vec![64, 59, 55, 50, 45, 40, 35, 30],
                                    _ => STANDARD_GUITAR_TUNING_MIDI.to_vec(),
                                };
                                for (line, midi) in parsed_tunings {
                                    if line >= 1 && line <= n_str {
                                        // MusicXML line 1 = bottom (lowest string N), line N = top (highest string 1).
                                        tuning_vec[n_str - line] = midi;
                                    }
                                }
                                staff_tunings[s_idx] = tuning_vec.clone();
                                if tuning_vec.as_slice() != STANDARD_GUITAR_TUNING_MIDI {
                                    doc.parts[sp_idx].string_tuning = Some(tuning_vec);
                                }
                            }
                            if let Some(capo) = child_text(sd, "capo")
                                .and_then(|s| s.trim().parse::<u8>().ok())
                                .filter(|&c| c > 0)
                            {
                                staff_capos[s_idx] = capo.min(12);
                                doc.parts[sp_idx].capo_fret = capo.min(12);
                            }
                        }
                        if let Some(tr_node) =
                            child.children().find(|n| n.has_tag_name("transpose"))
                        {
                            let chromatic = child_text(tr_node, "chromatic")
                                .and_then(|s| s.trim().parse::<i32>().ok())
                                .unwrap_or(0);
                            let octave_chg = child_text(tr_node, "octave-change")
                                .and_then(|s| s.trim().parse::<i32>().ok())
                                .unwrap_or(0);
                            let total_semi = (chromatic + octave_chg * 12).clamp(-36, 36) as i8;
                            for &sp_idx in &staff_part_indices {
                                doc.parts[sp_idx].transposition_semitones = total_semi;
                            }
                        }
                    }
                    "sound" => {
                        if let Some(bpm) =
                            child.attribute("tempo").and_then(|s| s.parse::<f64>().ok())
                        {
                            let bpm_u16 = (bpm.round() as i32).clamp(30, 280) as u16;
                            if m_idx == 0 && p_idx == 0 {
                                doc.meta.initial_tempo_bpm = bpm_u16;
                            } else if m_idx > 0 {
                                for attr in &mut m_attrs {
                                    attr.tempo_bpm = Some(bpm_u16);
                                }
                            }
                        }
                    }
                    "direction" => {
                        let explicit_dir_staff = child_text(child, "staff")
                            .and_then(|s| s.trim().parse::<usize>().ok())
                            .map(|n| n.saturating_sub(1).min(staff_count - 1));
                        let dir_staff = explicit_dir_staff.unwrap_or(0);
                        let target_p_idx = staff_part_indices[dir_staff];
                        let cur_m_id = doc.parts[target_p_idx].measures[m_idx].id;
                        let dir_offset_divs = child_text(child, "offset")
                            .and_then(|s| s.trim().parse::<i64>().ok())
                            .unwrap_or(0);
                        let dir_divs = (cursor_divs + dir_offset_divs).max(0);
                        let cur_beat = Ratio::new(dir_divs as u32, divisions.max(1) * 4);

                        if let Some(dyn_node) = child
                            .descendants()
                            .find(|n| n.has_tag_name("dynamics"))
                            .and_then(|d| d.children().find(|c| c.is_element()))
                        {
                            pending_dynamic_by_staff[dir_staff] =
                                DynamicMark::from_name(dyn_node.tag_name().name());
                        }
                        if child.descendants().any(|n| n.has_tag_name("segno")) {
                            doc.parts[staff_part_indices[0]].measures[m_idx]
                                .navigation
                                .push(NavigationMark::Segno);
                        }
                        if child.descendants().any(|n| n.has_tag_name("coda")) {
                            doc.parts[staff_part_indices[0]].measures[m_idx]
                                .navigation
                                .push(NavigationMark::Coda);
                        }
                        for w in child.descendants().filter(|n| n.has_tag_name("words")) {
                            if let Some(txt) = w.text() {
                                if let Some(nav) = NavigationMark::from_name(txt) {
                                    doc.parts[staff_part_indices[0]].measures[m_idx]
                                        .navigation
                                        .push(nav);
                                }
                            }
                        }
                        if let Some(wedge) = child.descendants().find(|n| n.has_tag_name("wedge")) {
                            match wedge.attribute("type") {
                                Some("crescendo") => {
                                    open_wedge[dir_staff] =
                                        Some((SpannerKind::HairpinCrescendo, cur_m_id, cur_beat));
                                }
                                Some("diminuendo") => {
                                    open_wedge[dir_staff] =
                                        Some((SpannerKind::HairpinDiminuendo, cur_m_id, cur_beat));
                                }
                                Some("stop") => {
                                    if let Some((kind, sm, sb)) = open_wedge[dir_staff].take() {
                                        let end_b = if sm == cur_m_id && cur_beat < sb {
                                            sb
                                        } else {
                                            cur_beat
                                        };
                                        doc.add_spanner(
                                            kind,
                                            target_p_idx,
                                            sm,
                                            sb,
                                            cur_m_id,
                                            end_b,
                                            false,
                                        );
                                    }
                                }
                                _ => {}
                            }
                        }
                        if let Some(ped) = child.descendants().find(|n| n.has_tag_name("pedal")) {
                            let ped_staff = explicit_dir_staff.unwrap_or(staff_count - 1);
                            let ped_p_idx = staff_part_indices[ped_staff];
                            let ped_m_id = doc.parts[ped_p_idx].measures[m_idx].id;
                            match ped.attribute("type") {
                                Some("start") => {
                                    open_pedal[ped_staff] = Some((ped_m_id, cur_beat));
                                }
                                Some("change") => {
                                    if let Some((sm, sb)) = open_pedal[ped_staff].take() {
                                        let end_b = if sm == ped_m_id && cur_beat < sb {
                                            sb
                                        } else {
                                            cur_beat
                                        };
                                        doc.add_spanner(
                                            SpannerKind::Pedal,
                                            ped_p_idx,
                                            sm,
                                            sb,
                                            ped_m_id,
                                            end_b,
                                            false,
                                        );
                                    }
                                    open_pedal[ped_staff] = Some((ped_m_id, cur_beat));
                                }
                                Some("stop") => {
                                    if let Some((sm, sb)) = open_pedal[ped_staff].take() {
                                        let end_b = if sm == ped_m_id && cur_beat < sb {
                                            sb
                                        } else {
                                            cur_beat
                                        };
                                        doc.add_spanner(
                                            SpannerKind::Pedal,
                                            ped_p_idx,
                                            sm,
                                            sb,
                                            ped_m_id,
                                            end_b,
                                            false,
                                        );
                                    }
                                }
                                _ => {}
                            }
                        }
                        if let Some(reh) = child.descendants().find(|n| n.has_tag_name("rehearsal"))
                        {
                            if let Some(t) = reh.text() {
                                let trimmed = t.trim();
                                if !trimmed.is_empty() {
                                    doc.parts[staff_part_indices[0]].measures[m_idx]
                                        .rehearsal_mark = Some(trimmed.to_owned());
                                }
                            }
                        }
                        if let Some(oct) =
                            child.descendants().find(|n| n.has_tag_name("octave-shift"))
                        {
                            match oct.attribute("type") {
                                Some("down") => {
                                    open_ottava[dir_staff] =
                                        Some((SpannerKind::OttavaUp, cur_m_id, cur_beat));
                                }
                                Some("up") => {
                                    open_ottava[dir_staff] =
                                        Some((SpannerKind::OttavaDown, cur_m_id, cur_beat));
                                }
                                Some("stop") => {
                                    if let Some((kind, sm, sb)) = open_ottava[dir_staff].take() {
                                        let end_b = if sm == cur_m_id && cur_beat < sb {
                                            sb
                                        } else {
                                            cur_beat
                                        };
                                        doc.add_spanner(
                                            kind,
                                            target_p_idx,
                                            sm,
                                            sb,
                                            cur_m_id,
                                            end_b,
                                            false,
                                        );
                                    }
                                }
                                _ => {}
                            }
                        }
                        let dashes_node = child.descendants().find(|n| n.has_tag_name("dashes"));
                        let dashes_type = dashes_node.and_then(|d| d.attribute("type"));
                        let dashes_num = dashes_node.and_then(|d| d.attribute("number"));
                        let word_text_lo = child
                            .descendants()
                            .find(|n| n.has_tag_name("words"))
                            .and_then(|w| w.text())
                            .map(|t| t.trim().to_ascii_lowercase());
                        let is_pm_word = word_text_lo.as_deref().is_some_and(|lo| {
                            lo.starts_with("p.m") || lo == "pm" || lo.starts_with("palm mute")
                        });
                        let is_let_ring_word = word_text_lo.as_deref().is_some_and(|lo| {
                            lo.starts_with("let ring") || lo.starts_with("let-ring") || lo == "l.r."
                        });
                        let tempo_word_kind = word_text_lo.as_deref().and_then(|lo| {
                            if lo.starts_with("rit") || lo.starts_with("rall") {
                                Some(SpannerKind::Ritardando)
                            } else if lo.starts_with("accel") {
                                Some(SpannerKind::Accelerando)
                            } else {
                                None
                            }
                        });
                        let top_p_idx = staff_part_indices[0];
                        let top_m_id = doc.parts[top_p_idx].measures[m_idx].id;
                        if is_pm_word {
                            if dashes_type == Some("start") {
                                open_palm_mute[dir_staff] = Some((cur_m_id, cur_beat));
                            } else {
                                let end_b =
                                    doc.effective_time(target_p_idx, m_idx).measure_duration();
                                doc.add_spanner(
                                    SpannerKind::PalmMute,
                                    target_p_idx,
                                    cur_m_id,
                                    cur_beat,
                                    cur_m_id,
                                    end_b,
                                    false,
                                );
                            }
                        } else if is_let_ring_word {
                            if dashes_type == Some("start") {
                                open_let_ring[dir_staff] = Some((cur_m_id, cur_beat));
                            } else {
                                let end_b =
                                    doc.effective_time(target_p_idx, m_idx).measure_duration();
                                doc.add_spanner(
                                    SpannerKind::LetRing,
                                    target_p_idx,
                                    cur_m_id,
                                    cur_beat,
                                    cur_m_id,
                                    end_b,
                                    false,
                                );
                            }
                        } else if let Some(kind) = tempo_word_kind {
                            if dashes_type == Some("start") {
                                open_tempo_span = Some((kind, top_m_id, cur_beat));
                            } else {
                                let end_b = doc.effective_time(top_p_idx, m_idx).measure_duration();
                                doc.add_spanner(
                                    kind, top_p_idx, top_m_id, cur_beat, top_m_id, end_b, false,
                                );
                            }
                        } else if dashes_type == Some("stop") {
                            if dashes_num == Some("3") || open_let_ring[dir_staff].is_some() {
                                if let Some((sm, sb)) = open_let_ring[dir_staff].take() {
                                    let end_b = if cur_beat > Ratio::new(0, 1) {
                                        cur_beat
                                    } else {
                                        doc.effective_time(target_p_idx, m_idx).measure_duration()
                                    };
                                    doc.add_spanner(
                                        SpannerKind::LetRing,
                                        target_p_idx,
                                        sm,
                                        sb,
                                        cur_m_id,
                                        end_b,
                                        false,
                                    );
                                }
                            } else if dashes_num == Some("2") || open_palm_mute[dir_staff].is_some()
                            {
                                if let Some((sm, sb)) = open_palm_mute[dir_staff].take() {
                                    let end_b = if cur_beat > Ratio::new(0, 1) {
                                        cur_beat
                                    } else {
                                        doc.effective_time(target_p_idx, m_idx).measure_duration()
                                    };
                                    doc.add_spanner(
                                        SpannerKind::PalmMute,
                                        target_p_idx,
                                        sm,
                                        sb,
                                        cur_m_id,
                                        end_b,
                                        false,
                                    );
                                }
                            } else if let Some((kind, sm, sb)) = open_tempo_span.take() {
                                let end_b = if cur_beat > Ratio::new(0, 1) {
                                    cur_beat
                                } else {
                                    doc.effective_time(top_p_idx, m_idx).measure_duration()
                                };
                                doc.add_spanner(kind, top_p_idx, sm, sb, top_m_id, end_b, false);
                            }
                        }
                        if let Some(bpm) = child
                            .children()
                            .find(|n| n.has_tag_name("sound"))
                            .and_then(|s| s.attribute("tempo"))
                            .and_then(|s| s.parse::<f64>().ok())
                        {
                            let bpm_u16 = (bpm.round() as i32).clamp(30, 280) as u16;
                            if m_idx == 0 && p_idx == 0 {
                                doc.meta.initial_tempo_bpm = bpm_u16;
                            } else if m_idx > 0 {
                                for attr in &mut m_attrs {
                                    attr.tempo_bpm = Some(bpm_u16);
                                }
                            }
                        }
                    }
                    "harmony" => {
                        let root_step = child
                            .children()
                            .find(|n| n.has_tag_name("root"))
                            .and_then(|r| child_text(r, "root-step"))
                            .unwrap_or_else(|| "C".to_owned());
                        let root_alter = child
                            .children()
                            .find(|n| n.has_tag_name("root"))
                            .and_then(|r| child_text(r, "root-alter"))
                            .and_then(|s| s.parse::<i8>().ok())
                            .unwrap_or(0);
                        let kind_node = child.children().find(|n| n.has_tag_name("kind"));
                        let label = kind_node
                            .and_then(|k| k.attribute("text"))
                            .filter(|s| !s.is_empty())
                            .map(str::to_owned)
                            .unwrap_or_else(|| {
                                let acc = match root_alter {
                                    -1 => "b",
                                    1 => "#",
                                    _ => "",
                                };
                                let kind_val = kind_node.and_then(|k| k.text()).unwrap_or("");
                                format!("{root_step}{acc}{}", short_chord_kind(kind_val))
                            });
                        let fretboard = child
                            .children()
                            .find(|n| n.has_tag_name("frame"))
                            .and_then(|fr| {
                                let n_str = child_text(fr, "frame-strings")
                                    .and_then(|s| s.trim().parse::<usize>().ok())
                                    .unwrap_or(6)
                                    .clamp(4, 8);
                                let first_fret = child_text(fr, "first-fret")
                                    .and_then(|s| s.trim().parse::<u8>().ok())
                                    .unwrap_or(1)
                                    .max(1);
                                let mut string_frets = vec![-1i8; n_str];
                                let mut any_note = false;
                                for fnote in fr.children().filter(|n| n.has_tag_name("frame-note"))
                                {
                                    let s = child_text(fnote, "string")
                                        .and_then(|s| s.trim().parse::<usize>().ok())
                                        .filter(|&v| v >= 1 && v <= n_str);
                                    let f = child_text(fnote, "fret")
                                        .and_then(|s| s.trim().parse::<i32>().ok());
                                    if let (Some(sv), Some(fv)) = (s, f) {
                                        let idx = n_str - sv;
                                        let rel = if fv <= 0 {
                                            0
                                        } else if first_fret > 1 && fv >= first_fret as i32 {
                                            (fv - first_fret as i32 + 1).clamp(1, 5) as i8
                                        } else {
                                            fv.clamp(1, 5) as i8
                                        };
                                        string_frets[idx] = rel;
                                        any_note = true;
                                    }
                                }
                                any_note.then(|| ChordFretboard::new(first_fret, string_frets))
                            });
                        let beat_offset =
                            Ratio::new(cursor_divs.max(0) as u32, divisions.max(1) * 4);
                        doc.parts[staff_part_indices[0]].measures[m_idx]
                            .chords
                            .push(AnchoredChordSymbol {
                                beat_offset,
                                text: label,
                                fretboard,
                            });
                    }
                    "barline" => {
                        if let Some(rep) = child.children().find(|n| n.has_tag_name("repeat")) {
                            match rep.attribute("direction") {
                                Some("forward") => m_repeat.start = true,
                                Some("backward") => m_repeat.end = true,
                                _ => {}
                            }
                        }
                        if let Some(end) = child.children().find(|n| n.has_tag_name("ending")) {
                            let parsed_volta = end
                                .attribute("number")
                                .and_then(|s| s.split(',').next())
                                .and_then(|s| s.trim().parse::<u8>().ok());
                            match end.attribute("type") {
                                Some("start") => {
                                    if let Some(num) = parsed_volta {
                                        m_repeat.volta = Some(num);
                                        active_volta = Some(num);
                                    }
                                }
                                Some("stop") | Some("discontinue") => {
                                    if let Some(num) = parsed_volta {
                                        m_repeat.volta = Some(num);
                                    }
                                    active_volta = None;
                                }
                                _ => {
                                    if let Some(num) = parsed_volta {
                                        m_repeat.volta = Some(num);
                                    }
                                }
                            }
                        }
                    }
                    "backup" => {
                        let d = child_text(child, "duration")
                            .and_then(|s| s.trim().parse::<i64>().ok())
                            .unwrap_or(0);
                        cursor_divs = (cursor_divs - d).max(0);
                    }
                    "forward" => {
                        let d = child_text(child, "duration")
                            .and_then(|s| s.trim().parse::<i64>().ok())
                            .unwrap_or(0);
                        cursor_divs += d;
                        max_cursor_divs = max_cursor_divs.max(cursor_divs);
                    }
                    "note" => {
                        let is_chord = child.children().any(|n| n.has_tag_name("chord"));
                        let staff_idx = child_text(child, "staff")
                            .and_then(|s| s.trim().parse::<usize>().ok())
                            .unwrap_or(1)
                            .saturating_sub(1)
                            .min(staff_count - 1);
                        let target_p_idx = staff_part_indices[staff_idx];
                        let raw_voice = child_text(child, "voice")
                            .map(|s| s.trim().to_owned())
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| "1".to_owned());

                        let is_rest = child.children().any(|n| n.has_tag_name("rest"));
                        let notations_node = child.children().find(|n| n.has_tag_name("notations"));
                        let technical_node = notations_node
                            .and_then(|not| not.children().find(|n| n.has_tag_name("technical")));
                        let technical_fret: Option<FretPosition> =
                            technical_node.and_then(|tech| {
                                let s = child_text(tech, "string")?
                                    .trim()
                                    .parse::<u8>()
                                    .ok()
                                    .filter(|&v| (1..=8).contains(&v))?;
                                let f = child_text(tech, "fret")?
                                    .trim()
                                    .parse::<u8>()
                                    .ok()
                                    .filter(|&v| v <= 29)?;
                                Some(FretPosition::new(s, f))
                            });
                        let notehead_node = child.children().find(|n| n.has_tag_name("notehead"));
                        let notehead_hint = notehead_node
                            .and_then(|n| n.text())
                            .map(|s| s.trim().to_owned());
                        let eff_clef_here = doc.effective_clef(target_p_idx, m_idx);
                        let part_is_perc = eff_clef_here == Clef::Percussion
                            || doc.parts[target_p_idx].effective_midi_channel(target_p_idx) == 9;
                        let mut imported_technique = GuitarTechnique::default();
                        if notehead_node.and_then(|n| n.attribute("parentheses")) == Some("yes") {
                            imported_technique.ghost_note = true;
                        }
                        let mut tech_hopo_start = false;
                        let mut tech_hopo_stop = false;
                        if let Some(tech) = technical_node {
                            if let Some(bend) = tech.children().find(|n| n.has_tag_name("bend")) {
                                if let Some(alter) = child_text(bend, "bend-alter")
                                    .and_then(|s| s.trim().parse::<f32>().ok())
                                {
                                    let q = (alter.abs() * 2.0).round() as u8;
                                    if q > 0 {
                                        imported_technique.bend_quarter_tones = q.min(12);
                                    }
                                }
                                if bend.children().any(|n| n.has_tag_name("release")) {
                                    imported_technique.bend_release = true;
                                }
                            }
                            if let Some(hm) = tech.children().find(|n| n.has_tag_name("harmonic")) {
                                imported_technique.harmonic =
                                    Some(if hm.children().any(|n| n.has_tag_name("artificial")) {
                                        GuitarHarmonicKind::Artificial
                                    } else {
                                        GuitarHarmonicKind::Natural
                                    });
                            }
                            for hp in tech.children().filter(|n| {
                                n.has_tag_name("hammer-on") || n.has_tag_name("pull-off")
                            }) {
                                match hp.attribute("type") {
                                    Some("start") => {
                                        imported_technique.hammer_pull = true;
                                        tech_hopo_start = true;
                                    }
                                    Some("stop") => {
                                        tech_hopo_stop = true;
                                    }
                                    _ => {}
                                }
                            }
                            if tech.children().any(|n| n.has_tag_name("tap")) {
                                imported_technique.tap = true;
                            }
                        }
                        if let Some(not) = notations_node {
                            if not.children().any(|n| {
                                n.has_tag_name("slide") && n.attribute("type") == Some("start")
                            }) {
                                imported_technique.slide = Some(GuitarSlideKind::LegatoUp);
                            }
                            if not
                                .children()
                                .find(|n| n.has_tag_name("ornaments"))
                                .is_some_and(|o| o.children().any(|n| n.has_tag_name("wavy-line")))
                            {
                                imported_technique.vibrato = true;
                            }
                            if not.children().any(|n| {
                                n.has_tag_name("other-notation")
                                    && n.text()
                                        .is_some_and(|t| t.trim().eq_ignore_ascii_case("let-ring"))
                            }) {
                                imported_technique.let_ring = true;
                            }
                            if eff_clef_here == Clef::Tab {
                                if let Some(arp) =
                                    not.children().find(|n| n.has_tag_name("arpeggiate"))
                                {
                                    match arp.attribute("direction") {
                                        Some("down") => {
                                            imported_technique.brush =
                                                Some(GuitarBrushDirection::Down);
                                        }
                                        Some("up") => {
                                            imported_technique.brush =
                                                Some(GuitarBrushDirection::Up);
                                        }
                                        _ => {}
                                    }
                                }
                            }
                        }
                        if !part_is_perc {
                            if let Some(nh) = notehead_hint.as_deref() {
                                let lo = nh.trim().to_ascii_lowercase();
                                if lo == "x" || lo == "cross" {
                                    imported_technique.dead_note = true;
                                } else if lo == "diamond" && imported_technique.harmonic.is_none() {
                                    imported_technique.harmonic = Some(GuitarHarmonicKind::Natural);
                                }
                            }
                        }
                        if child
                            .children()
                            .find(|n| n.has_tag_name("play"))
                            .and_then(|pl| child_text(pl, "mute"))
                            .is_some_and(|m| m.trim().eq_ignore_ascii_case("palm"))
                        {
                            imported_technique.palm_mute = true;
                        }
                        let pitch_opt = if is_rest {
                            None
                        } else {
                            child
                                .children()
                                .find(|n| n.has_tag_name("pitch"))
                                .and_then(|p| {
                                    let step_ch = child_text(p, "step")?.chars().next()?;
                                    let step = DiatonicStep::from_char(step_ch)?;
                                    let alter = child_text(p, "alter")
                                        .and_then(|s| s.trim().parse::<f32>().ok())
                                        .map(|f| (f.round() as i8).clamp(-2, 2))
                                        .unwrap_or(0);
                                    let oct = child_text(p, "octave")
                                        .and_then(|s| s.trim().parse::<i8>().ok())
                                        .map(|o| o.clamp(-1, 9))
                                        .unwrap_or(4);
                                    Some(Pitch::new(step, alter, oct))
                                })
                                .or_else(|| {
                                    child
                                        .children()
                                        .find(|n| n.has_tag_name("unpitched"))
                                        .and_then(|u| {
                                            let step_ch =
                                                child_text(u, "display-step")?.chars().next()?;
                                            let step = DiatonicStep::from_char(step_ch)?;
                                            let oct = child_text(u, "display-octave")
                                                .and_then(|s| s.trim().parse::<i8>().ok())
                                                .map(|o| o.clamp(-1, 9))
                                                .unwrap_or(4);
                                            Some(drum_pitch_from_unpitched_display(
                                                step,
                                                oct,
                                                notehead_hint.as_deref(),
                                            ))
                                        })
                                })
                                .or_else(|| {
                                    technical_fret.map(|fp| {
                                        let midi = fp.midi_pitch_with_tuning(
                                            &staff_tunings[staff_idx],
                                            staff_capos[staff_idx],
                                        );
                                        Pitch::from_midi_with_key(
                                            midi,
                                            doc.effective_key(target_p_idx, m_idx),
                                        )
                                    })
                                })
                        };

                        let make_imported_note = |pitch: Pitch, tie: bool| -> NoteData {
                            let mut nd = NoteData::with_tie(pitch, tie);
                            nd.fretted = technical_fret;
                            nd.technique = imported_technique;
                            nd
                        };

                        let is_grace = child.children().find(|n| n.has_tag_name("grace"));
                        if let Some(gr_node) = is_grace {
                            if let Some(pitch) = pitch_opt {
                                let slashed = gr_node.attribute("slash") == Some("yes");
                                pending_graces
                                    .entry((staff_idx, raw_voice))
                                    .or_default()
                                    .push(GraceNote { pitch, slashed });
                            }
                            continue;
                        }

                        if is_chord {
                            let chord_tie_start = child.children().any(|n| {
                                n.has_tag_name("tie") && n.attribute("type") == Some("start")
                            });
                            if let Some(pitch) = pitch_opt {
                                if let Some(prev_id) = chord_event_by_staff[staff_idx] {
                                    if let Some(prev_ev) = doc.events.get_mut(prev_id) {
                                        let new_note = make_imported_note(pitch, chord_tie_start);
                                        match &mut prev_ev.kind {
                                            EventKind::Note(existing) => {
                                                let first = *existing;
                                                prev_ev.kind =
                                                    EventKind::Chord(vec![first, new_note]);
                                            }
                                            EventKind::Chord(notes) => {
                                                notes.push(new_note);
                                            }
                                            EventKind::Rest => {}
                                        }
                                        if chord_tie_start {
                                            prev_ev.tie_to_next = true;
                                        }
                                    }
                                } else if let Some((_, c_onset, c_dur, c_dots, c_adv)) =
                                    last_non_chord_info
                                {
                                    // Cross-staff chord note: emit on `staff_idx` at exact `c_onset`.
                                    let v_idx = if let Some(free_lane) = voice_written_divs
                                        [staff_idx]
                                        .iter()
                                        .position(|&w| w <= c_onset)
                                    {
                                        free_lane
                                    } else {
                                        let new_idx = voice_keys[staff_idx].len();
                                        voice_keys[staff_idx]
                                            .push(format!("{raw_voice}#x{new_idx}"));
                                        voice_written_divs[staff_idx].push(0);
                                        new_idx
                                    };
                                    let written = voice_written_divs[staff_idx][v_idx];
                                    if c_onset > written {
                                        let gap_divs = (c_onset - written) as u32;
                                        let gap_ratio = Ratio::new(gap_divs, divisions.max(1) * 4);
                                        for (atom, atom_dots) in
                                            split_duration_into_standard_atoms(gap_ratio)
                                        {
                                            doc.push_event(
                                                target_p_idx,
                                                m_idx,
                                                v_idx,
                                                TimedEvent {
                                                    duration: atom,
                                                    dots: atom_dots,
                                                    kind: EventKind::Rest,
                                                    articulations: ArticulationSet::empty(),
                                                    ornaments: OrnamentSet::empty(),
                                                    grace_notes: Vec::new(),
                                                    dynamic: None,
                                                    tie_to_next: false,
                                                    slur: SlurRole::None,
                                                },
                                            );
                                        }
                                        voice_written_divs[staff_idx][v_idx] = c_onset;
                                    }
                                    let ev_id = doc.push_event(
                                        target_p_idx,
                                        m_idx,
                                        v_idx,
                                        TimedEvent {
                                            duration: c_dur,
                                            dots: c_dots,
                                            kind: EventKind::Note(make_imported_note(
                                                pitch,
                                                chord_tie_start,
                                            )),
                                            articulations: ArticulationSet::empty(),
                                            ornaments: OrnamentSet::empty(),
                                            grace_notes: Vec::new(),
                                            dynamic: None,
                                            tie_to_next: chord_tie_start,
                                            slur: SlurRole::None,
                                        },
                                    );
                                    staff_has_notes[staff_idx] = true;
                                    voice_written_divs[staff_idx][v_idx] += c_adv;
                                    chord_event_by_staff[staff_idx] = Some(ev_id);
                                    last_event_by_staff[staff_idx] = Some(ev_id);
                                } else if let Some(prev_id) = last_event_by_staff_voice
                                    .get(&(staff_idx, raw_voice))
                                    .copied()
                                    .or(last_event_by_staff[staff_idx])
                                {
                                    if let Some(prev_ev) = doc.events.get_mut(prev_id) {
                                        let new_note = make_imported_note(pitch, chord_tie_start);
                                        match &mut prev_ev.kind {
                                            EventKind::Note(existing) => {
                                                let first = *existing;
                                                prev_ev.kind =
                                                    EventKind::Chord(vec![first, new_note]);
                                            }
                                            EventKind::Chord(notes) => {
                                                notes.push(new_note);
                                            }
                                            EventKind::Rest => {}
                                        }
                                        if chord_tie_start {
                                            prev_ev.tie_to_next = true;
                                        }
                                    }
                                }
                            }
                            continue;
                        }

                        let onset_divs = cursor_divs;
                        let dur_divs = child_text(child, "duration")
                            .and_then(|s| s.trim().parse::<u32>().ok())
                            .filter(|&d| d > 0);
                        let is_whole_bar_rest = child.children().any(|n| {
                            n.has_tag_name("rest") && n.attribute("measure") == Some("yes")
                        });
                        let (duration, dots, adv_divs) = if let Some(dd) = dur_divs {
                            let (r, dt) = divs_to_duration(dd, divisions);
                            (r, dt, dd as i64)
                        } else if is_whole_bar_rest {
                            let r = doc
                                .effective_time(staff_part_indices[0], m_idx)
                                .measure_duration();
                            let dt = decompose_duration(r).map(|(_, d)| d).unwrap_or(0);
                            let approx = ((*r.numer() as i64) * (divisions as i64) * 4)
                                / (*r.denom() as i64).max(1);
                            (r, dt, approx.max(1))
                        } else {
                            let denom = child_text(child, "type")
                                .map(|s| xml_type_to_denom(&s))
                                .unwrap_or(4);
                            let dot_cnt = child
                                .children()
                                .filter(|n| n.has_tag_name("dot"))
                                .count()
                                .min(2) as u8;
                            let r = duration_from_denom_and_dots(denom, dot_cnt);
                            let approx = ((*r.numer() as i64) * (divisions as i64) * 4)
                                / (*r.denom() as i64).max(1);
                            (r, dot_cnt, approx.max(1))
                        };
                        cursor_divs += adv_divs;
                        max_cursor_divs = max_cursor_divs.max(cursor_divs);

                        // Map `(staff_idx, raw_voice)` cleanly to a compact per-staff voice lane,
                        // allocating a fresh lane if `<backup>` rewound within the same voice tag.
                        let v_idx = if let Some(existing) =
                            voice_keys[staff_idx].iter().position(|k| k == &raw_voice)
                        {
                            if voice_written_divs[staff_idx][existing] <= onset_divs {
                                existing
                            } else if let Some(free_lane) = voice_written_divs[staff_idx]
                                .iter()
                                .position(|&w| w <= onset_divs)
                            {
                                free_lane
                            } else {
                                let new_idx = voice_keys[staff_idx].len();
                                voice_keys[staff_idx].push(format!("{raw_voice}#{new_idx}"));
                                voice_written_divs[staff_idx].push(0);
                                new_idx
                            }
                        } else {
                            let new_idx = voice_keys[staff_idx].len();
                            voice_keys[staff_idx].push(raw_voice.clone());
                            voice_written_divs[staff_idx].push(0);
                            new_idx
                        };

                        // Pad any `<forward>` or mid-measure voice entry gap with exact rests so
                        // this note's rational beat onset matches MusicXML Ground Truth 100%.
                        let written = voice_written_divs[staff_idx][v_idx];
                        if onset_divs > written {
                            let gap_divs = (onset_divs - written) as u32;
                            let gap_ratio = Ratio::new(gap_divs, divisions.max(1) * 4);
                            for (atom, atom_dots) in split_duration_into_standard_atoms(gap_ratio) {
                                doc.push_event(
                                    target_p_idx,
                                    m_idx,
                                    v_idx,
                                    TimedEvent {
                                        duration: atom,
                                        dots: atom_dots,
                                        kind: EventKind::Rest,
                                        articulations: ArticulationSet::empty(),
                                        ornaments: OrnamentSet::empty(),
                                        grace_notes: Vec::new(),
                                        dynamic: None,
                                        tie_to_next: false,
                                        slur: SlurRole::None,
                                    },
                                );
                            }
                            voice_written_divs[staff_idx][v_idx] = onset_divs;
                        }

                        let tie_to_next = child
                            .children()
                            .any(|n| n.has_tag_name("tie") && n.attribute("type") == Some("start"));
                        let mut slur = SlurRole::None;
                        let mut articulations = ArticulationSet::empty();
                        let mut ornaments = OrnamentSet::empty();
                        if let Some(notations) =
                            child.children().find(|n| n.has_tag_name("notations"))
                        {
                            let mut has_start = tech_hopo_start;
                            let mut has_stop = tech_hopo_stop;
                            for sl in notations.children().filter(|n| n.has_tag_name("slur")) {
                                match sl.attribute("type") {
                                    Some("start") => has_start = true,
                                    Some("stop") => has_stop = true,
                                    _ => {}
                                }
                            }
                            slur = match (has_start, has_stop) {
                                (true, true) => SlurRole::StartAndEnd,
                                (true, false) => SlurRole::Start,
                                (false, true) => SlurRole::End,
                                (false, false) => SlurRole::None,
                            };
                            if let Some(arts) = notations
                                .children()
                                .find(|n| n.has_tag_name("articulations"))
                            {
                                if arts.children().any(|n| n.has_tag_name("staccato")) {
                                    articulations |= ArticulationSet::STACCATO;
                                }
                                if arts.children().any(|n| n.has_tag_name("accent")) {
                                    articulations |= ArticulationSet::ACCENT;
                                }
                                if arts.children().any(|n| n.has_tag_name("tenuto")) {
                                    articulations |= ArticulationSet::TENUTO;
                                }
                            }
                            if notations.children().any(|n| n.has_tag_name("fermata")) {
                                articulations |= ArticulationSet::FERMATA;
                            }
                            if let Some(orns) =
                                notations.children().find(|n| n.has_tag_name("ornaments"))
                            {
                                if orns.children().any(|n| n.has_tag_name("trill-mark")) {
                                    ornaments |= OrnamentSet::TRILL;
                                }
                                if orns.children().any(|n| {
                                    n.has_tag_name("mordent") || n.has_tag_name("inverted-mordent")
                                }) {
                                    ornaments |= OrnamentSet::MORDENT;
                                }
                                if orns.children().any(|n| {
                                    n.has_tag_name("turn") || n.has_tag_name("inverted-turn")
                                }) {
                                    ornaments |= OrnamentSet::TURN;
                                }
                                if let Some(trem) =
                                    orns.children().find(|n| n.has_tag_name("tremolo"))
                                {
                                    match trem.text().map(str::trim) {
                                        Some("1") => ornaments |= OrnamentSet::TREMOLO_1,
                                        Some("2") => ornaments |= OrnamentSet::TREMOLO_2,
                                        Some("3") => ornaments |= OrnamentSet::TREMOLO_3,
                                        _ => ornaments |= OrnamentSet::TREMOLO_2,
                                    }
                                }
                            }
                            if imported_technique.brush.is_none()
                                && notations.children().any(|n| n.has_tag_name("arpeggiate"))
                            {
                                ornaments |= OrnamentSet::ARPEGGIO;
                            }
                            if notations.children().any(|n| n.has_tag_name("glissando")) {
                                ornaments |= OrnamentSet::GLISSANDO;
                            }
                        }

                        let graces = pending_graces
                            .remove(&(staff_idx, raw_voice.clone()))
                            .unwrap_or_default();
                        let dyn_mark = if pitch_opt.is_some() {
                            pending_dynamic_by_staff[staff_idx].take()
                        } else {
                            None
                        };
                        let ev = TimedEvent {
                            duration,
                            dots,
                            kind: match pitch_opt {
                                Some(p) => EventKind::Note(make_imported_note(p, tie_to_next)),
                                None => EventKind::Rest,
                            },
                            articulations,
                            ornaments,
                            grace_notes: graces,
                            dynamic: dyn_mark,
                            tie_to_next,
                            slur,
                        };
                        let ev_idx = doc.parts[target_p_idx].measures[m_idx]
                            .voices
                            .get(v_idx)
                            .map(|v| v.events.len())
                            .unwrap_or(0);
                        let ev_id = doc.push_event(target_p_idx, m_idx, v_idx, ev);
                        staff_has_notes[staff_idx] = true;
                        voice_written_divs[staff_idx][v_idx] += adv_divs;
                        last_event_by_staff_voice.insert((staff_idx, raw_voice), ev_id);
                        last_event_by_staff[staff_idx] = Some(ev_id);
                        last_non_chord_info =
                            Some((staff_idx, onset_divs, duration, dots, adv_divs));
                        chord_event_by_staff.fill(None);
                        chord_event_by_staff[staff_idx] = Some(ev_id);

                        for lyr_node in child.children().filter(|n| n.has_tag_name("lyric")) {
                            let mut combined = String::new();
                            for c in lyr_node.children() {
                                if c.has_tag_name("text") || c.has_tag_name("elision") {
                                    if let Some(t) = c.text() {
                                        combined.push_str(t);
                                    }
                                }
                            }
                            let trimmed_lyr = combined.trim();
                            if !trimmed_lyr.is_empty() {
                                let mut verse = lyr_node
                                    .attribute("number")
                                    .and_then(|s| s.parse::<u8>().ok())
                                    .unwrap_or(1)
                                    .max(1);
                                let syll = child_text(lyr_node, "syllabic").unwrap_or_default();
                                let hyphenated = syll == "begin" || syll == "middle";
                                let attach_idx = if v_idx == 0 {
                                    ev_idx
                                } else {
                                    doc.parts[target_p_idx].measures[m_idx]
                                        .voices
                                        .first()
                                        .map(|v| {
                                            let mut acc = Ratio::new(0, 1);
                                            let target_off = Ratio::new(
                                                onset_divs.max(0) as u32,
                                                divisions.max(1) * 4,
                                            );
                                            let mut best_i = 0usize;
                                            for (i, &eid) in v.events.iter().enumerate() {
                                                if acc <= target_off {
                                                    best_i = i;
                                                }
                                                if let Some(e0) = doc.events.get(eid) {
                                                    acc += e0.duration;
                                                }
                                            }
                                            best_i
                                        })
                                        .unwrap_or(0)
                                };
                                let existing_lyrics =
                                    &mut doc.parts[target_p_idx].measures[m_idx].lyrics;
                                while existing_lyrics
                                    .iter()
                                    .any(|l| l.event_index == attach_idx && l.verse == verse)
                                {
                                    verse = verse.saturating_add(1);
                                }
                                existing_lyrics.push(LyricToken::new(
                                    attach_idx,
                                    trimmed_lyr.to_owned(),
                                    hyphenated,
                                    verse,
                                ));
                            }
                        }
                    }
                    _ => {}
                }
            }

            if m_idx == 0 {
                set_initial_meta = true;
            }
            for &sp_idx in &staff_part_indices {
                doc.parts[sp_idx].measures[m_idx]
                    .chords
                    .sort_by_key(|c| c.beat_offset);
            }

            // Attach any trailing end-of-measure after-grace notes (Nachschlag / trill terminations)
            // onto the preceding event in the matching voice/staff so they are never dropped.
            if !pending_graces.is_empty() {
                for ((g_staff, g_voice), graces) in pending_graces.drain() {
                    if let Some(prev_id) = last_event_by_staff_voice
                        .get(&(g_staff, g_voice))
                        .copied()
                        .or(last_event_by_staff[g_staff])
                    {
                        if let Some(prev_ev) = doc.events.get_mut(prev_id) {
                            prev_ev.grace_notes.extend(graces);
                        }
                    }
                }
            }

            // Detect pickup / incomplete split measures (ignoring bars padded to full length by `<forward>`).
            let max_written_divs = voice_written_divs
                .iter()
                .flat_map(|v| v.iter().copied())
                .max()
                .unwrap_or(0);
            let effective_bar_divs = max_cursor_divs.max(max_written_divs);
            let expected_dur = doc
                .effective_time(staff_part_indices[0], m_idx)
                .measure_duration();
            let actual_dur = if effective_bar_divs > 0 {
                Ratio::new(effective_bar_divs as u32, divisions.max(1) * 4)
            } else {
                expected_dur
            };
            let auto_pickup = effective_bar_divs > 0
                && actual_dur < expected_dur
                && (m_idx == 0
                    || implicit_pickup
                    || parsed_num == Some(0)
                    || m_repeat.start
                    || m_repeat.end);
            if auto_pickup {
                for &sp_idx in &staff_part_indices {
                    doc.parts[sp_idx].measures[m_idx].is_pickup = true;
                }
            }

            // Ensure every staff in a multi-staff part has at least a full-bar rest if silent.
            let fill_dur = if doc.parts[staff_part_indices[0]].measures[m_idx].is_pickup {
                actual_dur
            } else {
                expected_dur
            };
            for (s, &sp_idx) in staff_part_indices.iter().enumerate() {
                if doc.parts[sp_idx].measures[m_idx]
                    .voices
                    .first()
                    .is_none_or(|v| v.events.is_empty())
                {
                    for (atom, atom_dots) in split_duration_into_standard_atoms(fill_dur) {
                        doc.push_event(
                            sp_idx,
                            m_idx,
                            0,
                            TimedEvent {
                                duration: atom,
                                dots: atom_dots,
                                kind: EventKind::Rest,
                                articulations: ArticulationSet::empty(),
                                ornaments: OrnamentSet::empty(),
                                grace_notes: Vec::new(),
                                dynamic: None,
                                tie_to_next: false,
                                slur: SlurRole::None,
                            },
                        );
                    }
                }
                let attrs = m_attrs[s];
                if attrs.clef.is_some()
                    || attrs.key.is_some()
                    || attrs.time.is_some()
                    || attrs.tempo_bpm.is_some()
                {
                    doc.parts[sp_idx].measures[m_idx].attributes_change = Some(attrs);
                }
                if !m_repeat.is_empty() {
                    doc.parts[sp_idx].measures[m_idx].repeat = m_repeat;
                }
            }
        }
    }

    if doc.parts.is_empty() {
        return Err(FormatError::Parse("MusicXML contains no parts".to_owned()));
    }

    Ok(doc)
}

fn child_text(node: Node<'_, '_>, tag: &str) -> Option<String> {
    node.children()
        .find(|n| n.has_tag_name(tag))
        .and_then(|n| n.text())
        .map(str::to_owned)
}

fn split_chord_symbol(label: &str) -> (char, i8, &'static str) {
    let mut chars = label.trim().chars();
    let first = chars.next().map(|c| c.to_ascii_uppercase());
    if !matches!(first, Some('A'..='G')) {
        return ('C', 0, "none");
    }
    let root = first.unwrap_or('C');
    let mut rest = chars.as_str();
    let alter = if let Some(r) = rest.strip_prefix('#').or_else(|| rest.strip_prefix('♯')) {
        rest = r;
        1
    } else if let Some(r) = rest.strip_prefix('b').or_else(|| rest.strip_prefix('♭')) {
        rest = r;
        -1
    } else {
        0
    };
    let kind = match rest {
        "maj7" => "major-seventh",
        "m7" => "minor-seventh",
        "m7b5" => "half-diminished",
        "dim" | "dim7" => "diminished",
        "m" | "min" => "minor",
        "7" => "dominant",
        _ => "major",
    };
    (root, alter, kind)
}

fn short_chord_kind(kind_val: &str) -> &'static str {
    match kind_val.trim() {
        "minor" => "m",
        "minor-seventh" => "m7",
        "major-seventh" => "maj7",
        "dominant" => "7",
        "half-diminished" => "m7b5",
        "diminished" => "dim",
        _ => "",
    }
}
