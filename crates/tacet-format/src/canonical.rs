use std::collections::BTreeMap;

use num_rational::Ratio;
use serde::{Deserialize, Serialize};
use tacet_ir::{
    decompose_duration, format_duration_token, parse_duration_token, AnchoredChordSymbol,
    ArticulationSet, ChordFretboard, Clef, DynamicMark, EventKind, GraceNote, GuitarBrushDirection,
    GuitarHarmonicKind, GuitarSlideKind, GuitarTechnique, KeySignature, LyricToken,
    MeasureAttributes, MeasureRepeat, MusicalDuration, NavigationMark, NoteData, OrnamentSet,
    Pitch, ScoreDocument, ScoreMetadata, ScoreSpanner, SlurRole, SpannerKind, TimeSignature,
    TimedEvent,
};

use crate::FormatError;

#[derive(Debug, Serialize, Deserialize)]
struct TacetFile {
    score: ScoreSection,
    #[serde(default)]
    part: Vec<PartSection>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    spanner: Vec<SpannerSection>,
}

#[derive(Debug, Serialize, Deserialize)]
struct ScoreSection {
    version: u32,
    title: String,
    #[serde(default)]
    composer: String,
    key: String,
    time: String,
    tempo: u16,
}

fn is_zero_i8(v: &i8) -> bool {
    *v == 0
}

fn is_zero_u8(v: &u8) -> bool {
    *v == 0
}

fn default_volume_100() -> u8 {
    100
}

fn is_default_volume(v: &u8) -> bool {
    *v == 100
}

fn default_pan_64() -> u8 {
    64
}

fn is_default_pan(v: &u8) -> bool {
    *v == 64
}

#[derive(Debug, Serialize, Deserialize)]
struct PartSection {
    id: String,
    name: String,
    clef: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    midi_channel: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    gm_program: Option<u8>,
    #[serde(default, skip_serializing_if = "is_zero_i8")]
    transpose_semitones: i8,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    muted: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    solo: bool,
    #[serde(
        default = "default_volume_100",
        skip_serializing_if = "is_default_volume"
    )]
    volume: u8,
    #[serde(default = "default_pan_64", skip_serializing_if = "is_default_pan")]
    pan: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    string_tuning: Option<Vec<u8>>,
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    capo_fret: u8,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    show_chord_diagrams: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    staff_lines_override: Option<u8>,
    #[serde(default)]
    measures: BTreeMap<String, MeasureSection>,
}

#[derive(Debug, Serialize, Deserialize)]
struct SpannerSection {
    kind: String,
    part: usize,
    start_measure: usize,
    start_beat: String,
    end_measure: usize,
    end_beat: String,
    #[serde(default)]
    written_ottava: bool,
}

#[derive(Debug, Serialize, Deserialize)]
struct MeasureSection {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pickup: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    clef: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    time: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tempo: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    repeat: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    nav: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rehearsal: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    chords: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    voices: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lyrics: Option<String>,
}

/// Serializes a canonical `ScoreDocument` into a clean, Git-diff-friendly `.tacet` TOML string.
pub fn to_tacet_string(doc: &ScoreDocument) -> Result<String, FormatError> {
    let mut parts = Vec::with_capacity(doc.parts.len());

    for part in &doc.parts {
        let mut measures = BTreeMap::new();
        for (m_idx, measure) in part.measures.iter().enumerate() {
            let mut voices = Vec::with_capacity(measure.voices.len());
            for voice in &measure.voices {
                let tokens: Vec<String> = voice
                    .events
                    .iter()
                    .filter_map(|id| doc.events.get(*id))
                    .map(encode_event_token)
                    .collect();
                voices.push(tokens.join(" "));
            }

            let chords = if measure.chords.is_empty() {
                None
            } else {
                let encoded: Vec<String> = measure
                    .chords
                    .iter()
                    .map(|c| {
                        let base = format!(
                            "{}/{}:{}",
                            c.beat_offset.numer(),
                            c.beat_offset.denom(),
                            escape_inline_field(&c.text, false)
                        );
                        if let Some(fb) = &c.fretboard {
                            let frets: Vec<String> =
                                fb.string_frets.iter().map(|f| f.to_string()).collect();
                            format!("{base}[{}:{}]", fb.first_fret, frets.join(","))
                        } else {
                            base
                        }
                    })
                    .collect();
                Some(encoded.join(" "))
            };

            let lyrics = if measure.lyrics.is_empty() {
                None
            } else {
                let encoded: Vec<String> = measure
                    .lyrics
                    .iter()
                    .map(|l| {
                        let escaped = escape_inline_field(&l.text, !l.hyphenated);
                        let suffix = if l.hyphenated { "-" } else { "" };
                        if l.verse <= 1 {
                            format!("{}:{}{}", l.event_index, escaped, suffix)
                        } else {
                            format!("v{}:{}:{}{}", l.verse, l.event_index, escaped, suffix)
                        }
                    })
                    .collect();
                Some(encoded.join(" "))
            };

            let repeat = if measure.repeat.is_empty() {
                None
            } else {
                let mut tags = Vec::new();
                if measure.repeat.start {
                    tags.push("start".to_owned());
                }
                if measure.repeat.end {
                    tags.push("end".to_owned());
                }
                if let Some(v) = measure.repeat.volta {
                    tags.push(format!("volta:{v}"));
                }
                Some(tags.join(","))
            };

            let nav = if measure.navigation.is_empty() {
                None
            } else {
                Some(
                    measure
                        .navigation
                        .iter()
                        .map(|n| n.as_str())
                        .collect::<Vec<_>>()
                        .join(","),
                )
            };

            let attrs = measure.attributes_change.unwrap_or_default();
            // Key by sequential 1-based slot so pickup bars (display number 0) still sort cleanly first.
            let key_num = format!("{:04}", m_idx + 1);
            measures.insert(
                key_num,
                MeasureSection {
                    pickup: measure.is_pickup.then_some(true),
                    clef: attrs.clef.map(|c| c.as_str().to_owned()),
                    key: attrs.key.map(|k| k.display_name().to_owned()),
                    time: attrs.time.map(|t| t.to_string()),
                    tempo: attrs.tempo_bpm,
                    repeat,
                    nav,
                    rehearsal: measure.rehearsal_mark.clone(),
                    chords,
                    voices,
                    lyrics,
                },
            );
        }

        parts.push(PartSection {
            id: part.id.clone(),
            name: part.name.clone(),
            clef: part.initial_clef.as_str().to_owned(),
            midi_channel: part.midi_channel,
            gm_program: part.gm_program,
            transpose_semitones: part.transposition_semitones,
            muted: part.muted,
            solo: part.solo,
            volume: part.volume.min(127),
            pan: part.pan.min(127),
            string_tuning: part.string_tuning.clone(),
            capo_fret: part.capo_fret,
            show_chord_diagrams: part.show_chord_diagrams,
            staff_lines_override: part.staff_lines_override,
            measures,
        });
    }

    let mut spanners = Vec::new();
    for sp in &doc.spanners {
        if let (Some((_, sm)), Some((_, em))) = (
            doc.locate_measure(sp.start_measure),
            doc.locate_measure(sp.end_measure),
        ) {
            spanners.push(SpannerSection {
                kind: sp.kind.as_str().to_owned(),
                part: sp.part_idx,
                start_measure: sm,
                start_beat: format!("{}/{}", sp.start_beat.numer(), sp.start_beat.denom()),
                end_measure: em,
                end_beat: format!("{}/{}", sp.end_beat.numer(), sp.end_beat.denom()),
                written_ottava: sp.written_ottava,
            });
        }
    }

    let file = TacetFile {
        score: ScoreSection {
            version: crate::TACET_FORMAT_VERSION,
            title: doc.meta.title.clone(),
            composer: doc.meta.composer.clone(),
            key: doc.meta.initial_key.display_name().to_owned(),
            time: doc.meta.initial_time.to_string(),
            tempo: doc.meta.initial_tempo_bpm,
        },
        part: parts,
        spanner: spanners,
    };

    toml::to_string_pretty(&file).map_err(|e| FormatError::Serialize(e.to_string()))
}

/// Parses a `.tacet` canonical TOML document back into a `ScoreDocument`.
pub fn from_tacet_str(input: &str) -> Result<ScoreDocument, FormatError> {
    let parsed: TacetFile = toml::from_str(input).map_err(|e| FormatError::Parse(e.to_string()))?;

    let initial_key = KeySignature::from_name(&parsed.score.key)
        .map_err(|e| FormatError::Parse(e.to_string()))?;
    let initial_time = TimeSignature::from_str_meter(&parsed.score.time)
        .map_err(|e| FormatError::Parse(e.to_string()))?;

    let mut doc = ScoreDocument::new(ScoreMetadata {
        title: parsed.score.title,
        composer: parsed.score.composer,
        initial_key,
        initial_time,
        initial_tempo_bpm: parsed.score.tempo.max(20),
    });

    for part_sec in parsed.part {
        let clef = Clef::from_name(&part_sec.clef).unwrap_or(Clef::Treble);
        let p_idx = doc.add_part(part_sec.id, part_sec.name, clef);
        doc.parts[p_idx].midi_channel = part_sec.midi_channel.map(|c| c.min(15));
        doc.parts[p_idx].gm_program = part_sec.gm_program.map(|p| p.min(127));
        doc.parts[p_idx].transposition_semitones = part_sec.transpose_semitones.clamp(-36, 36);
        doc.parts[p_idx].muted = part_sec.muted;
        doc.parts[p_idx].solo = part_sec.solo;
        doc.parts[p_idx].volume = part_sec.volume.min(127);
        doc.parts[p_idx].pan = part_sec.pan.min(127);
        doc.parts[p_idx].string_tuning = part_sec
            .string_tuning
            .filter(|t| !t.is_empty() && t.len() <= 8);
        doc.parts[p_idx].capo_fret = part_sec.capo_fret.min(12);
        doc.parts[p_idx].show_chord_diagrams = part_sec.show_chord_diagrams;
        doc.parts[p_idx].staff_lines_override = part_sec.staff_lines_override;

        let mut ordered_measures: Vec<(u32, MeasureSection)> = part_sec
            .measures
            .into_iter()
            .filter_map(|(k, v)| k.trim().parse::<u32>().ok().map(|n| (n, v)))
            .collect();
        ordered_measures.sort_by_key(|(n, _)| *n);

        for (m_idx, (_key_num, m_sec)) in ordered_measures.into_iter().enumerate() {
            doc.alloc_measure(p_idx);
            doc.parts[p_idx].measures[m_idx].is_pickup = m_sec.pickup.unwrap_or(false);

            let attrs = MeasureAttributes {
                clef: m_sec.clef.as_deref().and_then(Clef::from_name),
                key: m_sec
                    .key
                    .as_deref()
                    .and_then(|s| KeySignature::from_name(s).ok()),
                time: m_sec
                    .time
                    .as_deref()
                    .and_then(|s| TimeSignature::from_str_meter(s).ok()),
                tempo_bpm: m_sec.tempo,
            };
            if attrs.clef.is_some()
                || attrs.key.is_some()
                || attrs.time.is_some()
                || attrs.tempo_bpm.is_some()
            {
                doc.parts[p_idx].measures[m_idx].attributes_change = Some(attrs);
            }

            if let Some(rep_str) = m_sec.repeat {
                let mut rep = MeasureRepeat::default();
                for tag in rep_str.split(',').map(str::trim) {
                    if tag == "start" {
                        rep.start = true;
                    } else if tag == "end" {
                        rep.end = true;
                    } else if let Some(v_s) = tag.strip_prefix("volta:") {
                        rep.volta = v_s.parse::<u8>().ok();
                    }
                }
                doc.parts[p_idx].measures[m_idx].repeat = rep;
            }

            if let Some(nav_str) = m_sec.nav {
                let mut nav = Vec::new();
                for tag in nav_str.split(',').map(str::trim) {
                    if let Some(mark) = NavigationMark::from_name(tag) {
                        nav.push(mark);
                    }
                }
                doc.parts[p_idx].measures[m_idx].navigation = nav;
            }
            doc.parts[p_idx].measures[m_idx].rehearsal_mark = m_sec.rehearsal.and_then(|s| {
                let t = s.trim();
                (!t.is_empty()).then(|| t.to_owned())
            });

            for (v_idx, voice_str) in m_sec.voices.iter().enumerate() {
                for tok in voice_str.split_whitespace() {
                    let ev = decode_event_token(tok)?;
                    doc.push_event(p_idx, m_idx, v_idx, ev);
                }
            }

            if let Some(chords_str) = m_sec.chords {
                let mut chords = Vec::new();
                for tok in chords_str.split_whitespace() {
                    if let Some((offset_str, raw_label)) = tok.split_once(':') {
                        let offset =
                            parse_ratio_offset(offset_str).unwrap_or_else(|| Ratio::new(0, 1));
                        let (label_part, fretboard) = if let Some(b_start) = raw_label.rfind('[') {
                            if let Some(inner) = raw_label[b_start + 1..].strip_suffix(']') {
                                let fb = inner.split_once(':').and_then(|(ff_s, frets_s)| {
                                    let ff = ff_s.parse::<u8>().ok()?;
                                    let frets: Vec<i8> = frets_s
                                        .split(',')
                                        .filter_map(|s| s.parse::<i8>().ok())
                                        .collect();
                                    (!frets.is_empty()).then(|| ChordFretboard::new(ff, frets))
                                });
                                (&raw_label[..b_start], fb)
                            } else {
                                (raw_label, None)
                            }
                        } else {
                            (raw_label, None)
                        };
                        let (unescaped, _) = unescape_inline_field(label_part);
                        chords.push(AnchoredChordSymbol {
                            beat_offset: offset,
                            text: unescaped,
                            fretboard,
                        });
                    }
                }
                doc.parts[p_idx].measures[m_idx].chords = chords;
            }

            if let Some(lyrics_str) = m_sec.lyrics {
                let mut lyrics = Vec::new();
                for tok in lyrics_str.split_whitespace() {
                    if let Some(after_v) = tok.strip_prefix('v') {
                        if let Some((v_s, rest)) = after_v.split_once(':') {
                            if let (Ok(verse), Some((idx_s, raw))) =
                                (v_s.parse::<u8>(), rest.split_once(':'))
                            {
                                if let Ok(event_index) = idx_s.parse::<usize>() {
                                    let (text, hyphenated) = unescape_inline_field(raw);
                                    lyrics.push(LyricToken::new(
                                        event_index,
                                        text,
                                        hyphenated,
                                        verse,
                                    ));
                                    continue;
                                }
                            }
                        }
                    }
                    if let Some((idx_s, raw)) = tok.split_once(':') {
                        if let Ok(event_index) = idx_s.parse::<usize>() {
                            let (text, hyphenated) = unescape_inline_field(raw);
                            lyrics.push(LyricToken::new(event_index, text, hyphenated, 1));
                        }
                    }
                }
                doc.parts[p_idx].measures[m_idx].lyrics = lyrics;
            }
        }
    }

    doc.renumber_measures();

    for sp_sec in parsed.spanner {
        let Some(kind) = SpannerKind::from_name(&sp_sec.kind) else {
            continue;
        };
        let Some(part) = doc.parts.get(sp_sec.part) else {
            continue;
        };
        let (Some(sm), Some(em)) = (
            part.measures.get(sp_sec.start_measure).map(|m| m.id),
            part.measures.get(sp_sec.end_measure).map(|m| m.id),
        ) else {
            continue;
        };
        let sb = parse_ratio_offset(&sp_sec.start_beat).unwrap_or_else(|| Ratio::new(0, 1));
        let eb = parse_ratio_offset(&sp_sec.end_beat).unwrap_or_else(|| Ratio::new(0, 1));
        doc.add_spanner(kind, sp_sec.part, sm, sb, em, eb, sp_sec.written_ottava);
    }

    Ok(doc)
}

fn escape_inline_field(s: &str, escape_trailing_hyphen: bool) -> String {
    let mut out = String::with_capacity(s.len());
    let chars: Vec<char> = s.chars().collect();
    for (idx, &ch) in chars.iter().enumerate() {
        if ch == '\\' {
            out.push_str("\\\\");
        } else if ch.is_whitespace() {
            out.push_str("\\_");
        } else if escape_trailing_hyphen && ch == '-' && idx + 1 == chars.len() {
            out.push_str("\\-");
        } else {
            out.push(ch);
        }
    }
    out
}

fn unescape_inline_field(raw: &str) -> (String, bool) {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    let mut trailing_unescaped_hyphen = false;
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('_') => {
                    out.push(' ');
                    trailing_unescaped_hyphen = false;
                }
                Some('-') => {
                    out.push('-');
                    trailing_unescaped_hyphen = false;
                }
                Some('\\') => {
                    out.push('\\');
                    trailing_unescaped_hyphen = false;
                }
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                    trailing_unescaped_hyphen = false;
                }
                None => {
                    out.push('\\');
                    trailing_unescaped_hyphen = false;
                }
            }
        } else if ch == '-' && chars.peek().is_none() {
            trailing_unescaped_hyphen = true;
        } else {
            out.push(ch);
            trailing_unescaped_hyphen = false;
        }
    }
    (out, trailing_unescaped_hyphen)
}

fn parse_ratio_offset(s: &str) -> Option<MusicalDuration> {
    if let Some((n_s, d_s)) = s.split_once('/') {
        let n: u32 = n_s.parse().ok()?;
        let d: u32 = d_s.parse().ok()?;
        if d == 0 {
            return None;
        }
        Some(Ratio::new(n, d))
    } else {
        let beats: u32 = s.parse().ok()?;
        Some(Ratio::new(beats, 4))
    }
}

fn encode_note_head(n: &NoteData) -> String {
    let mut out = match n.fretted {
        Some(fp) => format!(
            "{}:{}:{}",
            n.pitch.to_canonical_string(),
            fp.string,
            fp.fret
        ),
        None => n.pitch.to_canonical_string(),
    };
    if !n.technique.is_empty() {
        let mut flags: Vec<String> = Vec::new();
        if n.technique.bend_quarter_tones > 0 {
            if n.technique.bend_release {
                flags.push(format!("br{}", n.technique.bend_quarter_tones));
            } else {
                flags.push(format!("b{}", n.technique.bend_quarter_tones));
            }
        }
        if let Some(sl) = n.technique.slide {
            flags.push(
                match sl {
                    GuitarSlideKind::ShiftUp => "su",
                    GuitarSlideKind::ShiftDown => "sd",
                    GuitarSlideKind::LegatoUp => "lu",
                    GuitarSlideKind::LegatoDown => "ld",
                }
                .to_owned(),
            );
        }
        if let Some(hm) = n.technique.harmonic {
            flags.push(
                match hm {
                    GuitarHarmonicKind::Natural => "hn",
                    GuitarHarmonicKind::Artificial => "ha",
                }
                .to_owned(),
            );
        }
        if n.technique.dead_note {
            flags.push("x".to_owned());
        }
        if n.technique.hammer_pull {
            flags.push("hp".to_owned());
        }
        if n.technique.palm_mute {
            flags.push("pm".to_owned());
        }
        if n.technique.vibrato {
            flags.push("vib".to_owned());
        }
        if n.technique.tap {
            flags.push("tap".to_owned());
        }
        if n.technique.let_ring {
            flags.push("lr".to_owned());
        }
        if n.technique.ghost_note {
            flags.push("gh".to_owned());
        }
        if let Some(brush) = n.technique.brush {
            flags.push(
                match brush {
                    GuitarBrushDirection::Down => "bd",
                    GuitarBrushDirection::Up => "bu",
                }
                .to_owned(),
            );
        }
        if !flags.is_empty() {
            out.push('|');
            out.push_str(&flags.join(";"));
        }
    }
    out
}

fn decode_note_head(raw: &str, tie_to_next: bool) -> Result<NoteData, FormatError> {
    let (base_raw, tech_raw) = match raw.split_once('|') {
        Some((b, t)) => (b, Some(t)),
        None => (raw, None),
    };
    let mut parts = base_raw.split(':');
    let p_str = parts
        .next()
        .ok_or_else(|| FormatError::Parse(format!("empty note head: {raw}")))?;
    let pitch = Pitch::from_canonical_str(p_str).map_err(|e| FormatError::Parse(e.to_string()))?;
    let mut nd = match (parts.next(), parts.next(), parts.next()) {
        (None, _, _) => NoteData::with_tie(pitch, tie_to_next),
        (Some(s_str), Some(f_str), None) => {
            let string: u8 = s_str
                .parse()
                .map_err(|_| FormatError::Parse(format!("invalid TAB string in '{raw}'")))?;
            let fret: u8 = f_str
                .parse()
                .map_err(|_| FormatError::Parse(format!("invalid TAB fret in '{raw}'")))?;
            if !(1..=8).contains(&string) || fret > 29 {
                return Err(FormatError::Parse(format!(
                    "out-of-range TAB string:fret in '{raw}'"
                )));
            }
            NoteData::with_fret(pitch, string, fret, tie_to_next)
        }
        _ => {
            return Err(FormatError::Parse(format!(
                "invalid fretted note head '{raw}'"
            )))
        }
    };
    if let Some(flags_str) = tech_raw {
        let mut tech = GuitarTechnique::default();
        for tok in flags_str.split(';').filter(|s| !s.is_empty()) {
            match tok {
                "su" => tech.slide = Some(GuitarSlideKind::ShiftUp),
                "sd" => tech.slide = Some(GuitarSlideKind::ShiftDown),
                "lu" => tech.slide = Some(GuitarSlideKind::LegatoUp),
                "ld" => tech.slide = Some(GuitarSlideKind::LegatoDown),
                "hn" => tech.harmonic = Some(GuitarHarmonicKind::Natural),
                "ha" => tech.harmonic = Some(GuitarHarmonicKind::Artificial),
                "x" => tech.dead_note = true,
                "hp" => tech.hammer_pull = true,
                "pm" => tech.palm_mute = true,
                "vib" => tech.vibrato = true,
                "tap" => tech.tap = true,
                "lr" => tech.let_ring = true,
                "gh" => tech.ghost_note = true,
                "bd" => tech.brush = Some(GuitarBrushDirection::Down),
                "bu" => tech.brush = Some(GuitarBrushDirection::Up),
                _ => {
                    if let Some(num) = tok.strip_prefix("br") {
                        if let Ok(q) = num.parse::<u8>() {
                            tech.bend_quarter_tones = q.min(12);
                            tech.bend_release = true;
                        }
                    } else if let Some(num) = tok.strip_prefix('b') {
                        if let Ok(q) = num.parse::<u8>() {
                            tech.bend_quarter_tones = q.min(12);
                        }
                    }
                }
            }
        }
        nd.technique = tech;
    }
    Ok(nd)
}

/// Canonical token encoding:
/// `<head>/<dur>[~][<slur>][!<arts>][%<orns>][^<graces>][@<dyn>]`
fn encode_event_token(ev: &TimedEvent) -> String {
    let head = match &ev.kind {
        EventKind::Rest => "r".to_owned(),
        EventKind::Note(n) => encode_note_head(n),
        EventKind::Chord(notes) => {
            let inner: Vec<String> = notes
                .iter()
                .enumerate()
                .map(|(idx, n)| {
                    let mut p = encode_note_head(n);
                    if ev.is_note_tied(idx) {
                        p.push('~');
                    }
                    p
                })
                .collect();
            format!("{{{}}}", inner.join(","))
        }
    };
    let dur_tok = format_duration_token(ev.duration, ev.dots);
    let mut out = format!("{head}/{dur_tok}");
    if matches!(ev.kind, EventKind::Note(_)) && ev.has_any_tie() {
        out.push('~');
    }
    match ev.slur {
        SlurRole::None => {}
        SlurRole::Start => out.push('('),
        SlurRole::End => out.push(')'),
        SlurRole::StartAndEnd => out.push_str("()"),
    }
    if !ev.articulations.is_empty() {
        out.push('!');
        if ev.articulations.contains(ArticulationSet::STACCATO) {
            out.push('s');
        }
        if ev.articulations.contains(ArticulationSet::ACCENT) {
            out.push('a');
        }
        if ev.articulations.contains(ArticulationSet::TENUTO) {
            out.push('t');
        }
        if ev.articulations.contains(ArticulationSet::FERMATA) {
            out.push('f');
        }
    }
    if !ev.ornaments.is_empty() {
        out.push('%');
        if ev.ornaments.contains(OrnamentSet::TRILL) {
            out.push('t');
        }
        if ev.ornaments.contains(OrnamentSet::MORDENT) {
            out.push('m');
        }
        if ev.ornaments.contains(OrnamentSet::TURN) {
            out.push('u');
        }
        if ev.ornaments.contains(OrnamentSet::ARPEGGIO) {
            out.push('a');
        }
        if ev.ornaments.contains(OrnamentSet::TREMOLO_1) {
            out.push('1');
        }
        if ev.ornaments.contains(OrnamentSet::TREMOLO_2) {
            out.push('2');
        }
        if ev.ornaments.contains(OrnamentSet::TREMOLO_3) {
            out.push('3');
        }
        if ev.ornaments.contains(OrnamentSet::GLISSANDO) {
            out.push('g');
        }
    }
    if !ev.grace_notes.is_empty() {
        out.push('^');
        let list: Vec<String> = ev
            .grace_notes
            .iter()
            .map(|g| {
                let tag = if g.slashed { "s" } else { "p" };
                format!("{tag}:{}", g.pitch.to_canonical_string())
            })
            .collect();
        out.push_str(&list.join(","));
    }
    if let Some(d) = ev.dynamic {
        out.push('@');
        out.push_str(d.as_str());
    }
    out
}

fn decode_event_token(token: &str) -> Result<TimedEvent, FormatError> {
    let (head, mut rest) = token
        .split_once('/')
        .ok_or_else(|| FormatError::Parse(format!("invalid canonical event token: {token}")))?;

    let mut dynamic = None;
    if let Some((before_dyn, dyn_part)) = rest.split_once('@') {
        dynamic = DynamicMark::from_name(dyn_part);
        rest = before_dyn;
    }

    let mut grace_notes = Vec::new();
    if let Some((before_gr, gr_part)) = rest.split_once('^') {
        for item in gr_part.split(',') {
            if let Some((tag, p_s)) = item.split_once(':') {
                if let Ok(pitch) = Pitch::from_canonical_str(p_s) {
                    grace_notes.push(GraceNote {
                        pitch,
                        slashed: tag == "s",
                    });
                }
            }
        }
        rest = before_gr;
    }

    let mut ornaments = OrnamentSet::empty();
    if let Some((before_orn, orn_part)) = rest.split_once('%') {
        for ch in orn_part.chars() {
            match ch {
                't' => ornaments |= OrnamentSet::TRILL,
                'm' => ornaments |= OrnamentSet::MORDENT,
                'u' => ornaments |= OrnamentSet::TURN,
                'a' => ornaments |= OrnamentSet::ARPEGGIO,
                '1' => ornaments |= OrnamentSet::TREMOLO_1,
                '2' => ornaments |= OrnamentSet::TREMOLO_2,
                '3' => ornaments |= OrnamentSet::TREMOLO_3,
                'g' => ornaments |= OrnamentSet::GLISSANDO,
                _ => {}
            }
        }
        rest = before_orn;
    }

    let mut articulations = ArticulationSet::empty();
    if let Some((before_art, art_part)) = rest.split_once('!') {
        for ch in art_part.chars() {
            match ch {
                's' => articulations |= ArticulationSet::STACCATO,
                'a' => articulations |= ArticulationSet::ACCENT,
                't' => articulations |= ArticulationSet::TENUTO,
                'f' => articulations |= ArticulationSet::FERMATA,
                _ => {}
            }
        }
        rest = before_art;
    }

    let slur = if let Some(stripped) = rest.strip_suffix("()") {
        rest = stripped;
        SlurRole::StartAndEnd
    } else if let Some(stripped) = rest.strip_suffix('(') {
        rest = stripped;
        SlurRole::Start
    } else if let Some(stripped) = rest.strip_suffix(')') {
        rest = stripped;
        SlurRole::End
    } else {
        SlurRole::None
    };

    let tie_to_next = if let Some(stripped) = rest.strip_suffix('~') {
        rest = stripped;
        true
    } else {
        false
    };

    let (duration, dots) = parse_duration_token(rest)
        .ok_or_else(|| FormatError::Parse(format!("invalid duration in token: {token}")))?;

    let mut chord_has_per_note_tie = false;
    let kind = if head == "r" {
        EventKind::Rest
    } else if head.starts_with('{') && head.ends_with('}') {
        let inner = &head[1..head.len() - 1];
        let mut notes = Vec::new();
        for raw_p in inner.split(',') {
            let (p_str, note_tied) = match raw_p.strip_suffix('~') {
                Some(stripped) => {
                    chord_has_per_note_tie = true;
                    (stripped, true)
                }
                None => (raw_p, false),
            };
            notes.push(decode_note_head(p_str, note_tied)?);
        }
        if tie_to_next && !chord_has_per_note_tie {
            for n in &mut notes {
                n.tie_to_next = true;
            }
        }
        EventKind::Chord(notes)
    } else {
        EventKind::Note(decode_note_head(head, tie_to_next)?)
    };

    let normalized_dots = decompose_duration(duration).map(|(_, d)| d).unwrap_or(dots);
    let effective_tie = tie_to_next || chord_has_per_note_tie;

    Ok(TimedEvent {
        duration,
        dots: normalized_dots,
        kind,
        articulations,
        ornaments,
        grace_notes,
        dynamic,
        tie_to_next: effective_tie,
        slur,
    })
}

#[allow(dead_code)]
fn _keep_spanner_used(_: &ScoreSpanner) {}
