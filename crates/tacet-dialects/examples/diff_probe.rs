//! Headless batch differential-testing probe for Tacet.
//!
//! Reads NDJSON requests from stdin and emits one JSON response per line on stdout,
//! exposing Tacet's canonical IR notes, MusicXML export, engraved staff positions &
//! printed accidental state machine, 2D collision audit, playback repeat/MIDI timeline,
//! Lily-Relative dialect resolution, and smart transposition without linking GPUI.

use std::collections::HashMap;
use std::io::{self, BufRead, Write};

use num_rational::Ratio;
use serde::{Deserialize, Serialize};
use tacet_audio::{compile_score_timeline, expand_playback_measure_order};
use tacet_authoring_api::{DialectContext, TextDialect};
use tacet_dialects::LilyRelativeDialect;
use tacet_engraving::{audit_engraved_score, engrave_score, DrawPrimitive, MusicFontTheme};
use tacet_format::{
    export_musicxml, from_tacet_str, import_abc, import_guitar_pro, import_musicxml, import_mxl,
};
use tacet_ir::{
    transpose_chord_symbol, Clef, DiatonicStep, EventId, EventKind, KeySignature, Pitch,
    ScoreDocument, TimeSignature,
};

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum ProbeRequest {
    AnalyzeScore {
        format: String,
        #[serde(default)]
        path: Option<String>,
        #[serde(default)]
        content: Option<String>,
        #[serde(default = "default_true")]
        include_export: bool,
        #[serde(default = "default_true")]
        include_engrave: bool,
        #[serde(default = "default_true")]
        include_timeline: bool,
    },
    EvalLilyRelative {
        #[serde(default)]
        clef: Option<String>,
        #[serde(default)]
        seed_pitch: Option<String>,
        phrases: Vec<String>,
    },
    EvalTranspose {
        cases: Vec<TransposeCaseReq>,
    },
}

#[derive(Debug, Deserialize)]
struct TransposeCaseReq {
    fifths: i8,
    semitones: i8,
    step: String,
    alter: i8,
    octave: i8,
    chord: String,
    #[serde(default)]
    prefer_flats: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Serialize)]
struct NoteOut {
    step: String,
    alter: i8,
    octave: i8,
    midi: u8,
    tie_to_next: bool,
    vis_staff_pos: i32,
}

#[derive(Debug, Serialize)]
struct EventOut {
    voice_idx: usize,
    event_idx: usize,
    beat_q: [i64; 2],
    onset_q: [i64; 2],
    dur_q: [i64; 2],
    is_rest: bool,
    notes: Vec<NoteOut>,
    printed_accidentals: Vec<i8>,
    grace_count: usize,
}

#[derive(Debug, Serialize)]
struct MeasureOut {
    measure_idx: usize,
    number: u32,
    is_pickup: bool,
    clef: String,
    fifths: i8,
    time_num: u8,
    time_den: u8,
    events: Vec<EventOut>,
}

#[derive(Debug, Serialize)]
struct PartOut {
    part_idx: usize,
    name: String,
    transposition_semitones: i8,
    measures: Vec<MeasureOut>,
}

#[derive(Debug, Serialize)]
struct MidiEventOut {
    start_beat: f64,
    duration_beats: f64,
    midi: u8,
    channel: u8,
}

#[derive(Debug, Serialize)]
struct TimelineOut {
    expanded_measures: Vec<usize>,
    total_beats: f64,
    midi_events: Vec<MidiEventOut>,
}

#[derive(Debug, Serialize)]
struct AnalyzeScoreResponse {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    part_count: usize,
    measure_count: usize,
    note_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    exported_musicxml: Option<String>,
    engrave_violations: Vec<String>,
    parts: Vec<PartOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    concert_pitch_midis: Option<Vec<Vec<u8>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    timeline: Option<TimelineOut>,
}

#[derive(Debug, Serialize)]
struct SimplePitchOut {
    step: String,
    alter: i8,
    octave: i8,
    midi: u8,
}

#[derive(Debug, Serialize)]
struct LilyPhraseOut {
    events: Vec<Vec<SimplePitchOut>>,
    errors: Vec<String>,
}

#[derive(Debug, Serialize)]
struct LilyEvalResponse {
    ok: bool,
    results: Vec<LilyPhraseOut>,
}

#[derive(Debug, Serialize)]
struct TransposeCaseOut {
    new_fifths: i8,
    pitch: SimplePitchOut,
    chord: String,
}

#[derive(Debug, Serialize)]
struct TransposeEvalResponse {
    ok: bool,
    results: Vec<TransposeCaseOut>,
}

fn ratio_to_quarters_pair(r: Ratio<u32>) -> [i64; 2] {
    let q = r * Ratio::new(4, 1);
    [*q.numer() as i64, *q.denom() as i64]
}

fn codepoint_to_accidental_alter(cp: char) -> Option<i8> {
    match cp {
        '\u{e264}' => Some(-2), // AccidentalDoubleFlat
        '\u{e260}' => Some(-1), // AccidentalFlat
        '\u{e261}' => Some(0),  // AccidentalNatural
        '\u{e262}' => Some(1),  // AccidentalSharp
        '\u{e263}' => Some(2),  // AccidentalDoubleSharp
        _ => None,
    }
}

fn load_document(
    format: &str,
    path: Option<&str>,
    content: Option<&str>,
) -> Result<ScoreDocument, String> {
    match format.to_ascii_lowercase().as_str() {
        "gp" | "gp3" | "gp4" | "gp5" => {
            let p = path.ok_or_else(|| "gp requires path".to_owned())?;
            let bytes = std::fs::read(p).map_err(|e| format!("read {p}: {e}"))?;
            import_guitar_pro(&bytes).map_err(|e| e.to_string())
        }
        "mxl" => {
            let p = path.ok_or_else(|| "mxl requires path".to_owned())?;
            let bytes = std::fs::read(p).map_err(|e| format!("read {p}: {e}"))?;
            import_mxl(&bytes).map_err(|e| e.to_string())
        }
        "musicxml" | "xml" => {
            let text = match (content, path) {
                (Some(c), _) => c.to_owned(),
                (None, Some(p)) => {
                    std::fs::read_to_string(p).map_err(|e| format!("read {p}: {e}"))?
                }
                (None, None) => return Err("musicxml requires path or content".to_owned()),
            };
            import_musicxml(&text).map_err(|e| e.to_string())
        }
        "abc" => {
            let text = match (content, path) {
                (Some(c), _) => c.to_owned(),
                (None, Some(p)) => {
                    std::fs::read_to_string(p).map_err(|e| format!("read {p}: {e}"))?
                }
                (None, None) => return Err("abc requires path or content".to_owned()),
            };
            import_abc(&text).map_err(|e| e.to_string())
        }
        "tacet" => {
            let text = match (content, path) {
                (Some(c), _) => c.to_owned(),
                (None, Some(p)) => {
                    std::fs::read_to_string(p).map_err(|e| format!("read {p}: {e}"))?
                }
                (None, None) => return Err("tacet requires path or content".to_owned()),
            };
            from_tacet_str(&text).map_err(|e| e.to_string())
        }
        other => Err(format!("unsupported format: {other}")),
    }
}

fn handle_analyze_score(
    format: &str,
    path: Option<&str>,
    content: Option<&str>,
    include_export: bool,
    include_engrave: bool,
    include_timeline: bool,
) -> AnalyzeScoreResponse {
    let doc = match load_document(format, path, content) {
        Ok(d) => d,
        Err(err) => {
            return AnalyzeScoreResponse {
                ok: false,
                error: Some(err),
                title: None,
                part_count: 0,
                measure_count: 0,
                note_count: 0,
                exported_musicxml: None,
                engrave_violations: Vec::new(),
                parts: Vec::new(),
                concert_pitch_midis: None,
                timeline: None,
            };
        }
    };

    let mut printed_accs_by_ev: HashMap<EventId, Vec<(f32, i8)>> = HashMap::new();
    let mut engrave_violations = Vec::new();
    if include_engrave {
        let engraved = engrave_score(&doc, MusicFontTheme::Bravura, 96.0);
        for v in audit_engraved_score(&doc, &engraved) {
            engrave_violations.push(format!("sys {} [{}]: {}", v.system_idx, v.kind, v.detail));
        }
        for sys in &engraved.systems {
            for prim in &sys.primitives {
                if let DrawPrimitive::SmuflGlyph {
                    pos_sp,
                    codepoint,
                    event_id: Some(ev_id),
                    ..
                } = prim
                {
                    if let Some(alter) = codepoint_to_accidental_alter(*codepoint) {
                        printed_accs_by_ev
                            .entry(*ev_id)
                            .or_default()
                            .push((pos_sp.y, alter));
                    }
                }
            }
        }
    }

    let mut total_notes = 0usize;
    let mut parts_out = Vec::with_capacity(doc.parts.len());

    // Precompute linear measure start offsets (whole-note fractions) to match MusicXML/music21 onsets.
    let mut measure_starts = Vec::with_capacity(doc.measure_count());
    let mut acc_start = Ratio::new(0, 1);
    for m_idx in 0..doc.measure_count() {
        measure_starts.push(acc_start);
        acc_start += doc.effective_measure_duration(m_idx);
    }

    for (p_idx, part) in doc.parts.iter().enumerate() {
        let mut measures_out = Vec::with_capacity(part.measures.len());
        for (m_idx, measure) in part.measures.iter().enumerate() {
            let clef = doc.effective_clef(p_idx, m_idx);
            let key = doc.effective_key(p_idx, m_idx);
            let time = doc.effective_time(p_idx, m_idx);
            let m_start = measure_starts
                .get(m_idx)
                .copied()
                .unwrap_or_else(|| Ratio::new(0, 1));
            let mut events_out = Vec::new();

            for (v_idx, voice) in measure.voices.iter().enumerate() {
                let mut offset = Ratio::new(0, 1);
                for (e_idx, &ev_id) in voice.events.iter().enumerate() {
                    let Some(ev) = doc.events.get(ev_id) else {
                        continue;
                    };
                    let (ottava_vis_steps, _) = doc.ottava_displacement_at(p_idx, m_idx, offset);
                    let mut notes = Vec::new();
                    match &ev.kind {
                        EventKind::Rest => {}
                        EventKind::Note(n) => {
                            total_notes += 1;
                            notes.push(NoteOut {
                                step: n.pitch.step.as_upper_char().to_string(),
                                alter: n.pitch.alter,
                                octave: n.pitch.octave,
                                midi: n.pitch.to_midi(),
                                tie_to_next: ev.is_note_tied(0),
                                vis_staff_pos: n.pitch.staff_position(clef) + ottava_vis_steps,
                            });
                        }
                        EventKind::Chord(list) => {
                            for (ni, n) in list.iter().enumerate() {
                                total_notes += 1;
                                notes.push(NoteOut {
                                    step: n.pitch.step.as_upper_char().to_string(),
                                    alter: n.pitch.alter,
                                    octave: n.pitch.octave,
                                    midi: n.pitch.to_midi(),
                                    tie_to_next: ev.is_note_tied(ni),
                                    vis_staff_pos: n.pitch.staff_position(clef) + ottava_vis_steps,
                                });
                            }
                        }
                    }

                    let mut accs = printed_accs_by_ev.get(&ev_id).cloned().unwrap_or_default();
                    // Sort bottom-to-top (descending Y in staff-space coordinates) for deterministic comparison.
                    accs.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
                    let printed_accidentals: Vec<i8> = accs.into_iter().map(|(_, a)| a).collect();

                    events_out.push(EventOut {
                        voice_idx: v_idx,
                        event_idx: e_idx,
                        beat_q: ratio_to_quarters_pair(offset),
                        onset_q: ratio_to_quarters_pair(m_start + offset),
                        dur_q: ratio_to_quarters_pair(ev.duration),
                        is_rest: matches!(ev.kind, EventKind::Rest),
                        notes,
                        printed_accidentals,
                        grace_count: ev.grace_notes.len(),
                    });
                    offset += ev.duration;
                }
            }

            measures_out.push(MeasureOut {
                measure_idx: m_idx,
                number: measure.number,
                is_pickup: measure.is_pickup,
                clef: clef.as_str().to_owned(),
                fifths: key.fifths,
                time_num: time.num,
                time_den: time.den,
                events: events_out,
            });
        }

        parts_out.push(PartOut {
            part_idx: p_idx,
            name: part.name.clone(),
            transposition_semitones: part.transposition_semitones,
            measures: measures_out,
        });
    }

    let exported_musicxml = include_export.then(|| export_musicxml(&doc));
    let timeline = include_timeline.then(|| {
        let expanded_measures = expand_playback_measure_order(&doc, 0);
        let compiled = compile_score_timeline(&doc, 0);
        TimelineOut {
            expanded_measures,
            total_beats: compiled.total_beats,
            midi_events: compiled
                .events
                .into_iter()
                .map(|e| MidiEventOut {
                    start_beat: e.start_beat,
                    duration_beats: e.duration_beats,
                    midi: e.midi,
                    channel: e.channel,
                })
                .collect(),
        }
    });

    let concert_pitch_midis = doc
        .parts
        .iter()
        .any(|p| p.transposition_semitones != 0)
        .then(|| {
            let concert = doc.to_concert_pitch_view();
            concert
                .parts
                .iter()
                .map(|part| {
                    let mut midis = Vec::new();
                    for m in &part.measures {
                        for v in &m.voices {
                            for &eid in &v.events {
                                if let Some(ev) = concert.events.get(eid) {
                                    for p in ev.kind.pitches() {
                                        midis.push(p.to_midi());
                                    }
                                }
                            }
                        }
                    }
                    midis
                })
                .collect()
        });

    AnalyzeScoreResponse {
        ok: true,
        error: None,
        title: Some(doc.meta.title.clone()),
        part_count: doc.parts.len(),
        measure_count: doc.measure_count(),
        note_count: total_notes,
        exported_musicxml,
        engrave_violations,
        parts: parts_out,
        concert_pitch_midis,
        timeline,
    }
}

fn parse_simple_pitch(s: &str) -> Option<Pitch> {
    let mut chars = s.trim().chars();
    let step = DiatonicStep::from_char(chars.next()?)?;
    let mut rest = chars.as_str();
    let alter = if let Some(r) = rest.strip_prefix("##") {
        rest = r;
        2
    } else if let Some(r) = rest.strip_prefix("bb") {
        rest = r;
        -2
    } else if let Some(r) = rest.strip_prefix('#') {
        rest = r;
        1
    } else if let Some(r) = rest.strip_prefix('b') {
        rest = r;
        -1
    } else {
        0
    };
    let octave: i8 = rest.parse().ok()?;
    Some(Pitch::new(step, alter, octave))
}

fn handle_eval_lily(
    clef_str: Option<&str>,
    seed_pitch_str: Option<&str>,
    phrases: &[String],
) -> LilyEvalResponse {
    let clef = clef_str.and_then(Clef::from_name).unwrap_or(Clef::Treble);
    let seed = seed_pitch_str
        .and_then(parse_simple_pitch)
        .unwrap_or_else(|| Pitch::new(DiatonicStep::C, 0, 4));
    let dialect = LilyRelativeDialect;
    let ctx = DialectContext {
        active_key: KeySignature::new(0),
        active_time: TimeSignature::new(4, 4),
        active_clef: clef,
        prev_ending_pitch: Some(seed),
        downstream_compensation: false,
        is_pickup: true,
    };

    let mut results = Vec::with_capacity(phrases.len());
    for phrase in phrases {
        let parsed = dialect.parse_measure(&ctx, phrase);
        let errors: Vec<String> = parsed
            .diagnostics
            .iter()
            .filter(|d| d.severity == tacet_authoring_api::DiagnosticSeverity::Error)
            .map(|d| format!("{:?}", d.kind))
            .collect();
        let mut events = Vec::new();
        for ev in &parsed.events {
            match &ev.kind {
                EventKind::Rest => {}
                EventKind::Note(n) => {
                    events.push(vec![SimplePitchOut {
                        step: n.pitch.step.as_upper_char().to_string(),
                        alter: n.pitch.alter,
                        octave: n.pitch.octave,
                        midi: n.pitch.to_midi(),
                    }]);
                }
                EventKind::Chord(list) => {
                    events.push(
                        list.iter()
                            .map(|n| SimplePitchOut {
                                step: n.pitch.step.as_upper_char().to_string(),
                                alter: n.pitch.alter,
                                octave: n.pitch.octave,
                                midi: n.pitch.to_midi(),
                            })
                            .collect(),
                    );
                }
            }
        }
        results.push(LilyPhraseOut { events, errors });
    }
    LilyEvalResponse { ok: true, results }
}

fn handle_eval_transpose(cases: &[TransposeCaseReq]) -> TransposeEvalResponse {
    let mut results = Vec::with_capacity(cases.len());
    for c in cases {
        let key = KeySignature::new(c.fifths);
        let new_key = key.transpose_semitones(c.semitones);
        let step = c
            .step
            .chars()
            .next()
            .and_then(DiatonicStep::from_char)
            .unwrap_or(DiatonicStep::C);
        let p = Pitch::new(step, c.alter, c.octave);
        let tp = new_key.spell_transposed_pitch(p, c.semitones);
        let prefer_flats = c.prefer_flats || new_key.fifths < 0;
        let chord = transpose_chord_symbol(&c.chord, c.semitones, prefer_flats);
        results.push(TransposeCaseOut {
            new_fifths: new_key.fifths,
            pitch: SimplePitchOut {
                step: tp.step.as_upper_char().to_string(),
                alter: tp.alter,
                octave: tp.octave,
                midi: tp.to_midi(),
            },
            chord,
        });
    }
    TransposeEvalResponse { ok: true, results }
}

fn main() {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = io::BufWriter::new(stdout.lock());

    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let json_str = match serde_json::from_str::<ProbeRequest>(trimmed) {
            Ok(ProbeRequest::AnalyzeScore {
                format,
                path,
                content,
                include_export,
                include_engrave,
                include_timeline,
            }) => serde_json::to_string(&handle_analyze_score(
                &format,
                path.as_deref(),
                content.as_deref(),
                include_export,
                include_engrave,
                include_timeline,
            ))
            .unwrap_or_else(|e| format!(r#"{{"ok":false,"error":"serialize: {e}"}}"#)),
            Ok(ProbeRequest::EvalLilyRelative {
                clef,
                seed_pitch,
                phrases,
            }) => serde_json::to_string(&handle_eval_lily(
                clef.as_deref(),
                seed_pitch.as_deref(),
                &phrases,
            ))
            .unwrap_or_else(|e| format!(r#"{{"ok":false,"error":"serialize: {e}"}}"#)),
            Ok(ProbeRequest::EvalTranspose { cases }) => {
                serde_json::to_string(&handle_eval_transpose(&cases))
                    .unwrap_or_else(|e| format!(r#"{{"ok":false,"error":"serialize: {e}"}}"#))
            }
            Err(e) => {
                serde_json::json!({"ok": false, "error": format!("bad request: {e}")}).to_string()
            }
        };
        if writeln!(out, "{json_str}").is_err() || out.flush().is_err() {
            break;
        }
    }
}
