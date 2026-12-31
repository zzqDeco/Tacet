use std::borrow::Cow;
use std::ops::Range;

use num_rational::Ratio;
use tacet_authoring_api::{
    compute_meter_diagnostic_with_pickup, DiagnosticKind, DiagnosticSeverity, DialectCapabilities,
    DialectContext, DialectDiagnostic, DialectParseOutput, DraftEvent, LensMask, ProjectedText,
    TextDialect,
};
use tacet_ir::{
    decompose_duration, decompose_tuplet, duration_from_denom_and_dots, AnchoredChordSymbol,
    ArticulationSet, Clef, DiatonicStep, DynamicMark, EventKind, GraceNote, KeySignature, Measure,
    MeasureAttributes, MeasureRepeat, NavigationMark, NoteData, OrnamentSet, Pitch, ScoreDocument,
    SlurRole, TimeSignature,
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
            id: Cow::Borrowed("lily-relative"),
            display_name: Cow::Borrowed("Lily-Relative (Anchored Relative Pitch)"),
            short_badge: Cow::Borrowed("LILY-REL"),
            target_lens: LensMask::PITCH_AND_RHYTHM
                | LensMask::TIES_AND_SLURS
                | LensMask::ARTICULATIONS
                | LensMask::DYNAMICS
                | LensMask::CHORD_SYMBOLS
                | LensMask::ORNAMENTS,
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

        if measure.repeat.start {
            text.push_str("|:");
        }
        if measure.is_pickup {
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str("@pickup");
        }
        if let Some(attrs) = measure.attributes_change {
            if let Some(c) = attrs.clef {
                if !text.is_empty() {
                    text.push(' ');
                }
                text.push_str(&format!("@clef:{}", c.as_str()));
            }
            if let Some(k) = attrs.key {
                if !text.is_empty() {
                    text.push(' ');
                }
                text.push_str(&format!("@key:{}", k.display_name()));
            }
            if let Some(t) = attrs.time {
                if !text.is_empty() {
                    text.push(' ');
                }
                text.push_str(&format!("@time:{t}"));
            }
            if let Some(bpm) = attrs.tempo_bpm {
                if !text.is_empty() {
                    text.push(' ');
                }
                text.push_str(&format!("@tempo:{bpm}"));
            }
        }
        for nav in &measure.navigation {
            if !text.is_empty() {
                text.push(' ');
            }
            text.push('@');
            text.push_str(nav.as_str());
        }
        if let Some(v) = measure.repeat.volta {
            if !text.is_empty() {
                text.push(' ');
            }
            text.push('[');
            text.push_str(&v.to_string());
            text.push_str(". ");
            text = text.trim_end().to_owned();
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

            // Detect contiguous tuplet groups (e.g. 3 eighth-triplets -> `3{c8 d e}`).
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
                    let mut inner_last_dur: Option<(u32, u8)> = None;
                    for &tid in &voice.events[e_cursor..end] {
                        let Some(tev) = doc.events.get(tid) else {
                            continue;
                        };
                        if !text.ends_with('{') {
                            text.push(' ');
                        }
                        let start_byte = text.len();
                        let emit_dur = inner_last_dur != Some((t_denom, 0));
                        inner_last_dur = Some((t_denom, 0));
                        let mut anchored_note = false;
                        match &tev.kind {
                            EventKind::Rest => text.push('r'),
                            EventKind::Note(note) => {
                                if is_first_pitched {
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
                                let mut chord_ref = ref_pitch;
                                for (idx, note) in notes.iter().enumerate() {
                                    if idx > 0 {
                                        text.push(' ');
                                    }
                                    if is_first_pitched && idx == 0 {
                                        text.push_str(&format_anchored_pitch(note.pitch));
                                        is_first_pitched = false;
                                    } else {
                                        text.push_str(&format_relative_pitch(
                                            chord_ref, note.pitch,
                                        ));
                                    }
                                    if idx == 0 {
                                        ref_pitch = note.pitch;
                                    }
                                    chord_ref = note.pitch;
                                }
                                text.push('>');
                            }
                        }
                        if emit_dur || anchored_note {
                            if anchored_note {
                                text.push('/');
                            }
                            text.push_str(&t_denom.to_string());
                        }
                        if tev.tie_to_next {
                            text.push('~');
                        }
                        match tev.slur {
                            SlurRole::None => {}
                            SlurRole::Start => text.push('('),
                            SlurRole::End => text.push(')'),
                            SlurRole::StartAndEnd => text.push_str("()"),
                        }
                        if tev.articulations.contains(ArticulationSet::STACCATO) {
                            text.push_str("-.");
                        }
                        if tev.articulations.contains(ArticulationSet::ACCENT) {
                            text.push_str("->");
                        }
                        if tev.articulations.contains(ArticulationSet::TENUTO) {
                            text.push_str("--");
                        }
                        if tev.articulations.contains(ArticulationSet::FERMATA) {
                            text.push_str("-^");
                        }
                        if tev.ornaments.contains(OrnamentSet::TRILL) {
                            text.push_str("\\tr");
                        }
                        if tev.ornaments.contains(OrnamentSet::MORDENT) {
                            text.push_str("\\mordent");
                        }
                        if tev.ornaments.contains(OrnamentSet::TURN) {
                            text.push_str("\\turn");
                        }
                        if tev.ornaments.contains(OrnamentSet::ARPEGGIO) {
                            text.push_str("\\arp");
                        }
                        if let Some(d) = tev.dynamic {
                            text.push('\\');
                            text.push_str(d.as_str());
                        }
                        let end_byte = text.len();
                        token_anchors.push((start_byte..end_byte, tid));
                        offset += tev.duration;
                    }
                    text.push('}');
                    last_dur_token = Some((t_denom, 0));
                    e_cursor = end;
                    continue;
                }
            }

            if !text.is_empty() {
                text.push(' ');
            }
            let start_byte = text.len();

            let (denom, dots) = decompose_duration(ev.duration)
                .or_else(|| decompose_tuplet(ev.duration).map(|(d, _, _)| (d, 0)))
                .unwrap_or((4, ev.dots));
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
                    let mut chord_ref = ref_pitch;
                    for (idx, note) in notes.iter().enumerate() {
                        if idx > 0 {
                            text.push(' ');
                        }
                        if is_first_pitched && idx == 0 {
                            text.push_str(&format_anchored_pitch(note.pitch));
                            is_first_pitched = false;
                        } else {
                            text.push_str(&format_relative_pitch(chord_ref, note.pitch));
                        }
                        if idx == 0 {
                            ref_pitch = note.pitch;
                        }
                        chord_ref = note.pitch;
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
            if ev.articulations.contains(ArticulationSet::STACCATO) {
                text.push_str("-.");
            }
            if ev.articulations.contains(ArticulationSet::ACCENT) {
                text.push_str("->");
            }
            if ev.articulations.contains(ArticulationSet::TENUTO) {
                text.push_str("--");
            }
            if ev.articulations.contains(ArticulationSet::FERMATA) {
                text.push_str("-^");
            }
            if ev.ornaments.contains(OrnamentSet::TRILL) {
                text.push_str("\\tr");
            }
            if ev.ornaments.contains(OrnamentSet::MORDENT) {
                text.push_str("\\mordent");
            }
            if ev.ornaments.contains(OrnamentSet::TURN) {
                text.push_str("\\turn");
            }
            if ev.ornaments.contains(OrnamentSet::ARPEGGIO) {
                text.push_str("\\arp");
            }
            if let Some(d) = ev.dynamic {
                text.push('\\');
                text.push_str(d.as_str());
            }

            let end_byte = text.len();
            token_anchors.push((start_byte..end_byte, ev_id));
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
        let mut repeat_state = MeasureRepeat::default();
        let mut saw_repeat = false;
        let mut attrs_change = MeasureAttributes::default();
        let mut saw_attrs = false;
        let mut is_pickup: Option<bool> = None;
        let mut navigation: Vec<NavigationMark> = Vec::new();
        let mut saw_nav = false;

        let tokens = scan_tokens(source);
        for (span, tok) in tokens {
            if let Some(dir) = tok.strip_prefix('@') {
                if dir.eq_ignore_ascii_case("pickup") {
                    is_pickup = Some(true);
                    continue;
                }
                if let Some((k, v)) = dir.split_once(':') {
                    match k.to_ascii_lowercase().as_str() {
                        "clef" => {
                            if let Some(c) = Clef::from_name(v) {
                                attrs_change.clef = Some(c);
                                saw_attrs = true;
                            }
                        }
                        "key" => {
                            if let Ok(ks) = KeySignature::from_name(v) {
                                attrs_change.key = Some(ks);
                                saw_attrs = true;
                            }
                        }
                        "time" => {
                            if let Ok(ts) = TimeSignature::from_str_meter(v) {
                                attrs_change.time = Some(ts);
                                saw_attrs = true;
                            }
                        }
                        "tempo" => {
                            if let Ok(bpm) = v.parse::<u16>() {
                                attrs_change.tempo_bpm = Some(bpm.clamp(30, 280));
                                saw_attrs = true;
                            }
                        }
                        _ => {}
                    }
                    continue;
                }
                if let Some(mark) = NavigationMark::from_name(dir) {
                    navigation.push(mark);
                    saw_nav = true;
                    continue;
                }
            }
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
                let chord_label = tok[1..tok.len() - 1].trim();
                if !chord_label.is_empty() {
                    chords.push(AnchoredChordSymbol {
                        beat_offset: total_duration,
                        text: chord_label.to_owned(),
                    });
                }
                continue;
            }

            // Tuplet group token: `3{c8 d e}` or `5{c16 d e f g}`.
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
                        let inner_tokens = scan_tokens(inner);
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
                            match parse_event_token(
                                itok,
                                &mut ref_pitch,
                                &mut sticky_denom,
                                &mut sticky_dots,
                                abs_span.clone(),
                            ) {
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

        if let Some(meter_diag) = compute_meter_diagnostic_with_pickup(
            total_duration,
            ctx.active_time,
            source.len(),
            is_pickup.unwrap_or(ctx.is_pickup),
        ) {
            diagnostics.push(meter_diag);
        }

        DialectParseOutput {
            events,
            chords: Some(chords),
            repeat: saw_repeat.then_some(repeat_state),
            attributes_change: saw_attrs.then_some(attrs_change),
            is_pickup,
            navigation: saw_nav.then_some(navigation),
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
        Clef::Treble | Clef::Alto => Pitch::new(DiatonicStep::C, 0, 4),
        Clef::Bass | Clef::Tab => Pitch::new(DiatonicStep::C, 0, 3),
        Clef::Percussion => Pitch::new(DiatonicStep::C, 0, 2),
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
            // Handle volta endings `[1.` / `[2.` without scanning past whitespace.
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
        } else if bytes[i].is_ascii_digit() && i + 1 < bytes.len() && bytes[i + 1] == b'{' {
            i += 2;
            while i < bytes.len() && bytes[i] != b'}' {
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
    let mut dynamic: Option<DynamicMark> = None;
    let mut ornaments = OrnamentSet::empty();
    let grace_notes: Option<Vec<GraceNote>> = None;
    loop {
        if let Some(idx) = s.rfind('\\') {
            let tag = &s[idx + 1..];
            if let Some(d) = DynamicMark::from_name(tag) {
                dynamic = Some(d);
                s = &s[..idx];
                continue;
            }
            match tag.to_ascii_lowercase().as_str() {
                "tr" | "trill" => {
                    ornaments |= OrnamentSet::TRILL;
                    s = &s[..idx];
                    continue;
                }
                "mordent" | "mord" => {
                    ornaments |= OrnamentSet::MORDENT;
                    s = &s[..idx];
                    continue;
                }
                "turn" => {
                    ornaments |= OrnamentSet::TURN;
                    s = &s[..idx];
                    continue;
                }
                "arp" | "arpeggio" => {
                    ornaments |= OrnamentSet::ARPEGGIO;
                    s = &s[..idx];
                    continue;
                }
                _ => {}
            }
        }
        break;
    }
    let orn_opt = (!ornaments.is_empty()).then_some(ornaments);

    let mut articulations = ArticulationSet::empty();
    loop {
        if let Some(st) = s.strip_suffix("-.") {
            articulations |= ArticulationSet::STACCATO;
            s = st;
        } else if let Some(st) = s.strip_suffix("->") {
            articulations |= ArticulationSet::ACCENT;
            s = st;
        } else if let Some(st) = s.strip_suffix("--") {
            articulations |= ArticulationSet::TENUTO;
            s = st;
        } else if let Some(st) = s.strip_suffix("-^") {
            articulations |= ArticulationSet::FERMATA;
            s = st;
        } else {
            break;
        }
    }
    let art_opt = (!articulations.is_empty()).then_some(articulations);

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
            articulations: art_opt,
            ornaments: orn_opt,
            grace_notes: grace_notes.clone(),
            dynamic,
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
            let (pitch, leftover) = parse_pitch_head_ex(part, chord_ref, true)?;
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
            articulations: art_opt,
            ornaments: orn_opt,
            grace_notes: grace_notes.clone(),
            dynamic,
            source_span,
        });
    }

    let (pitch, tail) = parse_pitch_head(s, *ref_pitch)?;
    *ref_pitch = pitch;
    let (denom, dots) = parse_optional_duration(tail, sticky_denom, sticky_dots)?;
    Ok(DraftEvent {
        duration: duration_from_denom_and_dots(denom, dots),
        dots,
        kind: EventKind::Note(NoteData::new(pitch)),
        tie_to_next,
        slur,
        articulations: art_opt,
        ornaments: orn_opt,
        grace_notes,
        dynamic,
        source_span,
    })
}

fn parse_pitch_head(s: &str, ref_pitch: Pitch) -> Result<(Pitch, &str), DiagnosticKind> {
    parse_pitch_head_ex(s, ref_pitch, false)
}

fn parse_pitch_head_ex(
    s: &str,
    ref_pitch: Pitch,
    allow_all_octave_digits: bool,
) -> Result<(Pitch, &str), DiagnosticKind> {
    let mut chars = s.chars();
    let first = chars.next().ok_or(DiagnosticKind::EmptyNoteToken)?;
    let step =
        DiatonicStep::from_char(first).ok_or(DiagnosticKind::UnrecognizedNote { ch: first })?;
    let mut rest = chars.as_str();

    // Parse accidental: supports both LilyPond (`isis`, `eses`, `is`, `es`, plus Dutch
    // contractions `es`/`eses` for Eb/Ebb and `as`/`ases` for Ab/Abb) and modern (`##`, `bb`, `#`, `b`).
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
    } else if matches!(step, DiatonicStep::E | DiatonicStep::A) && rest.starts_with("ses") {
        alter = -2;
        rest = &rest[3..];
    } else if matches!(step, DiatonicStep::E | DiatonicStep::A) && rest.starts_with('s') {
        alter = -1;
        rest = &rest[1..];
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
                if let Some(oct) = first_ch.to_digit(10) {
                    return Ok((Pitch::new(step, alter, oct as i8), after_slash));
                }
            }
            // Inside `<...>` chords (where durations never appear), any single trailing digit
            // `0..=9` is an explicit octave anchor (`<a4 f>4`); outside chords, `0, 3, 5, 6, 7`
            // are unambiguous octave anchors (`c5`, `e3`).
            let next_is_digit = after_digit
                .chars()
                .next()
                .map(|c| c.is_ascii_digit())
                .unwrap_or(false);
            if !next_is_digit
                && (allow_all_octave_digits || matches!(first_ch, '0' | '3' | '5' | '6' | '7'))
            {
                if let Some(oct) = first_ch.to_digit(10) {
                    return Ok((Pitch::new(step, alter, oct as i8), after_digit));
                }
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
