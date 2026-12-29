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
        if line.len() >= 2 && line.as_bytes()[0].is_ascii_alphabetic() && line.as_bytes()[1] == b':'
        {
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

    // Join ABC music lines honoring trailing `\` continuations (ABC 2.1: no synthetic barline
    // inserted between continued lines).
    let mut joined_body = String::new();
    for line in &music_body_lines {
        if let Some(stripped) = line.strip_suffix('\\') {
            joined_body.push_str(stripped.trim_end());
            joined_body.push(' ');
        } else {
            joined_body.push_str(line);
            joined_body.push('\n');
        }
    }

    // Scan barline boundaries while preserving repeat signs (`|:`, `:|`, `:|:`) and Volta
    // endings (`|1`, `|2`, `[1`, `[2`).
    #[derive(Debug, Default)]
    struct RawAbcMeasure {
        content: String,
        repeat: tacet_ir::MeasureRepeat,
    }
    let mut parsed_measures: Vec<RawAbcMeasure> = Vec::new();
    let mut cur_content = String::new();
    let mut cur_repeat = tacet_ir::MeasureRepeat::default();
    let mut next_repeat = tacet_ir::MeasureRepeat::default();

    let flush_measure = |out: &mut Vec<RawAbcMeasure>,
                         content: &mut String,
                         rep: &mut tacet_ir::MeasureRepeat,
                         next_rep: &mut tacet_ir::MeasureRepeat| {
        let trimmed = content.trim();
        if !trimmed.is_empty() {
            out.push(RawAbcMeasure {
                content: trimmed.to_owned(),
                repeat: *rep,
            });
            content.clear();
            *rep = *next_rep;
            *next_rep = tacet_ir::MeasureRepeat::default();
        } else {
            // Merge leading repeat/volta markers into the upcoming measure.
            if next_rep.start {
                rep.start = true;
            }
            if next_rep.volta.is_some() {
                rep.volta = next_rep.volta;
            }
            *next_rep = tacet_ir::MeasureRepeat::default();
        }
    };

    let body_bytes = joined_body.as_bytes();
    let mut bi = 0usize;
    let mut in_quotes = false;
    while bi < body_bytes.len() {
        let ch = body_bytes[bi] as char;
        if ch == '"' {
            in_quotes = !in_quotes;
            cur_content.push(ch);
            bi += 1;
            continue;
        }
        if !in_quotes {
            // Unescaped newline acts as a measure boundary when current measure has content
            // (e.g. barline-less line endings in Essen Folksong; `\` continuations were already joined).
            if ch == '\n' {
                if !cur_content.trim().is_empty() {
                    flush_measure(
                        &mut parsed_measures,
                        &mut cur_content,
                        &mut cur_repeat,
                        &mut next_repeat,
                    );
                }
                bi += 1;
                continue;
            }
            // Repeat/barline tokens starting with `:`, `|`, or `[|`
            if ch == ':' && bi + 1 < body_bytes.len() && body_bytes[bi + 1] == b'|' {
                cur_repeat.end = true;
                bi += 2;
                while bi < body_bytes.len() && body_bytes[bi] == b':' {
                    next_repeat.start = true;
                    bi += 1;
                }
                if bi < body_bytes.len() && (body_bytes[bi] == b'1' || body_bytes[bi] == b'2') {
                    next_repeat.volta = Some(body_bytes[bi] - b'0');
                    bi += 1;
                }
                flush_measure(
                    &mut parsed_measures,
                    &mut cur_content,
                    &mut cur_repeat,
                    &mut next_repeat,
                );
                continue;
            }
            if ch == '[' && bi + 1 < body_bytes.len() && body_bytes[bi + 1] == b'|' {
                bi += 2;
                if bi < body_bytes.len() && body_bytes[bi] == b':' {
                    next_repeat.start = true;
                    bi += 1;
                }
                flush_measure(
                    &mut parsed_measures,
                    &mut cur_content,
                    &mut cur_repeat,
                    &mut next_repeat,
                );
                continue;
            }
            if ch == '|' {
                bi += 1;
                while bi < body_bytes.len() && (body_bytes[bi] == b'|' || body_bytes[bi] == b']') {
                    bi += 1;
                }
                if bi < body_bytes.len() && body_bytes[bi] == b':' {
                    while bi < body_bytes.len() && body_bytes[bi] == b':' {
                        next_repeat.start = true;
                        bi += 1;
                    }
                }
                if bi < body_bytes.len() && (body_bytes[bi] == b'1' || body_bytes[bi] == b'2') {
                    next_repeat.volta = Some(body_bytes[bi] - b'0');
                    bi += 1;
                }
                flush_measure(
                    &mut parsed_measures,
                    &mut cur_content,
                    &mut cur_repeat,
                    &mut next_repeat,
                );
                continue;
            }
            // Inline Volta marker `[1` or `[2` at the start of a measure (after a barline).
            if ch == '['
                && cur_content.trim().is_empty()
                && bi + 1 < body_bytes.len()
                && (body_bytes[bi + 1] == b'1' || body_bytes[bi + 1] == b'2')
            {
                cur_repeat.volta = Some(body_bytes[bi + 1] - b'0');
                bi += 2;
                continue;
            }
        }
        cur_content.push(ch);
        bi += 1;
    }
    flush_measure(
        &mut parsed_measures,
        &mut cur_content,
        &mut cur_repeat,
        &mut next_repeat,
    );

    if parsed_measures.is_empty() {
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
    let mut last_event_id: Option<tacet_ir::EventId> = None;

    for (m_idx, raw_meas) in parsed_measures.into_iter().enumerate() {
        doc.alloc_measure(part_idx);
        if !raw_meas.repeat.is_empty() {
            doc.parts[part_idx].measures[m_idx].repeat = raw_meas.repeat;
        }
        let raw_m = raw_meas.content.as_str();
        let mut active_acc: HashMap<(DiatonicStep, i8), i8> = HashMap::new();
        let bytes = raw_m.as_bytes();
        let mut i = 0usize;
        let mut beat_offset = Ratio::new(0, 1);
        let mut pending_slur_start = false;
        let mut pending_broken: Option<Ratio<u32>> = None;
        let mut triplet_remaining: u8 = 0;
        let mut pending_arts = ArticulationSet::empty();
        let mut pending_orns = tacet_ir::OrnamentSet::empty();
        let mut pending_graces: Vec<tacet_ir::GraceNote> = Vec::new();
        let mut pending_dynamic: Option<tacet_ir::DynamicMark> = None;

        while i < bytes.len() {
            let ch = bytes[i] as char;
            if ch.is_ascii_whitespace() {
                i += 1;
                continue;
            }
            // Skip ABC `!decoration!` and `+decoration+` blocks cleanly without parsing letters as notes.
            if ch == '!' || ch == '+' {
                let delim = bytes[i];
                let start = i + 1;
                let mut end = start;
                while end < bytes.len() && bytes[end] != delim {
                    end += 1;
                }
                if end < bytes.len() {
                    let tag = raw_m[start..end].trim().to_ascii_lowercase();
                    match tag.as_str() {
                        "trill" | "t" => pending_orns |= tacet_ir::OrnamentSet::TRILL,
                        "mordent" | "lowermordent" | "uppermordent" | "pralltriller" => {
                            pending_orns |= tacet_ir::OrnamentSet::MORDENT
                        }
                        "turn" | "invertedturn" => pending_orns |= tacet_ir::OrnamentSet::TURN,
                        "fermata" | "invertedfermata" => pending_arts |= ArticulationSet::FERMATA,
                        "accent" | ">" | "emphasis" => pending_arts |= ArticulationSet::ACCENT,
                        "staccato" => pending_arts |= ArticulationSet::STACCATO,
                        "tenuto" => pending_arts |= ArticulationSet::TENUTO,
                        other => {
                            if let Some(d) = tacet_ir::DynamicMark::from_name(other) {
                                pending_dynamic = Some(d);
                            }
                        }
                    }
                    i = end + 1;
                    continue;
                }
                i += 1;
                continue;
            }
            // ABC `{...}` grace-note groups (e.g. `{g}`, `{/g}`, `{ag}`).
            if ch == '{' {
                i += 1;
                let mut slashed = false;
                if i < bytes.len() && bytes[i] == b'/' {
                    slashed = true;
                    i += 1;
                }
                while i < bytes.len() && bytes[i] != b'}' {
                    if let Some(gp) = parse_abc_pitch_at(raw_m, &mut i, key, &mut active_acc) {
                        pending_graces.push(tacet_ir::GraceNote { pitch: gp, slashed });
                        let _ = parse_abc_duration_factor(raw_m, &mut i);
                    } else {
                        i += 1;
                    }
                }
                if i < bytes.len() && bytes[i] == b'}' {
                    i += 1;
                }
                continue;
            }
            // Single-character ABC shorthand decorations & bowings.
            match ch {
                '.' => {
                    pending_arts |= ArticulationSet::STACCATO;
                    i += 1;
                    continue;
                }
                'H' => {
                    pending_arts |= ArticulationSet::FERMATA;
                    i += 1;
                    continue;
                }
                'T' => {
                    pending_orns |= tacet_ir::OrnamentSet::TRILL;
                    i += 1;
                    continue;
                }
                'M' => {
                    pending_orns |= tacet_ir::OrnamentSet::MORDENT;
                    i += 1;
                    continue;
                }
                'L' => {
                    pending_arts |= ArticulationSet::ACCENT;
                    i += 1;
                    continue;
                }
                'u' | 'v' | '~' => {
                    i += 1;
                    continue;
                }
                _ => {}
            }
            // Standalone `-` tie token (e.g. `e2 -"Am/c"e2` with space before `-`).
            if ch == '-' {
                if let Some(prev_id) = last_event_id {
                    if let Some(prev_ev) = doc.events.get_mut(prev_id) {
                        prev_ev.tie_to_next = true;
                        match &mut prev_ev.kind {
                            EventKind::Note(n) => n.tie_to_next = true,
                            EventKind::Chord(notes) => {
                                for n in notes {
                                    n.tie_to_next = true;
                                }
                            }
                            EventKind::Rest => {}
                        }
                    }
                }
                i += 1;
                continue;
            }
            // Broken rhythms `>` (dotted first, halved next) and `<` (halved first, dotted next).
            if ch == '>' || ch == '<' {
                if let Some(prev_id) = last_event_id {
                    if let Some(prev_ev) = doc.events.get_mut(prev_id) {
                        let (prev_scale, next_scale) = if ch == '>' {
                            (Ratio::new(3, 2), Ratio::new(1, 2))
                        } else {
                            (Ratio::new(1, 2), Ratio::new(3, 2))
                        };
                        beat_offset -= prev_ev.duration;
                        prev_ev.duration *= prev_scale;
                        prev_ev.dots = decompose_duration(prev_ev.duration)
                            .map(|(_, d)| d)
                            .unwrap_or(0);
                        beat_offset += prev_ev.duration;
                        pending_broken = Some(next_scale);
                    }
                }
                i += 1;
                continue;
            }
            // Triplet `(3` or slur start `(`
            if ch == '(' {
                if i + 1 < bytes.len() && bytes[i + 1] == b'3' {
                    triplet_remaining = 3;
                    i += 2;
                    continue;
                }
                pending_slur_start = true;
                i += 1;
                continue;
            }
            if ch == ')' {
                if let Some(prev_id) = last_event_id {
                    if let Some(prev_ev) = doc.events.get_mut(prev_id) {
                        prev_ev.slur = match prev_ev.slur {
                            SlurRole::Start => SlurRole::StartAndEnd,
                            _ => SlurRole::End,
                        };
                    }
                }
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
                if !chord_text.is_empty()
                    && !chord_text.starts_with(['^', '_', '<', '>', '@'])
                    && chord_text
                        .chars()
                        .next()
                        .is_some_and(|c| matches!(c, 'A'..='G' | 'a'..='g'))
                {
                    doc.parts[part_idx].measures[m_idx]
                        .chords
                        .push(AnchoredChordSymbol {
                            beat_offset,
                            text: chord_text,
                        });
                }
                continue;
            }
            // ABC chord `[CEG]2` (or skip inline fields `[M:...]`/`[K:...]`).
            if ch == '[' {
                if i + 2 < bytes.len() && bytes[i + 2] == b':' {
                    while i < bytes.len() && bytes[i] != b']' {
                        i += 1;
                    }
                    if i < bytes.len() {
                        i += 1;
                    }
                    continue;
                }
                i += 1;
                let mut chord_notes: Vec<NoteData> = Vec::new();
                while i < bytes.len() && bytes[i] != b']' {
                    if (bytes[i] as char).is_ascii_whitespace() {
                        i += 1;
                        continue;
                    }
                    if let Some(p) = parse_abc_pitch_at(raw_m, &mut i, key, &mut active_acc) {
                        chord_notes.push(NoteData::new(p));
                        // Skip per-note duration inside chord if present.
                        let _ = parse_abc_duration_factor(raw_m, &mut i);
                    } else {
                        i += 1;
                    }
                }
                if i < bytes.len() && bytes[i] == b']' {
                    i += 1;
                }
                if chord_notes.is_empty() {
                    continue;
                }
                let (num, den) = parse_abc_duration_factor(raw_m, &mut i);
                let mut duration = default_unit * Ratio::new(num, den);
                if let Some(scale) = pending_broken.take() {
                    duration *= scale;
                }
                if triplet_remaining > 0 {
                    duration *= Ratio::new(2, 3);
                    triplet_remaining -= 1;
                }
                let dots = decompose_duration(duration).map(|(_, d)| d).unwrap_or(0);
                let mut tie_to_next = false;
                if i < bytes.len() && bytes[i] as char == '-' {
                    tie_to_next = true;
                    for n in &mut chord_notes {
                        n.tie_to_next = true;
                    }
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
                let kind = if chord_notes.len() == 1 {
                    EventKind::Note(chord_notes[0])
                } else {
                    EventKind::Chord(chord_notes)
                };
                let event_idx = doc.parts[part_idx].measures[m_idx].voices[0].events.len();
                let eid = doc.push_event(
                    part_idx,
                    m_idx,
                    0,
                    TimedEvent {
                        duration,
                        dots,
                        kind,
                        articulations: std::mem::replace(
                            &mut pending_arts,
                            ArticulationSet::empty(),
                        ),
                        ornaments: std::mem::replace(
                            &mut pending_orns,
                            tacet_ir::OrnamentSet::empty(),
                        ),
                        grace_notes: std::mem::take(&mut pending_graces),
                        dynamic: pending_dynamic.take(),
                        tie_to_next,
                        slur,
                    },
                );
                last_event_id = Some(eid);
                if lyric_cursor < all_lyric_syllables.len() {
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
                continue;
            }

            let kind = if ch == 'z' || ch == 'x' {
                i += 1;
                EventKind::Rest
            } else if let Some(pitch) = parse_abc_pitch_at(raw_m, &mut i, key, &mut active_acc) {
                EventKind::Note(NoteData::new(pitch))
            } else {
                i += 1;
                continue;
            };

            // Parse optional ABC duration multiplier/divisor (e.g., 2, 3/2, /2, /)
            let (num, den) = parse_abc_duration_factor(raw_m, &mut i);
            let mut duration = default_unit * Ratio::new(num, den);
            if let Some(scale) = pending_broken.take() {
                duration *= scale;
            }
            if triplet_remaining > 0 {
                duration *= Ratio::new(2, 3);
                triplet_remaining -= 1;
            }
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

            let kind = match kind {
                EventKind::Note(mut n) => {
                    n.tie_to_next = tie_to_next;
                    EventKind::Note(n)
                }
                other => other,
            };

            let is_pitched = !matches!(kind, EventKind::Rest);
            let event_idx = doc.parts[part_idx].measures[m_idx].voices[0].events.len();
            let eid = doc.push_event(
                part_idx,
                m_idx,
                0,
                TimedEvent {
                    duration,
                    dots,
                    kind,
                    articulations: if is_pitched {
                        std::mem::replace(&mut pending_arts, ArticulationSet::empty())
                    } else {
                        ArticulationSet::empty()
                    },
                    ornaments: if is_pitched {
                        std::mem::replace(&mut pending_orns, tacet_ir::OrnamentSet::empty())
                    } else {
                        tacet_ir::OrnamentSet::empty()
                    },
                    grace_notes: if is_pitched {
                        std::mem::take(&mut pending_graces)
                    } else {
                        Vec::new()
                    },
                    dynamic: if is_pitched {
                        pending_dynamic.take()
                    } else {
                        None
                    },
                    tie_to_next,
                    slur,
                },
            );
            last_event_id = Some(eid);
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

        // Mark incomplete pickup / split repeat bars accurately so timeline & cursor stay synced.
        if beat_offset > Ratio::new(0, 1)
            && beat_offset < time.measure_duration()
            && (m_idx == 0
                || doc.parts[part_idx].measures[m_idx].repeat.start
                || doc.parts[part_idx].measures[m_idx].repeat.end
                || doc.parts[part_idx].measures[m_idx].repeat.volta.is_some()
                || (m_idx > 0 && doc.parts[part_idx].measures[m_idx - 1].repeat.end))
        {
            doc.parts[part_idx].measures[m_idx].is_pickup = true;
        }
    }

    Ok(doc)
}

fn parse_abc_pitch_at(
    src: &str,
    idx: &mut usize,
    key: KeySignature,
    active_acc: &mut HashMap<(DiatonicStep, i8), i8>,
) -> Option<Pitch> {
    let bytes = src.as_bytes();
    let save = *idx;
    if *idx >= bytes.len() {
        return None;
    }
    let ch = bytes[*idx] as char;
    let mut explicit_acc: Option<i8> = None;
    if ch == '^' {
        *idx += 1;
        if *idx < bytes.len() && bytes[*idx] as char == '^' {
            explicit_acc = Some(2);
            *idx += 1;
        } else {
            explicit_acc = Some(1);
        }
    } else if ch == '_' {
        *idx += 1;
        if *idx < bytes.len() && bytes[*idx] as char == '_' {
            explicit_acc = Some(-2);
            *idx += 1;
        } else {
            explicit_acc = Some(-1);
        }
    } else if ch == '=' {
        explicit_acc = Some(0);
        *idx += 1;
    }

    if *idx >= bytes.len() {
        *idx = save;
        return None;
    }
    let note_ch = bytes[*idx] as char;
    let Some(step) = DiatonicStep::from_char(note_ch) else {
        *idx = save;
        return None;
    };
    let mut octave: i8 = if note_ch.is_ascii_uppercase() { 4 } else { 5 };
    *idx += 1;
    while *idx < bytes.len() {
        match bytes[*idx] as char {
            '\'' => {
                octave += 1;
                *idx += 1;
            }
            ',' => {
                octave -= 1;
                *idx += 1;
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
    Some(Pitch::new(step, alter, octave))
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
