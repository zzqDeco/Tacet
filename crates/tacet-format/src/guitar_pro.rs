//! Native pure-Rust Guitar Pro importer (`.gp` GP7/GP8 ZIP-GPIF XML and `.gp3`/`.gp4`/`.gp5`
//! binary formats) plus deterministic GP5.10 and GP7/GP8 GPIF writers for round-trip testing.

use std::collections::HashMap;
use std::fmt::Write as _;

use num_rational::Ratio;
use roxmltree::{Document, Node, ParsingOptions};
use tacet_ir::{
    decompose_duration, AnchoredChordSymbol, ArticulationSet, ChordFretboard, Clef, DiatonicStep,
    DynamicMark, EventKind, FretPosition, GraceNote, GuitarBrushDirection, GuitarHarmonicKind,
    GuitarSlideKind, GuitarTechnique, KeySignature, LyricToken, MeasureAttributes, NoteData,
    OrnamentSet, Pitch, ScoreDocument, ScoreMetadata, SlurRole, SpannerKind, TimeSignature,
    TimedEvent, Voice, STANDARD_GUITAR_TUNING_MIDI,
};

use crate::mxl_zip::{decode_xml_bytes, extract_zip_entry_bytes, write_zip_entries};
use crate::FormatError;

const MAX_GP_MEASURES: usize = 4_096;
const MAX_GP_TRACKS: usize = 64;
const MAX_GP_BEATS_PER_VOICE: usize = 512;
const MAX_GP_NOTICES: usize = 4_096;
const MAX_GP_BEND_POINTS: usize = 256;

/// Imports a Guitar Pro file from raw bytes, automatically detecting:
/// - **GP7 / GP8 `.gp`** (PKZIP archive containing `Content/score.gpif` XML)
/// - **GP3 / GP4 / GP5 `.gp3`/`.gp4`/`.gp5`** (binary `FICHIER GUITAR PRO v3.00` .. `v5.10`)
pub fn import_guitar_pro(bytes: &[u8]) -> Result<ScoreDocument, FormatError> {
    if bytes.len() >= 4 && bytes[0..4] == [0x50, 0x4B, 0x03, 0x04] {
        return import_gp_zip(bytes);
    }
    if bytes.len() >= 31 {
        let len = usize::from(bytes[0]).min(30);
        if let Ok(hdr) = std::str::from_utf8(&bytes[1..1 + len]) {
            if hdr.starts_with("FICHIER GUITAR PRO v") {
                return import_gp_binary(bytes);
            }
        }
    }
    Err(FormatError::Parse(
        "unrecognized Guitar Pro file (expected GP7/GP8 ZIP archive or GP3/GP4/GP5 binary header)"
            .to_owned(),
    ))
}

// =============================================================================
// Part 1: GP7 / GP8 `.gp` (PKZIP + `Content/score.gpif` XML)
// =============================================================================

fn child_by_tag<'a>(node: Node<'a, 'a>, tag: &str) -> Option<Node<'a, 'a>> {
    node.children().find(|n| n.has_tag_name(tag))
}

fn child_text<'a>(node: Node<'a, 'a>, tag: &str) -> Option<&'a str> {
    child_by_tag(node, tag)
        .and_then(|n| n.text())
        .map(str::trim)
}

fn gpif_property<'a>(node: Node<'a, 'a>, name: &str) -> Option<Node<'a, 'a>> {
    child_by_tag(node, "Properties")?
        .children()
        .find(|n| n.has_tag_name("Property") && n.attribute("name") == Some(name))
}

fn gpif_rhythm_duration(node: Node<'_, '_>) -> (Ratio<u32>, u8) {
    let base_den: u32 = match child_text(node, "NoteValue").unwrap_or("Quarter") {
        "Whole" => 1,
        "Half" => 2,
        "Quarter" => 4,
        "Eighth" => 8,
        "16th" => 16,
        "32nd" => 32,
        "64th" => 64,
        _ => 4,
    };
    let dots: u8 = child_by_tag(node, "AugmentationDot")
        .and_then(|d| d.attribute("count"))
        .and_then(|s| s.parse::<u8>().ok())
        .unwrap_or(0)
        .min(2);
    let mut dur = Ratio::new(1, base_den);
    if dots == 1 {
        dur *= Ratio::new(3, 2);
    } else if dots == 2 {
        dur *= Ratio::new(7, 4);
    }
    if let Some(tup) = child_by_tag(node, "PrimaryTuplet") {
        let num = tup
            .attribute("num")
            .and_then(|s| s.parse::<u32>().ok())
            .filter(|&v| v > 0);
        let den = tup
            .attribute("den")
            .and_then(|s| s.parse::<u32>().ok())
            .filter(|&v| v > 0);
        if let (Some(n), Some(d)) = (num, den) {
            dur *= Ratio::new(d, n);
        }
    }
    (dur, dots)
}

fn parse_gpif_dynamic(s: &str) -> Option<DynamicMark> {
    match s.trim().to_ascii_uppercase().as_str() {
        "PPP" | "PP" => Some(DynamicMark::PP),
        "P" => Some(DynamicMark::P),
        "MP" => Some(DynamicMark::MP),
        "MF" => Some(DynamicMark::MF),
        "F" => Some(DynamicMark::F),
        "FF" | "FFF" => Some(DynamicMark::FF),
        _ => None,
    }
}

fn parse_gpif_slide(flags: u32) -> Option<GuitarSlideKind> {
    if flags == 0 {
        return None;
    }
    if (flags & 0x02) != 0 {
        // Legato slide (direction refined later against destination fret if known)
        Some(GuitarSlideKind::LegatoUp)
    } else if (flags & 0x04) != 0 || (flags & 0x20) != 0 {
        Some(GuitarSlideKind::ShiftDown)
    } else {
        Some(GuitarSlideKind::ShiftUp)
    }
}

#[derive(Debug, Clone)]
struct GpifTrackInfo {
    id: String,
    name: String,
    clef: Clef,
    tuning_high_to_low: Option<Vec<u8>>,
    capo_fret: u8,
    midi_channel: Option<u8>,
    gm_program: Option<u8>,
    volume: u8,
    pan: u8,
    diagrams: HashMap<String, (String, ChordFretboard)>,
}

#[derive(Debug, Clone)]
struct GpifNoteInfo {
    gpif_string: Option<usize>, // 0 = lowest string in GPIF
    fret: Option<u8>,
    midi_override: Option<u8>,
    explicit_pitch: Option<Pitch>,
    tie_origin: bool,
    tie_dest: bool,
    articulations: ArticulationSet,
    ornaments: OrnamentSet,
    technique: GuitarTechnique,
    hopo_origin: bool,
    hopo_dest: bool,
}

#[derive(Debug, Clone)]
struct GpifBeatInfo {
    rhythm_ref: String,
    note_ids: Vec<String>,
    dynamic: Option<DynamicMark>,
    is_grace: bool,
    ornaments: OrnamentSet,
    articulations: ArticulationSet,
    chord_id: Option<String>,
    free_text: Option<String>,
    palm_mute_beat: bool,
    tap_beat: bool,
    brush: Option<GuitarBrushDirection>,
}

#[derive(Debug, Clone)]
struct GpifBarInfo {
    clef_hint: Option<Clef>,
    voice_ids: Vec<String>,
}

fn import_gp_zip(bytes: &[u8]) -> Result<ScoreDocument, FormatError> {
    let raw_gpif = extract_zip_entry_bytes(bytes, &["Content/score.gpif", "score.gpif", "*.gpif"])?;
    let xml_str = decode_xml_bytes(&raw_gpif)?;
    import_gpif_xml(&xml_str)
}

fn import_gpif_xml(xml_str: &str) -> Result<ScoreDocument, FormatError> {
    let trimmed = xml_str.strip_prefix('\u{feff}').unwrap_or(xml_str);
    let parsed = Document::parse_with_options(
        trimmed,
        ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        },
    )
    .map_err(|e| FormatError::Parse(format!("invalid GPIF XML: {e}")))?;
    let root = parsed.root_element();
    if !root.has_tag_name("GPIF") {
        return Err(FormatError::Parse(format!(
            "expected <GPIF> root element, found <{}>",
            root.tag_name().name()
        )));
    }

    // 1. Metadata
    let score_node = child_by_tag(root, "Score");
    let title = score_node
        .and_then(|s| child_text(s, "Title"))
        .filter(|s| !s.is_empty())
        .unwrap_or("Untitled")
        .to_owned();
    let composer = score_node
        .and_then(|s| {
            child_text(s, "Artist")
                .filter(|t| !t.is_empty())
                .or_else(|| child_text(s, "Music").filter(|t| !t.is_empty()))
                .or_else(|| child_text(s, "WordsAndMusic").filter(|t| !t.is_empty()))
        })
        .unwrap_or("")
        .to_owned();

    // 2. MasterTrack: track order, tempo automations, anacrusis
    let mut track_order: Vec<String> = Vec::new();
    let mut tempo_by_bar: HashMap<usize, u16> = HashMap::new();
    let mut has_anacrusis = false;
    if let Some(mt) = child_by_tag(root, "MasterTrack") {
        if let Some(t_txt) = child_text(mt, "Tracks") {
            track_order = t_txt.split_whitespace().map(str::to_owned).collect();
        }
        has_anacrusis = child_by_tag(mt, "Anacrusis").is_some();
        if let Some(autos) = child_by_tag(mt, "Automations") {
            for auto in autos.children().filter(|n| n.has_tag_name("Automation")) {
                if child_text(auto, "Type") != Some("Tempo") {
                    continue;
                }
                let bar = child_text(auto, "Bar")
                    .and_then(|s| s.parse::<usize>().ok())
                    .unwrap_or(0);
                if let Some(val_str) = child_text(auto, "Value") {
                    let mut parts = val_str.split_whitespace();
                    if let Some(raw_bpm) = parts.next().and_then(|s| s.parse::<f64>().ok()) {
                        let ref_val = parts.next().and_then(|s| s.parse::<u8>().ok()).unwrap_or(2);
                        let q_bpm = match ref_val {
                            1 => raw_bpm * 0.5,
                            3 => raw_bpm * 1.5,
                            4 => raw_bpm * 2.0,
                            5 => raw_bpm * 3.0,
                            _ => raw_bpm,
                        };
                        let clamped = q_bpm.round().clamp(24.0, 320.0) as u16;
                        tempo_by_bar.entry(bar).or_insert(clamped);
                    }
                }
            }
        }
    }
    let initial_tempo_bpm = tempo_by_bar.get(&0).copied().unwrap_or(120);

    // 3. Rhythms table
    let mut rhythms: HashMap<String, (Ratio<u32>, u8)> = HashMap::new();
    if let Some(r_node) = child_by_tag(root, "Rhythms") {
        for r in r_node.children().filter(|n| n.has_tag_name("Rhythm")) {
            if let Some(id) = r.attribute("id") {
                rhythms.insert(id.to_owned(), gpif_rhythm_duration(r));
            }
        }
    }

    // 4. Tracks table
    let mut tracks_map: HashMap<String, GpifTrackInfo> = HashMap::new();
    let mut discovered_track_ids: Vec<String> = Vec::new();
    if let Some(t_node) = child_by_tag(root, "Tracks") {
        for tr in t_node.children().filter(|n| n.has_tag_name("Track")) {
            let id = tr.attribute("id").unwrap_or("0").to_owned();
            let name = child_text(tr, "Name")
                .filter(|s| !s.is_empty())
                .unwrap_or("Track")
                .to_owned();
            let inst_type = child_by_tag(tr, "InstrumentSet")
                .and_then(|n| child_text(n, "Type"))
                .unwrap_or("")
                .to_ascii_lowercase();
            let gm_node =
                child_by_tag(tr, "GeneralMidi").or_else(|| child_by_tag(tr, "MidiConnection"));
            let midi_channel = gm_node
                .and_then(|n| child_text(n, "PrimaryChannel"))
                .and_then(|s| s.parse::<u8>().ok())
                .map(|c| c.min(15));
            let gm_program = child_by_tag(tr, "GeneralMidi")
                .and_then(|n| child_text(n, "Program"))
                .and_then(|s| s.parse::<u8>().ok())
                .map(|p| p.min(127));
            let volume = child_by_tag(tr, "GeneralMidi")
                .and_then(|n| child_text(n, "Volume"))
                .and_then(|s| s.parse::<u8>().ok())
                .map(|v| v.min(127))
                .unwrap_or(100);
            let pan = child_by_tag(tr, "GeneralMidi")
                .and_then(|n| child_text(n, "Pan"))
                .and_then(|s| s.parse::<u8>().ok())
                .map(|v| v.min(127))
                .unwrap_or(64);

            // Locate Staff Properties (GP7/GP8 stores tuning/capo/diagrams under Staves/Staff/Properties or Track/Properties)
            let staff_node = child_by_tag(tr, "Staves")
                .and_then(|st| child_by_tag(st, "Staff"))
                .unwrap_or(tr);
            let tuning_prop =
                gpif_property(staff_node, "Tuning").or_else(|| gpif_property(tr, "Tuning"));
            let tuning_low_to_high: Option<Vec<u8>> = tuning_prop
                .and_then(|p| child_text(p, "Pitches"))
                .map(|txt| {
                    txt.split_whitespace()
                        .filter_map(|tok| tok.parse::<u8>().ok())
                        .collect::<Vec<_>>()
                })
                .filter(|v| v.len() >= 4 && v.len() <= 8);

            let capo_fret = gpif_property(staff_node, "CapoFret")
                .or_else(|| gpif_property(tr, "CapoFret"))
                .and_then(|p| child_text(p, "Fret"))
                .and_then(|s| s.parse::<u8>().ok())
                .unwrap_or(0)
                .min(12);

            let is_drum = inst_type.contains("drum")
                || inst_type.contains("percussion")
                || midi_channel == Some(9);

            let (clef, tuning_high_to_low) = if is_drum {
                (Clef::Percussion, None)
            } else if let Some(mut low_to_high) = tuning_low_to_high {
                low_to_high.reverse();
                (Clef::Tab, Some(low_to_high))
            } else {
                (Clef::Treble, None)
            };

            let string_count = tuning_high_to_low.as_ref().map(|v| v.len()).unwrap_or(6);
            let mut diagrams: HashMap<String, (String, ChordFretboard)> = HashMap::new();
            if let Some(dc) = gpif_property(staff_node, "DiagramCollection")
                .or_else(|| gpif_property(tr, "DiagramCollection"))
            {
                if let Some(items) = child_by_tag(dc, "Items") {
                    for item in items.children().filter(|n| n.has_tag_name("Item")) {
                        let Some(did) = item.attribute("id") else {
                            continue;
                        };
                        let dname = item.attribute("name").unwrap_or("").trim().to_owned();
                        if let Some(diag) = child_by_tag(item, "Diagram") {
                            let sc = diag
                                .attribute("stringCount")
                                .and_then(|s| s.parse::<usize>().ok())
                                .unwrap_or(string_count)
                                .clamp(4, 8);
                            let base_fret = diag
                                .attribute("baseFret")
                                .and_then(|s| s.parse::<u8>().ok())
                                .unwrap_or(0);
                            let first_fret = if base_fret <= 1 { 1 } else { base_fret };
                            let mut frets = vec![-1i8; sc];
                            for fnode in diag.children().filter(|n| n.has_tag_name("Fret")) {
                                let Some(s_idx) = fnode
                                    .attribute("string")
                                    .and_then(|s| s.parse::<usize>().ok())
                                else {
                                    continue;
                                };
                                let Some(f_val) =
                                    fnode.attribute("fret").and_then(|s| s.parse::<i8>().ok())
                                else {
                                    continue;
                                };
                                // GPIF diagram string 0 = lowest string (rightmost/last in high-to-low);
                                // ChordFretboard::frets is ordered LOW-to-HIGH (index 0 = lowest string)!
                                if s_idx < sc {
                                    frets[s_idx] = f_val.clamp(-1, 29);
                                }
                            }
                            diagrams.insert(
                                did.to_owned(),
                                (
                                    dname,
                                    ChordFretboard {
                                        first_fret,
                                        string_frets: frets,
                                    },
                                ),
                            );
                        }
                    }
                }
            }

            discovered_track_ids.push(id.clone());
            tracks_map.insert(
                id.clone(),
                GpifTrackInfo {
                    id,
                    name,
                    clef,
                    tuning_high_to_low,
                    capo_fret,
                    midi_channel: if is_drum { Some(9) } else { midi_channel },
                    gm_program,
                    volume,
                    pan,
                    diagrams,
                },
            );
        }
    }
    if track_order.is_empty() {
        track_order = discovered_track_ids;
    }
    track_order.truncate(MAX_GP_TRACKS);
    if track_order.is_empty() {
        return Err(FormatError::Parse("GPIF contains zero tracks".to_owned()));
    }

    // 5. Notes table
    let mut notes_map: HashMap<String, GpifNoteInfo> = HashMap::new();
    if let Some(n_root) = child_by_tag(root, "Notes") {
        for n in n_root.children().filter(|c| c.has_tag_name("Note")) {
            let Some(id) = n.attribute("id") else {
                continue;
            };
            let tie_node = child_by_tag(n, "Tie");
            let tie_origin = tie_node
                .and_then(|t| t.attribute("origin"))
                .is_some_and(|v| v == "true");
            let tie_dest = tie_node
                .and_then(|t| t.attribute("destination"))
                .is_some_and(|v| v == "true");

            let mut articulations = ArticulationSet::empty();
            if let Some(acc) = child_text(n, "Accent").and_then(|s| s.parse::<u32>().ok()) {
                if acc != 0 {
                    articulations |= ArticulationSet::ACCENT;
                }
            }
            let mut ornaments = OrnamentSet::empty();
            if child_by_tag(n, "Trill").is_some() {
                ornaments |= OrnamentSet::TRILL;
            }

            let gpif_string = gpif_property(n, "String")
                .and_then(|p| child_text(p, "String"))
                .and_then(|s| s.parse::<usize>().ok());
            let fret = gpif_property(n, "Fret")
                .and_then(|p| child_text(p, "Fret"))
                .and_then(|s| s.parse::<u8>().ok())
                .map(|f| f.min(29));
            let midi_override = gpif_property(n, "Midi")
                .and_then(|p| child_text(p, "Number"))
                .and_then(|s| s.parse::<u8>().ok())
                .map(|m| m.min(127));
            let explicit_pitch = gpif_property(n, "ConcertPitch")
                .and_then(|p| child_by_tag(p, "Pitch"))
                .and_then(|p| {
                    let step_c = child_text(p, "Step")?.chars().next()?;
                    let step = DiatonicStep::from_char(step_c)?;
                    let alter = match child_text(p, "Accidental").unwrap_or("") {
                        "#" => 1,
                        "##" | "x" => 2,
                        "b" => -1,
                        "bb" => -2,
                        _ => 0,
                    };
                    let oct = child_text(p, "Octave")
                        .and_then(|s| s.parse::<i8>().ok())
                        .unwrap_or(4);
                    Some(Pitch::new(step, alter, oct))
                });

            let mut technique = GuitarTechnique::default();
            if gpif_property(n, "Muted").is_some() {
                technique.dead_note = true;
            }
            if gpif_property(n, "PalmMuted").is_some() {
                technique.palm_mute = true;
            }
            if child_by_tag(n, "AntiAccent").is_some() {
                technique.ghost_note = true;
            }
            if child_by_tag(n, "LetRing").is_some() {
                technique.let_ring = true;
            }
            if child_by_tag(n, "Vibrato").is_some() {
                technique.vibrato = true;
            }
            if gpif_property(n, "Tapped").is_some() {
                technique.tap = true;
            }
            if gpif_property(n, "Harmonic").is_some() || gpif_property(n, "HarmonicType").is_some()
            {
                let htype = gpif_property(n, "HarmonicType")
                    .and_then(|p| child_text(p, "HType"))
                    .unwrap_or("Natural");
                technique.harmonic = Some(if htype.eq_ignore_ascii_case("Natural") {
                    GuitarHarmonicKind::Natural
                } else {
                    GuitarHarmonicKind::Artificial
                });
            }
            let hopo_origin = gpif_property(n, "HopoOrigin").is_some();
            let hopo_dest = gpif_property(n, "HopoDestination").is_some();
            if hopo_origin {
                technique.hammer_pull = true;
            }
            if let Some(slide_flags) = gpif_property(n, "Slide")
                .and_then(|p| child_text(p, "Flags"))
                .and_then(|s| s.parse::<u32>().ok())
            {
                technique.slide = parse_gpif_slide(slide_flags);
            }
            if gpif_property(n, "Bended").is_some()
                || gpif_property(n, "BendDestinationValue").is_some()
            {
                let mid_val = gpif_property(n, "BendMiddleValue")
                    .and_then(|p| child_text(p, "Float"))
                    .and_then(|s| s.parse::<f32>().ok())
                    .unwrap_or(0.0);
                let dst_val = gpif_property(n, "BendDestinationValue")
                    .and_then(|p| child_text(p, "Float"))
                    .and_then(|s| s.parse::<f32>().ok())
                    .unwrap_or(0.0);
                let peak = mid_val.max(dst_val);
                if peak >= 12.5 {
                    technique.bend_quarter_tones = ((peak / 25.0).round() as u8).clamp(1, 8);
                    if mid_val > dst_val + 15.0 {
                        technique.bend_release = true;
                    }
                }
            }

            notes_map.insert(
                id.to_owned(),
                GpifNoteInfo {
                    gpif_string,
                    fret,
                    midi_override,
                    explicit_pitch,
                    tie_origin,
                    tie_dest,
                    articulations,
                    ornaments,
                    technique,
                    hopo_origin,
                    hopo_dest,
                },
            );
        }
    }

    // 6. Beats table
    let mut beats_map: HashMap<String, GpifBeatInfo> = HashMap::new();
    if let Some(b_root) = child_by_tag(root, "Beats") {
        for b in b_root.children().filter(|c| c.has_tag_name("Beat")) {
            let Some(id) = b.attribute("id") else {
                continue;
            };
            let rhythm_ref = child_by_tag(b, "Rhythm")
                .and_then(|r| r.attribute("ref"))
                .unwrap_or("0")
                .to_owned();
            let note_ids = child_text(b, "Notes")
                .map(|s| s.split_whitespace().map(str::to_owned).collect())
                .unwrap_or_default();
            let dynamic = child_text(b, "Dynamic").and_then(parse_gpif_dynamic);
            let is_grace = child_by_tag(b, "GraceNotes").is_some();
            let mut ornaments = OrnamentSet::empty();
            if child_by_tag(b, "Arpeggio").is_some() {
                ornaments |= OrnamentSet::ARPEGGIO;
            }
            let mut articulations = ArticulationSet::empty();
            if child_by_tag(b, "Staccato").is_some() {
                articulations |= ArticulationSet::STACCATO;
            }
            let chord_id = child_text(b, "Chord")
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            let free_text = child_text(b, "FreeText")
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            let palm_mute_beat = gpif_property(b, "PalmMuted").is_some();
            let tap_beat = gpif_property(b, "Tapped").is_some();
            let brush = child_text(b, "Brush")
                .or_else(|| gpif_property(b, "Brush").and_then(|p| child_text(p, "Direction")))
                .and_then(|dir| match dir.trim().to_ascii_lowercase().as_str() {
                    "down" => Some(GuitarBrushDirection::Down),
                    "up" => Some(GuitarBrushDirection::Up),
                    _ => None,
                });

            beats_map.insert(
                id.to_owned(),
                GpifBeatInfo {
                    rhythm_ref,
                    note_ids,
                    dynamic,
                    is_grace,
                    ornaments,
                    articulations,
                    chord_id,
                    free_text,
                    palm_mute_beat,
                    tap_beat,
                    brush,
                },
            );
        }
    }

    // 7. Voices & Bars tables
    let mut voices_map: HashMap<String, Vec<String>> = HashMap::new();
    if let Some(v_root) = child_by_tag(root, "Voices") {
        for v in v_root.children().filter(|c| c.has_tag_name("Voice")) {
            if let Some(id) = v.attribute("id") {
                let bids = child_text(v, "Beats")
                    .map(|s| {
                        s.split_whitespace()
                            .filter(|&tok| tok != "-1")
                            .take(MAX_GP_BEATS_PER_VOICE)
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
                voices_map.insert(id.to_owned(), bids);
            }
        }
    }

    let mut bars_map: HashMap<String, GpifBarInfo> = HashMap::new();
    if let Some(bars_root) = child_by_tag(root, "Bars") {
        for bar in bars_root.children().filter(|c| c.has_tag_name("Bar")) {
            if let Some(id) = bar.attribute("id") {
                let clef_hint = match child_text(bar, "Clef").unwrap_or("") {
                    "G2" => Some(Clef::Treble),
                    "F4" => Some(Clef::Bass),
                    "C3" => Some(Clef::Alto),
                    "Neutral" => Some(Clef::Percussion),
                    _ => None,
                };
                let voice_ids = child_text(bar, "Voices")
                    .map(|s| {
                        s.split_whitespace()
                            .filter(|&tok| tok != "-1")
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
                bars_map.insert(
                    id.to_owned(),
                    GpifBarInfo {
                        clef_hint,
                        voice_ids,
                    },
                );
            }
        }
    }

    // 8. MasterBars
    let master_bars: Vec<Node<'_, '_>> = child_by_tag(root, "MasterBars")
        .map(|mb| {
            mb.children()
                .filter(|c| c.has_tag_name("MasterBar"))
                .take(MAX_GP_MEASURES)
                .collect()
        })
        .unwrap_or_default();
    if master_bars.is_empty() {
        return Err(FormatError::Parse(
            "GPIF contains zero MasterBars".to_owned(),
        ));
    }

    let parse_time = |s: &str| -> Option<TimeSignature> {
        let (a, b) = s.split_once('/')?;
        let num = a.trim().parse::<u8>().ok()?;
        let den = b.trim().parse::<u8>().ok()?;
        if num > 0 && matches!(den, 1 | 2 | 4 | 8 | 16) {
            Some(TimeSignature::new(num, den))
        } else {
            None
        }
    };

    let initial_key = child_by_tag(master_bars[0], "Key")
        .and_then(|k| child_text(k, "AccidentalCount"))
        .and_then(|s| s.parse::<i8>().ok())
        .map(KeySignature::new)
        .unwrap_or_else(|| KeySignature::new(0));
    let initial_time = child_text(master_bars[0], "Time")
        .and_then(parse_time)
        .unwrap_or_else(|| TimeSignature::new(4, 4));

    let mut doc = ScoreDocument::new(ScoreMetadata {
        title,
        composer,
        initial_key,
        initial_time,
        initial_tempo_bpm,
    });

    // Add Parts in MasterTrack order
    let mut active_tracks: Vec<GpifTrackInfo> = Vec::new();
    for tid in &track_order {
        let Some(info) = tracks_map.get(tid).cloned() else {
            continue;
        };
        let p_idx = doc.add_part(
            format!("gp-track-{}", info.id),
            info.name.clone(),
            info.clef,
        );
        doc.parts[p_idx].string_tuning = info.tuning_high_to_low.clone();
        doc.parts[p_idx].capo_fret = info.capo_fret;
        doc.parts[p_idx].midi_channel = info.midi_channel;
        doc.parts[p_idx].gm_program = info.gm_program;
        doc.parts[p_idx].volume = info.volume;
        doc.parts[p_idx].pan = info.pan;
        doc.parts[p_idx].show_chord_diagrams = !info.diagrams.is_empty();
        active_tracks.push(info);
    }
    if active_tracks.is_empty() {
        return Err(FormatError::Parse(
            "GPIF resolved zero valid tracks".to_owned(),
        ));
    }

    let mut cur_key = initial_key;
    let mut cur_time = initial_time;

    for (m_idx, mb) in master_bars.iter().enumerate() {
        let bar_key = child_by_tag(*mb, "Key")
            .and_then(|k| child_text(k, "AccidentalCount"))
            .and_then(|s| s.parse::<i8>().ok())
            .map(KeySignature::new);
        let bar_time = child_text(*mb, "Time").and_then(parse_time);
        let bar_tempo = if m_idx > 0 {
            tempo_by_bar.get(&m_idx).copied()
        } else {
            None
        };

        let key_changed = m_idx > 0 && bar_key.is_some_and(|k| k != cur_key);
        let time_changed = m_idx > 0 && bar_time.is_some_and(|t| t != cur_time);
        if let Some(k) = bar_key {
            cur_key = k;
        }
        if let Some(t) = bar_time {
            cur_time = t;
        }

        let rep_node = child_by_tag(*mb, "Repeat");
        let rep_start = rep_node
            .and_then(|r| r.attribute("start"))
            .is_some_and(|v| v == "true");
        let rep_end = rep_node
            .and_then(|r| r.attribute("end"))
            .is_some_and(|v| v == "true");
        let volta = child_text(*mb, "AlternateEndings").and_then(|s| {
            s.split_whitespace()
                .next()
                .and_then(|tok| tok.parse::<u8>().ok())
                .filter(|&v| v == 1 || v == 2)
        });
        let rehearsal = child_by_tag(*mb, "Section").and_then(|sec| {
            let letter = child_text(sec, "Letter").unwrap_or("");
            let text = child_text(sec, "Text").unwrap_or("");
            let combined = if !letter.is_empty() && !text.is_empty() {
                format!("{letter} {text}")
            } else if !letter.is_empty() {
                letter.to_owned()
            } else {
                text.to_owned()
            };
            (!combined.is_empty()).then_some(combined)
        });

        let bar_ids: Vec<&str> = child_text(*mb, "Bars")
            .map(|s| s.split_whitespace().collect())
            .unwrap_or_default();

        for (p_idx, track) in active_tracks.iter().enumerate() {
            doc.alloc_measure(p_idx);
            if m_idx == 0 && has_anacrusis {
                doc.parts[p_idx].measures[m_idx].is_pickup = true;
            }
            doc.parts[p_idx].measures[m_idx].repeat.start = rep_start;
            doc.parts[p_idx].measures[m_idx].repeat.end = rep_end;
            doc.parts[p_idx].measures[m_idx].repeat.volta = volta;
            if p_idx == 0 {
                doc.parts[p_idx].measures[m_idx].rehearsal_mark = rehearsal.clone();
            }
            if key_changed || time_changed || bar_tempo.is_some() {
                doc.parts[p_idx].measures[m_idx].attributes_change = Some(MeasureAttributes {
                    clef: None,
                    key: key_changed.then_some(cur_key),
                    time: time_changed.then_some(cur_time),
                    tempo_bpm: bar_tempo,
                });
            }

            let bar_info = bar_ids.get(p_idx).and_then(|bid| bars_map.get(*bid));
            if m_idx == 0 {
                if let Some(hint) = bar_info.and_then(|b| b.clef_hint) {
                    if track.clef == Clef::Treble && hint != Clef::Percussion {
                        doc.parts[p_idx].initial_clef = hint;
                    }
                }
            }

            let tuning = doc.parts[p_idx].effective_string_tuning().to_vec();
            let n_str = tuning.len();
            let voice_ids: Vec<String> = bar_info.map(|b| b.voice_ids.clone()).unwrap_or_default();

            let mut any_voice_populated = false;
            for (v_idx, vid) in voice_ids.iter().take(2).enumerate() {
                let Some(beat_ids) = voices_map.get(vid) else {
                    continue;
                };
                if beat_ids.is_empty() {
                    continue;
                }
                while doc.parts[p_idx].measures[m_idx].voices.len() <= v_idx {
                    doc.parts[p_idx].measures[m_idx]
                        .voices
                        .push(Voice { events: Vec::new() });
                }

                let mut offset = Ratio::new(0, 1);
                let mut pending_graces: Vec<GraceNote> = Vec::new();
                let mut prev_hopo_open = false;

                for bid in beat_ids {
                    let Some(beat) = beats_map.get(bid) else {
                        continue;
                    };
                    let (dur, dots) = rhythms
                        .get(&beat.rhythm_ref)
                        .copied()
                        .unwrap_or((Ratio::new(1, 4), 0));

                    let mut resolved_notes: Vec<NoteData> = Vec::new();
                    let mut beat_arts = beat.articulations;
                    let mut beat_orns = beat.ornaments;
                    let mut beat_tie_origin = false;
                    let mut beat_hopo_origin = false;
                    let mut beat_hopo_dest = false;

                    for nid in &beat.note_ids {
                        let Some(ni) = notes_map.get(nid) else {
                            continue;
                        };
                        beat_arts |= ni.articulations;
                        beat_orns |= ni.ornaments;
                        if ni.tie_origin {
                            beat_tie_origin = true;
                        }
                        if ni.tie_dest {
                            if let Some(&prev_id) =
                                doc.parts[p_idx].measures[m_idx].voices[v_idx].events.last()
                            {
                                if let Some(prev_ev) = doc.events.get_mut(prev_id) {
                                    prev_ev.tie_to_next = true;
                                }
                            }
                        }
                        if ni.hopo_origin {
                            beat_hopo_origin = true;
                        }
                        if ni.hopo_dest {
                            beat_hopo_dest = true;
                        }

                        let mut tech = ni.technique;
                        if beat.palm_mute_beat {
                            tech.palm_mute = true;
                        }
                        if beat.tap_beat {
                            tech.tap = true;
                        }
                        if tech.brush.is_none() && beat.brush.is_some() {
                            tech.brush = beat.brush;
                        }

                        if track.clef == Clef::Percussion {
                            let drum_midi =
                                ni.midi_override.or(ni.fret).unwrap_or(38).clamp(27, 87);
                            let pitch = Pitch::from_midi_with_key(drum_midi, KeySignature::new(0));
                            let mut nd = NoteData::with_tie(pitch, ni.tie_origin);
                            nd.technique = tech;
                            resolved_notes.push(nd);
                        } else if track.clef == Clef::Tab {
                            if let (Some(g_str), Some(fret)) = (ni.gpif_string, ni.fret) {
                                // GPIF string 0 = lowest string (String N), N-1 = highest string (String 1)
                                let tacet_str = if g_str < n_str {
                                    (n_str - g_str) as u8
                                } else {
                                    1
                                };
                                let pitch = FretPosition::new(tacet_str, fret)
                                    .pitch_in_key_with_tuning(cur_key, &tuning, track.capo_fret);
                                let mut nd =
                                    NoteData::with_fret(pitch, tacet_str, fret, ni.tie_origin);
                                nd.technique = tech;
                                resolved_notes.push(nd);
                            } else if let Some(midi) = ni.midi_override {
                                let pitch = Pitch::from_midi_with_key(midi, cur_key);
                                let mut nd = NoteData::with_tie(pitch, ni.tie_origin);
                                nd.technique = tech;
                                resolved_notes.push(nd);
                            }
                        } else {
                            let pitch = ni.explicit_pitch.unwrap_or_else(|| {
                                let midi = ni.midi_override.unwrap_or(60);
                                Pitch::from_midi_with_key(midi, cur_key)
                            });
                            let mut nd = NoteData::with_tie(pitch, ni.tie_origin);
                            nd.technique = tech;
                            resolved_notes.push(nd);
                        }
                    }

                    if beat.is_grace {
                        for nd in &resolved_notes {
                            pending_graces.push(GraceNote::acciaccatura(nd.pitch));
                        }
                        continue;
                    }

                    // Chord diagram / symbol attached to beat (Voice 0)
                    if v_idx == 0 {
                        if let Some(cid) = &beat.chord_id {
                            if let Some((cname, fb)) = track.diagrams.get(cid) {
                                let label = if cname.is_empty() {
                                    cid.as_str()
                                } else {
                                    cname.as_str()
                                };
                                doc.parts[p_idx].measures[m_idx].chords.push(
                                    AnchoredChordSymbol::with_fretboard(offset, label, fb.clone()),
                                );
                                doc.parts[p_idx].show_chord_diagrams = true;
                            }
                        }
                        if let Some(txt) = &beat.free_text {
                            let ev_idx = doc.parts[p_idx].measures[m_idx].voices[0].events.len();
                            doc.parts[p_idx].measures[m_idx]
                                .lyrics
                                .push(LyricToken::new(ev_idx, txt.clone(), false, 1));
                        }
                    }

                    let kind = match resolved_notes.len() {
                        0 => EventKind::Rest,
                        1 => EventKind::Note(resolved_notes.pop().unwrap()),
                        _ => EventKind::Chord(resolved_notes),
                    };

                    let is_stop = prev_hopo_open || beat_hopo_dest;
                    let slur = match (beat_hopo_origin, is_stop) {
                        (true, true) => SlurRole::StartAndEnd,
                        (true, false) => SlurRole::Start,
                        (false, true) => SlurRole::End,
                        (false, false) => SlurRole::None,
                    };
                    prev_hopo_open = beat_hopo_origin;

                    let ev = TimedEvent {
                        duration: dur,
                        dots,
                        kind,
                        articulations: beat_arts,
                        ornaments: beat_orns,
                        grace_notes: std::mem::take(&mut pending_graces),
                        dynamic: beat.dynamic,
                        tie_to_next: beat_tie_origin,
                        slur,
                    };
                    doc.push_event(p_idx, m_idx, v_idx, ev);
                    offset += dur;
                    any_voice_populated = true;
                }
            }

            // Guarantee Voice 0 is never empty so layout/engraving invariants always hold
            if !any_voice_populated || doc.parts[p_idx].measures[m_idx].voices[0].events.is_empty()
            {
                let bar_dur = cur_time.measure_duration();
                let dots = decompose_duration(bar_dur).map(|(_, d)| d).unwrap_or(0);
                doc.push_event(
                    p_idx,
                    m_idx,
                    0,
                    TimedEvent {
                        duration: bar_dur,
                        dots,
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
    }

    // Refine slide directions when a slide starts on a fretted note and moves to a lower fret
    refine_tab_slide_directions(&mut doc);
    doc.renumber_measures();
    Ok(doc)
}

// =============================================================================
// Part 2: Binary `.gp3` / `.gp4` / `.gp5` (`v3.00` .. `v5.10`)
// =============================================================================

struct GpCursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> GpCursor<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn read_bytes(&mut self, n: usize) -> Result<&'a [u8], FormatError> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or_else(|| FormatError::Parse("Guitar Pro offset overflow".to_owned()))?;
        let slice = self
            .data
            .get(self.pos..end)
            .ok_or_else(|| FormatError::Parse("unexpected EOF in Guitar Pro file".to_owned()))?;
        self.pos = end;
        Ok(slice)
    }

    fn skip(&mut self, n: usize) -> Result<(), FormatError> {
        let _ = self.read_bytes(n)?;
        Ok(())
    }

    fn read_u8(&mut self) -> Result<u8, FormatError> {
        Ok(self.read_bytes(1)?[0])
    }

    fn read_i8(&mut self) -> Result<i8, FormatError> {
        Ok(self.read_u8()? as i8)
    }

    fn read_i16(&mut self) -> Result<i16, FormatError> {
        let b = self.read_bytes(2)?;
        Ok(i16::from_le_bytes([b[0], b[1]]))
    }

    fn read_i32(&mut self) -> Result<i32, FormatError> {
        let b = self.read_bytes(4)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// Fixed-capacity Pascal string: 1 byte actual length + `fixed_len` padded bytes.
    fn read_byte_size_string(&mut self, fixed_len: usize) -> Result<String, FormatError> {
        let actual = usize::from(self.read_u8()?).min(fixed_len);
        let raw = self.read_bytes(fixed_len)?;
        Ok(decode_gp_string(&raw[..actual]))
    }

    /// GP3/4/5 `int_byte_size_string`: `i32 total_len` (`str_len + 1`), `u8 str_len`, `str_len` bytes.
    fn read_int_byte_size_string(&mut self) -> Result<String, FormatError> {
        let total = self.read_i32()?;
        if !(0..=1_048_576).contains(&total) {
            return Err(FormatError::Parse(format!(
                "invalid Guitar Pro string length {total}"
            )));
        }
        let byte_len = usize::from(self.read_u8()?);
        let payload_len = (total as usize).saturating_sub(1);
        let raw = self.read_bytes(payload_len)?;
        let used = byte_len.min(raw.len());
        Ok(decode_gp_string(&raw[..used]))
    }

    /// GP4/5 `int_size_string` (lyrics): `i32 len` + `len` bytes.
    fn read_int_size_string(&mut self) -> Result<String, FormatError> {
        let len = self.read_i32()?;
        if !(0..=1_048_576).contains(&len) {
            return Err(FormatError::Parse(format!(
                "invalid Guitar Pro lyric length {len}"
            )));
        }
        let raw = self.read_bytes(len as usize)?;
        Ok(decode_gp_string(raw))
    }
}

fn decode_gp_string(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) => s.trim_end_matches('\0').to_owned(),
        Err(_) => bytes
            .iter()
            .take_while(|&&b| b != 0)
            .map(|&b| char::from(b))
            .collect(),
    }
}

fn parse_gp_version(hdr: &str) -> Result<(u8, u8), FormatError> {
    let ver = hdr
        .strip_prefix("FICHIER GUITAR PRO v")
        .ok_or_else(|| FormatError::Parse(format!("invalid Guitar Pro header '{hdr}'")))?;
    let (maj, min) = ver
        .split_once('.')
        .ok_or_else(|| FormatError::Parse(format!("malformed Guitar Pro version '{ver}'")))?;
    let major: u8 = maj
        .trim()
        .parse()
        .map_err(|_| FormatError::Parse(format!("invalid GP major version '{maj}'")))?;
    let minor: u8 = min
        .trim()
        .parse()
        .map_err(|_| FormatError::Parse(format!("invalid GP minor version '{min}'")))?;
    if !matches!(major, 3..=5) {
        return Err(FormatError::Parse(format!(
            "unsupported Guitar Pro binary version v{major}.{minor:02}"
        )));
    }
    Ok((major, minor))
}

fn gp_dur_exp_to_ratio(exp: i8, dotted: bool, tuplet_n: Option<i32>) -> (Ratio<u32>, u8) {
    let base_den: u32 = match exp {
        -2 => 1,
        -1 => 2,
        0 => 4,
        1 => 8,
        2 => 16,
        3 => 32,
        4 => 64,
        _ => 4,
    };
    let mut dur = Ratio::new(1, base_den);
    let dots = if dotted {
        dur *= Ratio::new(3, 2);
        1
    } else {
        0
    };
    if let Some(n) = tuplet_n {
        let (act, norm) = match n {
            3 => (3, 2),
            5 => (5, 4),
            6 => (6, 4),
            7 => (7, 4),
            9 => (9, 8),
            10 => (10, 8),
            11 => (11, 8),
            12 => (12, 8),
            13 => (13, 8),
            _ => (1, 1),
        };
        if act > 1 {
            dur *= Ratio::new(norm, act);
        }
    }
    (dur, dots)
}

fn gp_velocity_to_dynamic(vel: u8) -> Option<DynamicMark> {
    match vel {
        1 | 2 => Some(DynamicMark::PP),
        3 => Some(DynamicMark::P),
        4 => Some(DynamicMark::MP),
        5 => Some(DynamicMark::MF),
        6 => Some(DynamicMark::F),
        7 | 8 => Some(DynamicMark::FF),
        _ => None,
    }
}

fn read_gp_bend(cur: &mut GpCursor<'_>) -> Result<(u8, bool), FormatError> {
    let _bend_type = cur.read_i8()?;
    let bend_val = cur.read_i32()?;
    let pt_count = cur.read_i32()?;
    if pt_count < 0 || (pt_count as usize) > MAX_GP_BEND_POINTS {
        return Err(FormatError::Parse(format!(
            "invalid GP bend point count {pt_count}"
        )));
    }
    let mut peak = bend_val.max(0);
    let mut last_val = bend_val.max(0);
    for _ in 0..pt_count {
        let _pos = cur.read_i32()?;
        let val = cur.read_i32()?;
        let _vib = cur.read_u8()?;
        peak = peak.max(val);
        last_val = val;
    }
    if peak < 13 {
        return Ok((0, false));
    }
    let q_tones = ((peak as f32 / 25.0).round() as u8).clamp(1, 8);
    let release = pt_count >= 2 && peak - last_val >= 20;
    Ok((q_tones, release))
}

fn read_gp_chord(
    cur: &mut GpCursor<'_>,
    major: u8,
    string_count: usize,
) -> Result<Option<(String, Option<ChordFretboard>)>, FormatError> {
    let new_fmt = cur.read_u8()?;
    if new_fmt == 0 {
        // Old GP3 chord format
        let name = cur.read_int_byte_size_string()?;
        let first_fret = cur.read_i32()?;
        let mut raw_frets = [-1i8; 6];
        if first_fret > 0 {
            for slot in &mut raw_frets {
                *slot = (cur.read_i32()?.clamp(-1, 29)) as i8;
            }
        }
        if name.trim().is_empty() {
            return Ok(None);
        }
        let fb = if first_fret > 0 {
            // GP stores frets high-to-low (string 1 .. 6); ChordFretboard is low-to-high
            let mut frets = raw_frets.to_vec();
            frets.reverse();
            Some(ChordFretboard {
                first_fret: (first_fret as u8).clamp(1, 24),
                string_frets: frets,
            })
        } else {
            None
        };
        return Ok(Some((name.trim().to_owned(), fb)));
    }

    // GP4/GP5 new chord format
    if major >= 4 {
        cur.skip(16)?; // sharp, 3 blank, root, type, 9/11/13, bass, dim/aug, add
        let name = cur.read_byte_size_string(20)?;
        cur.skip(2)?; // blank
        let first_fret = cur.read_i32()?;
        let mut raw_frets = Vec::with_capacity(7);
        for _ in 0..7 {
            raw_frets.push((cur.read_i32()?.clamp(-1, 29)) as i8);
        }
        // 5 barres: count (1) + 5 frets (5) + 5 starts (5) + 5 ends (5) = 16 bytes
        // + 7 omissions (7) + 1 blank (1) + 7 fingerings (7) + 1 show_fingering (1) = 32 bytes
        cur.skip(32)?;
        let sc = string_count.clamp(4, 7);
        let mut frets: Vec<i8> = raw_frets.into_iter().take(sc).collect();
        frets.reverse(); // GP high-to-low -> ChordFretboard low-to-high
        let fb = if first_fret > 0 && frets.iter().any(|&f| f >= 0) {
            Some(ChordFretboard {
                first_fret: (first_fret as u8).clamp(1, 24),
                string_frets: frets,
            })
        } else {
            None
        };
        let trimmed = name.trim();
        if trimmed.is_empty() {
            Ok(None)
        } else {
            Ok(Some((trimmed.to_owned(), fb)))
        }
    } else {
        // GP3 new chord format
        cur.skip(25)?;
        let name = cur.read_byte_size_string(34)?;
        let first_fret = cur.read_i32()?;
        let mut raw_frets = Vec::with_capacity(6);
        for _ in 0..6 {
            raw_frets.push((cur.read_i32()?.clamp(-1, 29)) as i8);
        }
        cur.skip(36)?;
        raw_frets.reverse();
        let trimmed = name.trim();
        if trimmed.is_empty() {
            Ok(None)
        } else {
            let fb = (first_fret > 0).then_some(ChordFretboard {
                first_fret: (first_fret as u8).clamp(1, 24),
                string_frets: raw_frets,
            });
            Ok(Some((trimmed.to_owned(), fb)))
        }
    }
}

fn read_gp_mix_table_change(
    cur: &mut GpCursor<'_>,
    major: u8,
    minor: u8,
) -> Result<Option<u16>, FormatError> {
    let _instrument = cur.read_i8()?;
    if major >= 5 {
        cur.skip(16)?; // RSE instrument (4 × i32)
        if minor == 0 {
            cur.skip(1)?;
        }
    }
    let vol = cur.read_i8()?;
    let pan = cur.read_i8()?;
    let cho = cur.read_i8()?;
    let rev = cur.read_i8()?;
    let pha = cur.read_i8()?;
    let tre = cur.read_i8()?;
    if major >= 5 {
        let _tempo_name = cur.read_int_byte_size_string()?;
    }
    let tempo = cur.read_i32()?;
    if vol >= 0 {
        cur.skip(1)?;
    }
    if pan >= 0 {
        cur.skip(1)?;
    }
    if cho >= 0 {
        cur.skip(1)?;
    }
    if rev >= 0 {
        cur.skip(1)?;
    }
    if pha >= 0 {
        cur.skip(1)?;
    }
    if tre >= 0 {
        cur.skip(1)?;
    }
    if tempo >= 0 {
        cur.skip(1)?; // tempo change duration
        if major == 5 && minor >= 10 {
            cur.skip(1)?; // hide tempo
        }
    }
    if major >= 4 {
        cur.skip(1)?; // all-tracks flags
    }
    if major >= 5 {
        cur.skip(1)?; // wah flags
        if minor >= 10 {
            let _eff1 = cur.read_int_byte_size_string()?;
            let _eff2 = cur.read_int_byte_size_string()?;
        }
    }
    Ok((tempo > 0).then_some((tempo as u16).clamp(24, 320)))
}

#[derive(Debug, Clone)]
struct GpBinaryMeasureHeader {
    time_num: Option<u8>,
    time_den: Option<u8>,
    repeat_start: bool,
    repeat_end: bool,
    volta: Option<u8>,
    marker: Option<String>,
    key_fifths: Option<i8>,
}

#[derive(Debug, Clone)]
struct GpBinaryTrackHeader {
    name: String,
    is_drums: bool,
    tuning_high_to_low: Vec<u8>,
    capo: u8,
    midi_channel: u8,
    gm_program: u8,
    volume: u8,
    pan: u8,
}

fn import_gp_binary(bytes: &[u8]) -> Result<ScoreDocument, FormatError> {
    let mut cur = GpCursor::new(bytes);
    let version_str = cur.read_byte_size_string(30)?;
    let (major, minor) = parse_gp_version(&version_str)?;

    // Score Info
    let title = cur.read_int_byte_size_string()?;
    let _subtitle = cur.read_int_byte_size_string()?;
    let artist = cur.read_int_byte_size_string()?;
    let _album = cur.read_int_byte_size_string()?;
    let composer_extra = if major >= 5 {
        let _words = cur.read_int_byte_size_string()?;
        cur.read_int_byte_size_string()?
    } else {
        cur.read_int_byte_size_string()?
    };
    let _copyright = cur.read_int_byte_size_string()?;
    let _tabber = cur.read_int_byte_size_string()?;
    let _instructions = cur.read_int_byte_size_string()?;

    let notice_count = cur.read_i32()?;
    if notice_count < 0 || (notice_count as usize) > MAX_GP_NOTICES {
        return Err(FormatError::Parse(format!(
            "invalid GP notice count {notice_count}"
        )));
    }
    for _ in 0..notice_count {
        let _ = cur.read_int_byte_size_string()?;
    }

    if major <= 4 {
        let _triplet_feel = cur.read_u8()?;
    }

    // Lyrics (GP4+)
    let mut lyric_track: Option<usize> = None;
    let mut lyric_lines: Vec<(usize, String)> = Vec::new();
    if major >= 4 {
        let lt = cur.read_i32()?;
        if lt > 0 {
            lyric_track = Some((lt - 1) as usize);
        }
        for _ in 0..5 {
            let start_bar = cur.read_i32()?;
            let text = cur.read_int_size_string()?;
            if !text.trim().is_empty() {
                lyric_lines.push(((start_bar.max(1) - 1) as usize, text));
            }
        }
    }

    // RSE Master Effect (GP5.10)
    if major == 5 && minor >= 10 {
        cur.skip(19)?;
    }

    // Page setup + tempo name (GP5)
    if major >= 5 {
        cur.skip(30)?; // 7 × i32 + 1 × i16
        for _ in 0..11 {
            let _ = cur.read_int_byte_size_string()?;
        }
    }

    let initial_tempo_bpm = (cur.read_i32()?.clamp(24, 320)) as u16;
    if major == 5 && minor >= 10 {
        cur.skip(1)?; // hide tempo
    }

    let initial_key_fifths = if major >= 5 {
        let k = cur.read_i8()?;
        let _octave = cur.read_i32()?;
        k
    } else if major == 4 {
        let k = cur.read_i32()? as i8;
        let _octave = cur.read_i8()?;
        k
    } else {
        cur.read_i32()? as i8
    };

    // 64 MIDI channels (4 ports × 16 channels)
    let mut channel_programs = [25u8; 64];
    let mut channel_volumes = [100u8; 64];
    let mut channel_pans = [64u8; 64];
    for ch_i in 0..64 {
        let inst = cur.read_i32()?;
        let gp_vol = cur.read_u8()?;
        let gp_pan = cur.read_u8()?;
        cur.skip(6)?; // cho, rev, pha, tre, blank1, blank2
        channel_programs[ch_i] = inst.clamp(0, 127) as u8;
        channel_volumes[ch_i] = if gp_vol == 13 {
            100
        } else {
            ((u16::from(gp_vol.min(16)) * 127 + 8) / 16).min(127) as u8
        };
        channel_pans[ch_i] = if gp_pan == 8 {
            64
        } else {
            ((u16::from(gp_pan.min(16)) * 127 + 8) / 16).min(127) as u8
        };
    }

    // Musical directions (19 × i16) + Master reverb (i32) in GP5
    if major >= 5 {
        cur.skip(42)?;
    }

    let measure_count = cur.read_i32()?;
    let track_count = cur.read_i32()?;
    if measure_count <= 0
        || (measure_count as usize) > MAX_GP_MEASURES
        || track_count <= 0
        || (track_count as usize) > MAX_GP_TRACKS
    {
        return Err(FormatError::Parse(format!(
            "invalid GP measure_count={measure_count} / track_count={track_count}"
        )));
    }
    let measure_count = measure_count as usize;
    let track_count = track_count as usize;

    // Measure Headers
    let mut m_headers = Vec::with_capacity(measure_count);
    for m_idx in 0..measure_count {
        if major >= 5 && m_idx > 0 {
            cur.skip(1)?;
        }
        let flags = cur.read_u8()?;
        let time_num = if (flags & 0x01) != 0 {
            Some((cur.read_i8()?.clamp(1, 32)) as u8)
        } else {
            None
        };
        let time_den = if (flags & 0x02) != 0 {
            let d = cur.read_i8()? as u8;
            Some(if matches!(d, 1 | 2 | 4 | 8 | 16) {
                d
            } else {
                4
            })
        } else {
            None
        };
        let repeat_start = (flags & 0x04) != 0;
        let repeat_end = if (flags & 0x08) != 0 {
            let _count = cur.read_i8()?;
            true
        } else {
            false
        };
        let mut volta = None;
        let mut marker = None;
        if major >= 5 {
            if (flags & 0x20) != 0 {
                let mtext = cur.read_int_byte_size_string()?;
                cur.skip(4)?; // RGB0 color
                if !mtext.trim().is_empty() {
                    marker = Some(mtext.trim().to_owned());
                }
            }
            if (flags & 0x10) != 0 {
                let alt = cur.read_u8()?;
                if (alt & 0x01) != 0 {
                    volta = Some(1);
                } else if (alt & 0x02) != 0 {
                    volta = Some(2);
                }
            }
        } else {
            if (flags & 0x10) != 0 {
                let alt = cur.read_u8()?;
                if (alt & 0x01) != 0 {
                    volta = Some(1);
                } else if (alt & 0x02) != 0 {
                    volta = Some(2);
                }
            }
            if (flags & 0x20) != 0 {
                let mtext = cur.read_int_byte_size_string()?;
                cur.skip(4)?; // RGB0 color
                if !mtext.trim().is_empty() {
                    marker = Some(mtext.trim().to_owned());
                }
            }
        }
        let key_fifths = if (flags & 0x40) != 0 {
            let kf = cur.read_i8()?;
            let _mode = cur.read_i8()?;
            Some(kf)
        } else {
            None
        };
        if major >= 5 {
            if (flags & 0x03) != 0 {
                cur.skip(4)?; // 8th-note beaming
            }
            if (flags & 0x10) == 0 {
                cur.skip(1)?;
            }
            cur.skip(1)?; // triplet feel
        }
        m_headers.push(GpBinaryMeasureHeader {
            time_num,
            time_den,
            repeat_start,
            repeat_end,
            volta,
            marker,
            key_fifths,
        });
    }

    // Track Headers
    let mut t_headers = Vec::with_capacity(track_count);
    for t_idx in 0..track_count {
        if major >= 5 && (t_idx == 0 || minor == 0) {
            cur.skip(1)?;
        }
        let flags1 = cur.read_u8()?;
        let name = cur.read_byte_size_string(40)?;
        let raw_strings = cur.read_i32()?;
        let string_count = raw_strings.clamp(4, 7) as usize;
        let mut raw_tunings = [0i32; 7];
        for slot in &mut raw_tunings {
            *slot = cur.read_i32()?;
        }
        let midi_port = cur.read_i32()?.clamp(1, 4) as usize;
        let midi_ch_1based = cur.read_i32()?.clamp(1, 16) as usize;
        let _midi_ch_fx = cur.read_i32()?;
        let _fret_count = cur.read_i32()?;
        let capo = cur.read_i32()?.clamp(0, 12) as u8;
        cur.skip(4)?; // color

        if major >= 5 {
            cur.skip(2 + 1 + 1 + 1 + 12 + 10)?; // flags2, auto_acc, bank, human, display/chord block
            cur.skip(12)?; // RSE instrument, unknown, soundbank
            if minor == 0 {
                cur.skip(3)?; // effect_num (i16) + 1 byte
            } else {
                cur.skip(8)?; // effect_num (i32) + 3-band EQ (4 bytes)
                let _eff_name = cur.read_int_byte_size_string()?;
                let _eff_cat = cur.read_int_byte_size_string()?;
            }
        }

        let ch_idx = ((midi_port - 1) * 16 + (midi_ch_1based - 1)).min(63);
        let midi_ch_0based = (midi_ch_1based - 1) as u8;
        let is_drums = (flags1 & 0x01) != 0 || midi_ch_0based == 9;
        let tuning: Vec<u8> = raw_tunings[..string_count]
            .iter()
            .map(|&v| v.clamp(24, 96) as u8)
            .collect();
        t_headers.push(GpBinaryTrackHeader {
            name: if name.trim().is_empty() {
                format!("Track {}", t_idx + 1)
            } else {
                name.trim().to_owned()
            },
            is_drums,
            tuning_high_to_low: tuning,
            capo,
            midi_channel: if is_drums { 9 } else { midi_ch_0based },
            gm_program: channel_programs[ch_idx],
            volume: channel_volumes[ch_idx],
            pan: channel_pans[ch_idx],
        });
    }
    if major >= 5 {
        cur.skip(if minor == 0 { 2 } else { 1 })?;
    }

    // Build ScoreDocument
    let initial_time = TimeSignature::new(
        m_headers[0].time_num.unwrap_or(4),
        m_headers[0].time_den.unwrap_or(4),
    );
    let initial_key = KeySignature::new(m_headers[0].key_fifths.unwrap_or(initial_key_fifths));
    let mut doc = ScoreDocument::new(ScoreMetadata {
        title: if title.trim().is_empty() {
            "Untitled".to_owned()
        } else {
            title.trim().to_owned()
        },
        composer: if !artist.trim().is_empty() {
            artist.trim().to_owned()
        } else {
            composer_extra.trim().to_owned()
        },
        initial_key,
        initial_time,
        initial_tempo_bpm,
    });

    for (t_idx, th) in t_headers.iter().enumerate() {
        let clef = if th.is_drums {
            Clef::Percussion
        } else {
            Clef::Tab
        };
        let p_idx = doc.add_part(format!("gp-p{}", t_idx + 1), th.name.clone(), clef);
        if !th.is_drums {
            doc.parts[p_idx].string_tuning = Some(th.tuning_high_to_low.clone());
            doc.parts[p_idx].capo_fret = th.capo;
        }
        doc.parts[p_idx].midi_channel = Some(th.midi_channel);
        doc.parts[p_idx].gm_program = Some(th.gm_program);
        doc.parts[p_idx].volume = th.volume;
        doc.parts[p_idx].pan = th.pan;
    }

    let mut cur_time = initial_time;
    let mut cur_key = initial_key;
    let voice_count = if major >= 5 { 2 } else { 1 };
    // Track last note fret per (track, string) for resolving tied notes (type == 2)
    let mut last_fret_per_str: Vec<[u8; 8]> = vec![[0u8; 8]; track_count];

    for (m_idx, mh) in m_headers.iter().enumerate() {
        let time_changed = m_idx > 0
            && (mh.time_num.is_some() || mh.time_den.is_some())
            && TimeSignature::new(
                mh.time_num.unwrap_or(cur_time.num),
                mh.time_den.unwrap_or(cur_time.den),
            ) != cur_time;
        if mh.time_num.is_some() || mh.time_den.is_some() {
            cur_time = TimeSignature::new(
                mh.time_num.unwrap_or(cur_time.num),
                mh.time_den.unwrap_or(cur_time.den),
            );
        }
        let key_changed = m_idx > 0
            && mh
                .key_fifths
                .is_some_and(|k| KeySignature::new(k) != cur_key);
        if let Some(k) = mh.key_fifths {
            cur_key = KeySignature::new(k);
        }

        for (t_idx, th) in t_headers.iter().enumerate() {
            doc.alloc_measure(t_idx);
            doc.parts[t_idx].measures[m_idx].repeat.start = mh.repeat_start;
            doc.parts[t_idx].measures[m_idx].repeat.end = mh.repeat_end;
            doc.parts[t_idx].measures[m_idx].repeat.volta = mh.volta;
            if t_idx == 0 {
                doc.parts[t_idx].measures[m_idx].rehearsal_mark = mh.marker.clone();
            }

            let mut tempo_change_here: Option<u16> = None;

            for v_idx in 0..voice_count {
                let beat_count = cur.read_i32()?;
                if beat_count < 0 || (beat_count as usize) > MAX_GP_BEATS_PER_VOICE {
                    return Err(FormatError::Parse(format!(
                        "invalid GP beat_count {beat_count} at m={m_idx} t={t_idx} v={v_idx}"
                    )));
                }
                if beat_count > 0 && v_idx > 0 {
                    while doc.parts[t_idx].measures[m_idx].voices.len() <= v_idx {
                        doc.parts[t_idx].measures[m_idx]
                            .voices
                            .push(Voice { events: Vec::new() });
                    }
                }
                let mut offset = Ratio::new(0, 1);
                let mut prev_hopo_open = false;

                for _ in 0..beat_count {
                    let bflags = cur.read_u8()?;
                    let status = if (bflags & 0x40) != 0 {
                        cur.read_u8()?
                    } else {
                        1 // normal beat
                    };
                    let dur_exp = cur.read_i8()?;
                    let tuplet_n = if (bflags & 0x20) != 0 {
                        Some(cur.read_i32()?)
                    } else {
                        None
                    };
                    let (dur, dots) = gp_dur_exp_to_ratio(dur_exp, (bflags & 0x01) != 0, tuplet_n);

                    if (bflags & 0x02) != 0 {
                        if let Some((cname, fb_opt)) =
                            read_gp_chord(&mut cur, major, th.tuning_high_to_low.len())?
                        {
                            if v_idx == 0 {
                                let sym = match fb_opt {
                                    Some(fb) => {
                                        doc.parts[t_idx].show_chord_diagrams = true;
                                        AnchoredChordSymbol::with_fretboard(offset, cname, fb)
                                    }
                                    None => AnchoredChordSymbol::new(offset, cname),
                                };
                                doc.parts[t_idx].measures[m_idx].chords.push(sym);
                            }
                        }
                    }

                    let mut beat_text: Option<String> = None;
                    if (bflags & 0x04) != 0 {
                        let txt = cur.read_int_byte_size_string()?;
                        if !txt.trim().is_empty() {
                            beat_text = Some(txt.trim().to_owned());
                        }
                    }

                    let mut beat_ornaments = OrnamentSet::empty();
                    let mut beat_tap = false;
                    let mut beat_brush: Option<GuitarBrushDirection> = None;
                    if (bflags & 0x08) != 0 {
                        let ef1 = cur.read_u8()?;
                        let ef2 = if major >= 4 { cur.read_u8()? } else { 0 };
                        if (ef1 & 0x20) != 0 {
                            let slap = cur.read_u8()?;
                            if slap == 1 {
                                beat_tap = true;
                            }
                            if major == 3 {
                                cur.skip(4)?; // GP3 tremolo value
                            }
                        }
                        if (ef2 & 0x04) != 0 {
                            let _ = read_gp_bend(&mut cur)?; // tremolo bar
                        }
                        if (ef1 & 0x40) != 0 {
                            let down = cur.read_u8()?;
                            let up = cur.read_u8()?;
                            if down > 0 && up == 0 {
                                beat_brush = Some(GuitarBrushDirection::Down);
                            } else if up > 0 && down == 0 {
                                beat_brush = Some(GuitarBrushDirection::Up);
                            } else if down > 0 && up > 0 {
                                beat_ornaments |= OrnamentSet::ARPEGGIO;
                            }
                        }
                        if (ef2 & 0x02) != 0 {
                            cur.skip(1)?; // pickstroke
                        }
                    }

                    if (bflags & 0x10) != 0 {
                        if let Some(t_bpm) = read_gp_mix_table_change(&mut cur, major, minor)? {
                            tempo_change_here = Some(t_bpm);
                        }
                    }

                    let string_bits = cur.read_u8()?;
                    let mut beat_notes: Vec<NoteData> = Vec::new();
                    let mut beat_arts = ArticulationSet::empty();
                    let mut beat_graces: Vec<GraceNote> = Vec::new();
                    let mut beat_dyn: Option<DynamicMark> = None;
                    let mut beat_hopo = false;

                    for (s_zero, last_fret_slot) in
                        last_fret_per_str[t_idx].iter_mut().enumerate().take(7)
                    {
                        if (string_bits & (1u8 << (6 - s_zero))) == 0 {
                            continue;
                        }
                        let str_1based = (s_zero + 1) as u8;
                        let nflags = cur.read_u8()?;
                        let note_type = if (nflags & 0x20) != 0 {
                            cur.read_u8()?
                        } else {
                            1
                        };
                        if major <= 4 && (nflags & 0x01) != 0 {
                            cur.skip(2)?; // GP3/4 note duration override
                        }
                        if (nflags & 0x10) != 0 {
                            let vel = cur.read_u8()?;
                            beat_dyn = beat_dyn.or_else(|| gp_velocity_to_dynamic(vel));
                        }
                        let raw_fret = if (nflags & 0x20) != 0 {
                            cur.read_i8()?.max(0) as u8
                        } else {
                            0
                        };
                        if (nflags & 0x80) != 0 {
                            cur.skip(2)?; // left/right hand fingering
                        }
                        if major >= 5 {
                            if (nflags & 0x01) != 0 {
                                cur.skip(8)?; // f64 duration percent
                            }
                            let _nflags2 = cur.read_u8()?;
                        }

                        if (nflags & 0x02) != 0 || (nflags & 0x40) != 0 {
                            beat_arts |= ArticulationSet::ACCENT;
                        }

                        let mut tech = GuitarTechnique::default();
                        if note_type == 3 {
                            tech.dead_note = true;
                        }
                        if (nflags & 0x04) != 0 {
                            tech.ghost_note = true;
                        }
                        if beat_tap {
                            tech.tap = true;
                        }
                        if beat_brush.is_some() {
                            tech.brush = beat_brush;
                        }

                        // Note effects
                        if (nflags & 0x08) != 0 {
                            let ne1 = cur.read_u8()?;
                            let ne2 = if major >= 4 { cur.read_u8()? } else { 0 };
                            if (ne1 & 0x01) != 0 {
                                let (q_tones, rel) = read_gp_bend(&mut cur)?;
                                if q_tones > 0 {
                                    tech.bend_quarter_tones = q_tones;
                                    tech.bend_release = rel;
                                }
                            }
                            if (ne1 & 0x02) != 0 {
                                tech.hammer_pull = true;
                                beat_hopo = true;
                            }
                            if major == 3 && (ne1 & 0x04) != 0 {
                                tech.slide = Some(GuitarSlideKind::ShiftUp);
                            }
                            if (ne1 & 0x08) != 0 {
                                tech.let_ring = true;
                            }
                            if (ne1 & 0x10) != 0 {
                                let g_fret = cur.read_i8()?.clamp(0, 29) as u8;
                                let _g_vel = cur.read_u8()?;
                                let _g_trans = cur.read_u8()?;
                                let _g_dur = cur.read_u8()?;
                                if major >= 5 {
                                    let _g_flags = cur.read_u8()?;
                                }
                                if !th.is_drums {
                                    let gp = FretPosition::new(
                                        str_1based.min(th.tuning_high_to_low.len() as u8),
                                        g_fret,
                                    )
                                    .pitch_in_key_with_tuning(
                                        cur_key,
                                        &th.tuning_high_to_low,
                                        th.capo,
                                    );
                                    beat_graces.push(GraceNote::acciaccatura(gp));
                                }
                            }
                            if (ne2 & 0x01) != 0 {
                                beat_arts |= ArticulationSet::STACCATO;
                            }
                            if (ne2 & 0x02) != 0 {
                                tech.palm_mute = true;
                            }
                            if (ne2 & 0x04) != 0 {
                                let _tp = cur.read_u8()?;
                                beat_ornaments |= OrnamentSet::TREMOLO_2;
                            }
                            if (ne2 & 0x08) != 0 {
                                let sl = cur.read_i8()?;
                                tech.slide = match sl {
                                    1 => Some(GuitarSlideKind::ShiftUp),
                                    2 => Some(GuitarSlideKind::LegatoUp),
                                    3 | 4 => Some(GuitarSlideKind::ShiftDown),
                                    _ if sl != 0 => Some(GuitarSlideKind::ShiftUp),
                                    _ => None,
                                };
                            }
                            if (ne2 & 0x10) != 0 {
                                let htype = cur.read_i8()?;
                                if major >= 5 {
                                    match htype {
                                        2 => cur.skip(3)?, // artificial harmonic (semitone, acc, oct)
                                        3 => cur.skip(1)?, // tapped fret
                                        _ => {}
                                    }
                                }
                                tech.harmonic = Some(if htype == 1 {
                                    GuitarHarmonicKind::Natural
                                } else {
                                    GuitarHarmonicKind::Artificial
                                });
                            }
                            if (ne2 & 0x20) != 0 {
                                cur.skip(2)?; // trill fret + period
                                beat_ornaments |= OrnamentSet::TRILL;
                            }
                            if (ne2 & 0x40) != 0 {
                                tech.vibrato = true;
                            }
                        }

                        // Tied note (type == 2): tie previous event on same voice forward!
                        let fret = if note_type == 2 {
                            // Mark previous event in this voice (or previous measure's last event) as tied forward
                            let prev_id_opt = doc.parts[t_idx].measures[m_idx].voices[v_idx]
                                .events
                                .last()
                                .copied()
                                .or_else(|| {
                                    (m_idx > 0).then(|| {
                                        doc.parts[t_idx].measures[m_idx - 1]
                                            .voices
                                            .get(v_idx)
                                            .and_then(|v| v.events.last().copied())
                                    })?
                                });
                            if let Some(prev_id) = prev_id_opt {
                                if let Some(prev_ev) = doc.events.get_mut(prev_id) {
                                    prev_ev.tie_to_next = true;
                                    match &mut prev_ev.kind {
                                        EventKind::Note(pn) => pn.tie_to_next = true,
                                        EventKind::Chord(pns) => {
                                            for pn in pns {
                                                if pn
                                                    .fretted
                                                    .is_some_and(|f| f.string == str_1based)
                                                {
                                                    pn.tie_to_next = true;
                                                }
                                            }
                                        }
                                        EventKind::Rest => {}
                                    }
                                }
                            }
                            *last_fret_slot
                        } else {
                            let f = raw_fret.min(if th.is_drums { 127 } else { 29 });
                            *last_fret_slot = f;
                            f
                        };

                        if th.is_drums {
                            let drum_midi = fret.clamp(27, 87);
                            let pitch = Pitch::from_midi_with_key(drum_midi, KeySignature::new(0));
                            let mut nd = NoteData::new(pitch);
                            nd.technique = tech;
                            beat_notes.push(nd);
                        } else {
                            let clamped_str = str_1based.min(th.tuning_high_to_low.len() as u8);
                            let clamped_fret = fret.min(29);
                            let pitch = FretPosition::new(clamped_str, clamped_fret)
                                .pitch_in_key_with_tuning(cur_key, &th.tuning_high_to_low, th.capo);
                            let mut nd =
                                NoteData::with_fret(pitch, clamped_str, clamped_fret, false);
                            nd.technique = tech;
                            beat_notes.push(nd);
                        }
                    }

                    if major >= 5 {
                        let bflags2 = cur.read_i16()?;
                        if (bflags2 & 0x0800) != 0 {
                            cur.skip(1)?;
                        }
                    }

                    if status == 0 && v_idx > 0 && beat_notes.is_empty() {
                        // Empty secondary voice placeholder — skip emitting redundant rest
                        continue;
                    }

                    if v_idx == 0 {
                        if let Some(txt) = beat_text {
                            let ev_idx = doc.parts[t_idx].measures[m_idx].voices[0].events.len();
                            doc.parts[t_idx].measures[m_idx]
                                .lyrics
                                .push(LyricToken::new(ev_idx, txt, false, 1));
                        }
                    }

                    let kind = if status == 2 || beat_notes.is_empty() {
                        EventKind::Rest
                    } else if beat_notes.len() == 1 {
                        EventKind::Note(beat_notes.pop().unwrap())
                    } else {
                        EventKind::Chord(beat_notes)
                    };

                    let slur = match (beat_hopo, prev_hopo_open) {
                        (true, true) => SlurRole::StartAndEnd,
                        (true, false) => SlurRole::Start,
                        (false, true) => SlurRole::End,
                        (false, false) => SlurRole::None,
                    };
                    prev_hopo_open = beat_hopo;

                    doc.push_event(
                        t_idx,
                        m_idx,
                        v_idx,
                        TimedEvent {
                            duration: dur,
                            dots,
                            kind,
                            articulations: beat_arts,
                            ornaments: beat_ornaments,
                            grace_notes: beat_graces,
                            dynamic: beat_dyn,
                            tie_to_next: false,
                            slur,
                        },
                    );
                    offset += dur;
                }
            }

            if major >= 5 {
                let _line_break = cur.read_u8()?;
            }

            if key_changed || time_changed || tempo_change_here.is_some() {
                doc.parts[t_idx].measures[m_idx].attributes_change = Some(MeasureAttributes {
                    clef: None,
                    key: key_changed.then_some(cur_key),
                    time: time_changed.then_some(cur_time),
                    tempo_bpm: tempo_change_here,
                });
            }

            // Ensure Voice 0 has at least one event
            if doc.parts[t_idx].measures[m_idx].voices[0].events.is_empty() {
                let bar_dur = cur_time.measure_duration();
                let dots = decompose_duration(bar_dur).map(|(_, d)| d).unwrap_or(0);
                doc.push_event(
                    t_idx,
                    m_idx,
                    0,
                    TimedEvent {
                        duration: bar_dur,
                        dots,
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
    }

    // Attach GP4/5 lyrics block onto target track if present
    if let Some(lt) = lyric_track {
        if lt < doc.parts.len() {
            for (v_line, (start_m, raw_text)) in lyric_lines.into_iter().enumerate() {
                let verse = (v_line + 1) as u8;
                let mut m_cursor = start_m;
                let mut e_cursor = 0usize;
                for tok in raw_text.split_whitespace() {
                    while m_cursor < doc.parts[lt].measures.len()
                        && e_cursor >= doc.parts[lt].measures[m_cursor].voices[0].events.len()
                    {
                        m_cursor += 1;
                        e_cursor = 0;
                    }
                    if m_cursor >= doc.parts[lt].measures.len() {
                        break;
                    }
                    doc.parts[lt].measures[m_cursor]
                        .lyrics
                        .push(LyricToken::new(e_cursor, tok, false, verse));
                    e_cursor += 1;
                }
            }
        }
    }

    refine_tab_slide_directions(&mut doc);
    doc.renumber_measures();
    Ok(doc)
}

/// Refines slide directions (`ShiftUp`/`LegatoUp` -> `ShiftDown`/`LegatoDown`) whenever the next
/// event in the same voice plays a strictly lower fret on the same string.
fn refine_tab_slide_directions(doc: &mut ScoreDocument) {
    for p_idx in 0..doc.parts.len() {
        if doc.parts[p_idx].initial_clef != Clef::Tab {
            continue;
        }
        let m_count = doc.parts[p_idx].measures.len();
        for m_idx in 0..m_count {
            let v_count = doc.parts[p_idx].measures[m_idx].voices.len();
            for v_idx in 0..v_count {
                let eids = doc.parts[p_idx].measures[m_idx].voices[v_idx]
                    .events
                    .clone();
                for i in 0..eids.len().saturating_sub(1) {
                    let cur_id = eids[i];
                    let next_id = eids[i + 1];
                    let next_frets: Vec<FretPosition> = match &doc.events[next_id].kind {
                        EventKind::Note(n) => n.fretted.into_iter().collect(),
                        EventKind::Chord(ns) => ns.iter().filter_map(|n| n.fretted).collect(),
                        EventKind::Rest => Vec::new(),
                    };
                    if next_frets.is_empty() {
                        continue;
                    }
                    if let Some(ev) = doc.events.get_mut(cur_id) {
                        let update_note = |n: &mut NoteData| {
                            let (Some(fp), Some(sl)) = (n.fretted, n.technique.slide) else {
                                return;
                            };
                            if let Some(dest) = next_frets.iter().find(|nf| nf.string == fp.string)
                            {
                                if dest.fret < fp.fret {
                                    n.technique.slide = Some(match sl {
                                        GuitarSlideKind::LegatoUp | GuitarSlideKind::LegatoDown => {
                                            GuitarSlideKind::LegatoDown
                                        }
                                        GuitarSlideKind::ShiftUp | GuitarSlideKind::ShiftDown => {
                                            GuitarSlideKind::ShiftDown
                                        }
                                    });
                                }
                            }
                        };
                        match &mut ev.kind {
                            EventKind::Note(n) => update_note(n),
                            EventKind::Chord(ns) => {
                                for n in ns {
                                    update_note(n);
                                }
                            }
                            EventKind::Rest => {}
                        }
                    }
                }
            }
        }
    }
}

// =============================================================================
// Part 3: Deterministic GP5.10 & GP7/GP8 `.gp` Exporters (Tests & Corpus Tools)
// =============================================================================

fn write_byte_size_string(out: &mut Vec<u8>, s: &str, fixed_len: usize) {
    let bytes = s.as_bytes();
    let len = bytes.len().min(fixed_len).min(255);
    out.push(len as u8);
    out.extend_from_slice(&bytes[..len]);
    for _ in len..fixed_len {
        out.push(0);
    }
}

fn write_int_byte_size_string(out: &mut Vec<u8>, s: &str) {
    let bytes = s.as_bytes();
    let len = bytes.len().min(255);
    out.extend_from_slice(&((len + 1) as i32).to_le_bytes());
    out.push(len as u8);
    out.extend_from_slice(&bytes[..len]);
}

fn ratio_to_gp_dur_exp(dur: Ratio<u32>) -> (i8, bool, Option<i32>) {
    if let Some((den, dots)) = decompose_duration(dur) {
        let exp = match den {
            1 => -2,
            2 => -1,
            4 => 0,
            8 => 1,
            16 => 2,
            32 => 3,
            _ => 0,
        };
        return (exp, dots > 0, None);
    }
    // Check triplet (e.g. 1/12 = eighth triplet, 1/6 = quarter triplet, 1/24 = 16th triplet)
    let trip = dur * Ratio::new(3, 2);
    if let Some((den, dots)) = decompose_duration(trip) {
        let exp = match den {
            1 => -2,
            2 => -1,
            4 => 0,
            8 => 1,
            16 => 2,
            32 => 3,
            _ => 1,
        };
        return (exp, dots > 0, Some(3));
    }
    (0, false, None)
}

fn dynamic_to_gp_vel(d: DynamicMark) -> u8 {
    match d {
        DynamicMark::PPP => 1,
        DynamicMark::PP => 2,
        DynamicMark::P => 3,
        DynamicMark::MP => 4,
        DynamicMark::MF => 5,
        DynamicMark::F | DynamicMark::FP => 6,
        DynamicMark::FF | DynamicMark::SF | DynamicMark::SFZ => 7,
        DynamicMark::FFF => 8,
    }
}

/// Serializes `doc` into a clean, spec-compliant binary **Guitar Pro 5.10** (`.gp5`) byte buffer.
pub fn export_gp5(doc: &ScoreDocument) -> Vec<u8> {
    let mut out = Vec::with_capacity(4096);
    write_byte_size_string(&mut out, "FICHIER GUITAR PRO v5.10", 30);

    // Score Info (9 strings + notices)
    write_int_byte_size_string(&mut out, &doc.meta.title);
    write_int_byte_size_string(&mut out, "");
    write_int_byte_size_string(&mut out, &doc.meta.composer);
    write_int_byte_size_string(&mut out, "");
    write_int_byte_size_string(&mut out, "");
    write_int_byte_size_string(&mut out, &doc.meta.composer);
    write_int_byte_size_string(&mut out, "");
    write_int_byte_size_string(&mut out, "Tacet");
    write_int_byte_size_string(&mut out, "");
    out.extend_from_slice(&0i32.to_le_bytes()); // notice_count

    // Lyrics (GP4/5): track=0, 5 empty lines
    out.extend_from_slice(&0i32.to_le_bytes());
    for _ in 0..5 {
        out.extend_from_slice(&1i32.to_le_bytes());
        out.extend_from_slice(&0i32.to_le_bytes());
    }

    // RSE Master Effect (19 bytes)
    out.extend_from_slice(&100i32.to_le_bytes());
    out.extend_from_slice(&0i32.to_le_bytes());
    out.extend_from_slice(&[0u8; 11]);

    // Page setup (30 bytes + 11 strings)
    out.extend_from_slice(&210i32.to_le_bytes());
    out.extend_from_slice(&297i32.to_le_bytes());
    out.extend_from_slice(&10i32.to_le_bytes());
    out.extend_from_slice(&10i32.to_le_bytes());
    out.extend_from_slice(&15i32.to_le_bytes());
    out.extend_from_slice(&10i32.to_le_bytes());
    out.extend_from_slice(&100i32.to_le_bytes());
    out.extend_from_slice(&0i16.to_le_bytes());
    for _ in 0..11 {
        write_int_byte_size_string(&mut out, "");
    }

    // Tempo, hide_tempo, key, octave
    out.extend_from_slice(&(doc.meta.initial_tempo_bpm as i32).to_le_bytes());
    out.push(0); // hide tempo
    out.push(doc.meta.initial_key.fifths as u8);
    out.extend_from_slice(&0i32.to_le_bytes()); // octave

    // 64 MIDI channels
    let mut programs = [25i32; 64];
    let mut volumes = [13u8; 64];
    let mut pans = [8u8; 64];
    for (p_idx, part) in doc.parts.iter().enumerate() {
        let ch = part.effective_midi_channel(p_idx) as usize;
        if ch < 64 {
            programs[ch] = i32::from(part.gm_program.unwrap_or(25));
            volumes[ch] = if part.volume == 100 {
                13
            } else {
                ((u16::from(part.volume.min(127)) * 16 + 63) / 127).min(16) as u8
            };
            pans[ch] = if part.pan == 64 {
                8
            } else {
                ((u16::from(part.pan.min(127)) * 16 + 63) / 127).min(16) as u8
            };
        }
    }
    for ch_i in 0..64 {
        out.extend_from_slice(&programs[ch_i].to_le_bytes());
        out.extend_from_slice(&[volumes[ch_i], pans[ch_i], 0, 0, 0, 0, 0, 0]);
    }

    // Musical directions (38 bytes) + master reverb (4 bytes)
    out.extend_from_slice(&[0u8; 42]);

    let m_count = doc.measure_count().max(1);
    let t_count = doc.parts.len().max(1);
    out.extend_from_slice(&(m_count as i32).to_le_bytes());
    out.extend_from_slice(&(t_count as i32).to_le_bytes());

    // Measure Headers
    for m_idx in 0..m_count {
        if m_idx > 0 {
            out.push(0);
        }
        let m0 = doc.parts.first().and_then(|p| p.measures.get(m_idx));
        let mut flags = 0u8;
        let time_opt = if m_idx == 0 {
            Some(doc.meta.initial_time)
        } else {
            m0.and_then(|m| m.attributes_change).and_then(|a| a.time)
        };
        if time_opt.is_some() {
            flags |= 0x03;
        }
        if m0.is_some_and(|m| m.repeat.start) {
            flags |= 0x04;
        }
        if m0.is_some_and(|m| m.repeat.end) {
            flags |= 0x08;
        }
        if m0.and_then(|m| m.repeat.volta).is_some() {
            flags |= 0x10;
        }
        if m0.and_then(|m| m.rehearsal_mark.as_ref()).is_some() {
            flags |= 0x20;
        }
        let key_opt = if m_idx == 0 {
            Some(doc.meta.initial_key)
        } else {
            m0.and_then(|m| m.attributes_change).and_then(|a| a.key)
        };
        if key_opt.is_some() {
            flags |= 0x40;
        }
        out.push(flags);
        if let Some(ts) = time_opt {
            out.push(ts.num);
            out.push(ts.den);
        }
        if (flags & 0x08) != 0 {
            out.push(2); // repeat count
        }
        if (flags & 0x20) != 0 {
            write_int_byte_size_string(
                &mut out,
                m0.and_then(|m| m.rehearsal_mark.as_deref()).unwrap_or(""),
            );
            out.extend_from_slice(&[0xC0, 0x30, 0x30, 0x00]);
        }
        if (flags & 0x10) != 0 {
            let v = m0.and_then(|m| m.repeat.volta).unwrap_or(1);
            out.push(if v == 2 { 0x02 } else { 0x01 });
        }
        if let Some(k) = key_opt {
            out.push(k.fifths as u8);
            out.push(0); // major mode
        }
        if (flags & 0x03) != 0 {
            out.extend_from_slice(&[2, 2, 2, 2]);
        }
        if (flags & 0x10) == 0 {
            out.push(0);
        }
        out.push(0); // triplet feel
    }

    // Track Headers
    for (p_idx, part) in doc.parts.iter().enumerate() {
        if p_idx == 0 {
            out.push(0);
        }
        let is_drums = part.initial_clef == Clef::Percussion;
        out.push(if is_drums { 0x01 } else { 0x00 });
        write_byte_size_string(&mut out, &part.name, 40);
        let tuning = if is_drums {
            STANDARD_GUITAR_TUNING_MIDI.to_vec()
        } else {
            part.effective_string_tuning().to_vec()
        };
        let sc = tuning.len().clamp(4, 7);
        out.extend_from_slice(&(sc as i32).to_le_bytes());
        for i in 0..7 {
            let midi = tuning.get(i).copied().unwrap_or(40) as i32;
            out.extend_from_slice(&midi.to_le_bytes());
        }
        out.extend_from_slice(&1i32.to_le_bytes()); // MIDI port 1
        let ch_1based = (part.effective_midi_channel(p_idx) as i32) + 1;
        out.extend_from_slice(&ch_1based.to_le_bytes());
        out.extend_from_slice(&ch_1based.to_le_bytes());
        out.extend_from_slice(&24i32.to_le_bytes()); // frets
        out.extend_from_slice(&(part.capo_fret as i32).to_le_bytes());
        out.extend_from_slice(&[0xC8, 0x38, 0x28, 0x00]); // color
                                                          // GP5.10 track tail
        out.extend_from_slice(&[0u8; 2 + 1 + 1 + 1 + 12 + 10 + 12 + 8]);
        write_int_byte_size_string(&mut out, "");
        write_int_byte_size_string(&mut out, "");
    }
    out.push(0); // GP5.10 post-track byte

    // Measures × Tracks × 2 Voices
    for m_idx in 0..m_count {
        for part in &doc.parts {
            let is_drums = part.initial_clef == Clef::Percussion;
            let measure = &part.measures[m_idx];
            for v_idx in 0..2 {
                let events: &[tacet_ir::EventId] = measure
                    .voices
                    .get(v_idx)
                    .map(|v| v.events.as_slice())
                    .unwrap_or(&[]);
                out.extend_from_slice(&(events.len() as i32).to_le_bytes());

                let mut offset = Ratio::new(0, 1);
                for (e_idx, &eid) in events.iter().enumerate() {
                    let ev = &doc.events[eid];
                    let (dur_exp, dotted, tuplet_n) = ratio_to_gp_dur_exp(ev.duration);
                    let chord_here = if v_idx == 0 {
                        measure.chords.iter().find(|c| c.beat_offset == offset)
                    } else {
                        None
                    };
                    let lyric_here = if v_idx == 0 {
                        measure
                            .lyrics
                            .iter()
                            .find(|l| l.event_index == e_idx && l.verse == 1)
                    } else {
                        None
                    };
                    let tempo_here = if v_idx == 0 && e_idx == 0 && m_idx > 0 {
                        measure.attributes_change.and_then(|a| a.tempo_bpm)
                    } else {
                        None
                    };

                    let beat_note_slice: Vec<&NoteData> = match &ev.kind {
                        EventKind::Note(n) => vec![n],
                        EventKind::Chord(ns) => ns.iter().collect(),
                        EventKind::Rest => Vec::new(),
                    };
                    let beat_has_tap = beat_note_slice.iter().any(|n| n.technique.tap);
                    let beat_brush = beat_note_slice.iter().find_map(|n| n.technique.brush);
                    let has_beat_fx = beat_has_tap
                        || beat_brush.is_some()
                        || ev.ornaments.contains(OrnamentSet::ARPEGGIO);
                    let mut bflags = 0u8;
                    if dotted {
                        bflags |= 0x01;
                    }
                    if chord_here.is_some() {
                        bflags |= 0x02;
                    }
                    if lyric_here.is_some() {
                        bflags |= 0x04;
                    }
                    if has_beat_fx {
                        bflags |= 0x08;
                    }
                    if tempo_here.is_some() {
                        bflags |= 0x10;
                    }
                    if tuplet_n.is_some() {
                        bflags |= 0x20;
                    }
                    let is_rest = matches!(ev.kind, EventKind::Rest);
                    if is_rest {
                        bflags |= 0x40;
                    }
                    out.push(bflags);
                    if is_rest {
                        out.push(2); // rest status
                    }
                    out.push(dur_exp as u8);
                    if let Some(tn) = tuplet_n {
                        out.extend_from_slice(&tn.to_le_bytes());
                    }
                    if let Some(ch) = chord_here {
                        out.push(1); // new GP4/5 chord format
                        out.extend_from_slice(&[0u8; 16]);
                        write_byte_size_string(&mut out, &ch.text, 20);
                        out.extend_from_slice(&[0u8; 2]);
                        let (first_fret, raw_frets) = if let Some(fb) = &ch.fretboard {
                            let mut rev = fb.string_frets.clone();
                            rev.reverse(); // low-to-high -> GP high-to-low
                            while rev.len() < 7 {
                                rev.push(-1);
                            }
                            (i32::from(fb.first_fret), rev)
                        } else {
                            (1, vec![-1; 7])
                        };
                        out.extend_from_slice(&first_fret.to_le_bytes());
                        for f in raw_frets.into_iter().take(7) {
                            out.extend_from_slice(&i32::from(f).to_le_bytes());
                        }
                        out.extend_from_slice(&[0u8; 32]);
                    }
                    if let Some(lyr) = lyric_here {
                        write_int_byte_size_string(&mut out, &lyr.text);
                    }
                    if (bflags & 0x08) != 0 {
                        let mut ef1 = 0u8;
                        if beat_has_tap {
                            ef1 |= 0x20;
                        }
                        if beat_brush.is_some() || ev.ornaments.contains(OrnamentSet::ARPEGGIO) {
                            ef1 |= 0x40;
                        }
                        out.push(ef1);
                        out.push(0x00);
                        if (ef1 & 0x20) != 0 {
                            out.push(1); // 1 = Tapping
                        }
                        if (ef1 & 0x40) != 0 {
                            match beat_brush {
                                Some(GuitarBrushDirection::Down) => {
                                    out.push(2);
                                    out.push(0);
                                }
                                Some(GuitarBrushDirection::Up) => {
                                    out.push(0);
                                    out.push(2);
                                }
                                None => {
                                    out.push(2);
                                    out.push(2);
                                }
                            }
                        }
                    }
                    if let Some(bpm) = tempo_here {
                        out.push(0xFF); // instrument unchanged
                        out.extend_from_slice(&[0u8; 16]); // RSE
                        out.extend_from_slice(&[0xFF; 6]); // vol..tre unchanged
                        write_int_byte_size_string(&mut out, "");
                        out.extend_from_slice(&(bpm as i32).to_le_bytes());
                        out.push(0); // duration
                        out.push(0); // hide tempo
                        out.push(1); // all tracks
                        out.push(0); // wah
                        write_int_byte_size_string(&mut out, "");
                        write_int_byte_size_string(&mut out, "");
                    }

                    // Collect notes mapped to unique GP string slots 0..7
                    let mut slots: [Option<&NoteData>; 7] = [None; 7];
                    let mut string_bits = 0u8;
                    let note_slice: Vec<&NoteData> = match &ev.kind {
                        EventKind::Note(n) => vec![n],
                        EventKind::Chord(ns) => ns.iter().collect(),
                        EventKind::Rest => Vec::new(),
                    };
                    for (idx_n, nd) in note_slice.into_iter().enumerate() {
                        let s_zero = if is_drums {
                            idx_n.min(6)
                        } else {
                            nd.fretted
                                .map(|f| (f.string.saturating_sub(1) as usize).min(6))
                                .unwrap_or_else(|| idx_n.min(6))
                        };
                        if slots[s_zero].is_none() {
                            slots[s_zero] = Some(nd);
                            string_bits |= 1u8 << (6 - s_zero);
                        }
                    }
                    out.push(string_bits);

                    let prev_tied = if e_idx > 0 {
                        doc.events
                            .get(events[e_idx - 1])
                            .is_some_and(|pe| pe.tie_to_next)
                    } else if m_idx > 0 {
                        part.measures[m_idx - 1]
                            .voices
                            .get(v_idx)
                            .and_then(|v| v.events.last().copied())
                            .and_then(|pid| doc.events.get(pid))
                            .is_some_and(|pe| pe.tie_to_next)
                    } else {
                        false
                    };

                    for (s_zero, slot) in slots.into_iter().enumerate() {
                        let Some(nd) = slot else {
                            continue;
                        };
                        let tech = nd.technique;
                        let has_fx = tech.bend_quarter_tones > 0
                            || tech.hammer_pull
                            || tech.let_ring
                            || tech.vibrato
                            || tech.slide.is_some()
                            || tech.harmonic.is_some()
                            || tech.palm_mute
                            || ev.articulations.contains(ArticulationSet::STACCATO)
                            || ev.ornaments.contains(OrnamentSet::TRILL)
                            || ev.ornaments.contains(OrnamentSet::TREMOLO_2);
                        let mut nflags = 0x20u8; // type + fret present
                        if tech.ghost_note {
                            nflags |= 0x04;
                        }
                        if ev.articulations.contains(ArticulationSet::ACCENT) {
                            nflags |= 0x40;
                        }
                        if ev.dynamic.is_some() {
                            nflags |= 0x10;
                        }
                        if has_fx {
                            nflags |= 0x08;
                        }
                        out.push(nflags);
                        let note_type = if tech.dead_note {
                            3
                        } else if prev_tied {
                            2
                        } else {
                            1
                        };
                        out.push(note_type);
                        if let Some(d) = ev.dynamic {
                            out.push(dynamic_to_gp_vel(d));
                        }
                        let fret_val = if is_drums {
                            nd.pitch.to_midi()
                        } else {
                            nd.fretted.map(|f| f.fret).unwrap_or(0)
                        };
                        out.push(fret_val);
                        out.push(0); // GP5 nflags2

                        if has_fx {
                            let mut ne1 = 0u8;
                            let mut ne2 = 0u8;
                            if tech.bend_quarter_tones > 0 {
                                ne1 |= 0x01;
                            }
                            if tech.hammer_pull {
                                ne1 |= 0x02;
                            }
                            if tech.let_ring {
                                ne1 |= 0x08;
                            }
                            if ev.articulations.contains(ArticulationSet::STACCATO) {
                                ne2 |= 0x01;
                            }
                            if tech.palm_mute {
                                ne2 |= 0x02;
                            }
                            if ev.ornaments.contains(OrnamentSet::TREMOLO_2) {
                                ne2 |= 0x04;
                            }
                            if tech.slide.is_some() {
                                ne2 |= 0x08;
                            }
                            if tech.harmonic.is_some() {
                                ne2 |= 0x10;
                            }
                            if ev.ornaments.contains(OrnamentSet::TRILL) {
                                ne2 |= 0x20;
                            }
                            if tech.vibrato {
                                ne2 |= 0x40;
                            }
                            out.push(ne1);
                            out.push(ne2);
                            if (ne1 & 0x01) != 0 {
                                let peak = i32::from(tech.bend_quarter_tones) * 25;
                                out.push(if tech.bend_release { 2 } else { 1 }); // type
                                out.extend_from_slice(&peak.to_le_bytes());
                                if tech.bend_release {
                                    out.extend_from_slice(&3i32.to_le_bytes());
                                    for (pos, val) in [(0i32, 0i32), (30, peak), (60, 0)] {
                                        out.extend_from_slice(&pos.to_le_bytes());
                                        out.extend_from_slice(&val.to_le_bytes());
                                        out.push(0);
                                    }
                                } else {
                                    out.extend_from_slice(&2i32.to_le_bytes());
                                    for (pos, val) in [(0i32, 0i32), (60, peak)] {
                                        out.extend_from_slice(&pos.to_le_bytes());
                                        out.extend_from_slice(&val.to_le_bytes());
                                        out.push(0);
                                    }
                                }
                            }
                            if (ne2 & 0x04) != 0 {
                                out.push(2); // 16th tremolo picking
                            }
                            if let Some(sl) = tech.slide {
                                let code: i8 = match sl {
                                    GuitarSlideKind::ShiftUp => 1,
                                    GuitarSlideKind::LegatoUp => 2,
                                    GuitarSlideKind::ShiftDown => 3,
                                    GuitarSlideKind::LegatoDown => 2,
                                };
                                out.push(code as u8);
                            }
                            if let Some(hk) = tech.harmonic {
                                match hk {
                                    GuitarHarmonicKind::Natural => out.push(1),
                                    GuitarHarmonicKind::Artificial => {
                                        out.push(2);
                                        out.extend_from_slice(&[0, 0, 1]);
                                    }
                                }
                            }
                            if (ne2 & 0x20) != 0 {
                                out.push(fret_val.saturating_add(2));
                                out.push(2);
                            }
                        }
                        let _ = s_zero;
                    }
                    out.extend_from_slice(&0i16.to_le_bytes()); // GP5 bflags2
                    offset += ev.duration;
                }
            }
            out.push(0); // GP5 line_break
        }
    }

    out
}

fn xml_esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn ratio_to_gpif_rhythm(dur: Ratio<u32>) -> (&'static str, u8, Option<(u32, u32)>) {
    if let Some((den, dots)) = decompose_duration(dur) {
        let name = match den {
            1 => "Whole",
            2 => "Half",
            4 => "Quarter",
            8 => "Eighth",
            16 => "16th",
            32 => "32nd",
            _ => "Quarter",
        };
        return (name, dots, None);
    }
    let trip = dur * Ratio::new(3, 2);
    if let Some((den, dots)) = decompose_duration(trip) {
        let name = match den {
            1 => "Whole",
            2 => "Half",
            4 => "Quarter",
            8 => "Eighth",
            16 => "16th",
            32 => "32nd",
            _ => "Eighth",
        };
        return (name, dots, Some((3, 2)));
    }
    ("Quarter", 0, None)
}

/// Serializes `doc` into a spec-compliant **Guitar Pro 7 / 8 `.gp`** PKZIP archive containing
/// `Content/score.gpif`.
pub fn export_gp(doc: &ScoreDocument) -> Result<Vec<u8>, FormatError> {
    let mut xml = String::with_capacity(16 * 1024);
    xml.push_str("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<GPIF>\n");
    xml.push_str("  <GPVersion>7.6.0</GPVersion>\n");
    let _ = writeln!(
        xml,
        "  <Score>\n    <Title>{}</Title>\n    <Artist>{}</Artist>\n  </Score>",
        xml_esc(&doc.meta.title),
        xml_esc(&doc.meta.composer)
    );

    let track_ids_str: String = (0..doc.parts.len())
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join(" ");
    xml.push_str("  <MasterTrack>\n");
    let _ = writeln!(xml, "    <Tracks>{track_ids_str}</Tracks>");
    if doc
        .parts
        .first()
        .and_then(|p| p.measures.first())
        .is_some_and(|m| m.is_pickup)
    {
        xml.push_str("    <Anacrusis/>\n");
    }
    xml.push_str("    <Automations>\n");
    let _ = writeln!(
        xml,
        "      <Automation><Type>Tempo</Type><Bar>0</Bar><Position>0</Position><Value>{} 2</Value></Automation>",
        doc.meta.initial_tempo_bpm
    );
    if let Some(p0) = doc.parts.first() {
        for (m_idx, m) in p0.measures.iter().enumerate().skip(1) {
            if let Some(bpm) = m.attributes_change.and_then(|a| a.tempo_bpm) {
                let _ = writeln!(
                    xml,
                    "      <Automation><Type>Tempo</Type><Bar>{m_idx}</Bar><Position>0</Position><Value>{bpm} 2</Value></Automation>"
                );
            }
        }
    }
    xml.push_str("    </Automations>\n  </MasterTrack>\n");

    // Pre-collect per-track chord diagrams
    let mut track_diagram_ids: Vec<HashMap<String, String>> = vec![HashMap::new(); doc.parts.len()];
    xml.push_str("  <Tracks>\n");
    for (p_idx, part) in doc.parts.iter().enumerate() {
        let is_drums = part.initial_clef == Clef::Percussion;
        let ch = part.effective_midi_channel(p_idx);
        let prog = part.gm_program.unwrap_or(25);
        let _ = writeln!(xml, r#"    <Track id="{p_idx}">"#);
        let _ = writeln!(xml, "      <Name>{}</Name>", xml_esc(&part.name));
        let _ = writeln!(
            xml,
            "      <InstrumentSet><Type>{}</Type></InstrumentSet>",
            if is_drums { "drumKit" } else { "guitar" }
        );
        let vol_xml = if part.volume != 100 {
            format!("<Volume>{}</Volume>", part.volume.min(127))
        } else {
            String::new()
        };
        let pan_xml = if part.pan != 64 {
            format!("<Pan>{}</Pan>", part.pan.min(127))
        } else {
            String::new()
        };
        let _ = writeln!(
            xml,
            "      <GeneralMidi><Program>{prog}</Program><PrimaryChannel>{ch}</PrimaryChannel>{vol_xml}{pan_xml}</GeneralMidi>"
        );
        xml.push_str("      <Staves><Staff><Properties>\n");
        if part.initial_clef == Clef::Tab {
            let mut low_to_high = part.effective_string_tuning().to_vec();
            low_to_high.reverse();
            let pitches_str = low_to_high
                .iter()
                .map(u8::to_string)
                .collect::<Vec<_>>()
                .join(" ");
            let _ = writeln!(
                xml,
                r#"        <Property name="Tuning"><Pitches>{pitches_str}</Pitches></Property>"#
            );
            if part.capo_fret > 0 {
                let _ = writeln!(
                    xml,
                    r#"        <Property name="CapoFret"><Fret>{}</Fret></Property>"#,
                    part.capo_fret
                );
            }
        }
        // Emit DiagramCollection if any chord diagrams exist
        let mut diag_entries: Vec<(String, String, ChordFretboard)> = Vec::new();
        for m in &part.measures {
            for c in &m.chords {
                if let Some(fb) = &c.fretboard {
                    if !track_diagram_ids[p_idx].contains_key(&c.text) {
                        let did = format!("d{p_idx}_{}", diag_entries.len());
                        track_diagram_ids[p_idx].insert(c.text.clone(), did.clone());
                        diag_entries.push((did, c.text.clone(), fb.clone()));
                    }
                }
            }
        }
        if !diag_entries.is_empty() {
            xml.push_str(r#"        <Property name="DiagramCollection"><Items>"#);
            for (did, cname, fb) in &diag_entries {
                let base = if fb.first_fret <= 1 { 0 } else { fb.first_fret };
                let _ = write!(
                    xml,
                    r#"<Item id="{did}" name="{}"><Diagram stringCount="{}" fretCount="4" baseFret="{base}">"#,
                    xml_esc(cname),
                    fb.string_frets.len()
                );
                for (s_idx, &f) in fb.string_frets.iter().enumerate() {
                    if f >= 0 {
                        let _ = write!(xml, r#"<Fret string="{s_idx}" fret="{f}"/>"#);
                    }
                }
                xml.push_str("</Diagram></Item>");
            }
            xml.push_str("</Items></Property>\n");
        }
        xml.push_str("      </Properties></Staff></Staves>\n    </Track>\n");
    }
    xml.push_str("  </Tracks>\n");

    type GpifRhythmKey = (&'static str, u8, Option<(u32, u32)>);
    let mut rhythms_map: HashMap<GpifRhythmKey, usize> = HashMap::new();
    let mut rhythms_xml = String::new();
    let mut bars_xml = String::new();
    let mut voices_xml = String::new();
    let mut beats_xml = String::new();
    let mut notes_xml = String::new();
    let mut master_bars_xml = String::new();

    let mut next_bar_id = 0usize;
    let mut next_voice_id = 0usize;
    let mut next_beat_id = 0usize;
    let mut next_note_id = 0usize;

    let m_count = doc.measure_count();
    let mut cur_key = doc.meta.initial_key;
    let mut cur_time = doc.meta.initial_time;

    for m_idx in 0..m_count {
        if let Some(a) = doc.parts[0].measures[m_idx].attributes_change {
            if let Some(k) = a.key {
                cur_key = k;
            }
            if let Some(t) = a.time {
                cur_time = t;
            }
        }
        let mut bar_ids_for_master = Vec::with_capacity(doc.parts.len());

        for (p_idx, part) in doc.parts.iter().enumerate() {
            let measure = &part.measures[m_idx];
            let bar_id = next_bar_id;
            next_bar_id += 1;
            bar_ids_for_master.push(bar_id.to_string());

            let tuning = part.effective_string_tuning();
            let n_str = tuning.len();
            let mut voice_ids_for_bar = Vec::new();

            for (v_idx, voice) in measure.voices.iter().take(2).enumerate() {
                let voice_id = next_voice_id;
                next_voice_id += 1;
                voice_ids_for_bar.push(voice_id.to_string());

                let mut beat_ids_for_voice = Vec::new();
                let mut offset = Ratio::new(0, 1);
                for (e_idx, &eid) in voice.events.iter().enumerate() {
                    let ev = &doc.events[eid];
                    let r_key = ratio_to_gpif_rhythm(ev.duration);
                    let r_id = if let Some(&id) = rhythms_map.get(&r_key) {
                        id
                    } else {
                        let id = rhythms_map.len();
                        rhythms_map.insert(r_key, id);
                        let _ = write!(
                            rhythms_xml,
                            r#"    <Rhythm id="{id}"><NoteValue>{}</NoteValue>"#,
                            r_key.0
                        );
                        if r_key.1 > 0 {
                            let _ =
                                write!(rhythms_xml, r#"<AugmentationDot count="{}"/>"#, r_key.1);
                        }
                        if let Some((num, den)) = r_key.2 {
                            let _ =
                                write!(rhythms_xml, r#"<PrimaryTuplet num="{num}" den="{den}"/>"#);
                        }
                        rhythms_xml.push_str("</Rhythm>\n");
                        id
                    };

                    let beat_id = next_beat_id;
                    next_beat_id += 1;
                    beat_ids_for_voice.push(beat_id.to_string());

                    let mut note_ids_for_beat = Vec::new();
                    let note_slice: Vec<&NoteData> = match &ev.kind {
                        EventKind::Note(n) => vec![n],
                        EventKind::Chord(ns) => ns.iter().collect(),
                        EventKind::Rest => Vec::new(),
                    };

                    for nd in note_slice {
                        let nid = next_note_id;
                        next_note_id += 1;
                        note_ids_for_beat.push(nid.to_string());
                        let _ = write!(notes_xml, r#"    <Note id="{nid}">"#);
                        if nd.tie_to_next {
                            notes_xml.push_str(r#"<Tie origin="true" destination="false"/>"#);
                        }
                        if ev.articulations.contains(ArticulationSet::ACCENT) {
                            notes_xml.push_str("<Accent>8</Accent>");
                        }
                        if ev.ornaments.contains(OrnamentSet::TRILL) {
                            notes_xml.push_str("<Trill>1</Trill>");
                        }
                        if nd.technique.ghost_note {
                            notes_xml.push_str("<AntiAccent>Normal</AntiAccent>");
                        }
                        if nd.technique.let_ring {
                            notes_xml.push_str("<LetRing/>");
                        }
                        if nd.technique.vibrato {
                            notes_xml.push_str("<Vibrato>Slight</Vibrato>");
                        }
                        notes_xml.push_str("<Properties>");
                        if part.initial_clef == Clef::Percussion {
                            let _ = write!(
                                notes_xml,
                                r#"<Property name="Midi"><Number>{}</Number></Property>"#,
                                nd.pitch.to_midi()
                            );
                        } else if part.initial_clef == Clef::Tab {
                            if let Some(fp) = nd.fretted {
                                let gp_s = n_str.saturating_sub(usize::from(fp.string));
                                let _ = write!(
                                    notes_xml,
                                    r#"<Property name="String"><String>{gp_s}</String></Property><Property name="Fret"><Fret>{}</Fret></Property>"#,
                                    fp.fret
                                );
                            } else {
                                let _ = write!(
                                    notes_xml,
                                    r#"<Property name="Midi"><Number>{}</Number></Property>"#,
                                    nd.pitch.to_midi()
                                );
                            }
                        } else {
                            let _ = write!(
                                notes_xml,
                                r#"<Property name="Midi"><Number>{}</Number></Property>"#,
                                nd.pitch.to_midi()
                            );
                        }
                        let tech = nd.technique;
                        if tech.dead_note {
                            notes_xml.push_str(r#"<Property name="Muted"><Enable/></Property>"#);
                        }
                        if tech.palm_mute {
                            notes_xml
                                .push_str(r#"<Property name="PalmMuted"><Enable/></Property>"#);
                        }
                        if tech.tap {
                            notes_xml.push_str(r#"<Property name="Tapped"><Enable/></Property>"#);
                        }
                        if let Some(hk) = tech.harmonic {
                            let ht = match hk {
                                GuitarHarmonicKind::Natural => "Natural",
                                GuitarHarmonicKind::Artificial => "Artificial",
                            };
                            let _ = write!(
                                notes_xml,
                                r#"<Property name="Harmonic"><Enable/></Property><Property name="HarmonicType"><HType>{ht}</HType></Property>"#
                            );
                        }
                        if tech.hammer_pull {
                            notes_xml
                                .push_str(r#"<Property name="HopoOrigin"><Enable/></Property>"#);
                        }
                        if let Some(sl) = tech.slide {
                            let fl: u32 = match sl {
                                GuitarSlideKind::ShiftUp => 1,
                                GuitarSlideKind::LegatoUp => 2,
                                GuitarSlideKind::ShiftDown => 4,
                                GuitarSlideKind::LegatoDown => 2,
                            };
                            let _ = write!(
                                notes_xml,
                                r#"<Property name="Slide"><Flags>{fl}</Flags></Property>"#
                            );
                        }
                        if tech.bend_quarter_tones > 0 {
                            let peak = f32::from(tech.bend_quarter_tones) * 25.0;
                            let dst = if tech.bend_release { 0.0 } else { peak };
                            let _ = write!(
                                notes_xml,
                                r#"<Property name="Bended"><Enable/></Property><Property name="BendMiddleValue"><Float>{peak:.1}</Float></Property><Property name="BendDestinationValue"><Float>{dst:.1}</Float></Property>"#
                            );
                        }
                        notes_xml.push_str("</Properties></Note>\n");
                    }

                    let _ = write!(
                        beats_xml,
                        r#"    <Beat id="{beat_id}"><Rhythm ref="{r_id}"/>"#
                    );
                    if !note_ids_for_beat.is_empty() {
                        let _ = write!(beats_xml, "<Notes>{}</Notes>", note_ids_for_beat.join(" "));
                    }
                    if let Some(d) = ev.dynamic {
                        let _ = write!(
                            beats_xml,
                            "<Dynamic>{}</Dynamic>",
                            d.as_str().to_uppercase()
                        );
                    }
                    if ev.articulations.contains(ArticulationSet::STACCATO) {
                        beats_xml.push_str("<Staccato/>");
                    }
                    let gpif_brush = match &ev.kind {
                        EventKind::Note(n) => n.technique.brush,
                        EventKind::Chord(ns) => ns.iter().find_map(|n| n.technique.brush),
                        EventKind::Rest => None,
                    };
                    if let Some(dir) = gpif_brush {
                        let d_str = match dir {
                            GuitarBrushDirection::Down => "Down",
                            GuitarBrushDirection::Up => "Up",
                        };
                        let _ = write!(beats_xml, "<Brush>{d_str}</Brush>");
                    } else if ev.ornaments.contains(OrnamentSet::ARPEGGIO) {
                        beats_xml.push_str("<Arpeggio>Up</Arpeggio>");
                    }
                    if v_idx == 0 {
                        if let Some(ch) = measure.chords.iter().find(|c| c.beat_offset == offset) {
                            if let Some(did) = track_diagram_ids[p_idx].get(&ch.text) {
                                let _ = write!(beats_xml, "<Chord>{did}</Chord>");
                            }
                        }
                        if let Some(lyr) = measure
                            .lyrics
                            .iter()
                            .find(|l| l.event_index == e_idx && l.verse == 1)
                        {
                            let _ =
                                write!(beats_xml, "<FreeText>{}</FreeText>", xml_esc(&lyr.text));
                        }
                    }
                    beats_xml.push_str("</Beat>\n");
                    offset += ev.duration;
                }

                let _ = writeln!(
                    voices_xml,
                    r#"    <Voice id="{voice_id}"><Beats>{}</Beats></Voice>"#,
                    beat_ids_for_voice.join(" ")
                );
            }

            let clef_str = match part.initial_clef {
                Clef::Treble | Clef::Tab => "G2",
                Clef::Bass => "F4",
                Clef::Alto => "C3",
                Clef::Percussion => "Neutral",
            };
            let _ = writeln!(
                bars_xml,
                r#"    <Bar id="{bar_id}"><Clef>{clef_str}</Clef><Voices>{}</Voices></Bar>"#,
                voice_ids_for_bar.join(" ")
            );
        }

        let m0 = &doc.parts[0].measures[m_idx];
        master_bars_xml.push_str("    <MasterBar>");
        let _ = write!(
            master_bars_xml,
            "<Key><AccidentalCount>{}</AccidentalCount></Key><Time>{}/{}</Time>",
            cur_key.fifths, cur_time.num, cur_time.den
        );
        if m0.repeat.start || m0.repeat.end {
            let _ = write!(
                master_bars_xml,
                r#"<Repeat start="{}" end="{}" count="2"/>"#,
                m0.repeat.start, m0.repeat.end
            );
        }
        if let Some(v) = m0.repeat.volta {
            let _ = write!(master_bars_xml, "<AlternateEndings>{v}</AlternateEndings>");
        }
        if let Some(ref rh) = m0.rehearsal_mark {
            let _ = write!(
                master_bars_xml,
                "<Section><Letter>{}</Letter></Section>",
                xml_esc(rh)
            );
        }
        let _ = writeln!(
            master_bars_xml,
            "<Bars>{}</Bars></MasterBar>",
            bar_ids_for_master.join(" ")
        );
    }

    // Emit explicit SpannerKind::PalmMute marker note: already encoded per-note on `tech.palm_mute`
    let _ = SpannerKind::PalmMute;

    xml.push_str("  <MasterBars>\n");
    xml.push_str(&master_bars_xml);
    xml.push_str("  </MasterBars>\n  <Bars>\n");
    xml.push_str(&bars_xml);
    xml.push_str("  </Bars>\n  <Voices>\n");
    xml.push_str(&voices_xml);
    xml.push_str("  </Voices>\n  <Beats>\n");
    xml.push_str(&beats_xml);
    xml.push_str("  </Beats>\n  <Notes>\n");
    xml.push_str(&notes_xml);
    xml.push_str("  </Notes>\n  <Rhythms>\n");
    xml.push_str(&rhythms_xml);
    xml.push_str("  </Rhythms>\n</GPIF>\n");

    write_zip_entries(&[("Content/score.gpif", xml.as_bytes())])
}
