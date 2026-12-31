use std::path::PathBuf;

use gpui::{div, prelude::*, px, Context, Window};
use num_rational::Ratio;
use tacet_i18n::{bundle, Locale};
use tacet_ir::{
    Clef, EditOrigin, GraceNote, KeySignature, NavigationMark, OrnamentSet, Pitch, ScoreOp,
    ScoreTransaction, SpannerKind, TimeSignature,
};

use tacet_ui::{
    ui_icon, ChromeMetrics, DotTone, IconSize, KbdBadge, ListItem, ModalCard, RowDensity,
    SearchHeader, SpacingTokens, StatusDot, StyledTypographyExt, UiIcon, UiTheme,
};

use crate::studio::tabs_ui::OpenTabMode;
use crate::tab::compute_disambiguated_tab_titles;

use super::TacetStudio;

/// Default search mode when opening the unified Quick Open / Command Palette overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaletteMode {
    /// `⌘P` — bare query searches Open Tabs (MRU), Workspace Folder files, and Recent Files.
    Files,
    /// `⌘K` / `⇧⌘P` / `/` — bare query searches Score & Workbench commands.
    Commands,
}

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
        id: "mid_clef_percussion",
        label: "Set Clef Change: Percussion / Drum Kit (Current Measure)",
        keywords: "clef percussion drum kit rhythm unpitched 打击乐 爵士鼓 架子鼓",
        shortcut: "",
    },
    PaletteCommand {
        id: "mid_clef_tab",
        label: "Set Clef Change: 6-String Guitar TAB (Current Measure)",
        keywords: "clef tab tablature guitar 6-string fret 六线谱 吉他",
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
        id: "view_staff_tab",
        label: "Notation View: Synchronized Staff + Guitar TAB Dual",
        keywords: "view dual staff tab guitar tablature synchronized 六线谱 吉他",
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
        keywords: "instrument gm midi program guitar nylon 尼龙 吉他",
        shortcut: "",
    },
    PaletteCommand {
        id: "gm_steel_guitar",
        label: "Instrument (Active Part): Acoustic Guitar Steel (GM 25)",
        keywords: "instrument gm midi program guitar steel acoustic folk 钢弦 木吉他",
        shortcut: "",
    },
    PaletteCommand {
        id: "gm_clean_electric",
        label: "Instrument (Active Part): Electric Guitar Clean (GM 27)",
        keywords: "instrument gm midi program electric guitar clean jazz 清音 电吉他",
        shortcut: "",
    },
    PaletteCommand {
        id: "gm_overdrive_guitar",
        label: "Instrument (Active Part): Overdriven Electric Guitar (GM 29)",
        keywords:
            "instrument gm midi program electric guitar overdrive rock distortion 过载 失真 电吉他",
        shortcut: "",
    },
    PaletteCommand {
        id: "gm_acoustic_bass",
        label: "Instrument (Active Part): Acoustic Bass (GM 32)",
        keywords: "instrument gm midi program bass acoustic upright 原声 贝斯",
        shortcut: "",
    },
    PaletteCommand {
        id: "gm_electric_bass",
        label: "Instrument (Active Part): Electric Bass Finger (GM 33)",
        keywords: "instrument gm midi program electric bass finger rock funk 电贝斯 指弹",
        shortcut: "",
    },
    PaletteCommand {
        id: "guitar_tuning_standard",
        label: "Guitar Tuning: 6-String Standard (E A D G B E)",
        keywords: "guitar tuning standard 6-string tab eadgbe 吉他 调弦 标准",
        shortcut: "",
    },
    PaletteCommand {
        id: "guitar_tuning_drop_d",
        label: "Guitar Tuning: 6-String Drop D (D A D G B E)",
        keywords: "guitar tuning drop d dadgbe rock metal tab 吉他 调弦 降D",
        shortcut: "",
    },
    PaletteCommand {
        id: "guitar_tuning_eb",
        label: "Guitar Tuning: 6-String Eb Half-Step Down",
        keywords: "guitar tuning eb flat half step down tab 吉他 调弦 降半音",
        shortcut: "",
    },
    PaletteCommand {
        id: "guitar_tuning_dadgad",
        label: "Guitar Tuning: 6-String DADGAD",
        keywords: "guitar tuning dadgad celtic fingerstyle tab 吉他 调弦 指弹",
        shortcut: "",
    },
    PaletteCommand {
        id: "guitar_tuning_open_g",
        label: "Guitar Tuning: 6-String Open G (D G D G B D)",
        keywords: "guitar tuning open g blues slide tab 吉他 调弦 开放",
        shortcut: "",
    },
    PaletteCommand {
        id: "guitar_tuning_7str",
        label: "Guitar Tuning: 7-String Standard (B E A D G B E)",
        keywords: "guitar tuning 7-string seven metal tab 7弦 吉他 调弦",
        shortcut: "",
    },
    PaletteCommand {
        id: "guitar_tuning_bass4",
        label: "Bass Tuning: 4-String Standard Electric Bass (E A D G)",
        keywords: "bass tuning 4-string eadg tab 4弦 贝斯 调弦",
        shortcut: "",
    },
    PaletteCommand {
        id: "guitar_tuning_bass5",
        label: "Bass Tuning: 5-String Standard Electric Bass (B E A D G)",
        keywords: "bass tuning 5-string beadg tab 5弦 贝斯 调弦",
        shortcut: "",
    },
    PaletteCommand {
        id: "guitar_tuning_ukulele",
        label: "Ukulele Tuning: 4-String Standard (G C E A)",
        keywords: "ukulele tuning 4-string gcea tab 尤克里里 调弦",
        shortcut: "",
    },
    PaletteCommand {
        id: "guitar_capo_0",
        label: "Guitar Capo: Remove Capo (0)",
        keywords: "guitar capo 0 off clear remove 变调夹 移除",
        shortcut: "",
    },
    PaletteCommand {
        id: "guitar_capo_2",
        label: "Guitar Capo: Fret 2 (Capo II)",
        keywords: "guitar capo 2 ii fret 变调夹 2品",
        shortcut: "",
    },
    PaletteCommand {
        id: "guitar_capo_3",
        label: "Guitar Capo: Fret 3 (Capo III)",
        keywords: "guitar capo 3 iii fret 变调夹 3品",
        shortcut: "",
    },
    PaletteCommand {
        id: "guitar_capo_4",
        label: "Guitar Capo: Fret 4 (Capo IV)",
        keywords: "guitar capo 4 iv fret 变调夹 4品",
        shortcut: "",
    },
    PaletteCommand {
        id: "guitar_capo_5",
        label: "Guitar Capo: Fret 5 (Capo V)",
        keywords: "guitar capo 5 v fret 变调夹 5品",
        shortcut: "",
    },
    PaletteCommand {
        id: "guitar_capo_up",
        label: "Guitar Capo: Move Up +1 Fret",
        keywords: "guitar capo up plus next fret 变调夹 升品",
        shortcut: "",
    },
    PaletteCommand {
        id: "guitar_capo_down",
        label: "Guitar Capo: Move Down -1 Fret",
        keywords: "guitar capo down minus prev fret 变调夹 降品",
        shortcut: "",
    },
    PaletteCommand {
        id: "guitar_toggle_chord_diagrams",
        label: "Toggle Guitar Chord Fretboard Diagrams (Auto-Fill)",
        keywords: "guitar chord diagram fretboard box grid auto 吉他 和弦 指型图 六线谱",
        shortcut: "⌃⌥F",
    },
    PaletteCommand {
        id: "mixer_toggle_solo",
        label: "Mixer: Toggle Active Part Solo (S)",
        keywords: "mixer solo track part practice audio 混音器 独奏 声部",
        shortcut: "⌃⌥S",
    },
    PaletteCommand {
        id: "mixer_toggle_mute",
        label: "Mixer: Toggle Active Part Mute (M)",
        keywords: "mixer mute silent track part practice audio 混音器 静音 声部",
        shortcut: "⌃⌥U",
    },
    PaletteCommand {
        id: "mixer_reset_all",
        label: "Mixer: Clear All Mute & Solo",
        keywords: "mixer clear reset unmute unsolo all parts 混音器 清除 静音 独奏",
        shortcut: "⌃⌥⇧U",
    },
    PaletteCommand {
        id: "mixer_vol_up",
        label: "Mixer: Increase Active Part Volume (+15%)",
        keywords: "mixer volume louder up gain part 混音器 音量 增大",
        shortcut: "",
    },
    PaletteCommand {
        id: "mixer_vol_down",
        label: "Mixer: Decrease Active Part Volume (-15%)",
        keywords: "mixer volume quieter down gain part 混音器 音量 减小",
        shortcut: "",
    },
    PaletteCommand {
        id: "mixer_pan_left",
        label: "Mixer: Pan Active Part Left (L)",
        keywords: "mixer pan stereo left l part 混音器 声像 左",
        shortcut: "",
    },
    PaletteCommand {
        id: "mixer_pan_center",
        label: "Mixer: Center Active Part Pan (C)",
        keywords: "mixer pan stereo center c part 混音器 声像 居中",
        shortcut: "",
    },
    PaletteCommand {
        id: "mixer_pan_right",
        label: "Mixer: Pan Active Part Right (R)",
        keywords: "mixer pan stereo right r part 混音器 声像 右",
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
    WorkbenchCmd {
        id: &'static str,
        label: String,
        shortcut: &'static str,
    },
    DynamicSynth {
        spec: tacet_audio::ExternalSynthSpec,
        label: String,
    },
    SwitchTab {
        tab_id: u64,
        title: String,
        subtitle: String,
        is_dirty: bool,
        is_pinned: bool,
    },
    OpenFile {
        path: PathBuf,
        title: String,
        subtitle: String,
        badge: String,
    },
    GoToMeasure {
        measure_idx: usize,
        label: String,
        subtitle: String,
    },
    GoToSymbol {
        part_idx: Option<usize>,
        measure_idx: usize,
        label: String,
        badge: String,
    },
}

fn fuzzy_match_score(haystack: &str, query: &str) -> Option<i32> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Some(0);
    }
    let hay = haystack.to_lowercase();
    if hay.starts_with(&q) {
        return Some(300 - hay.len() as i32);
    }
    if hay.contains(&q) {
        return Some(200 - hay.len() as i32);
    }
    if q.split_whitespace().all(|tok| hay.contains(tok)) {
        return Some(150 - hay.len() as i32);
    }
    // Subsequence match for compact initials like "dd" -> "dearest-drop".
    let mut hi = hay.chars();
    let mut gaps = 0i32;
    for qc in q.chars().filter(|c| !c.is_whitespace()) {
        let mut found = false;
        for hc in hi.by_ref() {
            if hc == qc {
                found = true;
                break;
            }
            gaps += 1;
        }
        if !found {
            return None;
        }
    }
    Some(80 - gaps.min(75))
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
        self.open_quick_open("", PaletteMode::Commands, window, cx);
    }

    pub(crate) fn open_quick_open(
        &mut self,
        initial_text: &str,
        mode: PaletteMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.palette_open = true;
        self.palette_mode = mode;
        self.palette_selected_idx = 0;
        self.tab_context_menu = None;
        self.tab_overflow_open = None;
        self.breadcrumb_popover = None;
        let theme = self.theme;
        let placeholder = match mode {
            PaletteMode::Files => bundle(self.locale).workbench.quick_open_placeholder.clone(),
            PaletteMode::Commands => bundle(self.locale).actions.command_palette.clone(),
        };
        let mut focus_fh = None;
        let cursor = initial_text.len();
        self.palette_input.update(cx, |inp, cx| {
            inp.theme = theme;
            inp.monospace = false;
            inp.pipe_advances_measure = false;
            inp.set_placeholder(placeholder, cx);
            inp.set_text_and_cursor(initial_text.to_owned(), cursor, window, cx);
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

    fn record_recent_palette_cmd(&mut self, cmd_id: &str) {
        self.recent_palette_cmd_ids.retain(|id| id != cmd_id);
        self.recent_palette_cmd_ids.insert(0, cmd_id.to_owned());
        self.recent_palette_cmd_ids.truncate(8);
    }

    pub(crate) fn execute_palette_command(
        &mut self,
        cmd_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.palette_open = false;
        self.record_recent_palette_cmd(cmd_id);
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
            "mid_clef_treble"
            | "mid_clef_bass"
            | "mid_clef_alto"
            | "mid_clef_percussion"
            | "mid_clef_tab" => {
                let clef = match cmd_id {
                    "mid_clef_treble" => Clef::Treble,
                    "mid_clef_bass" => Clef::Bass,
                    "mid_clef_percussion" => Clef::Percussion,
                    "mid_clef_tab" => Clef::Tab,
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
            "view_staff" | "view_jianpu" | "view_dual" | "view_staff_tab" => {
                self.notation_view = match cmd_id {
                    "view_jianpu" => tacet_engraving::NotationViewMode::Jianpu,
                    "view_dual" => tacet_engraving::NotationViewMode::Dual,
                    "view_staff_tab" => tacet_engraving::NotationViewMode::StaffTab,
                    _ => tacet_engraving::NotationViewMode::Staff,
                };
                self.prefs.notation_view = self.notation_view.pref_key().to_owned();
                self.save_active_tab_view_state();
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
            "gm_piano"
            | "gm_epiano"
            | "gm_nylon_guitar"
            | "gm_steel_guitar"
            | "gm_clean_electric"
            | "gm_overdrive_guitar"
            | "gm_acoustic_bass"
            | "gm_electric_bass"
            | "gm_violin"
            | "gm_cello"
            | "gm_trumpet"
            | "gm_flute"
            | "gm_synth_pad" => {
                let prog = match cmd_id {
                    "gm_epiano" => 4,
                    "gm_nylon_guitar" => 24,
                    "gm_steel_guitar" => 25,
                    "gm_clean_electric" => 27,
                    "gm_overdrive_guitar" => 29,
                    "gm_acoustic_bass" => 32,
                    "gm_electric_bass" => 33,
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
                if mutated {
                    self.hot_swap_active_playback();
                }
            }
            "guitar_tuning_standard" => {
                self.apply_guitar_tuning_preset(vec![64, 59, 55, 50, 45, 40], false, window, cx);
                window.focus(&self.canvas_focus, cx);
                return;
            }
            "guitar_tuning_drop_d" => {
                self.apply_guitar_tuning_preset(vec![64, 59, 55, 50, 45, 38], false, window, cx);
                window.focus(&self.canvas_focus, cx);
                return;
            }
            "guitar_tuning_eb" => {
                self.apply_guitar_tuning_preset(vec![63, 58, 54, 49, 44, 39], false, window, cx);
                window.focus(&self.canvas_focus, cx);
                return;
            }
            "guitar_tuning_dadgad" => {
                self.apply_guitar_tuning_preset(vec![62, 57, 55, 50, 45, 38], false, window, cx);
                window.focus(&self.canvas_focus, cx);
                return;
            }
            "guitar_tuning_open_g" => {
                self.apply_guitar_tuning_preset(vec![62, 59, 55, 50, 43, 38], false, window, cx);
                window.focus(&self.canvas_focus, cx);
                return;
            }
            "guitar_tuning_7str" => {
                self.apply_guitar_tuning_preset(
                    vec![64, 59, 55, 50, 45, 40, 35],
                    false,
                    window,
                    cx,
                );
                window.focus(&self.canvas_focus, cx);
                return;
            }
            "guitar_tuning_bass4" => {
                self.apply_guitar_tuning_preset(vec![43, 38, 33, 28], true, window, cx);
                window.focus(&self.canvas_focus, cx);
                return;
            }
            "guitar_tuning_bass5" => {
                self.apply_guitar_tuning_preset(vec![43, 38, 33, 28, 23], true, window, cx);
                window.focus(&self.canvas_focus, cx);
                return;
            }
            "guitar_tuning_ukulele" => {
                self.apply_guitar_tuning_preset(vec![69, 64, 60, 67], false, window, cx);
                window.focus(&self.canvas_focus, cx);
                return;
            }
            "guitar_capo_0" => {
                self.set_active_part_capo(0, window, cx);
                window.focus(&self.canvas_focus, cx);
                return;
            }
            "guitar_capo_2" => {
                self.set_active_part_capo(2, window, cx);
                window.focus(&self.canvas_focus, cx);
                return;
            }
            "guitar_capo_3" => {
                self.set_active_part_capo(3, window, cx);
                window.focus(&self.canvas_focus, cx);
                return;
            }
            "guitar_capo_4" => {
                self.set_active_part_capo(4, window, cx);
                window.focus(&self.canvas_focus, cx);
                return;
            }
            "guitar_capo_5" => {
                self.set_active_part_capo(5, window, cx);
                window.focus(&self.canvas_focus, cx);
                return;
            }
            "guitar_capo_up" => {
                self.step_active_part_capo(1, window, cx);
                window.focus(&self.canvas_focus, cx);
                return;
            }
            "guitar_capo_down" => {
                self.step_active_part_capo(-1, window, cx);
                window.focus(&self.canvas_focus, cx);
                return;
            }
            "guitar_toggle_chord_diagrams" => {
                self.toggle_active_part_chord_diagrams(window, cx);
                window.focus(&self.canvas_focus, cx);
                return;
            }
            "mixer_toggle_solo" => {
                self.toggle_active_part_solo(window, cx);
                window.focus(&self.canvas_focus, cx);
                return;
            }
            "mixer_toggle_mute" => {
                self.toggle_active_part_mute(window, cx);
                window.focus(&self.canvas_focus, cx);
                return;
            }
            "mixer_reset_all" => {
                self.clear_all_parts_mute_solo(window, cx);
                window.focus(&self.canvas_focus, cx);
                return;
            }
            "mixer_vol_up" => {
                self.step_active_part_volume(15, window, cx);
                window.focus(&self.canvas_focus, cx);
                return;
            }
            "mixer_vol_down" => {
                self.step_active_part_volume(-15, window, cx);
                window.focus(&self.canvas_focus, cx);
                return;
            }
            "mixer_pan_left" => {
                self.set_active_part_pan(24, window, cx);
                window.focus(&self.canvas_focus, cx);
                return;
            }
            "mixer_pan_center" => {
                self.set_active_part_pan(64, window, cx);
                window.focus(&self.canvas_focus, cx);
                return;
            }
            "mixer_pan_right" => {
                self.set_active_part_pan(104, window, cx);
                window.focus(&self.canvas_focus, cx);
                return;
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

    fn workbench_palette_commands(
        &self,
    ) -> Vec<(&'static str, String, &'static str, &'static str)> {
        let b = bundle(self.locale);
        let wb = &b.workbench;
        vec![
            (
                "wb_quick_open",
                wb.quick_open_action.clone(),
                "quick open file tab switcher 快速打开 文件 标签",
                "⌘P",
            ),
            (
                "wb_goto_measure",
                wb.go_to_measure_action.clone(),
                "go to measure bar jump 跳转 小节",
                "⌘G",
            ),
            (
                "wb_goto_symbol",
                wb.go_to_symbol_action.clone(),
                "go to symbol part rehearsal 跳转 声部 排练记号",
                "⇧⌘O",
            ),
            (
                "wb_find_in_score",
                wb.find_in_score_action.clone(),
                "find search lyrics chord 查找 搜索 歌词 和弦",
                "⌘F",
            ),
            (
                "wb_pin_tab",
                if self.active_tab().is_pinned {
                    wb.unpin_tab.clone()
                } else {
                    wb.pin_tab.clone()
                },
                "pin unpin tab 固定 标签",
                "",
            ),
            (
                "wb_reopen_closed",
                wb.reopen_closed_tab.clone(),
                "reopen closed tab undo close 恢复 已关闭 标签",
                "⇧⌘T",
            ),
            (
                "wb_close_saved",
                wb.close_saved.clone(),
                "close saved clean tabs 关闭 已保存 标签",
                "",
            ),
            (
                "wb_keep_preview",
                wb.keep_preview_open.clone(),
                "keep preview tab open 保持 预览 标签",
                "",
            ),
            (
                "wb_split_right",
                wb.split_right.clone(),
                "split editor right pane horizontal 向右 分屏 左右",
                "⌘\\",
            ),
            (
                "wb_split_down",
                wb.split_down.clone(),
                "split editor down pane vertical 向下 分屏 上下",
                "⇧⌘\\",
            ),
            (
                "wb_close_split",
                wb.close_split_pane.clone(),
                "close unsplit editor pane 关闭 分屏",
                "⌥⌘\\",
            ),
            (
                "wb_focus_next_pane",
                wb.focus_next_pane.clone(),
                "focus switch next split pane 切换 分屏",
                "",
            ),
            (
                "wb_open_folder",
                wb.open_folder.clone(),
                "open folder workspace project directory 打开 文件夹 工作区",
                "⌥⌘O",
            ),
            (
                "wb_close_folder",
                wb.close_folder.clone(),
                "close folder workspace 关闭 文件夹",
                "",
            ),
            (
                "wb_refresh_folder",
                wb.refresh_folder.clone(),
                "refresh workspace folder tree 刷新 目录树",
                "",
            ),
            (
                "wb_export_png",
                b.actions.export_png.clone(),
                "export png image 300 dpi picture 导出 图片 高清",
                "⌥⌘G",
            ),
            (
                "wb_export_gp",
                b.actions.export_gp.clone(),
                "export guitar pro gp gp7 gp8 tab 导出 吉他谱",
                "⌃⌥G",
            ),
            (
                "wb_export_gp5",
                b.actions.export_gp5.clone(),
                "export guitar pro 5 gp5 tab 导出 吉他谱",
                "⌃⌥⇧G",
            ),
            (
                "wb_insert_measure_before",
                b.actions.insert_measure_before.clone(),
                "insert measure before bar 前 插入 小节",
                "⌥⌘M",
            ),
            (
                "wb_insert_measure_after",
                b.actions.insert_measure_after.clone(),
                "insert measure after bar 后 插入 小节",
                "⌥⇧⌘M",
            ),
            (
                "wb_delete_selected_measures",
                b.actions.delete_selected_measures.clone(),
                "delete selected measure range 删除 选中 小节",
                "⌥⌘⌫",
            ),
            (
                "wb_toggle_loop",
                b.actions.toggle_loop_playback.clone(),
                "loop repeat range playback a-b 循环 区间 播放",
                "⌥⌘L",
            ),
            (
                "wb_toggle_count_in",
                b.actions.toggle_count_in.clone(),
                "count in metronome lead bar 预备拍",
                "⌃⌥K",
            ),
            (
                "wb_speed_down",
                b.actions.playback_speed_down.clone(),
                "playback speed slower tempo 放慢 倍速 练习",
                "⌃⌥[",
            ),
            (
                "wb_speed_up",
                b.actions.playback_speed_up.clone(),
                "playback speed faster tempo 加快 倍速 练习",
                "⌃⌥]",
            ),
            (
                "wb_speed_reset",
                b.actions.playback_speed_reset.clone(),
                "playback speed reset 100% 重置 倍速",
                "⌃⌥0",
            ),
        ]
    }

    fn execute_workbench_command(
        &mut self,
        cmd_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.palette_open = false;
        self.record_recent_palette_cmd(cmd_id);
        match cmd_id {
            "wb_quick_open" => self.open_quick_open("", PaletteMode::Files, window, cx),
            "wb_goto_measure" => self.open_quick_open(":", PaletteMode::Files, window, cx),
            "wb_goto_symbol" => self.open_quick_open("@", PaletteMode::Files, window, cx),
            "wb_find_in_score" => self.open_find_in_score(window, cx),
            "wb_pin_tab" => {
                let id = self.active_tab().id;
                self.toggle_pin_tab(id, window, cx);
                self.refresh_app_menus(cx);
            }
            "wb_reopen_closed" => {
                self.reopen_closed_tab(window, cx);
            }
            "wb_close_saved" => {
                let pane = self.active_tab().pane_idx;
                self.close_saved_tabs(pane, window, cx);
            }
            "wb_keep_preview" => {
                let id = self.active_tab().id;
                self.keep_preview_tab_open(id, cx);
            }
            "wb_split_right" => {
                self.split_editor(super::SplitDirection::Horizontal, None, window, cx);
            }
            "wb_split_down" => {
                self.split_editor(super::SplitDirection::Vertical, None, window, cx);
            }
            "wb_close_split" => {
                self.close_split_pane(window, cx);
            }
            "wb_focus_next_pane" => {
                let next_pane = if self.focused_pane == 0 { 1 } else { 0 };
                self.focus_pane(next_pane, window, cx);
            }
            "wb_open_folder" => {
                self.open_folder_dialog(window, cx);
            }
            "wb_close_folder" => {
                self.close_workspace_folder(cx);
            }
            "wb_refresh_folder" => {
                self.refresh_workspace_folder(cx);
            }
            "wb_export_png" => {
                self.export_png_dialog(window, cx);
            }
            "wb_export_gp" => {
                self.export_binary_dialog(
                    "gp",
                    "Guitar Pro",
                    |doc, _, _, _| Ok(tacet_format::export_gp(doc)?),
                    window,
                    cx,
                );
            }
            "wb_export_gp5" => {
                self.export_binary_dialog(
                    "gp5",
                    "Guitar Pro 5",
                    |doc, _, _, _| Ok(tacet_format::export_gp5(doc)),
                    window,
                    cx,
                );
            }
            "wb_insert_measure_before" => {
                self.insert_measure_before(window, cx);
            }
            "wb_insert_measure_after" => {
                self.insert_measure_after(window, cx);
            }
            "wb_delete_selected_measures" => {
                self.delete_selected_measures(window, cx);
            }
            "wb_toggle_loop" => {
                self.toggle_loop_playback(window, cx);
            }
            "wb_toggle_count_in" => {
                self.toggle_count_in(cx);
            }
            "wb_speed_down" => {
                self.step_playback_speed(-1, cx);
            }
            "wb_speed_up" => {
                self.step_playback_speed(1, cx);
            }
            "wb_speed_reset" => {
                self.reset_playback_speed(cx);
            }
            _ => {}
        }
    }

    pub(crate) fn filtered_palette_entries(&self, raw_query: &str) -> Vec<PaletteEntry> {
        let trimmed = raw_query.trim_start();
        let b = bundle(self.locale);

        // 1. `:` prefix -> Go to Measure
        if let Some(rest) = trimmed.strip_prefix(':') {
            let tab = self.active_tab();
            let total = tab.document.measure_count().max(1);
            let rest = rest.trim();
            if let Some(bar_str) = rest.split(['.', ':']).next().filter(|s| !s.is_empty()) {
                if let Ok(bar_num) = bar_str.parse::<usize>() {
                    let clamped = bar_num.clamp(1, total);
                    let m_idx = clamped - 1;
                    let rehearsal = tab
                        .document
                        .parts
                        .first()
                        .and_then(|p| p.measures.get(m_idx))
                        .and_then(|m| m.rehearsal_mark.as_ref())
                        .map(|r| format!("[{r}] · "))
                        .unwrap_or_default();
                    let time = tab.document.effective_time(tab.selection.part_idx, m_idx);
                    return vec![PaletteEntry::GoToMeasure {
                        measure_idx: m_idx,
                        label: b.measure_indicator(clamped, total),
                        subtitle: format!("{rehearsal}{time}"),
                    }];
                }
            }
            // Empty `:` -> quick jump landmarks (M1, current, rehearsals, final bar).
            let mut entries = Vec::new();
            let mut seen_bars = std::collections::HashSet::new();
            let mut push_bar = |m_idx: usize, extra: String| {
                if m_idx < total && seen_bars.insert(m_idx) {
                    entries.push(PaletteEntry::GoToMeasure {
                        measure_idx: m_idx,
                        label: b.measure_indicator(m_idx + 1, total),
                        subtitle: extra,
                    });
                }
            };
            if let Some(p0) = tab.document.parts.first() {
                for (m_idx, m) in p0.measures.iter().enumerate() {
                    if let Some(ref r) = m.rehearsal_mark {
                        push_bar(m_idx, format!("[{r}]"));
                    }
                }
            }
            push_bar(0, b.workbench.go_to_measure_hint.clone());
            push_bar(tab.selection.measure_idx, b.workbench.badge_measure.clone());
            if total > 1 {
                push_bar(total - 1, format!("M{total}"));
            }
            return entries;
        }

        // 2. `@` prefix -> Go to Symbol (Parts, Rehearsals, Navigation Marks, Meter/Clef changes)
        if let Some(rest) = trimmed.strip_prefix('@') {
            let tab = self.active_tab();
            let q = rest.trim();
            let mut scored: Vec<(i32, PaletteEntry)> = Vec::new();
            for (p_idx, part) in tab.document.parts.iter().enumerate() {
                let label = format!("P{} · {}", p_idx + 1, part.name);
                if let Some(sc) = fuzzy_match_score(&label, q) {
                    scored.push((
                        sc + 20,
                        PaletteEntry::GoToSymbol {
                            part_idx: Some(p_idx),
                            measure_idx: tab.selection.measure_idx,
                            label,
                            badge: b.workbench.badge_part.clone(),
                        },
                    ));
                }
            }
            if let Some(p0) = tab.document.parts.first() {
                for (m_idx, m) in p0.measures.iter().enumerate() {
                    if let Some(ref r) = m.rehearsal_mark {
                        let label = format!("[{r}] · M{}", m.number);
                        if let Some(sc) = fuzzy_match_score(&label, q) {
                            scored.push((
                                sc + 30,
                                PaletteEntry::GoToSymbol {
                                    part_idx: None,
                                    measure_idx: m_idx,
                                    label,
                                    badge: b.workbench.badge_rehearsal.clone(),
                                },
                            ));
                        }
                    }
                    for &nav in &m.navigation {
                        let label = format!("{} · M{}", nav.display_label(), m.number);
                        if let Some(sc) = fuzzy_match_score(&label, q) {
                            scored.push((
                                sc + 15,
                                PaletteEntry::GoToSymbol {
                                    part_idx: None,
                                    measure_idx: m_idx,
                                    label,
                                    badge: b.workbench.badge_rehearsal.clone(),
                                },
                            ));
                        }
                    }
                    if let Some(attr) = m.attributes_change {
                        if let Some(ts) = attr.time {
                            let label = format!("{ts} · M{}", m.number);
                            if let Some(sc) = fuzzy_match_score(&label, q) {
                                scored.push((
                                    sc,
                                    PaletteEntry::GoToSymbol {
                                        part_idx: None,
                                        measure_idx: m_idx,
                                        label,
                                        badge: b.workbench.badge_measure.clone(),
                                    },
                                ));
                            }
                        }
                    }
                }
            }
            scored.sort_by_key(|a| std::cmp::Reverse(a.0));
            return scored.into_iter().map(|(_, e)| e).collect();
        }

        // 3. `>` prefix OR `PaletteMode::Commands` -> Commands + Workbench + External Synths
        let explicit_cmd_query = trimmed.strip_prefix('>');
        if explicit_cmd_query.is_some() || self.palette_mode == PaletteMode::Commands {
            let cmd_q = explicit_cmd_query.unwrap_or(trimmed).trim();
            let q_low = cmd_q.to_lowercase();
            let mut entries: Vec<PaletteEntry> = Vec::new();

            // Workbench commands first when matching.
            for (id, label, kw, shortcut) in self.workbench_palette_commands() {
                let hay = format!("{} {kw}", label.to_lowercase());
                if q_low.is_empty() || q_low.split_whitespace().all(|tok| hay.contains(tok)) {
                    entries.push(PaletteEntry::WorkbenchCmd {
                        id,
                        label,
                        shortcut,
                    });
                }
            }

            let static_cmds = filter_palette_commands(cmd_q, self.locale);
            for cmd in static_cmds {
                entries.push(PaletteEntry::Static(cmd));
            }
            for (spec, label) in self.collect_selectable_synths() {
                let hay = format!(
                    "{} {} synth synthesizer audio tsp 音源 音色",
                    label.to_lowercase(),
                    spec.adapter_id.to_lowercase()
                );
                if q_low.is_empty() || q_low.split_whitespace().all(|tok| hay.contains(tok)) {
                    entries.push(PaletteEntry::DynamicSynth { spec, label });
                }
            }

            // Bubble recently used commands to the top when query is empty.
            if q_low.is_empty() && !self.recent_palette_cmd_ids.is_empty() {
                entries.sort_by_key(|entry| {
                    let id = match entry {
                        PaletteEntry::Static(c) => Some(c.id),
                        PaletteEntry::WorkbenchCmd { id, .. } => Some(*id),
                        _ => None,
                    };
                    id.and_then(|cid| self.recent_palette_cmd_ids.iter().position(|r| r == cid))
                        .unwrap_or(usize::MAX)
                });
            }
            return entries;
        }

        // 4. `PaletteMode::Files` (`⌘P`) -> Open Tabs (MRU order) + Workspace Files + Recent Files
        let titles = compute_disambiguated_tab_titles(&self.tabs, self.locale);
        let mut open_paths: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();
        let mut scored: Vec<(i32, PaletteEntry)> = Vec::new();

        // Build MRU-ordered list of open tab indices.
        let mut ordered_indices: Vec<usize> = Vec::with_capacity(self.tabs.len());
        for &mru_id in &self.mru_tab_ids {
            if let Some(i) = self.tabs.iter().position(|t| t.id == mru_id) {
                ordered_indices.push(i);
            }
        }
        for i in 0..self.tabs.len() {
            if !ordered_indices.contains(&i) {
                ordered_indices.push(i);
            }
        }

        for (rank, idx) in ordered_indices.into_iter().enumerate() {
            let tab = &self.tabs[idx];
            if let Some(ref p) = tab.file_path {
                open_paths.insert(std::fs::canonicalize(p).unwrap_or_else(|_| p.clone()));
            }
            let title = titles[idx].clone();
            let subtitle = tab
                .file_path
                .as_ref()
                .and_then(|p| p.parent())
                .map(|d| d.to_string_lossy().into_owned())
                .unwrap_or_else(|| tab.document.meta.title.clone());
            let hay = format!("{title} {subtitle} {}", tab.document.meta.title);
            if let Some(sc) = fuzzy_match_score(&hay, trimmed) {
                scored.push((
                    sc + 500 - (rank as i32 * 4),
                    PaletteEntry::SwitchTab {
                        tab_id: tab.id,
                        title,
                        subtitle,
                        is_dirty: tab.is_dirty(),
                        is_pinned: tab.is_pinned,
                    },
                ));
            }
        }

        // Workspace folder files (indexed in Phase 4)
        for path in &self.workspace_files {
            let canon = std::fs::canonicalize(path).unwrap_or_else(|_| path.clone());
            if open_paths.contains(&canon) {
                continue;
            }
            let title = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("score.tacet")
                .to_owned();
            let subtitle = path
                .parent()
                .and_then(|d| d.file_name())
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_owned();
            let hay = format!("{title} {}", path.to_string_lossy());
            if let Some(sc) = fuzzy_match_score(&hay, trimmed) {
                open_paths.insert(canon);
                scored.push((
                    sc + 250,
                    PaletteEntry::OpenFile {
                        path: path.clone(),
                        title,
                        subtitle,
                        badge: b.workbench.badge_workspace_file.clone(),
                    },
                ));
            }
        }

        // Recent files from preferences
        for path in &self.prefs.recent_files {
            if !path.is_file() {
                continue;
            }
            let canon = std::fs::canonicalize(path).unwrap_or_else(|_| path.clone());
            if open_paths.contains(&canon) {
                continue;
            }
            let title = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("score.tacet")
                .to_owned();
            let subtitle = path
                .parent()
                .map(|d| d.to_string_lossy().into_owned())
                .unwrap_or_default();
            let hay = format!("{title} {subtitle}");
            if let Some(sc) = fuzzy_match_score(&hay, trimmed) {
                scored.push((
                    sc + 120,
                    PaletteEntry::OpenFile {
                        path: path.clone(),
                        title,
                        subtitle,
                        badge: b.workbench.badge_recent_file.clone(),
                    },
                ));
            }
        }

        scored.sort_by_key(|a| std::cmp::Reverse(a.0));
        scored.into_iter().map(|(_, e)| e).collect()
    }

    pub(crate) fn execute_palette_entry(
        &mut self,
        entry: PaletteEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match entry {
            PaletteEntry::Static(cmd) => self.execute_palette_command(cmd.id, window, cx),
            PaletteEntry::WorkbenchCmd { id, .. } => self.execute_workbench_command(id, window, cx),
            PaletteEntry::DynamicSynth { spec, label } => {
                self.palette_open = false;
                self.activate_external_synth_async(spec, label, window, cx);
                window.focus(&self.canvas_focus, cx);
                cx.notify();
            }
            PaletteEntry::SwitchTab { tab_id, .. } => {
                self.palette_open = false;
                if let Some(idx) = self.tabs.iter().position(|t| t.id == tab_id) {
                    self.switch_to_tab(idx, window, cx);
                }
                window.focus(&self.canvas_focus, cx);
                cx.notify();
            }
            PaletteEntry::OpenFile { path, .. } => {
                self.palette_open = false;
                if let Err(err) =
                    self.open_path_in_tab_with_mode(path, OpenTabMode::Permanent, window, cx)
                {
                    let b = bundle(self.locale);
                    self.status_toast =
                        b.notice_error(b.actions.open_file.as_str(), &err.to_string());
                }
                window.focus(&self.canvas_focus, cx);
                cx.notify();
            }
            PaletteEntry::GoToMeasure { measure_idx, .. } => {
                self.palette_open = false;
                self.jump_to_measure_and_part(None, measure_idx, window, cx);
                window.focus(&self.canvas_focus, cx);
            }
            PaletteEntry::GoToSymbol {
                part_idx,
                measure_idx,
                ..
            } => {
                self.palette_open = false;
                self.jump_to_measure_and_part(part_idx, measure_idx, window, cx);
                window.focus(&self.canvas_focus, cx);
            }
        }
    }

    pub(super) fn render_command_palette(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = UiTheme::get(cx).colors;
        let b = bundle(self.locale);
        let query = self.palette_input.read(cx).content.to_string();
        let trimmed_q = query.trim_start();
        let matches = self.filtered_palette_entries(&query);
        let sel = self
            .palette_selected_idx
            .min(matches.len().saturating_sub(1));

        let mut search_header = SearchHeader::new(self.palette_input.clone())
            .height(ChromeMetrics::PALETTE_HEADER_H)
            .bottom_border(true)
            .trailing(KbdBadge::new("Esc"));
        search_header = if trimmed_q.starts_with(':') {
            search_header.leading_prefix_pill(":")
        } else if trimmed_q.starts_with('@') {
            search_header.leading_prefix_pill("@")
        } else if trimmed_q.starts_with('>') || self.palette_mode == PaletteMode::Commands {
            search_header.leading_icon(UiIcon::ChevronRight, IconSize::Lg, true)
        } else {
            search_header.leading_icon(UiIcon::Search, IconSize::Lg, false)
        };

        let rows: Vec<_> = matches
            .into_iter()
            .take(12)
            .enumerate()
            .map(|(idx, entry)| {
                let active = idx == sel;
                let (icon, label, subtitle, right_badge, is_shortcut, show_pin, show_dirty) =
                    match &entry {
                        PaletteEntry::Static(cmd) => (
                            UiIcon::ChevronRight,
                            b.palette_label(cmd.id).unwrap_or(cmd.label).to_owned(),
                            String::new(),
                            cmd.shortcut.to_owned(),
                            true,
                            false,
                            false,
                        ),
                        PaletteEntry::WorkbenchCmd {
                            label, shortcut, ..
                        } => (
                            UiIcon::ChevronRight,
                            label.clone(),
                            String::new(),
                            (*shortcut).to_owned(),
                            true,
                            false,
                            false,
                        ),
                        PaletteEntry::DynamicSynth { spec, label } => {
                            let is_cur = self.active_external_synth.as_ref().is_some_and(|cur| {
                                cur.adapter_id == spec.adapter_id && cur.target == spec.target
                            });
                            (
                                UiIcon::MusicNote,
                                label.clone(),
                                String::new(),
                                "TSP".to_owned(),
                                false,
                                false,
                                is_cur,
                            )
                        }
                        PaletteEntry::SwitchTab {
                            title,
                            subtitle,
                            is_dirty,
                            is_pinned,
                            ..
                        } => (
                            UiIcon::MusicNote,
                            title.clone(),
                            subtitle.clone(),
                            b.workbench.badge_open_tab.clone(),
                            false,
                            *is_pinned,
                            *is_dirty,
                        ),
                        PaletteEntry::OpenFile {
                            title,
                            subtitle,
                            badge,
                            ..
                        } => (
                            UiIcon::Folder,
                            title.clone(),
                            subtitle.clone(),
                            badge.clone(),
                            false,
                            false,
                            false,
                        ),
                        PaletteEntry::GoToMeasure {
                            label, subtitle, ..
                        } => (
                            UiIcon::Search,
                            label.clone(),
                            subtitle.clone(),
                            b.workbench.badge_measure.clone(),
                            false,
                            false,
                            false,
                        ),
                        PaletteEntry::GoToSymbol { label, badge, .. } => (
                            UiIcon::MusicNote,
                            label.clone(),
                            String::new(),
                            badge.clone(),
                            false,
                            false,
                            false,
                        ),
                    };

                let mut item = ListItem::new(("pal-row", idx), label)
                    .density(RowDensity::Comfortable)
                    .selected(active)
                    .selected_accent_text(false)
                    .leading_icon(icon, IconSize::Md)
                    .subtitle(subtitle)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.execute_palette_entry(entry.clone(), window, cx);
                    }));
                if show_pin {
                    item = item.trailing(
                        div()
                            .text_color(colors.text.muted)
                            .child(ui_icon(UiIcon::Pin, IconSize::Xs)),
                    );
                }
                if show_dirty {
                    item = item.trailing(StatusDot::new(DotTone::Accent).size(6.5));
                }
                if !right_badge.is_empty() {
                    if is_shortcut {
                        item = item.trailing(KbdBadge::new(right_badge));
                    } else {
                        item = item.trailing(
                            div()
                                .ui_micro()
                                .text_color(if active {
                                    colors.text.accent
                                } else {
                                    colors.text.muted
                                })
                                .child(right_badge),
                        );
                    }
                }
                item
            })
            .collect();

        let is_empty = rows.is_empty();

        ModalCard::new("command-palette-card")
            .width(ChromeMetrics::PALETTE_MODAL_W)
            .top_offset(ChromeMetrics::PALETTE_TOP_OFFSET)
            .on_dismiss(cx.listener(|this, _, window, cx| {
                this.close_command_palette(window, cx);
            }))
            .child(search_header)
            .child(
                div()
                    .id("command-palette-list")
                    .w_full()
                    .max_h(px(ChromeMetrics::PALETTE_LIST_MAX_H))
                    .overflow_y_scroll()
                    .p(px(SpacingTokens::MODAL_LIST_PAD))
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .when(is_empty, |el| {
                        el.child(
                            div()
                                .w_full()
                                .py_4()
                                .flex()
                                .items_center()
                                .justify_center()
                                .ui_caption()
                                .text_color(colors.text.muted)
                                .child(b.workbench.find_no_results.clone()),
                        )
                    })
                    .children(rows),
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
