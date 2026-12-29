use gpui::{div, prelude::*, px, Context, MouseButton, Window};
use num_rational::Ratio;
use tacet_i18n::{bundle, Locale};
use tacet_ir::{
    Clef, EditOrigin, GraceNote, KeySignature, NavigationMark, OrnamentSet, Pitch, ScoreOp,
    ScoreTransaction, SpannerKind, TimeSignature,
};

use super::TacetStudio;

#[derive(Clone, Debug)]
pub struct PaletteCommand {
    pub id: &'static str,
    pub label: &'static str,
    pub keywords: &'static str,
    pub shortcut: &'static str,
}

pub const PALETTE_COMMANDS: &[PaletteCommand] = &[
    PaletteCommand {
        id: "spanner_cresc",
        label: "Add Crescendo Hairpin (<)",
        keywords: "hairpin crescendo dynamic wedge <",
        shortcut: "",
    },
    PaletteCommand {
        id: "spanner_dim",
        label: "Add Diminuendo Hairpin (>)",
        keywords: "hairpin diminuendo decrescendo wedge >",
        shortcut: "",
    },
    PaletteCommand {
        id: "spanner_pedal",
        label: "Add Piano Sustain Pedal (Ped. — *)",
        keywords: "pedal sustain piano ped",
        shortcut: "",
    },
    PaletteCommand {
        id: "spanner_8va",
        label: "Add Ottava Alta (8va)",
        keywords: "8va ottava octave up high",
        shortcut: "",
    },
    PaletteCommand {
        id: "spanner_8vb",
        label: "Add Ottava Bassa (8vb)",
        keywords: "8vb ottava octave down low",
        shortcut: "",
    },
    PaletteCommand {
        id: "spanner_rit",
        label: "Add Ritardando (rit. - - -)",
        keywords: "rit ritardando rall slow down tempo spanner",
        shortcut: "",
    },
    PaletteCommand {
        id: "spanner_accel",
        label: "Add Accelerando (accel. - - -)",
        keywords: "accel accelerando speed up tempo spanner",
        shortcut: "",
    },
    PaletteCommand {
        id: "spanner_clear",
        label: "Clear Spanners on Current Measure",
        keywords: "clear remove spanner hairpin pedal ottava",
        shortcut: "",
    },
    PaletteCommand {
        id: "orn_trill",
        label: "Toggle Trill Ornament (tr)",
        keywords: "trill ornament tr",
        shortcut: "",
    },
    PaletteCommand {
        id: "orn_mordent",
        label: "Toggle Mordent Ornament",
        keywords: "mordent ornament",
        shortcut: "",
    },
    PaletteCommand {
        id: "orn_turn",
        label: "Toggle Turn Ornament",
        keywords: "turn ornament",
        shortcut: "",
    },
    PaletteCommand {
        id: "orn_arpeggio",
        label: "Toggle Chord Arpeggio Roll",
        keywords: "arpeggio roll chord ornament",
        shortcut: "",
    },
    PaletteCommand {
        id: "orn_tremolo",
        label: "Toggle Tremolo (2-slash)",
        keywords: "tremolo ornament roll slash",
        shortcut: "",
    },
    PaletteCommand {
        id: "orn_glissando",
        label: "Toggle Glissando Slide",
        keywords: "glissando slide ornament gliss",
        shortcut: "",
    },
    PaletteCommand {
        id: "rehearsal_a",
        label: "Set Rehearsal Mark [A]",
        keywords: "rehearsal mark letter a section",
        shortcut: "",
    },
    PaletteCommand {
        id: "rehearsal_b",
        label: "Set Rehearsal Mark [B]",
        keywords: "rehearsal mark letter b section",
        shortcut: "",
    },
    PaletteCommand {
        id: "rehearsal_clear",
        label: "Clear Rehearsal Mark",
        keywords: "rehearsal mark clear remove",
        shortcut: "",
    },
    PaletteCommand {
        id: "part_view_full",
        label: "Part View: Full Score",
        keywords: "part view full score all staves",
        shortcut: "⌥⌘E",
    },
    PaletteCommand {
        id: "part_view_next",
        label: "Part View: Cycle Extracted Part (Multi-Rest)",
        keywords: "part view extract single staff multi rest",
        shortcut: "⌥⌘E",
    },
    PaletteCommand {
        id: "grace_acc",
        label: "Toggle Acciaccatura Grace Note (Slashed)",
        keywords: "grace note acciaccatura slash ornament",
        shortcut: "",
    },
    PaletteCommand {
        id: "grace_app",
        label: "Toggle Appoggiatura Grace Note",
        keywords: "grace note appoggiatura ornament",
        shortcut: "",
    },
    PaletteCommand {
        id: "pickup_toggle",
        label: "Toggle Pickup Measure (Anacrusis)",
        keywords: "pickup anacrusis incomplete bar 0",
        shortcut: "",
    },
    PaletteCommand {
        id: "nav_segno",
        label: "Toggle Segno Sign",
        keywords: "segno navigation jump",
        shortcut: "",
    },
    PaletteCommand {
        id: "nav_coda",
        label: "Toggle Coda Sign",
        keywords: "coda navigation jump",
        shortcut: "",
    },
    PaletteCommand {
        id: "nav_fine",
        label: "Toggle Fine Marker",
        keywords: "fine end navigation",
        shortcut: "",
    },
    PaletteCommand {
        id: "nav_dc_fine",
        label: "Toggle D.C. al Fine",
        keywords: "dc da capo fine navigation",
        shortcut: "",
    },
    PaletteCommand {
        id: "nav_ds_coda",
        label: "Toggle D.S. al Coda",
        keywords: "ds dal segno coda navigation",
        shortcut: "",
    },
    PaletteCommand {
        id: "nav_to_coda",
        label: "Toggle To Coda",
        keywords: "to coda navigation jump",
        shortcut: "",
    },
    PaletteCommand {
        id: "transpose_up_1",
        label: "Transpose Score +1 Semitone",
        keywords: "transpose up half step semitone key",
        shortcut: "",
    },
    PaletteCommand {
        id: "transpose_down_1",
        label: "Transpose Score -1 Semitone",
        keywords: "transpose down half step semitone key",
        shortcut: "",
    },
    PaletteCommand {
        id: "transpose_up_2",
        label: "Transpose Score +2 Semitones (Major 2nd)",
        keywords: "transpose whole step up key",
        shortcut: "",
    },
    PaletteCommand {
        id: "transpose_down_2",
        label: "Transpose Score -2 Semitones (Major 2nd)",
        keywords: "transpose whole step down key",
        shortcut: "",
    },
    PaletteCommand {
        id: "transpose_to_eb",
        label: "Transpose Score to Eb Major (-3 flats)",
        keywords: "transpose eb flat major key",
        shortcut: "",
    },
    PaletteCommand {
        id: "transpose_to_c",
        label: "Transpose Score to C Major",
        keywords: "transpose c major key",
        shortcut: "",
    },
    PaletteCommand {
        id: "transpose_to_g",
        label: "Transpose Score to G Major (+1 sharp)",
        keywords: "transpose g sharp major key",
        shortcut: "",
    },
    PaletteCommand {
        id: "mid_clef_treble",
        label: "Set Clef Change: Treble (Current Measure)",
        keywords: "clef treble g mid score measure",
        shortcut: "",
    },
    PaletteCommand {
        id: "mid_clef_bass",
        label: "Set Clef Change: Bass (Current Measure)",
        keywords: "clef bass f mid score measure",
        shortcut: "",
    },
    PaletteCommand {
        id: "mid_clef_alto",
        label: "Set Clef Change: Alto (Current Measure)",
        keywords: "clef alto c mid score measure",
        shortcut: "",
    },
    PaletteCommand {
        id: "mid_time_3_4",
        label: "Set Meter Change: 3/4 (Current Measure)",
        keywords: "time meter 3/4 waltz mid score",
        shortcut: "",
    },
    PaletteCommand {
        id: "mid_time_6_8",
        label: "Set Meter Change: 6/8 (Current Measure)",
        keywords: "time meter 6/8 compound mid score",
        shortcut: "",
    },
    PaletteCommand {
        id: "mid_time_4_4",
        label: "Set Meter Change: 4/4 (Current Measure)",
        keywords: "time meter 4/4 common mid score",
        shortcut: "",
    },
    PaletteCommand {
        id: "measure_insert_here",
        label: "Insert Empty Measure Here",
        keywords: "insert add measure bar here current",
        shortcut: "",
    },
    PaletteCommand {
        id: "measure_delete_here",
        label: "Delete Current Measure",
        keywords: "delete remove measure bar here current",
        shortcut: "",
    },
    PaletteCommand {
        id: "lyric_v1",
        label: "Edit Lyrics: Verse 1",
        keywords: "lyrics verse 1 text",
        shortcut: "⌘L",
    },
    PaletteCommand {
        id: "lyric_v2",
        label: "Edit Lyrics: Verse 2",
        keywords: "lyrics verse 2 text",
        shortcut: "",
    },
    PaletteCommand {
        id: "lyric_v3",
        label: "Edit Lyrics: Verse 3",
        keywords: "lyrics verse 3 text",
        shortcut: "",
    },
    PaletteCommand {
        id: "lyric_v4",
        label: "Edit Lyrics: Verse 4",
        keywords: "lyrics verse 4 text",
        shortcut: "",
    },
    PaletteCommand {
        id: "view_staff",
        label: "Notation View: Five-Line Staff",
        keywords: "view staff five line standard notation",
        shortcut: "⌥⌘J",
    },
    PaletteCommand {
        id: "view_jianpu",
        label: "Notation View: Jianpu (Numbered Notation)",
        keywords: "view jianpu numbered notation movable do 简谱",
        shortcut: "⌥⌘J",
    },
    PaletteCommand {
        id: "view_dual",
        label: "Notation View: Synchronized Staff + Jianpu Dual",
        keywords: "view dual staff jianpu split synchronized 双谱",
        shortcut: "⌥⌘J",
    },
    PaletteCommand {
        id: "toggle_page_view",
        label: "Toggle A4 Print Page View",
        keywords: "page view a4 pdf print preview",
        shortcut: "⌥⌘P",
    },
    PaletteCommand {
        id: "toggle_source_view",
        label: "Toggle Projected Text Source View",
        keywords: "source text abc view",
        shortcut: "⌘/",
    },
    PaletteCommand {
        id: "toggle_metronome",
        label: "Toggle Metronome Click",
        keywords: "metronome click audio tempo",
        shortcut: "⌥⌘K",
    },
    PaletteCommand {
        id: "toggle_midi_record",
        label: "Toggle Live Hardware MIDI Recording",
        keywords: "record midi live quantize rec",
        shortcut: "⇧⌘R",
    },
    PaletteCommand {
        id: "gm_piano",
        label: "Instrument (Active Part): Acoustic Grand Piano (GM 0)",
        keywords: "instrument gm midi program piano",
        shortcut: "",
    },
    PaletteCommand {
        id: "gm_epiano",
        label: "Instrument (Active Part): Electric Piano 1 (GM 4)",
        keywords: "instrument gm midi program electric piano rhodes",
        shortcut: "",
    },
    PaletteCommand {
        id: "gm_nylon_guitar",
        label: "Instrument (Active Part): Acoustic Guitar Nylon (GM 24)",
        keywords: "instrument gm midi program guitar nylon",
        shortcut: "",
    },
    PaletteCommand {
        id: "gm_acoustic_bass",
        label: "Instrument (Active Part): Acoustic Bass (GM 32)",
        keywords: "instrument gm midi program bass acoustic upright",
        shortcut: "",
    },
    PaletteCommand {
        id: "gm_violin",
        label: "Instrument (Active Part): Violin (GM 40)",
        keywords: "instrument gm midi program violin strings",
        shortcut: "",
    },
    PaletteCommand {
        id: "gm_cello",
        label: "Instrument (Active Part): Cello (GM 42)",
        keywords: "instrument gm midi program cello strings",
        shortcut: "",
    },
    PaletteCommand {
        id: "gm_trumpet",
        label: "Instrument (Active Part): Trumpet (GM 56)",
        keywords: "instrument gm midi program trumpet brass",
        shortcut: "",
    },
    PaletteCommand {
        id: "gm_flute",
        label: "Instrument (Active Part): Flute (GM 73)",
        keywords: "instrument gm midi program flute woodwind",
        shortcut: "",
    },
    PaletteCommand {
        id: "gm_synth_pad",
        label: "Instrument (Active Part): Warm Synth Pad (GM 89)",
        keywords: "instrument gm midi program synth pad warm",
        shortcut: "",
    },
    PaletteCommand {
        id: "refresh_midi",
        label: "Refresh Hardware MIDI Ports",
        keywords: "midi refresh ports device",
        shortcut: "",
    },
    PaletteCommand {
        id: "synth_builtin",
        label: "Synthesizer: Built-in Acoustic Piano",
        keywords: "synth synthesizer audio piano builtin 音源 音色 钢琴",
        shortcut: "",
    },
    PaletteCommand {
        id: "synth_cycle",
        label: "Synthesizer: Cycle Installed / Recent Synths",
        keywords: "synth synthesizer cycle switch audio tsp 音源 切换",
        shortcut: "⌥⌘S",
    },
    PaletteCommand {
        id: "synth_load_file",
        label: "Synthesizer: Load External SoundFont / WASM File…",
        keywords: "synth sf2 soundfont wasm dsp load file 音源 音色库",
        shortcut: "",
    },
    PaletteCommand {
        id: "synth_reload",
        label: "Synthesizer: Reload Installed TSP Adapters",
        keywords: "synth reload refresh adapters tsp au audiounit 音源 刷新",
        shortcut: "",
    },
    PaletteCommand {
        id: "synth_open_dir",
        label: "Synthesizer: Reveal TSP Adapters Folder",
        keywords: "synth folder directory reveal finder adapters tsp 音源 目录",
        shortcut: "",
    },
    PaletteCommand {
        id: "toggle_concert_pitch",
        label: "View: Toggle Concert Pitch ↔ Transposed Pitch",
        keywords: "concert pitch sounding transposed instrument 实音 移调 总谱",
        shortcut: "⌃⌥T",
    },
    PaletteCommand {
        id: "part_trans_c",
        label: "Transposing Instrument (Active Part): Concert C (0)",
        keywords: "transpose instrument concert c part 移调 实音",
        shortcut: "",
    },
    PaletteCommand {
        id: "part_trans_bb",
        label: "Transposing Instrument (Active Part): B♭ Clarinet / Trumpet (−2)",
        keywords: "transpose instrument bb clarinet trumpet tenor sax 移调 降B 单簧管 小号",
        shortcut: "",
    },
    PaletteCommand {
        id: "part_trans_eb",
        label: "Transposing Instrument (Active Part): E♭ Alto Saxophone (−9)",
        keywords: "transpose instrument eb alto sax saxophone 移调 降E 萨克斯",
        shortcut: "",
    },
    PaletteCommand {
        id: "part_trans_f",
        label: "Transposing Instrument (Active Part): French Horn in F (−7)",
        keywords: "transpose instrument horn f french 移调 圆号",
        shortcut: "",
    },
    PaletteCommand {
        id: "part_trans_a",
        label: "Transposing Instrument (Active Part): Clarinet in A (−3)",
        keywords: "transpose instrument clarinet a 移调 单簧管",
        shortcut: "",
    },
    PaletteCommand {
        id: "dyn_ppp",
        label: "Dynamic: Pianississimo (ppp)",
        keywords: "dynamic ppp soft pianississimo 力度 极极弱",
        shortcut: "",
    },
    PaletteCommand {
        id: "dyn_fff",
        label: "Dynamic: Fortississimo (fff)",
        keywords: "dynamic fff loud fortississimo 力度 极极强",
        shortcut: "",
    },
    PaletteCommand {
        id: "dyn_sfz",
        label: "Dynamic: Sforzando (sfz)",
        keywords: "dynamic sfz sf accent sforzando 力度 突强",
        shortcut: "",
    },
    PaletteCommand {
        id: "dyn_fp",
        label: "Dynamic: Fortepiano (fp)",
        keywords: "dynamic fp fortepiano 力度 强后即弱",
        shortcut: "",
    },
];

#[derive(Clone, Debug)]
pub(crate) enum PaletteEntry {
    Static(&'static PaletteCommand),
    DynamicSynth {
        spec: tacet_audio::ExternalSynthSpec,
        label: String,
    },
}

pub fn filter_palette_commands(query: &str, locale: Locale) -> Vec<&'static PaletteCommand> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return PALETTE_COMMANDS.iter().collect();
    }
    let b = bundle(locale);
    PALETTE_COMMANDS
        .iter()
        .filter(|cmd| {
            let loc_lbl = b.palette_label(cmd.id).unwrap_or(cmd.label).to_lowercase();
            let en_lbl = cmd.label.to_ascii_lowercase();
            let kw = cmd.keywords.to_lowercase();
            q.split_whitespace()
                .all(|tok| loc_lbl.contains(tok) || en_lbl.contains(tok) || kw.contains(tok))
        })
        .collect()
}

impl TacetStudio {
    pub(crate) fn open_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.palette_open = true;
        self.palette_selected_idx = 0;
        let theme = self.theme;
        let mut focus_fh = None;
        self.palette_input.update(cx, |inp, cx| {
            inp.theme = theme;
            inp.monospace = false;
            inp.pipe_advances_measure = false;
            inp.set_text_and_cursor(String::new(), 0, window, cx);
            focus_fh = Some(inp.focus_handle.clone());
        });
        if let Some(fh) = focus_fh {
            window.focus(&fh, cx);
        }
        cx.notify();
    }

    pub(crate) fn close_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.palette_open = false;
        window.focus(&self.canvas_focus, cx);
        cx.notify();
    }

    pub(crate) fn execute_palette_command(
        &mut self,
        cmd_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.palette_open = false;
        let mut mutated = false;
        match cmd_id {
            "spanner_cresc" | "spanner_dim" | "spanner_pedal" | "spanner_8va" | "spanner_8vb"
            | "spanner_rit" | "spanner_accel" => {
                let kind = match cmd_id {
                    "spanner_cresc" => SpannerKind::HairpinCrescendo,
                    "spanner_dim" => SpannerKind::HairpinDiminuendo,
                    "spanner_pedal" => SpannerKind::Pedal,
                    "spanner_8va" => SpannerKind::OttavaUp,
                    "spanner_8vb" => SpannerKind::OttavaDown,
                    "spanner_rit" => SpannerKind::Ritardando,
                    _ => SpannerKind::Accelerando,
                };
                let tab = self.active_tab_mut();
                let cur_p_idx = tab.selection.part_idx;
                let p_idx = match kind {
                    SpannerKind::Pedal => tab
                        .document
                        .piano_grand_staff_partner(cur_p_idx)
                        .filter(|&partner| partner > cur_p_idx)
                        .unwrap_or(cur_p_idx),
                    SpannerKind::Ritardando | SpannerKind::Accelerando => tab
                        .document
                        .piano_grand_staff_partner(cur_p_idx)
                        .filter(|&partner| partner < cur_p_idx)
                        .unwrap_or(cur_p_idx),
                    _ => cur_p_idx,
                };
                let range = tab.selected_measure_range();
                let start_idx = *range.start();
                let end_idx = *range.end();
                if let (Some(sm), Some(em)) = (
                    tab.document
                        .parts
                        .get(p_idx)
                        .and_then(|p| p.measures.get(start_idx))
                        .map(|m| m.id),
                    tab.document
                        .parts
                        .get(p_idx)
                        .and_then(|p| p.measures.get(end_idx))
                        .map(|m| m.id),
                ) {
                    let end_ts = tab.document.effective_time(p_idx, end_idx);
                    let written = matches!(kind, SpannerKind::OttavaUp | SpannerKind::OttavaDown);
                    let sp = tacet_ir::ScoreSpanner {
                        id: 0,
                        kind,
                        part_idx: p_idx,
                        start_measure: sm,
                        start_beat: Ratio::new(0, 1),
                        end_measure: em,
                        end_beat: end_ts.measure_duration(),
                        written_ottava: written,
                    };
                    mutated = tab.apply_transaction(ScoreTransaction::new(
                        format!("Add {}", kind.as_str()),
                        EditOrigin::CanvasInteraction,
                        vec![ScoreOp::AddSpanner(sp)],
                    ));
                }
            }
            "spanner_clear" => {
                let tab = self.active_tab_mut();
                let p_idx = tab.selection.part_idx;
                let m_idx = tab.selection.measure_idx;
                if let Some(m_id) = tab
                    .document
                    .parts
                    .get(p_idx)
                    .and_then(|p| p.measures.get(m_idx))
                    .map(|m| m.id)
                {
                    let keep: Vec<_> = tab
                        .document
                        .spanners
                        .iter()
                        .filter(|s| {
                            !(s.part_idx == p_idx
                                && (s.start_measure == m_id || s.end_measure == m_id))
                        })
                        .cloned()
                        .collect();
                    mutated = tab.apply_transaction(ScoreTransaction::new(
                        "Clear spanners",
                        EditOrigin::CanvasInteraction,
                        vec![ScoreOp::SetSpanners(keep)],
                    ));
                }
            }
            "orn_trill" | "orn_mordent" | "orn_turn" | "orn_arpeggio" | "orn_tremolo"
            | "orn_glissando" => {
                let flag = match cmd_id {
                    "orn_trill" => OrnamentSet::TRILL,
                    "orn_mordent" => OrnamentSet::MORDENT,
                    "orn_turn" => OrnamentSet::TURN,
                    "orn_tremolo" => OrnamentSet::TREMOLO_2,
                    "orn_glissando" => OrnamentSet::GLISSANDO,
                    _ => OrnamentSet::ARPEGGIO,
                };
                if let Some(ev_id) = self.active_selected_event_id() {
                    let tab = self.active_tab_mut();
                    if let Some(m_id) = tab
                        .document
                        .parts
                        .get(tab.selection.part_idx)
                        .and_then(|p| p.measures.get(tab.selection.measure_idx))
                        .map(|m| m.id)
                    {
                        mutated = tab.apply_transaction(ScoreTransaction::new(
                            "Toggle ornament",
                            EditOrigin::CanvasInteraction,
                            vec![ScoreOp::ToggleOrnament {
                                measure: m_id,
                                event: ev_id,
                                flag,
                            }],
                        ));
                    }
                }
            }
            "grace_acc" | "grace_app" => {
                let slashed = cmd_id == "grace_acc";
                if let Some(ev_id) = self.active_selected_event_id() {
                    let tab = self.active_tab_mut();
                    let p_idx = tab.selection.part_idx;
                    let m_idx = tab.selection.measure_idx;
                    if let Some(m_id) = tab
                        .document
                        .parts
                        .get(p_idx)
                        .and_then(|p| p.measures.get(m_idx))
                        .map(|m| m.id)
                    {
                        let next_graces = if let Some(ev) = tab.document.events.get(ev_id) {
                            if ev.grace_notes.is_empty() {
                                let key = tab.document.effective_key(p_idx, m_idx);
                                let gp = ev
                                    .kind
                                    .primary_pitch()
                                    .map(|p| p.transpose_diatonic(1, key))
                                    .unwrap_or_else(|| Pitch::new(tacet_ir::DiatonicStep::D, 0, 4));
                                vec![GraceNote { pitch: gp, slashed }]
                            } else {
                                Vec::new()
                            }
                        } else {
                            Vec::new()
                        };
                        mutated = tab.apply_transaction(ScoreTransaction::new(
                            "Toggle grace note",
                            EditOrigin::CanvasInteraction,
                            vec![ScoreOp::SetGraceNotes {
                                measure: m_id,
                                event: ev_id,
                                grace_notes: next_graces,
                            }],
                        ));
                    }
                }
            }
            "pickup_toggle" => {
                let tab = self.active_tab_mut();
                if let Some(m) = tab
                    .document
                    .parts
                    .get(tab.selection.part_idx)
                    .and_then(|p| p.measures.get(tab.selection.measure_idx))
                {
                    let m_id = m.id;
                    let next = !m.is_pickup;
                    mutated = tab.apply_transaction(ScoreTransaction::new(
                        "Toggle pickup",
                        EditOrigin::CanvasInteraction,
                        vec![ScoreOp::SetMeasurePickup {
                            measure: m_id,
                            is_pickup: next,
                        }],
                    ));
                }
            }
            "nav_segno" | "nav_coda" | "nav_fine" | "nav_dc_fine" | "nav_ds_coda"
            | "nav_to_coda" => {
                let mark = match cmd_id {
                    "nav_segno" => NavigationMark::Segno,
                    "nav_coda" => NavigationMark::Coda,
                    "nav_fine" => NavigationMark::Fine,
                    "nav_dc_fine" => NavigationMark::DcAlFine,
                    "nav_ds_coda" => NavigationMark::DsAlCoda,
                    _ => NavigationMark::ToCoda,
                };
                let tab = self.active_tab_mut();
                if let Some(m_id) = tab
                    .document
                    .parts
                    .get(tab.selection.part_idx)
                    .and_then(|p| p.measures.get(tab.selection.measure_idx))
                    .map(|m| m.id)
                {
                    mutated = tab.apply_transaction(ScoreTransaction::new(
                        format!("Toggle {}", mark.display_label()),
                        EditOrigin::CanvasInteraction,
                        vec![ScoreOp::ToggleMeasureNavigation {
                            measure: m_id,
                            mark,
                        }],
                    ));
                }
            }
            "transpose_up_1" | "transpose_down_1" | "transpose_up_2" | "transpose_down_2"
            | "transpose_to_eb" | "transpose_to_c" | "transpose_to_g" => {
                let tab = self.active_tab_mut();
                let m_count = tab.document.measure_count();
                let cur_k = tab.document.meta.initial_key;
                let (semi, tk) = match cmd_id {
                    "transpose_up_1" => (1, None),
                    "transpose_down_1" => (-1, None),
                    "transpose_up_2" => (2, None),
                    "transpose_down_2" => (-2, None),
                    "transpose_to_eb" => {
                        let target = KeySignature::new(-3);
                        let diff = ((target.fifths - cur_k.fifths) as i32 * 7).rem_euclid(12);
                        let signed = if diff > 6 { diff - 12 } else { diff } as i8;
                        (signed, Some(target))
                    }
                    "transpose_to_c" => {
                        let target = KeySignature::new(0);
                        let diff = ((target.fifths - cur_k.fifths) as i32 * 7).rem_euclid(12);
                        let signed = if diff > 6 { diff - 12 } else { diff } as i8;
                        (signed, Some(target))
                    }
                    _ => {
                        let target = KeySignature::new(1);
                        let diff = ((target.fifths - cur_k.fifths) as i32 * 7).rem_euclid(12);
                        let signed = if diff > 6 { diff - 12 } else { diff } as i8;
                        (signed, Some(target))
                    }
                };
                mutated = tab.apply_transaction(ScoreTransaction::new(
                    "Smart transpose",
                    EditOrigin::CanvasInteraction,
                    vec![ScoreOp::TransposeRange {
                        start_measure: 0,
                        end_measure_exclusive: m_count,
                        semitones: semi,
                        target_key: tk,
                        update_key_signature: true,
                    }],
                ));
            }
            "mid_clef_treble" | "mid_clef_bass" | "mid_clef_alto" => {
                let clef = match cmd_id {
                    "mid_clef_treble" => Clef::Treble,
                    "mid_clef_bass" => Clef::Bass,
                    _ => Clef::Alto,
                };
                let tab = self.active_tab_mut();
                if let Some(m) = tab
                    .document
                    .parts
                    .get(tab.selection.part_idx)
                    .and_then(|p| p.measures.get(tab.selection.measure_idx))
                {
                    let m_id = m.id;
                    let mut attrs = m.attributes_change.unwrap_or_default();
                    attrs.clef = Some(clef);
                    mutated = tab.apply_transaction(ScoreTransaction::new(
                        "Set mid-score clef",
                        EditOrigin::CanvasInteraction,
                        vec![ScoreOp::SetMeasureAttributes {
                            measure: m_id,
                            attributes: Some(attrs),
                        }],
                    ));
                }
            }
            "mid_time_3_4" | "mid_time_6_8" | "mid_time_4_4" => {
                let ts = match cmd_id {
                    "mid_time_3_4" => TimeSignature::new(3, 4),
                    "mid_time_6_8" => TimeSignature::new(6, 8),
                    _ => TimeSignature::new(4, 4),
                };
                let tab = self.active_tab_mut();
                if let Some(m) = tab
                    .document
                    .parts
                    .get(tab.selection.part_idx)
                    .and_then(|p| p.measures.get(tab.selection.measure_idx))
                {
                    let m_id = m.id;
                    let mut attrs = m.attributes_change.unwrap_or_default();
                    attrs.time = Some(ts);
                    mutated = tab.apply_transaction(ScoreTransaction::new(
                        "Set mid-score meter",
                        EditOrigin::CanvasInteraction,
                        vec![ScoreOp::SetMeasureAttributes {
                            measure: m_id,
                            attributes: Some(attrs),
                        }],
                    ));
                }
            }
            "measure_insert_here" => {
                let tab = self.active_tab_mut();
                let at = tab.selection.measure_idx;
                mutated = tab.apply_transaction(ScoreTransaction::new(
                    "Insert measure",
                    EditOrigin::CanvasInteraction,
                    vec![ScoreOp::InsertMeasureAt(at)],
                ));
            }
            "measure_delete_here" => {
                let tab = self.active_tab_mut();
                let at = tab.selection.measure_idx;
                mutated = tab.apply_transaction(ScoreTransaction::new(
                    "Delete current measure",
                    EditOrigin::CanvasInteraction,
                    vec![ScoreOp::DeleteMeasureAt(at)],
                ));
                if mutated {
                    self.clamp_active_selection();
                }
            }
            "lyric_v1" | "lyric_v2" | "lyric_v3" | "lyric_v4" => {
                self.active_lyric_verse = match cmd_id {
                    "lyric_v1" => 1,
                    "lyric_v2" => 2,
                    "lyric_v3" => 3,
                    _ => 4,
                };
                self.lyrics_mode = true;
                self.ribbon_open = true;
                self.open_lyrics_for_current_measure(window, cx, true);
                cx.notify();
                return;
            }
            "rehearsal_a" | "rehearsal_b" | "rehearsal_clear" => {
                let mark = match cmd_id {
                    "rehearsal_a" => Some("A".to_owned()),
                    "rehearsal_b" => Some("B".to_owned()),
                    _ => None,
                };
                let tab = self.active_tab_mut();
                let m_id = tab.document.parts[tab.selection.part_idx].measures
                    [tab.selection.measure_idx]
                    .id;
                mutated = tab.apply_transaction(ScoreTransaction::new(
                    "Set rehearsal mark",
                    EditOrigin::CanvasInteraction,
                    vec![ScoreOp::SetRehearsalMark {
                        measure: m_id,
                        mark,
                    }],
                ));
            }
            "part_view_full" => {
                self.active_tab_mut().focused_part_idx = None;
                self.bump_doc_revision(window);
                self.refresh_app_menus(cx);
                cx.notify();
                return;
            }
            "part_view_next" => {
                let count = self.active_tab().document.parts.len();
                let next = match self.active_tab().focused_part_idx {
                    None if count > 0 => Some(0),
                    Some(i) if i + 1 < count => Some(i + 1),
                    _ => None,
                };
                self.active_tab_mut().focused_part_idx = next;
                self.bump_doc_revision(window);
                self.refresh_app_menus(cx);
                cx.notify();
                return;
            }
            "view_staff" | "view_jianpu" | "view_dual" => {
                self.notation_view = match cmd_id {
                    "view_jianpu" => tacet_engraving::NotationViewMode::Jianpu,
                    "view_dual" => tacet_engraving::NotationViewMode::Dual,
                    _ => tacet_engraving::NotationViewMode::Staff,
                };
                self.prefs.notation_view = self.notation_view.pref_key().to_owned();
                self.save_prefs();
                self.bump_doc_revision(window);
                self.refresh_app_menus(cx);
                cx.notify();
                return;
            }
            "toggle_page_view" => {
                self.page_view_mode = !self.page_view_mode;
                if self.page_view_mode {
                    self.source_view_mode = false;
                }
                self.clear_system_origins();
                self.refresh_app_menus(cx);
                cx.notify();
                return;
            }
            "toggle_source_view" => {
                self.toggle_source_view(window, cx);
                return;
            }
            "toggle_metronome" => {
                let next = !self.audio.metronome_enabled();
                self.audio.set_metronome(next);
                self.refresh_app_menus(cx);
                cx.notify();
                return;
            }
            "toggle_midi_record" => {
                if self.recorder.is_recording() {
                    let cur_beat = (self.audio.playback_snapshot().current_quarter_beat
                        - self.rec_start_beat)
                        .max(0.25);
                    self.audio.stop();
                    let idx = self.active_tab_idx.min(self.tabs.len().saturating_sub(1));
                    let p_idx = self.tabs[idx].selection.part_idx;
                    let v_idx = self.tabs[idx].selection.voice_idx;
                    let tx_opt = self.recorder.stop_and_build_transaction(
                        cur_beat,
                        &self.tabs[idx].document,
                        p_idx,
                        v_idx,
                    );
                    if let Some(tx) = tx_opt {
                        let tab = &mut self.tabs[idx];
                        if tab.apply_transaction(tx) {
                            self.sync_after_mutation(window);
                            self.sync_active_ribbon_from_ir(window, cx);
                        }
                    }
                } else {
                    let start_m = self.active_tab().selection.measure_idx;
                    self.reset_playback_scroll_state();
                    self.audio.set_metronome(true);
                    self.audio.play_score(&self.active_tab().document, start_m);
                    self.rec_start_beat = self.audio.playback_snapshot().current_quarter_beat;
                    self.recorder.start(start_m, 16);
                }
                self.refresh_app_menus(cx);
                cx.notify();
                return;
            }
            "gm_piano" | "gm_epiano" | "gm_nylon_guitar" | "gm_acoustic_bass" | "gm_violin"
            | "gm_cello" | "gm_trumpet" | "gm_flute" | "gm_synth_pad" => {
                let prog = match cmd_id {
                    "gm_epiano" => 4,
                    "gm_nylon_guitar" => 24,
                    "gm_acoustic_bass" => 32,
                    "gm_violin" => 40,
                    "gm_cello" => 42,
                    "gm_trumpet" => 56,
                    "gm_flute" => 73,
                    "gm_synth_pad" => 89,
                    _ => 0,
                };
                let tab = self.active_tab_mut();
                let part_idx = tab.selection.part_idx;
                let existing_ch = tab
                    .document
                    .parts
                    .get(part_idx)
                    .and_then(|p| p.midi_channel);
                mutated = tab.apply_transaction(ScoreTransaction::new(
                    "Set part GM instrument",
                    EditOrigin::CanvasInteraction,
                    vec![ScoreOp::SetPartInstrument {
                        part_idx,
                        midi_channel: existing_ch,
                        gm_program: Some(prog),
                    }],
                ));
            }
            "refresh_midi" => {
                let target = self.midi.preferred_port.clone();
                self.midi.refresh_and_connect(target.as_deref());
                self.midi_out_ports = tacet_audio::AudioEngine::list_midi_output_ports();
                self.refresh_app_menus(cx);
                cx.notify();
                return;
            }
            "synth_builtin" => {
                self.use_builtin_piano(cx);
                window.focus(&self.canvas_focus, cx);
                return;
            }
            "synth_cycle" => {
                self.cycle_synthesizer(window, cx);
                window.focus(&self.canvas_focus, cx);
                return;
            }
            "synth_load_file" => {
                self.load_synth_file_dialog(window, cx);
                return;
            }
            "synth_reload" => {
                self.synth_adapters = tacet_synth_protocol::discover_adapters();
                self.refresh_app_menus(cx);
                cx.notify();
                return;
            }
            "synth_open_dir" => {
                self.open_synth_adapters_dir(cx);
                window.focus(&self.canvas_focus, cx);
                return;
            }
            "toggle_concert_pitch" => {
                self.concert_pitch_mode = !self.concert_pitch_mode;
                self.refresh_app_menus(cx);
                window.focus(&self.canvas_focus, cx);
                cx.notify();
                return;
            }
            "part_trans_c" | "part_trans_bb" | "part_trans_eb" | "part_trans_f"
            | "part_trans_a" => {
                let semitones: i8 = match cmd_id {
                    "part_trans_bb" => -2,
                    "part_trans_eb" => -9,
                    "part_trans_f" => -7,
                    "part_trans_a" => -3,
                    _ => 0,
                };
                let tab = self.active_tab_mut();
                let part_idx = tab.selection.part_idx;
                mutated = tab.apply_transaction(ScoreTransaction::new(
                    "Set transposing instrument",
                    EditOrigin::CanvasInteraction,
                    vec![ScoreOp::SetPartTransposition {
                        part_idx,
                        semitones,
                        retranspose_written_notes: true,
                    }],
                ));
            }
            "dyn_ppp" | "dyn_fff" | "dyn_sfz" | "dyn_fp" => {
                let mark = match cmd_id {
                    "dyn_ppp" => tacet_ir::DynamicMark::PPP,
                    "dyn_fff" => tacet_ir::DynamicMark::FFF,
                    "dyn_sfz" => tacet_ir::DynamicMark::SFZ,
                    _ => tacet_ir::DynamicMark::FP,
                };
                if let Some(ev_id) = self.active_selected_event_id() {
                    let tab = self.active_tab_mut();
                    if let Some(m_id) = tab
                        .document
                        .parts
                        .get(tab.selection.part_idx)
                        .and_then(|p| p.measures.get(tab.selection.measure_idx))
                        .map(|m| m.id)
                    {
                        mutated = tab.apply_transaction(ScoreTransaction::new(
                            "Set dynamic",
                            EditOrigin::CanvasInteraction,
                            vec![ScoreOp::SetDynamic {
                                measure: m_id,
                                event: ev_id,
                                dynamic: Some(mark),
                            }],
                        ));
                    }
                }
            }
            _ => {}
        }

        if mutated {
            self.sync_after_mutation(window);
            self.sync_active_ribbon_from_ir(window, cx);
        }
        window.focus(&self.canvas_focus, cx);
        cx.notify();
    }

    pub(crate) fn filtered_palette_entries(&self, query: &str) -> Vec<PaletteEntry> {
        let mut entries: Vec<PaletteEntry> = filter_palette_commands(query, self.locale)
            .into_iter()
            .map(PaletteEntry::Static)
            .collect();
        let q = query.trim().to_lowercase();
        for (spec, label) in self.collect_selectable_synths() {
            let hay = format!(
                "{} {} synth synthesizer audio tsp 音源 音色",
                label.to_lowercase(),
                spec.adapter_id.to_lowercase()
            );
            if q.is_empty() || q.split_whitespace().all(|tok| hay.contains(tok)) {
                entries.push(PaletteEntry::DynamicSynth { spec, label });
            }
        }
        entries
    }

    pub(crate) fn execute_palette_entry(
        &mut self,
        entry: PaletteEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match entry {
            PaletteEntry::Static(cmd) => self.execute_palette_command(cmd.id, window, cx),
            PaletteEntry::DynamicSynth { spec, label } => {
                self.palette_open = false;
                self.activate_external_synth_async(spec, label, window, cx);
                window.focus(&self.canvas_focus, cx);
                cx.notify();
            }
        }
    }

    pub(super) fn render_command_palette(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.theme.palette();
        let b = bundle(self.locale);
        let query = self.palette_input.read(cx).content.to_string();
        let matches = self.filtered_palette_entries(&query);
        let sel = self
            .palette_selected_idx
            .min(matches.len().saturating_sub(1));

        let rows: Vec<_> = matches
            .into_iter()
            .take(12)
            .enumerate()
            .map(|(idx, entry)| {
                let active = idx == sel;
                let (label, shortcut, is_active_synth) = match &entry {
                    PaletteEntry::Static(cmd) => (
                        b.palette_label(cmd.id).unwrap_or(cmd.label).to_owned(),
                        cmd.shortcut,
                        false,
                    ),
                    PaletteEntry::DynamicSynth { spec, label } => {
                        let is_cur = self.active_external_synth.as_ref().is_some_and(|cur| {
                            cur.adapter_id == spec.adapter_id && cur.target == spec.target
                        });
                        (
                            format!("🎹 {label}"),
                            if is_cur { "●" } else { "TSP" },
                            is_cur,
                        )
                    }
                };
                div()
                    .id(("pal-row", idx))
                    .w_full()
                    .px_3()
                    .py_1p5()
                    .rounded_md()
                    .cursor_pointer()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .bg(if active {
                        palette.accent.opacity(0.14)
                    } else {
                        gpui::transparent_black()
                    })
                    .hover(|s| s.bg(palette.accent.opacity(0.10)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.execute_palette_entry(entry.clone(), window, cx);
                        }),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(if active || is_active_synth {
                                palette.accent
                            } else {
                                palette.text_primary
                            })
                            .child(label),
                    )
                    .when(!shortcut.is_empty(), |el| {
                        el.child(
                            div()
                                .font_family("Menlo")
                                .text_xs()
                                .text_color(palette.text_muted)
                                .child(shortcut),
                        )
                    })
            })
            .collect();

        div()
            .id("command-palette-backdrop")
            .absolute()
            .inset_0()
            .bg(gpui::hsla(0.0, 0.0, 0.0, 0.25))
            .flex()
            .flex_col()
            .items_center()
            .pt(px(92.0))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.close_command_palette(window, cx);
                }),
            )
            .child(
                div()
                    .id("command-palette-card")
                    .w(px(520.0))
                    .max_w_full()
                    .rounded_xl()
                    .bg(palette.chrome_bg)
                    .border_1()
                    .border_color(palette.border)
                    .shadow_lg()
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_, _, _, cx| {
                            cx.stop_propagation();
                        }),
                    )
                    .child(self.palette_input.clone())
                    .child(
                        div()
                            .w_full()
                            .max_h(px(340.0))
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .children(rows),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_palette_command_is_localized_in_all_six_locales() {
        for &loc in Locale::ALL {
            let b = bundle(loc);
            for cmd in PALETTE_COMMANDS {
                let lbl = b.palette_label(cmd.id).unwrap_or_else(|| {
                    panic!(
                        "missing palette translation for '{}' in {}",
                        cmd.id,
                        loc.code()
                    )
                });
                assert!(
                    !lbl.trim().is_empty(),
                    "empty palette translation for '{}' in {}",
                    cmd.id,
                    loc.code()
                );
            }
        }
        // Verify bilingual search works in Chinese and English keywords alike.
        let zh_hits = filter_palette_commands("颤音", Locale::ZhCn);
        assert!(zh_hits.iter().any(|c| c.id == "orn_trill"));
        let en_kw_hits = filter_palette_commands("trill", Locale::ZhCn);
        assert!(en_kw_hits.iter().any(|c| c.id == "orn_trill"));
    }
}
