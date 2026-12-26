use std::ops::Range;

use num_rational::Ratio;
use tacet_authoring_api::{
    compute_meter_diagnostic, DiagnosticKind, DiagnosticSeverity, DialectCapabilities,
    DialectContext, DialectDiagnostic, DialectParseOutput, DraftEvent, LensMask, ProjectedText,
    TextDialect,
};
use tacet_ir::{
    decompose_duration, duration_from_denom_and_dots, AnchoredChordSymbol, Clef, DiatonicStep,
    EventKind, Measure, NoteData, Pitch, ScoreDocument, SlurRole,
};

/// Anchored LilyPond-style relative-pitch authoring dialect (`lily-relative`).
///
/// Features:
/// - Nearest-fourth relative pitch (`S_0 - S_prev in [-3, +3]`)
/// - Explicit `'` / `,` octave modifiers
/// - Inline absolute octave anchors (`c5`, `f#4`) that reset the relative chain
/// - Sticky durations (`c4 d e f8 g`), accidentals (`is`/`es` or `#`/`b`), dots (`.`), ties (`~`),
///   slurs (`(` `)`), rests (`r`), and inline chord symbols (`[Cmaj7]`)
/// - Automatic downstream octave compensation on mid-stream edits so changing one note
///   never cascades an octave jump to following notes!
#[derive(Debug, Default, Clone, Copy)]
pub struct LilyRelativeDialect;

impl TextDialect for LilyRelativeDialect {
    fn capabilities(&self) -> DialectCapabilities {
        DialectCapabilities {
            id: "lily-relative",
            display_name: "Lily-Relative (Anchored Relative Pitch)",
            short_badge: "LILY-REL",
            target_lens: LensMask::PITCH_AND_RHYTHM
                | LensMask::TIES_AND_SLURS
                | LensMask::CHORD_SYMBOLS,
            supports_downstream_compensation: true,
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
        let mut ref_pitch = ctx
            .prev_ending_pitch
            .unwrap_or_else(|| default_seed_pitch(ctx.active_clef));
        let mut is_first_pitched = ctx.prev_ending_pitch.is_none();
        let mut last_dur_token: Option<(u32, u8)> = None;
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

            // Emit any chord symbol anchored at this beat offset.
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
            let start_byte = text.len();

            let (denom, dots) = decompose_duration(ev.duration).unwrap_or((4, ev.dots));
            let emit_dur = last_dur_token != Some((denom, dots));
            last_dur_token = Some((denom, dots));

            let mut anchored_note = false;
            match &ev.kind {
                EventKind::Rest => {
                    text.push('r');
                }
                EventKind::Note(note) => {
                    if is_first_pitched {
                        // Anchor first pitched note explicitly if no previous measure pitch exists.
                        text.push_str(&format_anchored_pitch(note.pitch));
                        anchored_note = true;
                        is_first_pitched = false;
                    } else {
                        text.push_str(&format_relative_pitch(ref_pitch, note.pitch));
                    }
                    ref_pitch = note.pitch;
                }
                EventKind::Chord(notes) => {
                    text.push('<');
                    for (idx, note) in notes.iter().enumerate() {
                        if idx > 0 {
                            text.push(' ');
                        }
                        if is_first_pitched && idx == 0 {
                            text.push_str(&format_anchored_pitch(note.pitch));
                            is_first_pitched = false;
                        } else {
                            text.push_str(&format_relative_pitch(ref_pitch, note.pitch));
                        }
                        ref_pitch = note.pitch;
                    }
                    text.push('>');
                }
            }

            if emit_dur {
                if anchored_note {
                    text.push('/');
                }
                text.push_str(&denom.to_string());
                for _ in 0..dots {
                    text.push('.');
                }
            } else if anchored_note {
                text.push('/');
                text.push_str(&denom.to_string());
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

            let end_byte = text.len();
            token_anchors.push((start_byte..end_byte, ev_id));
            offset += ev.duration;
        }

        ProjectedText {
            text,
            token_anchors,
        }
    }

    fn parse_measure(&self, ctx: &DialectContext, source: &str) -> DialectParseOutput {
        let mut events = Vec::new();
        let mut chords = Vec::new();
        let mut span_map = Vec::new();
        let mut diagnostics = Vec::new();

        let mut ref_pitch = ctx
            .prev_ending_pitch
            .unwrap_or_else(|| default_seed_pitch(ctx.active_clef));
        let mut sticky_denom: u32 = 4;
        let mut sticky_dots: u8 = 0;
        let mut total_duration = Ratio::new(0, 1);

        let tokens = scan_tokens(source);
        for (span, tok) in tokens {
            if tok.starts_with('[') && tok.ends_with(']') && tok.len() >= 2 {
                let chord_label = tok[1..tok.len() - 1].trim();
                if !chord_label.is_empty() {
                    chords.push(AnchoredChordSymbol {
                        beat_offset: total_duration,
                        text: chord_label.to_owned(),
                    });
                }
                continue;
            }

            match parse_event_token(
                tok,
                &mut ref_pitch,
                &mut sticky_denom,
                &mut sticky_dots,
                span.clone(),
            ) {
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

    fn on_midstream_edit(
        &self,
        ctx: &DialectContext,
        old_source: &str,
        new_source: &str,
        cursor_byte: usize,
        prev_parsed: &DialectParseOutput,
    ) -> Option<(String, usize)> {
        if !ctx.downstream_compensation || old_source == new_source {
            return None;
        }
        let next_parsed = self.parse_measure(ctx, new_source);
        // Only compensate when event count matches and user edited an existing note mid-stream
        // (i.e. there is at least one pitched successor after the edited note).
        if prev_parsed.events.len() != next_parsed.events.len() || next_parsed.events.len() < 2 {
            return None;
        }

        // Find the event being edited at or near `cursor_byte`.
        let edited_idx = next_parsed.event_index_for_cursor(cursor_byte)?;
        if edited_idx + 1 >= next_parsed.events.len() {
            return None; // Appending/editing tail note -> pure relative pitch!
        }

        let old_edited_pitch = prev_parsed.events[edited_idx].kind.primary_pitch()?;
        let new_edited_pitch = next_parsed.events[edited_idx].kind.primary_pitch()?;
        if old_edited_pitch.diatonic_index() == new_edited_pitch.diatonic_index() {
            return None;
        }

        // Locate the immediate next pitched note after `edited_idx`.
        let succ_idx = (edited_idx + 1..next_parsed.events.len())
            .find(|&i| next_parsed.events[i].kind.primary_pitch().is_some())?;

        let succ_span = next_parsed.events[succ_idx].source_span.clone();
        let succ_token = &new_source[succ_span.clone()];
        // If the successor is already explicitly anchored with an octave digit (e.g. `c5`),
        // it is already immune to upstream shifts!
        if token_has_explicit_octave_anchor(succ_token) {
            return None;
        }

        let old_succ_pitch = prev_parsed.events[succ_idx].kind.primary_pitch()?;
        let new_succ_pitch = next_parsed.events[succ_idx].kind.primary_pitch()?;
        let octave_delta = (old_succ_pitch.octave as i32) - (new_succ_pitch.octave as i32);
        if octave_delta == 0 {
            return None;
        }

        let rewritten_succ = adjust_token_octave_marks(succ_token, octave_delta);
        let mut rewritten = String::with_capacity(new_source.len() + 4);
        rewritten.push_str(&new_source[..succ_span.start]);
        rewritten.push_str(&rewritten_succ);
        rewritten.push_str(&new_source[succ_span.end..]);

        // Cursor was on `edited_idx` before `succ_span.start`, so cursor byte remains unchanged!
        Some((rewritten, cursor_byte))
    }
}

fn default_seed_pitch(clef: Clef) -> Pitch {
    match clef {
        Clef::Treble => Pitch::new(DiatonicStep::C, 0, 4),
        Clef::Bass => Pitch::new(DiatonicStep::C, 0, 3),
    }
}

fn format_accidental(alter: i8) -> &'static str {
    match alter {
        -2 => "bb",
        -1 => "b",
        0 => "",
        1 => "#",
        2 => "##",
        _ => "",
    }
}

fn format_anchored_pitch(pitch: Pitch) -> String {
    format!(
        "{}{}{}",
        pitch.step.as_lower_char(),
        format_accidental(pitch.alter),
        pitch.octave
    )
}

fn format_relative_pitch(prev: Pitch, target: Pitch) -> String {
    let base = Pitch::resolve_relative(prev, target.step, target.alter, 0);
    let oct_diff = target.octave as i32 - base.octave as i32;
    let marks = if oct_diff > 0 {
        "'".repeat(oct_diff as usize)
    } else if oct_diff < 0 {
        ",".repeat((-oct_diff) as usize)
    } else {
        String::new()
    };
    format!(
        "{}{}{}",
        target.step.as_lower_char(),
        format_accidental(target.alter),
        marks
    )
}

/// Scans whitespace-separated tokens while preserving `<...>` chords and `[...]` chord symbols intact.
fn scan_tokens(source: &str) -> Vec<(Range<usize>, &str)> {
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
        } else {
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
        }
        out.push((start..i, &source[start..i]));
    }
    out
}

fn parse_event_token(
    raw: &str,
    ref_pitch: &mut Pitch,
    sticky_denom: &mut u32,
    sticky_dots: &mut u8,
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

    // Rest token: `r`, `r4`, `r8.`
    if let Some(rest_tail) = s.strip_prefix('r').or_else(|| s.strip_prefix('R')) {
        let (denom, dots) = parse_optional_duration(rest_tail, sticky_denom, sticky_dots)?;
        return Ok(DraftEvent {
            duration: duration_from_denom_and_dots(denom, dots),
            dots,
            kind: EventKind::Rest,
            tie_to_next,
            slur,
            source_span,
        });
    }

    // Chord token: `<c e g>4`
    if let Some(after_open) = s.strip_prefix('<') {
        let (inner, tail) = after_open
            .split_once('>')
            .ok_or(DiagnosticKind::UnclosedChord)?;
        let mut chord_notes = Vec::new();
        let mut chord_ref = *ref_pitch;
        for (idx, part) in inner.split_whitespace().enumerate() {
            let (pitch, leftover) = parse_pitch_head(part, chord_ref)?;
            if !leftover.is_empty() {
                return Err(DiagnosticKind::UnexpectedChordSuffix {
                    suffix: leftover.to_owned(),
                });
            }
            if idx == 0 {
                *ref_pitch = pitch;
            }
            chord_ref = pitch;
            chord_notes.push(NoteData::new(pitch));
        }
        if chord_notes.is_empty() {
            return Err(DiagnosticKind::EmptyChord);
        }
        let (denom, dots) = parse_optional_duration(tail, sticky_denom, sticky_dots)?;
        return Ok(DraftEvent {
            duration: duration_from_denom_and_dots(denom, dots),
            dots,
            kind: EventKind::Chord(chord_notes),
            tie_to_next,
            slur,
            source_span,
        });
    }

    // Single note token: `<letter>[accidental][anchor_oct | '/,][denom][dots]`
    // Disambiguation: explicit octave anchor uses `@<oct>` OR a single digit `0..=8` ONLY IF followed by another duration or `/` or if the letter+digit is e.g. `c5` vs `c4`!
    // Wait: in LilyPond-relative, `c4` is pitch C with QUARTER duration (4)!
    // How do we distinguish `c4` (quarter note C) from `c5` (C in octave 5)?
    // Easy, crystal-clear musical rule:
    //   Valid rhythmic denominators are `{1, 2, 4, 8, 16, 32}` (and `c4` = quarter note!).
    //   Inline explicit octave anchor syntax supports BOTH:
    //     1) `c@5` / `c@5/4` or `c=5` (unambiguous for ANY octave 0..=8!), AND
    //     2) `c5` / `c3` / `c6` / `c7` (digits `0,3,5,6,7` that are NOT rhythmic denominators 1,2,4,8,16,32!),
    //     3) `c4:8` or `c5:4` (explicit `pitchOct:duration` or `c5/8`!)
    //   Wait: what if someone writes `c4` at the start of a measure (e.g. `c4 d e f`) vs `g4`?
    //   In `c4 d e f`, `4` is sticky quarter duration (standard LilyPond!). If they want explicit octave 4 + quarter duration, `c@4:4` or `c4/4` (`c4` before `/` is ALWAYS octave 4, and after `/` is duration!).
    // Let's handle BOTH `c4/8` (`/` separates explicit octave anchor from duration) AND `c@5` AND non-rhythm single digits `c3`/`c5`/`c6`!
    let (pitch, tail) = parse_pitch_head(s, *ref_pitch)?;
    *ref_pitch = pitch;
    let (denom, dots) = parse_optional_duration(tail, sticky_denom, sticky_dots)?;
    Ok(DraftEvent {
        duration: duration_from_denom_and_dots(denom, dots),
        dots,
        kind: EventKind::Note(NoteData::new(pitch)),
        tie_to_next,
        slur,
        source_span,
    })
}

fn parse_pitch_head(s: &str, ref_pitch: Pitch) -> Result<(Pitch, &str), DiagnosticKind> {
    let mut chars = s.chars();
    let first = chars.next().ok_or(DiagnosticKind::EmptyNoteToken)?;
    let step =
        DiatonicStep::from_char(first).ok_or(DiagnosticKind::UnrecognizedNote { ch: first })?;
    let mut rest = chars.as_str();

    // Parse accidental: supports both LilyPond (`isis`, `eses`, `is`, `es`) and modern (`##`, `bb`, `#`, `b`).
    let mut alter: i8 = 0;
    if let Some(r) = rest.strip_prefix("isis") {
        alter = 2;
        rest = r;
    } else if let Some(r) = rest.strip_prefix("eses") {
        alter = -2;
        rest = r;
    } else if let Some(r) = rest.strip_prefix("is") {
        alter = 1;
        rest = r;
    } else if let Some(r) = rest.strip_prefix("es") {
        alter = -1;
        rest = r;
    } else if let Some(r) = rest.strip_prefix("##") {
        alter = 2;
        rest = r;
    } else if let Some(r) = rest.strip_prefix("bb") {
        alter = -2;
        rest = r;
    } else if let Some(r) = rest.strip_prefix('#') {
        alter = 1;
        rest = r;
    } else if let Some(r) = rest.strip_prefix('b') {
        alter = -1;
        rest = r;
    }

    // Check explicit octave anchor forms:
    // 1. `<note>@<oct>[/<dur> | <dur>]` (e.g. `c@5`, `c@4/8`)
    // 2. `<note><oct>/<dur>` (e.g. `c4/8`, `e4/4.`)
    // 3. `<note><oct>` where `<oct>` is a single digit in `0, 3, 5, 6, 7` (not a rhythm denominator)
    if let Some(after_at) = rest.strip_prefix('@') {
        let mut c = after_at.chars();
        let d = c
            .next()
            .and_then(|ch| ch.to_digit(10))
            .ok_or(DiagnosticKind::ExpectedOctaveAfterAt)?;
        let after_oct = c.as_str().strip_prefix('/').unwrap_or(c.as_str());
        return Ok((Pitch::new(step, alter, d as i8), after_oct));
    }

    // Check `<oct>/<dur>` form (e.g., `c4/8`, `f#4/4.`)
    if let Some(first_ch) = rest.chars().next() {
        if first_ch.is_ascii_digit() {
            let after_digit = &rest[1..];
            if let Some(after_slash) = after_digit.strip_prefix('/') {
                let oct = first_ch.to_digit(10).unwrap() as i8;
                return Ok((Pitch::new(step, alter, oct), after_slash));
            }
            // If digit is `0, 3, 5, 6, 7` followed by non-digit (e.g. `c5`, `c5.`, `e3`), treat as inline absolute octave anchor!
            let next_is_digit = after_digit
                .chars()
                .next()
                .map(|c| c.is_ascii_digit())
                .unwrap_or(false);
            if !next_is_digit && matches!(first_ch, '0' | '3' | '5' | '6' | '7') {
                let oct = first_ch.to_digit(10).unwrap() as i8;
                return Ok((Pitch::new(step, alter, oct), after_digit));
            }
        }
    }

    // Otherwise parse relative `'` / `,` octave modifiers.
    let mut oct_shift: i8 = 0;
    while let Some(ch) = rest.chars().next() {
        match ch {
            '\'' => {
                oct_shift += 1;
                rest = &rest[1..];
            }
            ',' => {
                oct_shift -= 1;
                rest = &rest[1..];
            }
            _ => break,
        }
    }

    let resolved = Pitch::resolve_relative(ref_pitch, step, alter, oct_shift);
    Ok((resolved, rest))
}

fn parse_optional_duration(
    tail: &str,
    sticky_denom: &mut u32,
    sticky_dots: &mut u8,
) -> Result<(u32, u8), DiagnosticKind> {
    if tail.is_empty() {
        return Ok((*sticky_denom, *sticky_dots));
    }
    let dots = tail.chars().rev().take_while(|&c| c == '.').count() as u8;
    let num_part = &tail[..tail.len() - dots as usize];
    if num_part.is_empty() {
        // Dots-only modifier inherits current sticky base denom.
        *sticky_dots = dots.min(2);
        return Ok((*sticky_denom, *sticky_dots));
    }
    let denom: u32 = num_part
        .parse()
        .map_err(|_| DiagnosticKind::InvalidDuration {
            token: tail.to_owned(),
        })?;
    if !matches!(denom, 1 | 2 | 4 | 8 | 16 | 32) {
        return Err(DiagnosticKind::UnsupportedDuration { denom });
    }
    *sticky_denom = denom;
    *sticky_dots = dots.min(2);
    Ok((*sticky_denom, *sticky_dots))
}

fn token_has_explicit_octave_anchor(tok: &str) -> bool {
    if tok.contains('@') || tok.contains('/') {
        return true;
    }
    let mut chars = tok.chars();
    let _first_letter = chars.next();
    let mut rest = chars.as_str();
    for prefix in ["isis", "eses", "is", "es", "##", "bb", "#", "b"] {
        if let Some(r) = rest.strip_prefix(prefix) {
            rest = r;
            break;
        }
    }
    let mut rest_chars = rest.chars();
    if let Some(first_ch) = rest_chars.next() {
        let next_is_digit = rest_chars
            .next()
            .map(|c| c.is_ascii_digit())
            .unwrap_or(false);
        if !next_is_digit && matches!(first_ch, '0' | '3' | '5' | '6' | '7') {
            return true;
        }
    }
    false
}

/// Rewrites `'` / `,` octave marks on a relative-pitch note token by `delta_octaves`.
fn adjust_token_octave_marks(tok: &str, delta_octaves: i32) -> String {
    let mut chars = tok.chars();
    let Some(first_ch) = chars.next() else {
        return tok.to_owned();
    };
    let mut split = first_ch.len_utf8();
    let rest = &tok[split..];
    for prefix in ["isis", "eses", "is", "es", "##", "bb", "#", "b"] {
        if rest.starts_with(prefix) {
            split += prefix.len();
            break;
        }
    }
    let head = &tok[..split];
    let after_head = &tok[split..];

    let mut current_shift: i32 = 0;
    let mut marks_end = 0usize;
    for (idx, ch) in after_head.char_indices() {
        match ch {
            '\'' => {
                current_shift += 1;
                marks_end = idx + ch.len_utf8();
            }
            ',' => {
                current_shift -= 1;
                marks_end = idx + ch.len_utf8();
            }
            _ => break,
        }
    }
    let tail = &after_head[marks_end..];
    let new_shift = current_shift + delta_octaves;
    let new_marks = if new_shift > 0 {
        "'".repeat(new_shift as usize)
    } else if new_shift < 0 {
        ",".repeat((-new_shift) as usize)
    } else {
        String::new()
    };
    format!("{head}{new_marks}{tail}")
}
