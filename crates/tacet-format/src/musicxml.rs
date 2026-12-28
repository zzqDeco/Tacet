//! MusicXML 4.0 (`.musicxml`) and compressed `.mxl` bidirectional codec.

use std::fmt::Write as _;

use num_rational::Ratio;
use roxmltree::{Document, Node, ParsingOptions};
use tacet_ir::{
    decompose_duration, decompose_tuplet, duration_from_denom_and_dots, AnchoredChordSymbol,
    ArticulationSet, Clef, DiatonicStep, DynamicMark, EventKind, GraceNote, KeySignature,
    LyricToken, MeasureAttributes, MeasureRepeat, NavigationMark, NoteData, OrnamentSet, Pitch,
    ScoreDocument, ScoreMetadata, SlurRole, SpannerKind, TimeSignature, TimedEvent,
};

use crate::mxl_zip::{extract_mxl_musicxml, write_mxl_archive};
use crate::FormatError;

/// Exact divisions per quarter note: cleanly divides 1/1..1/32, triplets (/3), and quintuplets (/5).
const DIVISIONS_PER_QUARTER: u32 = 960;

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn duration_to_divs(dur: Ratio<u32>) -> i64 {
    let whole_divs = (DIVISIONS_PER_QUARTER * 4) as i64;
    (*dur.numer() as i64 * whole_divs + (*dur.denom() as i64 / 2)) / (*dur.denom() as i64).max(1)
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

fn write_clef_xml(out: &mut String, clef: Clef) {
    let (sign, line) = match clef {
        Clef::Treble => ("G", 2),
        Clef::Bass => ("F", 4),
        Clef::Alto => ("C", 3),
    };
    let _ = writeln!(out, "        <clef>");
    let _ = writeln!(out, "          <sign>{sign}</sign>");
    let _ = writeln!(out, "          <line>{line}</line>");
    let _ = writeln!(out, "        </clef>");
}

/// Exports a `ScoreDocument` as a MusicXML 4.0 `<score-partwise>` document.
pub fn export_musicxml(doc: &ScoreDocument) -> String {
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
        let _ = writeln!(
            out,
            r#"    <score-part id="{pid}"><part-name>{}</part-name></score-part>"#,
            xml_escape(&part.name)
        );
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
                        "        <divisions>{DIVISIONS_PER_QUARTER}</divisions>"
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
                    write_clef_xml(&mut out, attrs_chg.clef.unwrap_or(part.initial_clef));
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

                    let divs = duration_to_divs(ev.duration).max(1);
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
                         pitch_opt: Option<Pitch>,
                         note_idx: usize,
                         is_chord_cont: bool| {
                            let note_tie_start = ev.is_note_tied(note_idx);
                            let note_tie_stop = pitch_opt
                                .map(|p| prev_ties.contains(&p.to_midi()))
                                .unwrap_or(false);
                            if note_tie_start {
                                if let Some(p) = pitch_opt {
                                    next_ties.insert(p.to_midi());
                                }
                            }
                            let _ = writeln!(out, "      <note>");
                            if is_chord_cont {
                                let _ = writeln!(out, "        <chord/>");
                            }
                            if let Some(pitch) = pitch_opt {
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
                            if let Some((actual, normal)) = tuplet_opt {
                                let _ = writeln!(
                                out,
                                "        <time-modification><actual-notes>{actual}</actual-notes><normal-notes>{normal}</normal-notes></time-modification>"
                            );
                            }
                            let has_notations = note_tie_stop
                                || note_tie_start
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
                                        let _ = writeln!(out, "          </ornaments>");
                                    }
                                    if ev.ornaments.contains(OrnamentSet::ARPEGGIO) {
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
                            let _ = writeln!(out, "      </note>");
                        };

                    match &ev.kind {
                        EventKind::Rest => emit_single_note(&mut out, None, 0, false),
                        EventKind::Note(n) => emit_single_note(&mut out, Some(n.pitch), 0, false),
                        EventKind::Chord(notes) => {
                            for (i, n) in notes.iter().enumerate() {
                                emit_single_note(&mut out, Some(n.pitch), i, i > 0);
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
        let added_p_idx = doc.add_part(pid.clone(), pname, Clef::Treble);
        doc.parts[added_p_idx].midi_channel = part_midi_channels.get(&pid).copied();
        doc.parts[added_p_idx].gm_program = part_gm_programs.get(&pid).copied();
        let mut set_part_clef = false;
        let mut divisions: u32 = 4;
        let mut open_wedge: Option<(SpannerKind, tacet_ir::MeasureId, Ratio<u32>)> = None;
        let mut open_pedal: Option<(tacet_ir::MeasureId, Ratio<u32>)> = None;
        let mut open_ottava: Option<(SpannerKind, tacet_ir::MeasureId, Ratio<u32>)> = None;
        let mut open_tempo_span: Option<(SpannerKind, tacet_ir::MeasureId, Ratio<u32>)> = None;

        for (m_idx, m_node) in part_node
            .children()
            .filter(|n| n.has_tag_name("measure"))
            .enumerate()
        {
            doc.alloc_measure(added_p_idx);
            if m_node.attribute("implicit") == Some("yes") {
                doc.parts[added_p_idx].measures[m_idx].is_pickup = true;
            }
            if let Some(num) = m_node
                .attribute("number")
                .and_then(|s| s.parse::<u32>().ok())
            {
                doc.parts[added_p_idx].measures[m_idx].number = num;
            }

            let mut m_attrs = MeasureAttributes::default();
            let mut m_repeat = MeasureRepeat::default();
            let mut cursor_divs: i64 = 0;
            let mut pending_dynamic: Option<DynamicMark> = None;
            let mut pending_graces: Vec<GraceNote> = Vec::new();
            let mut last_event_by_voice: std::collections::HashMap<usize, tacet_ir::EventId> =
                std::collections::HashMap::new();

            for child in m_node.children().filter(|n| n.is_element()) {
                match child.tag_name().name() {
                    "attributes" => {
                        if let Some(d) = child_text(child, "divisions")
                            .and_then(|s| s.trim().parse::<u32>().ok())
                            .filter(|&d| d > 0)
                        {
                            divisions = d;
                        }
                        if let Some(k) = child
                            .children()
                            .find(|n| n.has_tag_name("key"))
                            .and_then(|kn| child_text(kn, "fifths"))
                            .and_then(|s| s.trim().parse::<i8>().ok())
                        {
                            let ks = KeySignature::new(k);
                            if !set_initial_meta && m_idx == 0 {
                                doc.meta.initial_key = ks;
                            } else if m_idx > 0 {
                                m_attrs.key = Some(ks);
                            }
                        }
                        if let Some(tn) = child.children().find(|n| n.has_tag_name("time")) {
                            let beats = child_text(tn, "beats")
                                .and_then(|s| s.trim().parse::<u8>().ok())
                                .unwrap_or(4);
                            let beat_type = child_text(tn, "beat-type")
                                .and_then(|s| s.trim().parse::<u8>().ok())
                                .unwrap_or(4);
                            let ts = TimeSignature::new(beats, beat_type);
                            if !set_initial_meta && m_idx == 0 {
                                doc.meta.initial_time = ts;
                            } else if m_idx > 0 {
                                m_attrs.time = Some(ts);
                            }
                        }
                        if let Some(cn) = child.children().find(|n| n.has_tag_name("clef")) {
                            let sign = child_text(cn, "sign").unwrap_or_else(|| "G".to_owned());
                            let clef = match sign.trim() {
                                "F" => Clef::Bass,
                                "C" => Clef::Alto,
                                _ => Clef::Treble,
                            };
                            if !set_part_clef {
                                doc.parts[added_p_idx].initial_clef = clef;
                                set_part_clef = true;
                            } else if m_idx > 0 {
                                m_attrs.clef = Some(clef);
                            }
                        }
                        if m_idx == 0 {
                            set_initial_meta = true;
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
                                m_attrs.tempo_bpm = Some(bpm_u16);
                            }
                        }
                    }
                    "direction" => {
                        let cur_m_id = doc.parts[added_p_idx].measures[m_idx].id;
                        let cur_beat = Ratio::new(cursor_divs.max(0) as u32, divisions.max(1) * 4);
                        if let Some(dyn_node) = child
                            .descendants()
                            .find(|n| n.has_tag_name("dynamics"))
                            .and_then(|d| d.children().find(|c| c.is_element()))
                        {
                            pending_dynamic = DynamicMark::from_name(dyn_node.tag_name().name());
                        }
                        if child.descendants().any(|n| n.has_tag_name("segno")) {
                            doc.parts[added_p_idx].measures[m_idx]
                                .navigation
                                .push(NavigationMark::Segno);
                        }
                        if child.descendants().any(|n| n.has_tag_name("coda")) {
                            doc.parts[added_p_idx].measures[m_idx]
                                .navigation
                                .push(NavigationMark::Coda);
                        }
                        for w in child.descendants().filter(|n| n.has_tag_name("words")) {
                            if let Some(txt) = w.text() {
                                if let Some(nav) = NavigationMark::from_name(txt) {
                                    doc.parts[added_p_idx].measures[m_idx].navigation.push(nav);
                                }
                            }
                        }
                        if let Some(wedge) = child.descendants().find(|n| n.has_tag_name("wedge")) {
                            match wedge.attribute("type") {
                                Some("crescendo") => {
                                    open_wedge =
                                        Some((SpannerKind::HairpinCrescendo, cur_m_id, cur_beat));
                                }
                                Some("diminuendo") => {
                                    open_wedge =
                                        Some((SpannerKind::HairpinDiminuendo, cur_m_id, cur_beat));
                                }
                                Some("stop") => {
                                    if let Some((kind, sm, sb)) = open_wedge.take() {
                                        doc.add_spanner(
                                            kind,
                                            added_p_idx,
                                            sm,
                                            sb,
                                            cur_m_id,
                                            cur_beat,
                                            false,
                                        );
                                    }
                                }
                                _ => {}
                            }
                        }
                        if let Some(ped) = child.descendants().find(|n| n.has_tag_name("pedal")) {
                            match ped.attribute("type") {
                                Some("start") => {
                                    open_pedal = Some((cur_m_id, cur_beat));
                                }
                                Some("stop") => {
                                    if let Some((sm, sb)) = open_pedal.take() {
                                        doc.add_spanner(
                                            SpannerKind::Pedal,
                                            added_p_idx,
                                            sm,
                                            sb,
                                            cur_m_id,
                                            cur_beat,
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
                                    doc.parts[added_p_idx].measures[m_idx].rehearsal_mark =
                                        Some(trimmed.to_owned());
                                }
                            }
                        }
                        if let Some(oct) =
                            child.descendants().find(|n| n.has_tag_name("octave-shift"))
                        {
                            match oct.attribute("type") {
                                Some("down") => {
                                    open_ottava = Some((SpannerKind::OttavaUp, cur_m_id, cur_beat));
                                }
                                Some("up") => {
                                    open_ottava =
                                        Some((SpannerKind::OttavaDown, cur_m_id, cur_beat));
                                }
                                Some("stop") => {
                                    if let Some((kind, sm, sb)) = open_ottava.take() {
                                        doc.add_spanner(
                                            kind,
                                            added_p_idx,
                                            sm,
                                            sb,
                                            cur_m_id,
                                            cur_beat,
                                            false,
                                        );
                                    }
                                }
                                _ => {}
                            }
                        }
                        let dashes_type = child
                            .descendants()
                            .find(|n| n.has_tag_name("dashes"))
                            .and_then(|d| d.attribute("type"));
                        let tempo_word_kind = child
                            .descendants()
                            .find(|n| n.has_tag_name("words"))
                            .and_then(|w| w.text())
                            .and_then(|t| {
                                let lo = t.trim().to_ascii_lowercase();
                                if lo.starts_with("rit") || lo.starts_with("rall") {
                                    Some(SpannerKind::Ritardando)
                                } else if lo.starts_with("accel") {
                                    Some(SpannerKind::Accelerando)
                                } else {
                                    None
                                }
                            });
                        if let Some(kind) = tempo_word_kind {
                            if dashes_type == Some("start") {
                                open_tempo_span = Some((kind, cur_m_id, cur_beat));
                            } else {
                                let end_b =
                                    doc.effective_time(added_p_idx, m_idx).measure_duration();
                                doc.add_spanner(
                                    kind,
                                    added_p_idx,
                                    cur_m_id,
                                    cur_beat,
                                    cur_m_id,
                                    end_b,
                                    false,
                                );
                            }
                        } else if dashes_type == Some("stop") {
                            if let Some((kind, sm, sb)) = open_tempo_span.take() {
                                let end_b = if cur_beat > Ratio::new(0, 1) {
                                    cur_beat
                                } else {
                                    doc.effective_time(added_p_idx, m_idx).measure_duration()
                                };
                                doc.add_spanner(kind, added_p_idx, sm, sb, cur_m_id, end_b, false);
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
                                m_attrs.tempo_bpm = Some(bpm_u16);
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
                        let beat_offset =
                            Ratio::new(cursor_divs.max(0) as u32, divisions.max(1) * 4);
                        doc.parts[added_p_idx].measures[m_idx]
                            .chords
                            .push(AnchoredChordSymbol {
                                beat_offset,
                                text: label,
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
                            if let Some(num) = end
                                .attribute("number")
                                .and_then(|s| s.split(',').next())
                                .and_then(|s| s.trim().parse::<u8>().ok())
                            {
                                m_repeat.volta = Some(num);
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
                    }
                    "note" => {
                        let is_chord = child.children().any(|n| n.has_tag_name("chord"));
                        let voice_num = child_text(child, "voice")
                            .and_then(|s| s.trim().parse::<usize>().ok())
                            .unwrap_or(1);
                        let v_idx = voice_num.saturating_sub(1).min(3);

                        let is_rest = child.children().any(|n| n.has_tag_name("rest"));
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
                                        .map(|f| f.round() as i8)
                                        .unwrap_or(0);
                                    let oct = child_text(p, "octave")
                                        .and_then(|s| s.trim().parse::<i8>().ok())
                                        .unwrap_or(4);
                                    Some(Pitch::new(step, alter, oct))
                                })
                        };

                        let is_grace = child.children().find(|n| n.has_tag_name("grace"));
                        if let Some(gr_node) = is_grace {
                            if let Some(pitch) = pitch_opt {
                                let slashed = gr_node.attribute("slash") == Some("yes");
                                pending_graces.push(GraceNote { pitch, slashed });
                            }
                            continue;
                        }

                        if is_chord {
                            let chord_tie_start = child.children().any(|n| {
                                n.has_tag_name("tie") && n.attribute("type") == Some("start")
                            });
                            if let (Some(pitch), Some(&prev_id)) =
                                (pitch_opt, last_event_by_voice.get(&v_idx))
                            {
                                if let Some(prev_ev) = doc.events.get_mut(prev_id) {
                                    let new_note = NoteData::with_tie(pitch, chord_tie_start);
                                    match &mut prev_ev.kind {
                                        EventKind::Note(existing) => {
                                            let first = *existing;
                                            prev_ev.kind = EventKind::Chord(vec![first, new_note]);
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
                            continue;
                        }

                        let dur_divs = child_text(child, "duration")
                            .and_then(|s| s.trim().parse::<u32>().ok());
                        let (duration, dots) = if let Some(dd) = dur_divs {
                            divs_to_duration(dd, divisions)
                        } else {
                            let denom = child_text(child, "type")
                                .map(|s| xml_type_to_denom(&s))
                                .unwrap_or(4);
                            let dot_cnt = child
                                .children()
                                .filter(|n| n.has_tag_name("dot"))
                                .count()
                                .min(2) as u8;
                            (duration_from_denom_and_dots(denom, dot_cnt), dot_cnt)
                        };
                        cursor_divs += dur_divs.unwrap_or(divisions) as i64;

                        let tie_to_next = child
                            .children()
                            .any(|n| n.has_tag_name("tie") && n.attribute("type") == Some("start"));
                        let mut slur = SlurRole::None;
                        let mut articulations = ArticulationSet::empty();
                        let mut ornaments = OrnamentSet::empty();
                        if let Some(notations) =
                            child.children().find(|n| n.has_tag_name("notations"))
                        {
                            let mut has_start = false;
                            let mut has_stop = false;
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
                            if notations.children().any(|n| n.has_tag_name("arpeggiate")) {
                                ornaments |= OrnamentSet::ARPEGGIO;
                            }
                            if notations.children().any(|n| n.has_tag_name("glissando")) {
                                ornaments |= OrnamentSet::GLISSANDO;
                            }
                        }

                        let ev = TimedEvent {
                            duration,
                            dots,
                            kind: match pitch_opt {
                                Some(p) => EventKind::Note(NoteData::with_tie(p, tie_to_next)),
                                None => EventKind::Rest,
                            },
                            articulations,
                            ornaments,
                            grace_notes: std::mem::take(&mut pending_graces),
                            dynamic: pending_dynamic.take(),
                            tie_to_next,
                            slur,
                        };
                        let ev_idx = doc.parts[added_p_idx].measures[m_idx]
                            .voices
                            .get(v_idx)
                            .map(|v| v.events.len())
                            .unwrap_or(0);
                        let ev_id = doc.push_event(added_p_idx, m_idx, v_idx, ev);
                        last_event_by_voice.insert(v_idx, ev_id);

                        if v_idx == 0 {
                            for lyr_node in child.children().filter(|n| n.has_tag_name("lyric")) {
                                if let Some(txt) = child_text(lyr_node, "text") {
                                    let verse = lyr_node
                                        .attribute("number")
                                        .and_then(|s| s.parse::<u8>().ok())
                                        .unwrap_or(1)
                                        .max(1);
                                    let syll = child_text(lyr_node, "syllabic").unwrap_or_default();
                                    let hyphenated = syll == "begin" || syll == "middle";
                                    doc.parts[added_p_idx].measures[m_idx].lyrics.push(
                                        LyricToken::new(
                                            ev_idx,
                                            txt.trim().to_owned(),
                                            hyphenated,
                                            verse,
                                        ),
                                    );
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }

            if m_attrs.clef.is_some()
                || m_attrs.key.is_some()
                || m_attrs.time.is_some()
                || m_attrs.tempo_bpm.is_some()
            {
                doc.parts[added_p_idx].measures[m_idx].attributes_change = Some(m_attrs);
            }
            if !m_repeat.is_empty() {
                doc.parts[added_p_idx].measures[m_idx].repeat = m_repeat;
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
    let mut chars = label.chars();
    let root = chars
        .next()
        .filter(|c| c.is_ascii_alphabetic())
        .map(|c| c.to_ascii_uppercase())
        .unwrap_or('C');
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
