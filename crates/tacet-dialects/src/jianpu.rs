use std::ops::Range;

use num_rational::Ratio;
use tacet_authoring_api::{
    compute_meter_diagnostic, DiagnosticKind, DiagnosticSeverity, DialectCapabilities,
    DialectContext, DialectDiagnostic, DialectParseOutput, DraftEvent, LensMask, ProjectedText,
    TextDialect,
};
use tacet_ir::{
    decompose_duration, duration_from_denom_and_dots, quarter, AnchoredChordSymbol, EventKind,
    Measure, NoteData, ScoreDocument, SlurRole,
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
            id: "jianpu-movable-do",
            display_name: "Jianpu (首调简谱 Movable-Do)",
            short_badge: "JIANPU",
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

        let Some(voice) = measure.voices.get(voice_idx) else {
            return ProjectedText {
                text,
                token_anchors,
            };
        };

        for &ev_id in &voice.events {
            let Some(ev) = doc.events.get(ev_id) else {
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

            if !text.is_empty() {
                text.push(' ');
            }
            let start = text.len();

            let head = match &ev.kind {
                EventKind::Rest => "0".to_owned(),
                EventKind::Note(note) => {
                    let (deg, oct_off, alter) = ctx.active_key.movable_do_from_pitch(note.pitch);
                    format_jianpu_pitch(deg, oct_off, alter)
                }
                EventKind::Chord(notes) => {
                    if let Some(first) = notes.first() {
                        let (deg, oct_off, alter) =
                            ctx.active_key.movable_do_from_pitch(first.pitch);
                        format_jianpu_pitch(deg, oct_off, alter)
                    } else {
                        "0".to_owned()
                    }
                }
            };

            let (denom, dots) = decompose_duration(ev.duration).unwrap_or((4, ev.dots));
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

            if ev.tie_to_next {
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

        let tokens = scan_jianpu_tokens(source);
        for (span, tok) in tokens {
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

            // Sustain dash `-` extends the previous note by +1 quarter beat (merging `1 -` -> half, `1 - -` -> dotted half, `1 - - -` -> whole).
            if tok == "-" {
                if let Some(last) = events.last_mut() {
                    let ext = quarter();
                    last.duration += ext;
                    last.dots = decompose_duration(last.duration)
                        .map(|(_, d)| d)
                        .unwrap_or(0);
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

        if let Some(meter_diag) =
            compute_meter_diagnostic(total_duration, ctx.active_time, source.len())
        {
            diagnostics.push(meter_diag);
        }

        DialectParseOutput {
            events,
            chords: Some(chords),
            span_map,
            total_duration,
            diagnostics,
        }
    }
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
            while i < bytes.len() && bytes[i] != b']' {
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
            '_' => denom = if denom == 4 { 8 } else { (denom * 2).min(32) },
            '=' => denom = 16,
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
        source_span,
    })
}
