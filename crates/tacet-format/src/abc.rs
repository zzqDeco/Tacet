use std::collections::HashMap;

use num_rational::Ratio;
use tacet_ir::{
    decompose_duration, AnchoredChordSymbol, ArticulationSet, Clef, DiatonicStep, EventKind,
    KeySignature, LyricToken, MusicalDuration, NoteData, Pitch, ScoreDocument, ScoreMetadata,
    SlurRole, TimeSignature, TimedEvent,
};

use crate::FormatError;

/// Exports Part 0 Voice 0 of a `ScoreDocument` into standard ABC Notation.
pub fn export_abc(doc: &ScoreDocument) -> String {
    let mut out = String::new();
    out.push_str("X:1\n");
    out.push_str(&format!("T:{}\n", doc.meta.title));
    if !doc.meta.composer.is_empty() {
        out.push_str(&format!("C:{}\n", doc.meta.composer));
    }
    out.push_str(&format!("M:{}\n", doc.meta.initial_time));
    out.push_str("L:1/8\n");
    out.push_str(&format!("Q:1/4={}\n", doc.meta.initial_tempo_bpm));
    out.push_str(&format!("K:{}\n", doc.meta.initial_key.display_name()));

    let Some(part) = doc.parts.first() else {
        return out;
    };

    let unit = Ratio::new(1, 8);
    let mut music_lines: Vec<String> = Vec::new();
    let mut lyric_lines: Vec<String> = Vec::new();

    for chunk in part.measures.chunks(4) {
        let mut line = String::new();
        let mut lyr = String::new();
        let mut has_lyrics = false;

        for (i, measure) in chunk.iter().enumerate() {
            let m_idx = (measure.number as usize).saturating_sub(1);
            let key = doc.effective_key(0, m_idx);
            let mut active_acc: HashMap<(DiatonicStep, i8), i8> = HashMap::new();
            let mut offset = Ratio::new(0, 1);

            if let Some(voice) = measure.voices.first() {
                for (e_idx, &ev_id) in voice.events.iter().enumerate() {
                    let Some(ev) = doc.events.get(ev_id) else {
                        continue;
                    };

                    // Attach any chord symbol anchored at this beat offset.
                    for chord in &measure.chords {
                        if chord.beat_offset == offset {
                            line.push_str(&format!("\"{}\"", chord.text));
                        }
                    }

                    if matches!(ev.slur, SlurRole::Start | SlurRole::StartAndEnd) {
                        line.push('(');
                    }

                    let factor = ev.duration / unit;
                    let dur_suffix = format_abc_duration(factor);

                    match &ev.kind {
                        EventKind::Rest => {
                            line.push('z');
                            line.push_str(&dur_suffix);
                        }
                        EventKind::Note(note) => {
                            line.push_str(&format_abc_pitch(note.pitch, key, &mut active_acc));
                            line.push_str(&dur_suffix);
                        }
                        EventKind::Chord(notes) => {
                            line.push('[');
                            for note in notes {
                                line.push_str(&format_abc_pitch(note.pitch, key, &mut active_acc));
                            }
                            line.push(']');
                            line.push_str(&dur_suffix);
                        }
                    }

                    if ev.tie_to_next {
                        line.push('-');
                    }
                    if matches!(ev.slur, SlurRole::End | SlurRole::StartAndEnd) {
                        line.push(')');
                    }
                    line.push(' ');

                    if let Some(tok) = measure.lyrics.iter().find(|l| l.event_index == e_idx) {
                        has_lyrics = true;
                        lyr.push_str(&tok.text);
                        if tok.hyphenated {
                            lyr.push('-');
                        } else {
                            lyr.push(' ');
                        }
                    }

                    offset += ev.duration;
                }
            }
            if i + 1 < chunk.len() {
                line.push_str("| ");
            } else {
                line.push('|');
            }
        }
        music_lines.push(line.trim().to_owned());
        if has_lyrics {
            lyric_lines.push(format!("w: {}", lyr.trim()));
        } else {
            lyric_lines.push(String::new());
        }
    }

    for (m_line, l_line) in music_lines.into_iter().zip(lyric_lines) {
        out.push_str(&m_line);
        out.push('\n');
        if !l_line.is_empty() {
            out.push_str(&l_line);
            out.push('\n');
        }
    }

    out
}

/// Imports a standard single-voice ABC Notation tune into a canonical `ScoreDocument`.
pub fn import_abc(input: &str) -> Result<ScoreDocument, FormatError> {
    let mut title = "Imported ABC Tune".to_owned();
    let mut composer = String::new();
    let mut key = KeySignature::default();
    let mut time = TimeSignature::default();
    let mut tempo_bpm: u16 = 112;
    let mut default_unit = Ratio::new(1, 8);
    let mut music_body_lines: Vec<String> = Vec::new();
    let mut pending_lyrics: Vec<String> = Vec::new();

    for raw_line in input.lines() {
        let line = raw_line.split('%').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.len() >= 2 && line.as_bytes()[1] == b':' {
            let field = line.as_bytes()[0] as char;
            let val = line[2..].trim();
            match field {
                'T' => title = val.to_owned(),
                'C' => composer = val.to_owned(),
                'M' => {
                    if let Ok(ts) = TimeSignature::from_str_meter(val) {
                        time = ts;
                    }
                }
                'L' => {
                    if let Some((n_s, d_s)) = val.split_once('/') {
                        if let (Ok(n), Ok(d)) =
                            (n_s.trim().parse::<u32>(), d_s.trim().parse::<u32>())
                        {
                            if n > 0 && d > 0 {
                                default_unit = Ratio::new(n, d);
                            }
                        }
                    }
                }
                'Q' => {
                    if let Some(rhs) = val.split('=').next_back() {
                        if let Ok(bpm) = rhs.trim().parse::<u16>() {
                            tempo_bpm = bpm.clamp(20, 300);
                        }
                    }
                }
                'K' => {
                    let key_tok = val.split_whitespace().next().unwrap_or("C");
                    if let Ok(k) = KeySignature::from_name(key_tok) {
                        key = k;
                    }
                }
                'w' => {
                    pending_lyrics.push(val.to_owned());
                }
                _ => {}
            }
        } else {
            music_body_lines.push(line.to_owned());
        }
    }

    let mut doc = ScoreDocument::new(ScoreMetadata {
        title,
        composer,
        initial_key: key,
        initial_time: time,
        initial_tempo_bpm: tempo_bpm,
    });
    let part_idx = doc.add_part("melody", "Melody", Clef::Treble);

    let full_body = music_body_lines.join(" | ");
    let raw_measures: Vec<&str> = full_body
        .split('|')
        .map(|s| {
            s.trim()
                .trim_matches(':')
                .trim_matches(']')
                .trim_matches('[')
        })
        .filter(|s| !s.is_empty())
        .collect();

    if raw_measures.is_empty() {
        return Err(FormatError::Parse(
            "ABC input contains no measures".to_owned(),
        ));
    }

    let mut all_lyric_syllables: Vec<(String, bool)> = Vec::new();
    for w_line in &pending_lyrics {
        for word in w_line.split_whitespace() {
            let parts: Vec<&str> = word.split('-').collect();
            for (idx, seg) in parts.iter().enumerate() {
                if seg.is_empty() {
                    continue;
                }
                let hyphenated = idx + 1 < parts.len();
                all_lyric_syllables.push(((*seg).to_owned(), hyphenated));
            }
        }
    }
    let mut lyric_cursor = 0usize;

    for (m_idx, raw_m) in raw_measures.into_iter().enumerate() {
        doc.alloc_measure(part_idx);
        let mut active_acc: HashMap<(DiatonicStep, i8), i8> = HashMap::new();
        let bytes = raw_m.as_bytes();
        let mut i = 0usize;
        let mut beat_offset = Ratio::new(0, 1);
        let mut pending_slur_start = false;

        while i < bytes.len() {
            let ch = bytes[i] as char;
            if ch.is_ascii_whitespace() {
                i += 1;
                continue;
            }
            if ch == '(' {
                pending_slur_start = true;
                i += 1;
                continue;
            }
            if ch == '"' {
                i += 1;
                let start = i;
                while i < bytes.len() && bytes[i] as char != '"' {
                    i += 1;
                }
                let chord_text = raw_m[start..i].trim().to_owned();
                if i < bytes.len() {
                    i += 1;
                }
                if !chord_text.is_empty() {
                    doc.parts[part_idx].measures[m_idx]
                        .chords
                        .push(AnchoredChordSymbol {
                            beat_offset,
                            text: chord_text,
                        });
                }
                continue;
            }

            // Optional explicit accidental prefix (^, ^^, _, __, =)
            let mut explicit_acc: Option<i8> = None;
            if ch == '^' {
                i += 1;
                if i < bytes.len() && bytes[i] as char == '^' {
                    explicit_acc = Some(2);
                    i += 1;
                } else {
                    explicit_acc = Some(1);
                }
            } else if ch == '_' {
                i += 1;
                if i < bytes.len() && bytes[i] as char == '_' {
                    explicit_acc = Some(-2);
                    i += 1;
                } else {
                    explicit_acc = Some(-1);
                }
            } else if ch == '=' {
                explicit_acc = Some(0);
                i += 1;
            }

            if i >= bytes.len() {
                break;
            }
            let note_ch = bytes[i] as char;
            let kind = if note_ch == 'z' || note_ch == 'x' {
                i += 1;
                EventKind::Rest
            } else if let Some(step) = DiatonicStep::from_char(note_ch) {
                let mut octave: i8 = if note_ch.is_ascii_uppercase() { 4 } else { 5 };
                i += 1;
                while i < bytes.len() {
                    match bytes[i] as char {
                        '\'' => {
                            octave += 1;
                            i += 1;
                        }
                        ',' => {
                            octave -= 1;
                            i += 1;
                        }
                        _ => break,
                    }
                }
                let alter = if let Some(a) = explicit_acc {
                    active_acc.insert((step, octave), a);
                    a
                } else if let Some(&prev_a) = active_acc.get(&(step, octave)) {
                    prev_a
                } else {
                    key.default_alter_for_step(step)
                };
                EventKind::Note(NoteData::new(Pitch::new(step, alter, octave)))
            } else {
                i += 1;
                continue;
            };

            // Parse optional ABC duration multiplier/divisor (e.g., 2, 3/2, /2, /)
            let (num, den) = parse_abc_duration_factor(raw_m, &mut i);
            let duration = default_unit * Ratio::new(num, den);
            let dots = decompose_duration(duration).map(|(_, d)| d).unwrap_or(0);

            let mut tie_to_next = false;
            if i < bytes.len() && bytes[i] as char == '-' {
                tie_to_next = true;
                i += 1;
            }

            let mut slur = if pending_slur_start {
                pending_slur_start = false;
                SlurRole::Start
            } else {
                SlurRole::None
            };
            if i < bytes.len() && bytes[i] as char == ')' {
                slur = match slur {
                    SlurRole::Start => SlurRole::StartAndEnd,
                    _ => SlurRole::End,
                };
                i += 1;
            }

            let is_pitched = !matches!(kind, EventKind::Rest);
            let event_idx = doc.parts[part_idx].measures[m_idx].voices[0].events.len();
            doc.push_event(
                part_idx,
                m_idx,
                0,
                TimedEvent {
                    duration,
                    dots,
                    kind,
                    articulations: ArticulationSet::empty(),
                    ornaments: tacet_ir::OrnamentSet::empty(),
                    grace_notes: Vec::new(),
                    dynamic: None,
                    tie_to_next,
                    slur,
                },
            );
            if is_pitched && lyric_cursor < all_lyric_syllables.len() {
                let (text, hyphenated) = all_lyric_syllables[lyric_cursor].clone();
                lyric_cursor += 1;
                doc.parts[part_idx].measures[m_idx].lyrics.push(LyricToken {
                    event_index: event_idx,
                    text,
                    hyphenated,
                    verse: 1,
                });
            }
            beat_offset += duration;
        }
    }

    Ok(doc)
}

fn format_abc_pitch(
    pitch: Pitch,
    key: KeySignature,
    active_acc: &mut HashMap<(DiatonicStep, i8), i8>,
) -> String {
    let expected = active_acc
        .get(&(pitch.step, pitch.octave))
        .copied()
        .unwrap_or_else(|| key.default_alter_for_step(pitch.step));
    let acc_prefix = if pitch.alter != expected {
        active_acc.insert((pitch.step, pitch.octave), pitch.alter);
        match pitch.alter {
            -2 => "__",
            -1 => "_",
            0 => "=",
            1 => "^",
            2 => "^^",
            _ => "",
        }
    } else {
        ""
    };

    let (letter, oct_marks) = if pitch.octave <= 4 {
        let commas = (4 - pitch.octave) as usize;
        (pitch.step.as_upper_char(), ",".repeat(commas))
    } else {
        let quotes = (pitch.octave - 5) as usize;
        (pitch.step.as_lower_char(), "'".repeat(quotes))
    };

    format!("{acc_prefix}{letter}{oct_marks}")
}

fn format_abc_duration(factor: MusicalDuration) -> String {
    let n = *factor.numer();
    let d = *factor.denom();
    match (n, d) {
        (1, 1) => String::new(),
        (n, 1) => format!("{n}"),
        (1, 2) => "/".to_owned(),
        (1, d) => format!("/{d}"),
        (n, d) => format!("{n}/{d}"),
    }
}

fn parse_abc_duration_factor(src: &str, idx: &mut usize) -> (u32, u32) {
    let bytes = src.as_bytes();
    let mut num: u32 = 1;
    let mut den: u32 = 1;

    let start_num = *idx;
    while *idx < bytes.len() && bytes[*idx].is_ascii_digit() {
        *idx += 1;
    }
    if *idx > start_num {
        num = src[start_num..*idx].parse().unwrap_or(1).max(1);
    }

    if *idx < bytes.len() && bytes[*idx] as char == '/' {
        let mut slashes = 0u32;
        while *idx < bytes.len() && bytes[*idx] as char == '/' {
            slashes += 1;
            *idx += 1;
        }
        let start_den = *idx;
        while *idx < bytes.len() && bytes[*idx].is_ascii_digit() {
            *idx += 1;
        }
        if *idx > start_den {
            den = src[start_den..*idx].parse().unwrap_or(2).max(1);
        } else {
            den = 1u32 << slashes.min(4);
        }
    }

    (num, den)
}
