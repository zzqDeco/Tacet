use std::borrow::Cow;
use std::ops::Range;

use num_rational::Ratio;
use tacet_authoring_api::{
    compute_meter_diagnostic_with_pickup, DiagnosticKind, DiagnosticSeverity, DialectCapabilities,
    DialectContext, DialectDiagnostic, DialectParseOutput, DraftEvent, LensMask, ProjectedText,
    TextDialect,
};
use tacet_ir::{
    decompose_duration, decompose_tuplet, duration_from_denom_and_dots, quarter,
    AnchoredChordSymbol, EventKind, Measure, MeasureRepeat, NoteData, ScoreDocument, SlurRole,
};

/// Movable-Do Jianpu (numbered musical notation) authoring dialect (`jianpu-movable-do`).
///
/// Syntax:
/// - Scale degrees `1`..`7` mapped against active `KeySignature` tonic (`1=G` -> `1` = G4), `0` = rest
/// - Chromatic prefixes `#` / `b` (e.g., `#4`, `b7`)
/// - Octave markers `'` (high dot) / `,` (low dot)
/// - Rhythm suffixes: bare = quarter (`1/4`), `_` = eighth (`1/8`), `=` = sixteenth (`1/16`),
///   `.` = augmentation dot, trailing `-` tokens extend sustain by `+1/4` each (`5 -` = half, `5 - - -` = whole!)
/// - Ties `~`, slurs `(` `)`, inline chords `[Am7]`
#[derive(Debug, Default, Clone, Copy)]
pub struct JianpuDialect;

impl TextDialect for JianpuDialect {
    fn capabilities(&self) -> DialectCapabilities {
        DialectCapabilities {
            id: Cow::Borrowed("jianpu-movable-do"),
            display_name: Cow::Borrowed("Jianpu (首调简谱 Movable-Do)"),
            short_badge: Cow::Borrowed("JIANPU"),
            target_lens: LensMask::PITCH_AND_RHYTHM
                | LensMask::TIES_AND_SLURS
                | LensMask::CHORD_SYMBOLS,
            supports_downstream_compensation: false,
        }
    }

    fn project_measure(
        &self,
        ctx: &DialectContext,
        measure: &Measure,
        doc: &ScoreDocument,
        voice_idx: usize,
    ) -> ProjectedText {
        let mut text = String::new();
        let mut token_anchors = Vec::new();
        let mut offset = Ratio::new(0, 1);

        if measure.repeat.start {
            text.push_str("|:");
        }
        if let Some(v) = measure.repeat.volta {
            if !text.is_empty() {
                text.push(' ');
            }
            text.push('[');
            text.push_str(&v.to_string());
            text.push('.');
        }

        let Some(voice) = measure.voices.get(voice_idx) else {
            if measure.repeat.end {
                if !text.is_empty() {
                    text.push(' ');
                }
                text.push_str(":|");
            }
            return ProjectedText {
                text,
                token_anchors,
            };
        };

        let mut e_cursor = 0usize;
        while e_cursor < voice.events.len() {
            let ev_id = voice.events[e_cursor];
            let Some(ev) = doc.events.get(ev_id) else {
                e_cursor += 1;
                continue;
            };

            for chord in &measure.chords {
                if chord.beat_offset == offset {
                    if !text.is_empty() {
                        text.push(' ');
                    }
                    text.push('[');
                    text.push_str(&chord.text);
                    text.push(']');
                }
            }

            if let Some((t_denom, actual, normal)) = decompose_tuplet(ev.duration) {
                let group_len = actual as usize;
                let mut end = e_cursor + 1;
                while end < voice.events.len() && end - e_cursor < group_len {
                    if let Some(ev2) = doc.events.get(voice.events[end]) {
                        if decompose_tuplet(ev2.duration) == Some((t_denom, actual, normal)) {
                            end += 1;
                            continue;
                        }
                    }
                    break;
                }
                if end - e_cursor >= 2 {
                    if !text.is_empty() {
                        text.push(' ');
                    }
                    text.push_str(&actual.to_string());
                    text.push('{');
                    for &tid in &voice.events[e_cursor..end] {
                        let Some(tev) = doc.events.get(tid) else {
                            continue;
                        };
                        if !text.ends_with('{') {
                            text.push(' ');
                        }
                        let start = text.len();
                        let mut emitted_partial_ties = false;
                        let head = match &tev.kind {
                            EventKind::Rest => "0".to_owned(),
                            EventKind::Note(note) => {
                                let (deg, oct_off, alter) =
                                    ctx.active_key.movable_do_from_pitch(note.pitch);
                                format_jianpu_pitch(deg, oct_off, alter)
                            }
                            EventKind::Chord(notes) => {
                                let (h, partial) = format_jianpu_chord_head(
                                    notes,
                                    ctx.active_key,
                                    !tev.tie_to_next,
                                );
                                emitted_partial_ties = partial;
                                h
                            }
                        };
                        text.push_str(&head);
                        match t_denom {
                            8 => text.push('_'),
                            16 => text.push('='),
                            32 => text.push_str("=="),
                            _ => {}
                        }
                        let all_tied = tev.tie_to_next
                            || matches!(
                                &tev.kind,
                                EventKind::Chord(ns)
                                    if !ns.is_empty() && ns.iter().all(|n| n.tie_to_next)
                            );
                        if all_tied && !emitted_partial_ties {
                            text.push('~');
                        }
                        match tev.slur {
                            SlurRole::None => {}
                            SlurRole::Start => text.push('('),
                            SlurRole::End => text.push(')'),
                            SlurRole::StartAndEnd => text.push_str("()"),
                        }
                        let end_b = text.len();
                        token_anchors.push((start..end_b, tid));
                        offset += tev.duration;
                    }
                    text.push('}');
                    e_cursor = end;
                    continue;
                }
            }

            if !text.is_empty() {
                text.push(' ');
            }
            let start = text.len();

            let mut emitted_partial_ties = false;
            let head = match &ev.kind {
                EventKind::Rest => "0".to_owned(),
                EventKind::Note(note) => {
                    let (deg, oct_off, alter) = ctx.active_key.movable_do_from_pitch(note.pitch);
                    format_jianpu_pitch(deg, oct_off, alter)
                }
                EventKind::Chord(notes) => {
                    let (h, partial) =
                        format_jianpu_chord_head(notes, ctx.active_key, !ev.tie_to_next);
                    emitted_partial_ties = partial;
                    h
                }
            };

            let (denom, dots) = decompose_duration(ev.duration)
                .or_else(|| decompose_tuplet(ev.duration).map(|(d, _, _)| (d, 0)))
                .unwrap_or((4, ev.dots));
            let is_rest = matches!(ev.kind, EventKind::Rest);
            text.push_str(&head);
            match (denom, dots) {
                (1, _) => {
                    if is_rest {
                        text.push_str(" 0 0 0");
                    } else {
                        text.push_str(" - - -");
                    }
                }
                (2, 1) => {
                    if is_rest {
                        text.push_str(" 0 0");
                    } else {
                        text.push_str(" - -");
                    }
                }
                (2, 0) => {
                    if is_rest {
                        text.push_str(" 0");
                    } else {
                        text.push_str(" -");
                    }
                }
                (4, d) => {
                    for _ in 0..d {
                        text.push('.');
                    }
                }
                (8, d) => {
                    text.push('_');
                    for _ in 0..d {
                        text.push('.');
                    }
                }
                (16, d) => {
                    text.push('=');
                    for _ in 0..d {
                        text.push('.');
                    }
                }
                _ => {
                    text.push_str("==");
                }
            }

            let all_tied = ev.tie_to_next
                || matches!(
                    &ev.kind,
                    EventKind::Chord(ns) if !ns.is_empty() && ns.iter().all(|n| n.tie_to_next)
                );
            if all_tied && !emitted_partial_ties {
                text.push('~');
            }
            match ev.slur {
                SlurRole::None => {}
                SlurRole::Start => text.push('('),
                SlurRole::End => text.push(')'),
                SlurRole::StartAndEnd => text.push_str("()"),
            }

            let end = text.len();
            token_anchors.push((start..end, ev_id));
            offset += ev.duration;
            e_cursor += 1;
        }

        if measure.repeat.end {
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(":|");
        }

        ProjectedText {
            text,
            token_anchors,
        }
    }

    fn parse_measure(&self, ctx: &DialectContext, source: &str) -> DialectParseOutput {
        let mut events: Vec<DraftEvent> = Vec::new();
        let mut chords: Vec<AnchoredChordSymbol> = Vec::new();
        let mut span_map: Vec<(Range<usize>, usize)> = Vec::new();
        let mut diagnostics: Vec<DialectDiagnostic> = Vec::new();
        let mut total_duration = Ratio::new(0, 1);
        let mut repeat_state = MeasureRepeat::default();
        let mut saw_repeat = false;

        let tokens = scan_jianpu_tokens(source);
        for (span, tok) in tokens {
            if tok == "|:" {
                repeat_state.start = true;
                saw_repeat = true;
                continue;
            }
            if tok == ":|" {
                repeat_state.end = true;
                saw_repeat = true;
                continue;
            }
            if tok == "[1." || tok == "[2." {
                repeat_state.volta = tok
                    .chars()
                    .nth(1)
                    .and_then(|c| c.to_digit(10))
                    .map(|d| d as u8);
                saw_repeat = true;
                continue;
            }
            if tok.starts_with('[') && tok.ends_with(']') && tok.len() >= 2 {
                let label = tok[1..tok.len() - 1].trim();
                if !label.is_empty() {
                    chords.push(AnchoredChordSymbol {
                        beat_offset: total_duration,
                        text: label.to_owned(),
                    });
                }
                continue;
            }

            if let Some((actual_s, rest)) = tok.split_once('{') {
                if let Ok(actual) = actual_s.parse::<u32>() {
                    if (2..=9).contains(&actual) {
                        let Some(inner) = rest.strip_suffix('}') else {
                            diagnostics.push(DialectDiagnostic::new(
                                span,
                                DiagnosticSeverity::Error,
                                DiagnosticKind::UnclosedTuplet,
                            ));
                            continue;
                        };
                        let normal = if actual == 5 { 4 } else { 2 };
                        let scale = Ratio::new(normal, actual);
                        let inner_base = span.start + actual_s.len() + 1;
                        let inner_tokens = scan_jianpu_tokens(inner);
                        if inner_tokens.is_empty() {
                            diagnostics.push(DialectDiagnostic::new(
                                span,
                                DiagnosticSeverity::Error,
                                DiagnosticKind::EmptyTuplet,
                            ));
                            continue;
                        }
                        for (ispan, itok) in inner_tokens {
                            let abs_span = (inner_base + ispan.start)..(inner_base + ispan.end);
                            match parse_jianpu_event(itok, ctx, abs_span.clone()) {
                                Ok(mut draft) => {
                                    draft.duration *= scale;
                                    let idx = events.len();
                                    total_duration += draft.duration;
                                    span_map.push((abs_span, idx));
                                    events.push(draft);
                                }
                                Err(kind) => {
                                    diagnostics.push(DialectDiagnostic::new(
                                        abs_span,
                                        DiagnosticSeverity::Error,
                                        kind,
                                    ));
                                }
                            }
                        }
                        continue;
                    }
                }
            }

            // Sustain dash `-` (optionally carrying trailing `~`, `(`, `)`, `()`) extends the
            // previous note by +1 quarter beat (`1 -` -> half, `1 - -` -> dotted half, `1 -~` -> tied half).
            if let Some(after_dash) = tok.strip_prefix('-') {
                let valid_tail = after_dash.chars().all(|c| matches!(c, '~' | '(' | ')'));
                if valid_tail {
                    if let Some(last) = events.last_mut() {
                        let ext = quarter();
                        last.duration += ext;
                        last.dots = decompose_duration(last.duration)
                            .map(|(_, d)| d)
                            .unwrap_or(0);
                        if after_dash.contains('~') {
                            last.tie_to_next = true;
                            match &mut last.kind {
                                EventKind::Rest => {}
                                EventKind::Note(n) => n.tie_to_next = true,
                                EventKind::Chord(notes) => {
                                    for n in notes {
                                        n.tie_to_next = true;
                                    }
                                }
                            }
                        }
                        if after_dash.contains("()") {
                            last.slur = SlurRole::StartAndEnd;
                        } else if after_dash.contains('(') {
                            last.slur = match last.slur {
                                SlurRole::End => SlurRole::StartAndEnd,
                                _ => SlurRole::Start,
                            };
                        } else if after_dash.contains(')') {
                            last.slur = match last.slur {
                                SlurRole::Start => SlurRole::StartAndEnd,
                                _ => SlurRole::End,
                            };
                        }
                        last.source_span.end = span.end;
                        if let Some((last_span, _)) = span_map.last_mut() {
                            last_span.end = span.end;
                        }
                        total_duration += ext;
                    } else {
                        diagnostics.push(DialectDiagnostic::new(
                            span,
                            DiagnosticSeverity::Error,
                            DiagnosticKind::SustainDashWithoutNote,
                        ));
                    }
                    continue;
                }
            }

            match parse_jianpu_event(tok, ctx, span.clone()) {
                Ok(draft) => {
                    let idx = events.len();
                    total_duration += draft.duration;
                    span_map.push((span, idx));
                    events.push(draft);
                }
                Err(kind) => {
                    diagnostics.push(DialectDiagnostic::new(
                        span,
                        DiagnosticSeverity::Error,
                        kind,
                    ));
                }
            }
        }

        if let Some(meter_diag) = compute_meter_diagnostic_with_pickup(
            total_duration,
            ctx.active_time,
            source.len(),
            ctx.is_pickup,
        ) {
            diagnostics.push(meter_diag);
        }

        DialectParseOutput {
            events,
            chords: Some(chords),
            repeat: saw_repeat.then_some(repeat_state),
            attributes_change: None,
            is_pickup: None,
            navigation: None,
            span_map,
            total_duration,
            diagnostics,
        }
    }
}

fn format_jianpu_chord_head(
    notes: &[NoteData],
    key: tacet_ir::KeySignature,
    allow_partial_ties: bool,
) -> (String, bool) {
    let all_tied = !notes.is_empty() && notes.iter().all(|n| n.tie_to_next);
    let any_tied = notes.iter().any(|n| n.tie_to_next);
    let emit_partial = allow_partial_ties && any_tied && !all_tied;
    let mut inner = String::from('<');
    for (idx, n) in notes.iter().enumerate() {
        if idx > 0 {
            inner.push(' ');
        }
        let (deg, oct_off, alter) = key.movable_do_from_pitch(n.pitch);
        inner.push_str(&format_jianpu_pitch(deg, oct_off, alter));
        if emit_partial && n.tie_to_next {
            inner.push('~');
        }
    }
    inner.push('>');
    (inner, emit_partial)
}

fn format_jianpu_pitch(degree: u8, oct_offset: i8, alter: i8) -> String {
    let acc = match alter {
        -2 => "bb",
        -1 => "b",
        0 => "",
        1 => "#",
        2 => "##",
        _ => "",
    };
    let oct = if oct_offset > 0 {
        "'".repeat(oct_offset as usize)
    } else if oct_offset < 0 {
        ",".repeat((-oct_offset) as usize)
    } else {
        String::new()
    };
    format!("{acc}{degree}{oct}")
}

fn scan_jianpu_tokens(source: &str) -> Vec<(Range<usize>, &str)> {
    let bytes = source.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let start = i;
        if bytes[i] == b'[' {
            if i + 2 < bytes.len() && matches!(bytes[i + 1], b'1'..=b'9') && bytes[i + 2] == b'.' {
                i += 3;
            } else {
                while i < bytes.len() && bytes[i] != b']' {
                    i += 1;
                }
                if i < bytes.len() {
                    i += 1;
                }
            }
        } else if bytes[i] == b'<' {
            while i < bytes.len() && bytes[i] != b'>' {
                i += 1;
            }
            if i < bytes.len() {
                i += 1;
            }
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
        } else if bytes[i].is_ascii_digit() && i + 1 < bytes.len() && bytes[i + 1] == b'{' {
            i += 2;
            while i < bytes.len() && bytes[i] != b'}' {
                i += 1;
            }
            if i < bytes.len() {
                i += 1;
            }
        } else {
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
        }
        out.push((start..i, &source[start..i]));
    }
    out
}

fn parse_jianpu_event(
    raw: &str,
    ctx: &DialectContext,
    source_span: Range<usize>,
) -> Result<DraftEvent, DiagnosticKind> {
    let mut s = raw;
    let slur = if let Some(st) = s.strip_suffix("()") {
        s = st;
        SlurRole::StartAndEnd
    } else if let Some(st) = s.strip_suffix('(') {
        s = st;
        SlurRole::Start
    } else if let Some(st) = s.strip_suffix(')') {
        s = st;
        SlurRole::End
    } else {
        SlurRole::None
    };

    let tie_to_next = if let Some(st) = s.strip_suffix('~') {
        s = st;
        true
    } else {
        false
    };

    // Chord token: `<1 3 5>`, `<1 3 5>_`, `<b3 5 b7>(`, etc.
    if let Some(after_open) = s.strip_prefix('<') {
        let (inner, tail) = after_open
            .split_once('>')
            .ok_or(DiagnosticKind::UnclosedChord)?;
        let mut chord_notes = Vec::new();
        for part in inner.split_whitespace() {
            let mut ps = part;
            let note_tied = if let Some(st) = ps.strip_suffix('~') {
                ps = st;
                true
            } else {
                false
            };
            let mut chromatic_alter: i8 = 0;
            if let Some(r) = ps.strip_prefix("##") {
                chromatic_alter = 2;
                ps = r;
            } else if let Some(r) = ps.strip_prefix("bb") {
                chromatic_alter = -2;
                ps = r;
            } else if let Some(r) = ps.strip_prefix('#') {
                chromatic_alter = 1;
                ps = r;
            } else if let Some(r) = ps.strip_prefix('b') {
                chromatic_alter = -1;
                ps = r;
            }
            let mut pc = ps.chars();
            let deg_ch = pc
                .next()
                .ok_or_else(|| DiagnosticKind::ExpectedJianpuDegree {
                    token: part.to_owned(),
                })?;
            let deg = deg_ch
                .to_digit(10)
                .filter(|&d| (1..=7).contains(&d))
                .ok_or(DiagnosticKind::InvalidJianpuDegree { ch: deg_ch })?
                as u8;
            let mut oct_off: i8 = 0;
            for ch in pc {
                match ch {
                    '\'' => oct_off += 1,
                    ',' => oct_off -= 1,
                    other => {
                        return Err(DiagnosticKind::UnexpectedJianpuSuffix {
                            suffix: other.to_string(),
                            token: part.to_owned(),
                        });
                    }
                }
            }
            let pitch = ctx
                .active_key
                .pitch_from_movable_do(deg, oct_off, chromatic_alter);
            chord_notes.push(NoteData::with_tie(pitch, tie_to_next || note_tied));
        }
        if chord_notes.is_empty() {
            return Err(DiagnosticKind::EmptyChord);
        }
        let mut denom: u32 = 4;
        let mut dots: u8 = 0;
        for ch in tail.chars() {
            match ch {
                '_' => denom = if denom == 4 { 8 } else { (denom * 2).min(64) },
                '=' => denom = if denom < 16 { 16 } else { (denom * 2).min(64) },
                '.' => dots = (dots + 1).min(2),
                other => {
                    return Err(DiagnosticKind::UnexpectedJianpuSuffix {
                        suffix: other.to_string(),
                        token: raw.to_owned(),
                    });
                }
            }
        }
        let full_tie = tie_to_next || chord_notes.iter().all(|n| n.tie_to_next);
        return Ok(DraftEvent {
            duration: duration_from_denom_and_dots(denom, dots),
            dots,
            kind: EventKind::Chord(chord_notes),
            tie_to_next: full_tie,
            slur,
            articulations: None,
            ornaments: None,
            grace_notes: None,
            dynamic: None,
            source_span,
        });
    }

    // Prefix accidentals (`#`, `##`, `b`, `bb`)
    let mut chromatic_alter: i8 = 0;
    if let Some(r) = s.strip_prefix("##") {
        chromatic_alter = 2;
        s = r;
    } else if let Some(r) = s.strip_prefix("bb") {
        chromatic_alter = -2;
        s = r;
    } else if let Some(r) = s.strip_prefix('#') {
        chromatic_alter = 1;
        s = r;
    } else if let Some(r) = s.strip_prefix('b') {
        chromatic_alter = -1;
        s = r;
    }

    let mut chars = s.chars();
    let deg_ch = chars
        .next()
        .ok_or_else(|| DiagnosticKind::ExpectedJianpuDegree {
            token: raw.to_owned(),
        })?;
    let degree = deg_ch
        .to_digit(10)
        .filter(|&d| d <= 7)
        .ok_or(DiagnosticKind::InvalidJianpuDegree { ch: deg_ch })? as u8;
    let mut tail = chars.as_str();

    let mut oct_offset: i8 = 0;
    while let Some(ch) = tail.chars().next() {
        match ch {
            '\'' => {
                oct_offset += 1;
                tail = &tail[1..];
            }
            ',' => {
                oct_offset -= 1;
                tail = &tail[1..];
            }
            _ => break,
        }
    }

    let mut denom: u32 = 4;
    let mut dots: u8 = 0;
    for ch in tail.chars() {
        match ch {
            '_' => denom = if denom == 4 { 8 } else { (denom * 2).min(64) },
            '=' => denom = if denom < 16 { 16 } else { (denom * 2).min(64) },
            '.' => dots = (dots + 1).min(2),
            other => {
                return Err(DiagnosticKind::UnexpectedJianpuSuffix {
                    suffix: other.to_string(),
                    token: raw.to_owned(),
                });
            }
        }
    }

    let kind = if degree == 0 {
        EventKind::Rest
    } else {
        let pitch = ctx
            .active_key
            .pitch_from_movable_do(degree, oct_offset, chromatic_alter);
        EventKind::Note(NoteData::new(pitch))
    };

    Ok(DraftEvent {
        duration: duration_from_denom_and_dots(denom, dots),
        dots,
        kind,
        tie_to_next,
        slur,
        articulations: None,
        ornaments: None,
        grace_notes: None,
        dynamic: None,
        source_span,
    })
}
