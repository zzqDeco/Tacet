//! Decoupled, data-driven internationalization crate for Tacet.
//!
//! All user-facing copy—menus, actions, dialogs, message templates, parser diagnostics,
//! and the 7-chapter User Manual—lives in declarative external TOML resource bundles
//! (`locales/{zh-CN,en-US,ja-JP,ko-KR,fr-FR,de-DE}.toml`) with zero GPUI or UI-code coupling.

use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use tacet_authoring_api::DiagnosticKind;

/// Supported UI locales across East Asian and European scripts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Locale {
    #[serde(rename = "zh-CN")]
    ZhCn,
    #[default]
    #[serde(rename = "en-US")]
    EnUs,
    #[serde(rename = "ja-JP")]
    JaJp,
    #[serde(rename = "ko-KR")]
    KoKr,
    #[serde(rename = "fr-FR")]
    FrFr,
    #[serde(rename = "de-DE")]
    DeDe,
}

impl Locale {
    /// Ordered list of every built-in locale (drives dynamic menus, cycling, and tests).
    pub const ALL: &'static [Locale] = &[
        Self::ZhCn,
        Self::EnUs,
        Self::JaJp,
        Self::KoKr,
        Self::FrFr,
        Self::DeDe,
    ];

    /// Canonical BCP-47 locale identifier.
    pub fn code(self) -> &'static str {
        match self {
            Self::ZhCn => "zh-CN",
            Self::EnUs => "en-US",
            Self::JaJp => "ja-JP",
            Self::KoKr => "ko-KR",
            Self::FrFr => "fr-FR",
            Self::DeDe => "de-DE",
        }
    }

    /// Autonym displayed in menus (loaded from the locale's own TOML resource).
    pub fn native_name(self) -> &'static str {
        &bundle(self).meta.native_name
    }

    /// Parses a BCP-47 / POSIX locale tag (e.g. `"zh-CN"`, `"ja_JP.UTF-8"`, `"ko"`, `"fr-CA"`, `"de"`).
    pub fn from_tag(tag: &str) -> Option<Self> {
        let lower = tag.trim().to_ascii_lowercase();
        if lower.is_empty() {
            return None;
        }
        let primary = lower.split(['-', '_', '.']).next().unwrap_or("");
        match primary {
            "zh" => Some(Self::ZhCn),
            "en" => Some(Self::EnUs),
            "ja" | "jp" => Some(Self::JaJp),
            "ko" | "kr" => Some(Self::KoKr),
            "fr" => Some(Self::FrFr),
            "de" => Some(Self::DeDe),
            _ => None,
        }
    }

    /// Detects the best initial locale from `TACET_LANG`, macOS `NSLocale.preferredLanguages`,
    /// and POSIX locale environment variables.
    pub fn detect_system() -> Self {
        if let Ok(val) = std::env::var("TACET_LANG") {
            if let Some(loc) = Self::from_tag(&val) {
                return loc;
            }
        }
        #[cfg(target_os = "macos")]
        {
            if let Some(loc) = detect_macos_locale() {
                return loc;
            }
        }
        for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
            if let Ok(val) = std::env::var(key) {
                if let Some(loc) = Self::from_tag(&val) {
                    return loc;
                }
            }
        }
        Self::EnUs
    }

    /// Advances to the next locale in `Locale::ALL`.
    pub fn next(self) -> Self {
        let idx = Self::ALL.iter().position(|&l| l == self).unwrap_or(0);
        Self::ALL[(idx + 1) % Self::ALL.len()]
    }

    /// Embedded raw TOML resource for this locale.
    fn embedded_toml(self) -> &'static str {
        match self {
            Self::ZhCn => include_str!("../locales/zh-CN.toml"),
            Self::EnUs => include_str!("../locales/en-US.toml"),
            Self::JaJp => include_str!("../locales/ja-JP.toml"),
            Self::KoKr => include_str!("../locales/ko-KR.toml"),
            Self::FrFr => include_str!("../locales/fr-FR.toml"),
            Self::DeDe => include_str!("../locales/de-DE.toml"),
        }
    }
}

#[cfg(target_os = "macos")]
fn detect_macos_locale() -> Option<Locale> {
    use objc2::rc::Retained;
    use objc2::{class, msg_send};
    use objc2_foundation::{NSArray, NSString};

    // SAFETY: `+[NSLocale preferredLanguages]` is a thread-safe Foundation class method that
    // returns an autoreleased `NSArray<NSString *> *` retained by `objc2`.
    unsafe {
        let langs: Option<Retained<NSArray<NSString>>> =
            msg_send![class!(NSLocale), preferredLanguages];
        let langs = langs?;
        for i in 0..langs.len() {
            let tag = langs.objectAtIndex(i).to_string();
            if let Some(loc) = Locale::from_tag(&tag) {
                return Some(loc);
            }
        }
        None
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct LocaleMeta {
    pub code: String,
    pub native_name: String,
    pub about_subtitle: String,
    pub manual_toc_heading: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MenuLabels {
    pub language: String,
    pub theme: String,
    pub file: String,
    pub new_from_template: String,
    pub edit: String,
    pub score: String,
    pub authoring: String,
    pub view: String,
    pub playback: String,
    pub help: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ActionLabels {
    pub about_tacet_manual: String,
    pub new_tab: String,
    pub open_file: String,
    pub save: String,
    pub save_as: String,
    pub export_svg: String,
    pub export_png: String,
    pub export_pdf: String,
    pub export_musicxml: String,
    pub export_mxl: String,
    pub export_gp: String,
    pub export_gp5: String,
    pub export_midi: String,
    pub export_wav: String,
    pub export_abc: String,
    pub close_tab: String,
    pub reveal_in_finder: String,
    pub undo: String,
    pub redo: String,
    pub cut: String,
    pub copy: String,
    pub paste: String,
    pub select_all: String,
    pub edit_metadata: String,
    pub append_measure: String,
    pub insert_measure_before: String,
    pub insert_measure_after: String,
    pub delete_selected_measures: String,
    pub delete_last_measure: String,
    pub cycle_dialect: String,
    pub transpose_step_up: String,
    pub transpose_step_down: String,
    pub transpose_octave_up: String,
    pub transpose_octave_down: String,
    pub cycle_duration: String,
    pub toggle_dot: String,
    pub toggle_tie: String,
    pub toggle_staccato: String,
    pub toggle_accent: String,
    pub toggle_tenuto: String,
    pub toggle_fermata: String,
    pub cycle_dynamic: String,
    pub cycle_repeat: String,
    pub toggle_volta_1: String,
    pub toggle_volta_2: String,
    pub toggle_lyrics: String,
    pub cycle_clef: String,
    pub add_staff_part: String,
    pub remove_last_part: String,
    pub switch_voice: String,
    pub key_fifths_up: String,
    pub key_fifths_down: String,
    pub cycle_meter: String,
    pub tempo_up: String,
    pub tempo_down: String,
    pub toggle_octave_guard: String,
    pub reload_wasm_plugins: String,
    pub toggle_sidebar: String,
    pub toggle_focus_mode: String,
    pub toggle_source_view: String,
    pub toggle_page_view: String,
    pub command_palette: String,
    pub export_parts_pdf: String,
    pub notation_view_staff: String,
    pub notation_view_jianpu: String,
    pub notation_view_dual: String,
    pub notation_view_staff_tab: String,
    pub part_view_full: String,
    pub part_view_prefix: String,
    pub toggle_concert_pitch: String,
    pub cycle_theme: String,
    pub zoom_in: String,
    pub zoom_out: String,
    pub zoom_reset: String,
    pub play_stop: String,
    pub play_from_start: String,
    pub toggle_loop_playback: String,
    pub toggle_count_in: String,
    pub playback_speed_down: String,
    pub playback_speed_up: String,
    pub playback_speed_reset: String,
    pub toggle_metronome: String,
    pub toggle_midi_record: String,
    pub load_soundfont: String,
    pub load_synth_file: String,
    pub reload_synth_adapters: String,
    pub use_builtin_piano: String,
    pub cycle_synth: String,
    pub open_synth_adapters_dir: String,
    pub midi_in_auto: String,
    pub midi_out_disabled: String,
    pub midi_out_virtual: String,
    pub refresh_midi_ports: String,
    pub switch_language: String,
    pub quit: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SidebarLabels {
    pub open_tabs: String,
    pub parts: String,
    pub rehearsals: String,
    pub recording_badge: String,
    pub recent_files: String,
    pub no_recent: String,
    pub templates: String,
    pub template_autumn: String,
    pub template_ode: String,
    pub template_minuet: String,
    pub template_guitar_tab: String,
    pub template_drum_groove: String,
    pub untitled_composer: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PaletteLabels {
    pub spanner_cresc: String,
    pub spanner_dim: String,
    pub spanner_pedal: String,
    pub spanner_8va: String,
    pub spanner_8vb: String,
    pub spanner_rit: String,
    pub spanner_accel: String,
    pub spanner_clear: String,
    pub orn_trill: String,
    pub orn_mordent: String,
    pub orn_turn: String,
    pub orn_arpeggio: String,
    pub orn_tremolo: String,
    pub orn_glissando: String,
    pub rehearsal_a: String,
    pub rehearsal_b: String,
    pub rehearsal_clear: String,
    pub part_view_full: String,
    pub part_view_next: String,
    pub grace_acc: String,
    pub grace_app: String,
    pub pickup_toggle: String,
    pub nav_segno: String,
    pub nav_coda: String,
    pub nav_fine: String,
    pub nav_dc_fine: String,
    pub nav_ds_coda: String,
    pub nav_to_coda: String,
    pub transpose_up_1: String,
    pub transpose_down_1: String,
    pub transpose_up_2: String,
    pub transpose_down_2: String,
    pub transpose_to_eb: String,
    pub transpose_to_c: String,
    pub transpose_to_g: String,
    pub mid_clef_treble: String,
    pub mid_clef_bass: String,
    pub mid_clef_alto: String,
    pub mid_clef_percussion: String,
    pub mid_clef_tab: String,
    pub mid_time_3_4: String,
    pub mid_time_6_8: String,
    pub mid_time_4_4: String,
    pub measure_insert_here: String,
    pub measure_delete_here: String,
    pub lyric_v1: String,
    pub lyric_v2: String,
    pub lyric_v3: String,
    pub lyric_v4: String,
    pub view_staff: String,
    pub view_jianpu: String,
    pub view_dual: String,
    pub view_staff_tab: String,
    pub toggle_page_view: String,
    pub toggle_source_view: String,
    pub toggle_metronome: String,
    pub toggle_midi_record: String,
    pub gm_piano: String,
    pub gm_epiano: String,
    pub gm_nylon_guitar: String,
    pub gm_steel_guitar: String,
    pub gm_clean_electric: String,
    pub gm_overdrive_guitar: String,
    pub gm_acoustic_bass: String,
    pub gm_electric_bass: String,
    pub gm_violin: String,
    pub gm_cello: String,
    pub gm_trumpet: String,
    pub gm_flute: String,
    pub gm_synth_pad: String,
    pub guitar_tuning_standard: String,
    pub guitar_tuning_drop_d: String,
    pub guitar_tuning_eb: String,
    pub guitar_tuning_dadgad: String,
    pub guitar_tuning_open_g: String,
    pub guitar_tuning_7str: String,
    pub guitar_tuning_bass4: String,
    pub guitar_tuning_bass5: String,
    pub guitar_tuning_ukulele: String,
    pub guitar_capo_0: String,
    pub guitar_capo_2: String,
    pub guitar_capo_3: String,
    pub guitar_capo_4: String,
    pub guitar_capo_5: String,
    pub guitar_capo_up: String,
    pub guitar_capo_down: String,
    pub guitar_toggle_chord_diagrams: String,
    pub mixer_toggle_solo: String,
    pub mixer_toggle_mute: String,
    pub mixer_reset_all: String,
    pub mixer_vol_up: String,
    pub mixer_vol_down: String,
    pub mixer_pan_left: String,
    pub mixer_pan_center: String,
    pub mixer_pan_right: String,
    pub refresh_midi: String,
    pub synth_builtin: String,
    pub synth_cycle: String,
    pub synth_load_file: String,
    pub synth_reload: String,
    pub synth_open_dir: String,
    pub toggle_concert_pitch: String,
    pub part_trans_c: String,
    pub part_trans_bb: String,
    pub part_trans_eb: String,
    pub part_trans_f: String,
    pub part_trans_a: String,
    pub dyn_ppp: String,
    pub dyn_fff: String,
    pub dyn_sfz: String,
    pub dyn_fp: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ModeThemeLabels {
    pub lily: String,
    pub jianpu: String,
    pub fixed_do_wasm: String,
    pub guitar_tab_wasm: String,
    pub drum_grid_wasm: String,
    pub vim: String,
    pub theme_classic: String,
    pub theme_realbook: String,
    pub theme_midnight: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DialogLabels {
    pub cancel: String,
    pub dont_save: String,
    pub unsaved_prompt_detail: String,
    pub open_dialog_prompt: String,
    pub open_soundfont_prompt: String,
    pub open_synth_file_prompt: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MessageTemplates {
    pub untitled_title: String,
    pub measure_indicator: String,
    pub ribbon_measure_tag: String,
    pub lyrics_ribbon_tag: String,
    pub voice_indicator: String,
    pub page_footer: String,
    pub key_display: String,
    pub part_header: String,
    pub vim_status_badge: String,
    pub unsaved_prompt_title: String,
    pub notice_saved: String,
    pub notice_exported: String,
    pub notice_wasm_reloaded: String,
    pub notice_soundfont_loaded: String,
    pub notice_synth_loaded: String,
    pub notice_synth_fallback: String,
    pub notice_error: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DiagnosticTemplates {
    pub overfilled_measure: String,
    pub incomplete_measure: String,
    pub unclosed_chord: String,
    pub empty_chord: String,
    pub unexpected_chord_suffix: String,
    pub empty_note_token: String,
    pub unrecognized_note: String,
    pub expected_octave_after_at: String,
    pub invalid_duration: String,
    pub unsupported_duration: String,
    pub sustain_dash_without_note: String,
    pub expected_jianpu_degree: String,
    pub invalid_jianpu_degree: String,
    pub unexpected_jianpu_suffix: String,
    pub unclosed_tuplet: String,
    pub empty_tuplet: String,
    pub wasm_plugin_fuel_exhausted: String,
    pub wasm_plugin_trap: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ManualSection {
    pub heading: String,
    #[serde(default)]
    pub paragraphs: Vec<String>,
    #[serde(default)]
    pub table: Vec<[String; 2]>,
    pub code_example: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ManualChapter {
    pub number: String,
    pub title: String,
    pub subtitle: String,
    pub sections: Vec<ManualSection>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct WorkbenchLabels {
    pub close_tab: String,
    pub close_others: String,
    pub close_right: String,
    pub close_saved: String,
    pub close_all: String,
    pub pin_tab: String,
    pub unpin_tab: String,
    pub keep_preview_open: String,
    pub reopen_closed_tab: String,
    pub copy_path: String,
    pub copy_relative_path: String,
    pub split_right: String,
    pub split_down: String,
    pub close_split_pane: String,
    pub focus_next_pane: String,
    pub badge_pinned: String,
    pub badge_preview: String,
    pub badge_unsaved: String,
    pub notice_tab_pinned: String,
    pub notice_path_copied: String,
    pub all_open_tabs: String,
    pub quick_open_action: String,
    pub go_to_measure_action: String,
    pub go_to_symbol_action: String,
    pub find_in_score_action: String,
    pub quick_open_placeholder: String,
    pub go_to_measure_hint: String,
    pub go_to_symbol_hint: String,
    pub badge_open_tab: String,
    pub badge_workspace_file: String,
    pub badge_recent_file: String,
    pub badge_part: String,
    pub badge_rehearsal: String,
    pub badge_measure: String,
    pub find_placeholder: String,
    pub find_no_results: String,
    pub breadcrumb_root: String,
    pub layout_continuous: String,
    pub layout_a4: String,
    pub layout_source: String,
    pub builtin_piano_short: String,
    pub open_folder: String,
    pub close_folder: String,
    pub refresh_folder: String,
    pub workspace_folder_section: String,
    pub no_folder_open: String,
    pub notice_disk_reloaded: String,
    pub disk_conflict_modified: String,
    pub disk_conflict_deleted: String,
    pub disk_reload_btn: String,
    pub disk_keep_btn: String,
    pub badge_loop: String,
    pub badge_count_in: String,
}

/// Complete, strongly-typed translation bundle deserialized from `locales/<code >.toml`.
#[derive(Debug, Clone, Deserialize)]
pub struct LocaleBundle {
    pub meta: LocaleMeta,
    pub menus: MenuLabels,
    pub actions: ActionLabels,
    pub sidebar: SidebarLabels,
    pub palette: PaletteLabels,
    pub modes: ModeThemeLabels,
    pub dialogs: DialogLabels,
    pub templates: MessageTemplates,
    pub diagnostics: DiagnosticTemplates,
    pub workbench: WorkbenchLabels,
    pub manual: Vec<ManualChapter>,
}

/// Interpolates `{key}` placeholders in `template` using `vars`.
pub fn render_template(template: &str, vars: &[(&str, &str)]) -> String {
    let mut out = template.to_owned();
    for (k, v) in vars {
        let needle = format!("{{{k}}}");
        out = out.replace(&needle, v);
    }
    out
}

impl LocaleBundle {
    /// Parses a TOML locale bundle strictly (missing keys fail immediately).
    pub fn parse_toml(raw: &str) -> Result<Self, toml::de::Error> {
        toml::from_str(raw)
    }

    /// Resolves a localized `⌘K` Command Palette label by command identifier.
    pub fn palette_label(&self, id: &str) -> Option<&str> {
        let p = &self.palette;
        Some(match id {
            "spanner_cresc" => &p.spanner_cresc,
            "spanner_dim" => &p.spanner_dim,
            "spanner_pedal" => &p.spanner_pedal,
            "spanner_8va" => &p.spanner_8va,
            "spanner_8vb" => &p.spanner_8vb,
            "spanner_rit" => &p.spanner_rit,
            "spanner_accel" => &p.spanner_accel,
            "spanner_clear" => &p.spanner_clear,
            "orn_trill" => &p.orn_trill,
            "orn_mordent" => &p.orn_mordent,
            "orn_turn" => &p.orn_turn,
            "orn_arpeggio" => &p.orn_arpeggio,
            "orn_tremolo" => &p.orn_tremolo,
            "orn_glissando" => &p.orn_glissando,
            "rehearsal_a" => &p.rehearsal_a,
            "rehearsal_b" => &p.rehearsal_b,
            "rehearsal_clear" => &p.rehearsal_clear,
            "part_view_full" => &p.part_view_full,
            "part_view_next" => &p.part_view_next,
            "grace_acc" => &p.grace_acc,
            "grace_app" => &p.grace_app,
            "pickup_toggle" => &p.pickup_toggle,
            "nav_segno" => &p.nav_segno,
            "nav_coda" => &p.nav_coda,
            "nav_fine" => &p.nav_fine,
            "nav_dc_fine" => &p.nav_dc_fine,
            "nav_ds_coda" => &p.nav_ds_coda,
            "nav_to_coda" => &p.nav_to_coda,
            "transpose_up_1" => &p.transpose_up_1,
            "transpose_down_1" => &p.transpose_down_1,
            "transpose_up_2" => &p.transpose_up_2,
            "transpose_down_2" => &p.transpose_down_2,
            "transpose_to_eb" => &p.transpose_to_eb,
            "transpose_to_c" => &p.transpose_to_c,
            "transpose_to_g" => &p.transpose_to_g,
            "mid_clef_treble" => &p.mid_clef_treble,
            "mid_clef_bass" => &p.mid_clef_bass,
            "mid_clef_alto" => &p.mid_clef_alto,
            "mid_clef_percussion" => &p.mid_clef_percussion,
            "mid_clef_tab" => &p.mid_clef_tab,
            "mid_time_3_4" => &p.mid_time_3_4,
            "mid_time_6_8" => &p.mid_time_6_8,
            "mid_time_4_4" => &p.mid_time_4_4,
            "measure_insert_here" => &p.measure_insert_here,
            "measure_delete_here" => &p.measure_delete_here,
            "lyric_v1" => &p.lyric_v1,
            "lyric_v2" => &p.lyric_v2,
            "lyric_v3" => &p.lyric_v3,
            "lyric_v4" => &p.lyric_v4,
            "view_staff" => &p.view_staff,
            "view_jianpu" => &p.view_jianpu,
            "view_dual" => &p.view_dual,
            "view_staff_tab" => &p.view_staff_tab,
            "toggle_page_view" => &p.toggle_page_view,
            "toggle_source_view" => &p.toggle_source_view,
            "toggle_metronome" => &p.toggle_metronome,
            "toggle_midi_record" => &p.toggle_midi_record,
            "gm_piano" => &p.gm_piano,
            "gm_epiano" => &p.gm_epiano,
            "gm_nylon_guitar" => &p.gm_nylon_guitar,
            "gm_steel_guitar" => &p.gm_steel_guitar,
            "gm_clean_electric" => &p.gm_clean_electric,
            "gm_overdrive_guitar" => &p.gm_overdrive_guitar,
            "gm_acoustic_bass" => &p.gm_acoustic_bass,
            "gm_electric_bass" => &p.gm_electric_bass,
            "gm_violin" => &p.gm_violin,
            "gm_cello" => &p.gm_cello,
            "gm_trumpet" => &p.gm_trumpet,
            "gm_flute" => &p.gm_flute,
            "gm_synth_pad" => &p.gm_synth_pad,
            "guitar_tuning_standard" => &p.guitar_tuning_standard,
            "guitar_tuning_drop_d" => &p.guitar_tuning_drop_d,
            "guitar_tuning_eb" => &p.guitar_tuning_eb,
            "guitar_tuning_dadgad" => &p.guitar_tuning_dadgad,
            "guitar_tuning_open_g" => &p.guitar_tuning_open_g,
            "guitar_tuning_7str" => &p.guitar_tuning_7str,
            "guitar_tuning_bass4" => &p.guitar_tuning_bass4,
            "guitar_tuning_bass5" => &p.guitar_tuning_bass5,
            "guitar_tuning_ukulele" => &p.guitar_tuning_ukulele,
            "guitar_capo_0" => &p.guitar_capo_0,
            "guitar_capo_2" => &p.guitar_capo_2,
            "guitar_capo_3" => &p.guitar_capo_3,
            "guitar_capo_4" => &p.guitar_capo_4,
            "guitar_capo_5" => &p.guitar_capo_5,
            "guitar_capo_up" => &p.guitar_capo_up,
            "guitar_capo_down" => &p.guitar_capo_down,
            "guitar_toggle_chord_diagrams" => &p.guitar_toggle_chord_diagrams,
            "mixer_toggle_solo" => &p.mixer_toggle_solo,
            "mixer_toggle_mute" => &p.mixer_toggle_mute,
            "mixer_reset_all" => &p.mixer_reset_all,
            "mixer_vol_up" => &p.mixer_vol_up,
            "mixer_vol_down" => &p.mixer_vol_down,
            "mixer_pan_left" => &p.mixer_pan_left,
            "mixer_pan_center" => &p.mixer_pan_center,
            "mixer_pan_right" => &p.mixer_pan_right,
            "refresh_midi" => &p.refresh_midi,
            "synth_builtin" => &p.synth_builtin,
            "synth_cycle" => &p.synth_cycle,
            "synth_load_file" => &p.synth_load_file,
            "synth_reload" => &p.synth_reload,
            "synth_open_dir" => &p.synth_open_dir,
            "toggle_concert_pitch" => &p.toggle_concert_pitch,
            "part_trans_c" => &p.part_trans_c,
            "part_trans_bb" => &p.part_trans_bb,
            "part_trans_eb" => &p.part_trans_eb,
            "part_trans_f" => &p.part_trans_f,
            "part_trans_a" => &p.part_trans_a,
            "dyn_ppp" => &p.dyn_ppp,
            "dyn_fff" => &p.dyn_fff,
            "dyn_sfz" => &p.dyn_sfz,
            "dyn_fp" => &p.dyn_fp,
            _ => return None,
        })
    }

    pub fn untitled_title(&self, n: u32) -> String {
        let n_str = n.to_string();
        render_template(&self.templates.untitled_title, &[("n", &n_str)])
    }

    pub fn measure_indicator(&self, current_1based: usize, total: usize) -> String {
        let c = current_1based.to_string();
        let t = total.to_string();
        render_template(
            &self.templates.measure_indicator,
            &[("current", &c), ("total", &t)],
        )
    }

    pub fn ribbon_measure_tag(&self, bar_1based: usize) -> String {
        let b = bar_1based.to_string();
        render_template(&self.templates.ribbon_measure_tag, &[("bar", &b)])
    }

    pub fn lyrics_ribbon_tag(&self, bar_1based: usize) -> String {
        let b = bar_1based.to_string();
        render_template(&self.templates.lyrics_ribbon_tag, &[("bar", &b)])
    }

    pub fn voice_indicator(&self, voice_1based: usize) -> String {
        let v = voice_1based.to_string();
        render_template(&self.templates.voice_indicator, &[("voice", &v)])
    }

    pub fn page_footer(&self, page: usize, total: usize) -> String {
        let p = page.to_string();
        let t = total.to_string();
        render_template(&self.templates.page_footer, &[("page", &p), ("total", &t)])
    }

    pub fn notice_wasm_reloaded(&self, count: usize) -> String {
        let c = count.to_string();
        render_template(&self.templates.notice_wasm_reloaded, &[("count", &c)])
    }

    pub fn notice_soundfont_loaded(&self, name: &str) -> String {
        render_template(&self.templates.notice_soundfont_loaded, &[("name", name)])
    }

    pub fn notice_synth_loaded(&self, name: &str) -> String {
        render_template(&self.templates.notice_synth_loaded, &[("name", name)])
    }

    pub fn notice_synth_fallback(&self) -> String {
        self.templates.notice_synth_fallback.clone()
    }

    pub fn key_display(&self, key_name: &str) -> String {
        render_template(&self.templates.key_display, &[("key", key_name)])
    }

    pub fn part_header(&self, idx_1based: usize, name: &str, clef: &str) -> String {
        let idx = idx_1based.to_string();
        render_template(
            &self.templates.part_header,
            &[("index", &idx), ("name", name), ("clef", clef)],
        )
    }

    pub fn vim_status_badge(&self, denom: u32) -> String {
        let d = denom.to_string();
        render_template(&self.templates.vim_status_badge, &[("denom", &d)])
    }

    pub fn unsaved_prompt_title(&self, title: &str) -> String {
        render_template(&self.templates.unsaved_prompt_title, &[("title", title)])
    }

    pub fn notice_saved(&self, name: &str) -> String {
        render_template(&self.templates.notice_saved, &[("name", name)])
    }

    pub fn notice_exported(&self, kind: &str, name: &str) -> String {
        render_template(
            &self.templates.notice_exported,
            &[("kind", kind), ("name", name)],
        )
    }

    pub fn notice_error(&self, action: &str, error: &str) -> String {
        render_template(
            &self.templates.notice_error,
            &[("action", action), ("error", error)],
        )
    }

    pub fn notice_disk_reloaded(&self, name: &str) -> String {
        render_template(&self.workbench.notice_disk_reloaded, &[("name", name)])
    }

    /// Formats a language-neutral `DiagnosticKind` from `tacet-authoring-api` into this locale.
    pub fn format_diagnostic(&self, kind: &DiagnosticKind) -> String {
        let d = &self.diagnostics;
        match kind {
            DiagnosticKind::OverfilledMeasure { filled, expected } => {
                let f = format!("{filled:.2}");
                let e = format!("{expected:.0}");
                render_template(&d.overfilled_measure, &[("filled", &f), ("expected", &e)])
            }
            DiagnosticKind::IncompleteMeasure { filled, expected } => {
                let f = format!("{filled:.2}");
                let e = format!("{expected:.0}");
                render_template(&d.incomplete_measure, &[("filled", &f), ("expected", &e)])
            }
            DiagnosticKind::UnclosedChord => d.unclosed_chord.clone(),
            DiagnosticKind::EmptyChord => d.empty_chord.clone(),
            DiagnosticKind::UnexpectedChordSuffix { suffix } => {
                render_template(&d.unexpected_chord_suffix, &[("suffix", suffix)])
            }
            DiagnosticKind::EmptyNoteToken => d.empty_note_token.clone(),
            DiagnosticKind::UnrecognizedNote { ch } => {
                let c = ch.to_string();
                render_template(&d.unrecognized_note, &[("ch", &c)])
            }
            DiagnosticKind::ExpectedOctaveAfterAt => d.expected_octave_after_at.clone(),
            DiagnosticKind::InvalidDuration { token } => {
                render_template(&d.invalid_duration, &[("token", token)])
            }
            DiagnosticKind::UnsupportedDuration { denom } => {
                let dn = denom.to_string();
                render_template(&d.unsupported_duration, &[("denom", &dn)])
            }
            DiagnosticKind::SustainDashWithoutNote => d.sustain_dash_without_note.clone(),
            DiagnosticKind::ExpectedJianpuDegree { token } => {
                render_template(&d.expected_jianpu_degree, &[("token", token)])
            }
            DiagnosticKind::InvalidJianpuDegree { ch } => {
                let c = ch.to_string();
                render_template(&d.invalid_jianpu_degree, &[("ch", &c)])
            }
            DiagnosticKind::UnexpectedJianpuSuffix { suffix, token } => render_template(
                &d.unexpected_jianpu_suffix,
                &[("suffix", suffix), ("token", token)],
            ),
            DiagnosticKind::UnclosedTuplet => d.unclosed_tuplet.clone(),
            DiagnosticKind::EmptyTuplet => d.empty_tuplet.clone(),
            DiagnosticKind::WasmPluginFuelExhausted { plugin } => {
                render_template(&d.wasm_plugin_fuel_exhausted, &[("plugin", plugin)])
            }
            DiagnosticKind::WasmPluginTrap { plugin, reason } => render_template(
                &d.wasm_plugin_trap,
                &[("plugin", plugin), ("reason", reason)],
            ),
            DiagnosticKind::Custom(msg) => msg.clone(),
        }
    }
}

/// Returns the cached static `LocaleBundle` for `locale` (parsed once on first access).
pub fn bundle(locale: Locale) -> &'static LocaleBundle {
    static ZH: OnceLock<LocaleBundle> = OnceLock::new();
    static EN: OnceLock<LocaleBundle> = OnceLock::new();
    static JA: OnceLock<LocaleBundle> = OnceLock::new();
    static KO: OnceLock<LocaleBundle> = OnceLock::new();
    static FR: OnceLock<LocaleBundle> = OnceLock::new();
    static DE: OnceLock<LocaleBundle> = OnceLock::new();

    let cell = match locale {
        Locale::ZhCn => &ZH,
        Locale::EnUs => &EN,
        Locale::JaJp => &JA,
        Locale::KoKr => &KO,
        Locale::FrFr => &FR,
        Locale::DeDe => &DE,
    };
    cell.get_or_init(|| {
        LocaleBundle::parse_toml(locale.embedded_toml())
            .unwrap_or_else(|e| panic!("invalid embedded locale bundle '{}': {e}", locale.code()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locale_tag_parsing_and_ring_cycling_cover_all_six_locales() {
        assert_eq!(Locale::from_tag("zh"), Some(Locale::ZhCn));
        assert_eq!(Locale::from_tag("zh-CN"), Some(Locale::ZhCn));
        assert_eq!(Locale::from_tag("zh_Hans_CN"), Some(Locale::ZhCn));
        assert_eq!(Locale::from_tag("en"), Some(Locale::EnUs));
        assert_eq!(Locale::from_tag("en_GB.UTF-8"), Some(Locale::EnUs));
        assert_eq!(Locale::from_tag("ja"), Some(Locale::JaJp));
        assert_eq!(Locale::from_tag("ja-JP"), Some(Locale::JaJp));
        assert_eq!(Locale::from_tag("ko"), Some(Locale::KoKr));
        assert_eq!(Locale::from_tag("ko_KR.UTF-8"), Some(Locale::KoKr));
        assert_eq!(Locale::from_tag("fr"), Some(Locale::FrFr));
        assert_eq!(Locale::from_tag("fr-CA"), Some(Locale::FrFr));
        assert_eq!(Locale::from_tag("de"), Some(Locale::DeDe));
        assert_eq!(Locale::from_tag("de-AT"), Some(Locale::DeDe));
        assert_eq!(Locale::from_tag("es-ES"), None);

        let mut cur = Locale::ZhCn;
        for expected in [
            Locale::EnUs,
            Locale::JaJp,
            Locale::KoKr,
            Locale::FrFr,
            Locale::DeDe,
            Locale::ZhCn,
        ] {
            cur = cur.next();
            assert_eq!(cur, expected);
        }
    }

    #[test]
    fn all_six_locale_bundles_parse_and_validate_every_placeholder_and_chapter() {
        let diag_samples = [
            DiagnosticKind::OverfilledMeasure {
                filled: 4.5,
                expected: 4.0,
            },
            DiagnosticKind::IncompleteMeasure {
                filled: 3.0,
                expected: 4.0,
            },
            DiagnosticKind::UnclosedChord,
            DiagnosticKind::EmptyChord,
            DiagnosticKind::UnexpectedChordSuffix {
                suffix: "xyz".to_owned(),
            },
            DiagnosticKind::EmptyNoteToken,
            DiagnosticKind::UnrecognizedNote { ch: 'q' },
            DiagnosticKind::ExpectedOctaveAfterAt,
            DiagnosticKind::InvalidDuration {
                token: "9x".to_owned(),
            },
            DiagnosticKind::UnsupportedDuration { denom: 7 },
            DiagnosticKind::SustainDashWithoutNote,
            DiagnosticKind::ExpectedJianpuDegree {
                token: "#".to_owned(),
            },
            DiagnosticKind::InvalidJianpuDegree { ch: '9' },
            DiagnosticKind::UnexpectedJianpuSuffix {
                suffix: "?".to_owned(),
                token: "1?".to_owned(),
            },
            DiagnosticKind::UnclosedTuplet,
            DiagnosticKind::EmptyTuplet,
            DiagnosticKind::WasmPluginFuelExhausted {
                plugin: "fixed-do-wasm".to_owned(),
            },
            DiagnosticKind::WasmPluginTrap {
                plugin: "fixed-do-wasm".to_owned(),
                reason: "oob".to_owned(),
            },
            DiagnosticKind::Custom("custom plugin message".to_owned()),
        ];

        for &loc in Locale::ALL {
            let b = bundle(loc);
            assert_eq!(b.meta.code, loc.code());
            assert!(!b.meta.native_name.is_empty());
            assert!(!b.meta.about_subtitle.is_empty());
            assert!(!b.meta.manual_toc_heading.is_empty());
            assert!(!b.menus.file.is_empty());
            assert!(!b.actions.save.is_empty());
            assert!(!b.sidebar.templates.is_empty());
            assert!(!b.modes.lily.is_empty());
            assert!(!b.dialogs.cancel.is_empty());
            let wb = &b.workbench;
            for (k, v) in [
                ("close_tab", &wb.close_tab),
                ("close_others", &wb.close_others),
                ("close_right", &wb.close_right),
                ("close_saved", &wb.close_saved),
                ("close_all", &wb.close_all),
                ("pin_tab", &wb.pin_tab),
                ("unpin_tab", &wb.unpin_tab),
                ("keep_preview_open", &wb.keep_preview_open),
                ("reopen_closed_tab", &wb.reopen_closed_tab),
                ("copy_path", &wb.copy_path),
                ("copy_relative_path", &wb.copy_relative_path),
                ("split_right", &wb.split_right),
                ("split_down", &wb.split_down),
                ("close_split_pane", &wb.close_split_pane),
                ("focus_next_pane", &wb.focus_next_pane),
                ("badge_pinned", &wb.badge_pinned),
                ("badge_preview", &wb.badge_preview),
                ("badge_unsaved", &wb.badge_unsaved),
                ("notice_tab_pinned", &wb.notice_tab_pinned),
                ("notice_path_copied", &wb.notice_path_copied),
                ("all_open_tabs", &wb.all_open_tabs),
                ("quick_open_action", &wb.quick_open_action),
                ("go_to_measure_action", &wb.go_to_measure_action),
                ("go_to_symbol_action", &wb.go_to_symbol_action),
                ("find_in_score_action", &wb.find_in_score_action),
                ("quick_open_placeholder", &wb.quick_open_placeholder),
                ("go_to_measure_hint", &wb.go_to_measure_hint),
                ("go_to_symbol_hint", &wb.go_to_symbol_hint),
                ("badge_open_tab", &wb.badge_open_tab),
                ("badge_workspace_file", &wb.badge_workspace_file),
                ("badge_recent_file", &wb.badge_recent_file),
                ("badge_part", &wb.badge_part),
                ("badge_rehearsal", &wb.badge_rehearsal),
                ("badge_measure", &wb.badge_measure),
                ("find_placeholder", &wb.find_placeholder),
                ("find_no_results", &wb.find_no_results),
                ("breadcrumb_root", &wb.breadcrumb_root),
                ("layout_continuous", &wb.layout_continuous),
                ("layout_a4", &wb.layout_a4),
                ("layout_source", &wb.layout_source),
                ("builtin_piano_short", &wb.builtin_piano_short),
                ("open_folder", &wb.open_folder),
                ("close_folder", &wb.close_folder),
                ("refresh_folder", &wb.refresh_folder),
                ("workspace_folder_section", &wb.workspace_folder_section),
                ("no_folder_open", &wb.no_folder_open),
                ("notice_disk_reloaded", &wb.notice_disk_reloaded),
                ("disk_conflict_modified", &wb.disk_conflict_modified),
                ("disk_conflict_deleted", &wb.disk_conflict_deleted),
                ("disk_reload_btn", &wb.disk_reload_btn),
                ("disk_keep_btn", &wb.disk_keep_btn),
                ("badge_loop", &wb.badge_loop),
                ("badge_count_in", &wb.badge_count_in),
            ] {
                assert!(
                    !v.trim().is_empty(),
                    "empty workbench label '{k}' in {}",
                    loc.code()
                );
            }

            // Verify every parameterized template leaves zero unreplaced `{...}` braces.
            let rendered_templates = [
                b.untitled_title(2),
                b.measure_indicator(3, 8),
                b.ribbon_measure_tag(4),
                b.lyrics_ribbon_tag(4),
                b.voice_indicator(2),
                b.page_footer(1, 3),
                b.key_display("G"),
                b.part_header(1, "Piano", "treble"),
                b.vim_status_badge(8),
                b.unsaved_prompt_title("Etude"),
                b.notice_saved("etude.tacet"),
                b.notice_exported("SVG", "etude.svg"),
                b.notice_wasm_reloaded(2),
                b.notice_soundfont_loaded("Piano.sf2"),
                b.notice_synth_loaded("DLSMusicDevice"),
                b.notice_synth_fallback(),
                b.notice_error("Save", "disk full"),
                b.notice_disk_reloaded("etude.tacet"),
            ];
            for s in rendered_templates {
                assert!(!s.is_empty(), "empty rendered template in {}", loc.code());
                assert!(
                    !s.contains('{') && !s.contains('}'),
                    "unreplaced placeholder in {}: {s}",
                    loc.code()
                );
            }

            // Verify every DiagnosticKind variant formats cleanly with zero leftover template braces.
            for kind in &diag_samples {
                let s = b.format_diagnostic(kind);
                assert!(!s.is_empty());
                if !matches!(
                    kind,
                    DiagnosticKind::UnclosedTuplet | DiagnosticKind::EmptyTuplet
                ) {
                    assert!(
                        !s.contains('{') && !s.contains('}'),
                        "unreplaced diagnostic placeholder in {}: {s}",
                        loc.code()
                    );
                }
            }

            // Verify all 7 User Manual chapters are populated.
            assert_eq!(
                b.manual.len(),
                7,
                "expected 7 manual chapters in {}",
                loc.code()
            );
            for ch in &b.manual {
                assert!(!ch.number.is_empty());
                assert!(!ch.title.is_empty());
                assert!(!ch.subtitle.is_empty());
                assert!(!ch.sections.is_empty());
                for sec in &ch.sections {
                    assert!(!sec.heading.is_empty());
                    assert!(
                        !sec.paragraphs.is_empty() || !sec.table.is_empty(),
                        "empty manual section '{}' in {}",
                        sec.heading,
                        loc.code()
                    );
                }
            }
        }
    }
}
