//! Compile-time-exhaustive bilingual internationalization (`zh-CN` and `en-US`) for Tacet.

use serde::{Deserialize, Serialize};

/// Supported UI locales.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Locale {
    #[serde(rename = "zh-CN")]
    ZhCn,
    #[default]
    #[serde(rename = "en-US")]
    EnUs,
}

impl Locale {
    /// Parses a BCP-47 / POSIX locale tag (e.g. `"zh"`, `"zh-CN"`, `"zh_Hans_CN"`, `"en-US"`).
    pub fn from_tag(tag: &str) -> Option<Self> {
        let lower = tag.trim().to_ascii_lowercase();
        if lower.is_empty() {
            return None;
        }
        if lower == "zh" || lower.starts_with("zh-") || lower.starts_with("zh_") {
            Some(Self::ZhCn)
        } else if lower == "en" || lower.starts_with("en-") || lower.starts_with("en_") {
            Some(Self::EnUs)
        } else {
            None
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

    pub fn next(self) -> Self {
        match self {
            Self::ZhCn => Self::EnUs,
            Self::EnUs => Self::ZhCn,
        }
    }

    pub fn untitled_title(self, n: u32) -> String {
        match self {
            Self::ZhCn => format!("未命名乐谱 {n}"),
            Self::EnUs => format!("Untitled Score {n}"),
        }
    }

    pub fn measure_indicator(self, current_1based: usize, total: usize) -> String {
        match self {
            Self::ZhCn => format!("第 {current_1based} / {total} 小节"),
            Self::EnUs => format!("Bar {current_1based} / {total}"),
        }
    }

    pub fn ribbon_measure_tag(self, bar_1based: usize) -> String {
        match self {
            Self::ZhCn => format!("第 {bar_1based} 小节"),
            Self::EnUs => format!("M{bar_1based}"),
        }
    }

    pub fn key_display(self, key_name: &str) -> String {
        match self {
            Self::ZhCn => format!("1 = {key_name}"),
            Self::EnUs => format!("Key of {key_name}"),
        }
    }

    pub fn part_header(self, idx_1based: usize, name: &str, clef: &str) -> String {
        match self {
            Self::ZhCn => format!("声部 {idx_1based} · {name}（{clef}）"),
            Self::EnUs => format!("Part {idx_1based} · {name} ({clef})"),
        }
    }

    pub fn unsaved_prompt_title(self, title: &str) -> String {
        match self {
            Self::ZhCn => format!("保存对“{title}”的更改吗？"),
            Self::EnUs => format!("Save changes to \"{title}\"?"),
        }
    }

    pub fn notice_saved(self, name: &str) -> String {
        match self {
            Self::ZhCn => format!("已保存 {name}"),
            Self::EnUs => format!("Saved {name}"),
        }
    }

    pub fn notice_exported(self, kind: &str, name: &str) -> String {
        match self {
            Self::ZhCn => format!("已导出 {kind} · {name}"),
            Self::EnUs => format!("Exported {kind} · {name}"),
        }
    }

    pub fn notice_error(self, action: &str, err: &str) -> String {
        match self {
            Self::ZhCn => format!("{action}失败：{err}"),
            Self::EnUs => format!("{action} failed: {err}"),
        }
    }
}

#[cfg(target_os = "macos")]
fn detect_macos_locale() -> Option<Locale> {
    use objc2::rc::Retained;
    use objc2::{class, msg_send};
    use objc2_foundation::{NSArray, NSString};

    unsafe {
        let langs: Option<Retained<NSArray<NSString>>> =
            msg_send![class!(NSLocale), preferredLanguages];
        let langs = langs?;
        if langs.is_empty() {
            return None;
        }
        let first = langs.objectAtIndex(0).to_string();
        Locale::from_tag(&first)
    }
}

/// Exhaustive compile-time-checked static string catalog for one locale.
pub struct Strings {
    // Native macOS Menu bar
    pub about_tacet_manual: &'static str,
    pub menu_language: &'static str,
    pub menu_theme: &'static str,
    pub menu_file: &'static str,
    pub menu_new_from_template: &'static str,
    pub menu_edit: &'static str,
    pub menu_score: &'static str,
    pub menu_authoring: &'static str,
    pub menu_view: &'static str,
    pub menu_playback: &'static str,
    pub menu_help: &'static str,

    // Menu & action labels
    pub new_tab: &'static str,
    pub open_file: &'static str,
    pub save: &'static str,
    pub save_as: &'static str,
    pub export_svg: &'static str,
    pub export_abc: &'static str,
    pub close_tab: &'static str,
    pub reveal_in_finder: &'static str,
    pub undo: &'static str,
    pub redo: &'static str,
    pub cut: &'static str,
    pub copy: &'static str,
    pub paste: &'static str,
    pub select_all: &'static str,
    pub edit_metadata: &'static str,
    pub append_measure: &'static str,
    pub delete_last_measure: &'static str,
    pub cycle_dialect: &'static str,
    pub transpose_step_up: &'static str,
    pub transpose_step_down: &'static str,
    pub transpose_octave_up: &'static str,
    pub transpose_octave_down: &'static str,
    pub cycle_duration: &'static str,
    pub toggle_dot: &'static str,
    pub toggle_tie: &'static str,
    pub key_fifths_up: &'static str,
    pub key_fifths_down: &'static str,
    pub cycle_meter: &'static str,
    pub tempo_up: &'static str,
    pub tempo_down: &'static str,
    pub toggle_octave_guard: &'static str,
    pub toggle_sidebar: &'static str,
    pub toggle_focus_mode: &'static str,
    pub toggle_source_view: &'static str,
    pub cycle_theme: &'static str,
    pub zoom_in: &'static str,
    pub zoom_out: &'static str,
    pub zoom_reset: &'static str,
    pub play_stop: &'static str,
    pub play_from_start: &'static str,
    pub switch_language: &'static str,
    pub quit: &'static str,

    // Sidebar file drawer (no editing buttons)
    pub sidebar_open_tabs: &'static str,
    pub sidebar_recent_files: &'static str,
    pub sidebar_no_recent: &'static str,
    pub sidebar_templates: &'static str,
    pub template_autumn: &'static str,
    pub template_ode: &'static str,
    pub template_minuet: &'static str,
    pub untitled_composer: &'static str,

    // Modes & themes
    pub mode_lily: &'static str,
    pub mode_jianpu: &'static str,
    pub mode_vim: &'static str,
    pub theme_classic: &'static str,
    pub theme_realbook: &'static str,
    pub theme_midnight: &'static str,

    // Dialogs & About Manual reader
    pub btn_cancel: &'static str,
    pub btn_dont_save: &'static str,
    pub unsaved_prompt_detail: &'static str,
    pub open_dialog_prompt: &'static str,
    pub about_subtitle: &'static str,
    pub manual_toc_heading: &'static str,
}

static ZH_CN: Strings = Strings {
    about_tacet_manual: "关于 Tacet（用户手册）…",
    menu_language: "语言",
    menu_theme: "主题",
    menu_file: "文件",
    menu_new_from_template: "从示例模板新建",
    menu_edit: "编辑",
    menu_score: "乐谱",
    menu_authoring: "输入",
    menu_view: "视图",
    menu_playback: "播放",
    menu_help: "帮助",

    new_tab: "新建空白乐谱",
    open_file: "打开文件…",
    save: "保存",
    save_as: "另存为…",
    export_svg: "导出矢量 SVG…",
    export_abc: "导出 ABC 文本谱…",
    close_tab: "关闭标签页",
    reveal_in_finder: "在 Finder 中显示",
    undo: "撤销",
    redo: "重做",
    cut: "剪切",
    copy: "拷贝",
    paste: "粘贴",
    select_all: "全选",
    edit_metadata: "编辑标题与速度",
    append_measure: "末尾新增小节",
    delete_last_measure: "删除末尾小节",
    cycle_dialect: "循环切换输入模式",
    transpose_step_up: "升高自然音阶",
    transpose_step_down: "降低自然音阶",
    transpose_octave_up: "升高八度",
    transpose_octave_down: "降低八度",
    cycle_duration: "循环切换音符时值",
    toggle_dot: "切换附点",
    toggle_tie: "切换延音线",
    key_fifths_up: "调号升号方向 (+♯)",
    key_fifths_down: "调号降号方向 (+♭)",
    cycle_meter: "循环切换拍号",
    tempo_up: "加快速度 (+4 BPM)",
    tempo_down: "减慢速度 (−4 BPM)",
    toggle_octave_guard: "下游八度防崩保护",
    toggle_sidebar: "文件侧边栏",
    toggle_focus_mode: "专注模式",
    toggle_source_view: "全谱源码视图",
    cycle_theme: "切换配色与字体主题",
    zoom_in: "放大谱面",
    zoom_out: "缩小谱面",
    zoom_reset: "实际大小 (100%)",
    play_stop: "播放 / 停止",
    play_from_start: "从第 1 小节播放",
    switch_language: "切换语言 (中文 / English)",
    quit: "退出 Tacet",

    sidebar_open_tabs: "打开的标签页",
    sidebar_recent_files: "最近文件",
    sidebar_no_recent: "暂无最近文件",
    sidebar_templates: "示例模板",
    template_autumn: "秋叶练习曲 (Autumn Leaves)",
    template_ode: "欢乐颂 (Ode to Joy)",
    template_minuet: "G大调小步舞曲（双声部）",
    untitled_composer: "作曲者",

    mode_lily: "LilyPond 相对",
    mode_jianpu: "简谱 首调",
    mode_vim: "Vim 步进",
    theme_classic: "古典雕版 (Bravura)",
    theme_realbook: "爵士手写 (Petaluma)",
    theme_midnight: "午夜工作台",

    btn_cancel: "取消",
    btn_dont_save: "不保存",
    unsaved_prompt_detail: "如果不保存，该标签页中未写入磁盘的修改将会丢失。",
    open_dialog_prompt: "选择 .tacet 或 .abc 乐谱文件",
    about_subtitle: "乐谱界的 Typora · 实时雕版制谱工作台",
    manual_toc_heading: "用户手册",
};

static EN_US: Strings = Strings {
    about_tacet_manual: "About Tacet (User Manual)…",
    menu_language: "Language",
    menu_theme: "Theme",
    menu_file: "File",
    menu_new_from_template: "New from Template",
    menu_edit: "Edit",
    menu_score: "Score",
    menu_authoring: "Authoring",
    menu_view: "View",
    menu_playback: "Playback",
    menu_help: "Help",

    new_tab: "New Blank Score",
    open_file: "Open File…",
    save: "Save",
    save_as: "Save As…",
    export_svg: "Export Vector SVG…",
    export_abc: "Export ABC Notation…",
    close_tab: "Close Tab",
    reveal_in_finder: "Reveal in Finder",
    undo: "Undo",
    redo: "Redo",
    cut: "Cut",
    copy: "Copy",
    paste: "Paste",
    select_all: "Select All",
    edit_metadata: "Edit Title & Tempo",
    append_measure: "Append Measure",
    delete_last_measure: "Delete Last Measure",
    cycle_dialect: "Cycle Authoring Mode",
    transpose_step_up: "Transpose Step Up",
    transpose_step_down: "Transpose Step Down",
    transpose_octave_up: "Transpose Octave Up",
    transpose_octave_down: "Transpose Octave Down",
    cycle_duration: "Cycle Note Duration",
    toggle_dot: "Toggle Dot",
    toggle_tie: "Toggle Tie",
    key_fifths_up: "Key Signature (+♯)",
    key_fifths_down: "Key Signature (+♭)",
    cycle_meter: "Cycle Time Signature",
    tempo_up: "Increase Tempo (+4 BPM)",
    tempo_down: "Decrease Tempo (−4 BPM)",
    toggle_octave_guard: "Downstream Octave Guard",
    toggle_sidebar: "File Drawer",
    toggle_focus_mode: "Focus Mode",
    toggle_source_view: "Projected Source View",
    cycle_theme: "Cycle Theme",
    zoom_in: "Zoom In",
    zoom_out: "Zoom Out",
    zoom_reset: "Actual Size (100%)",
    play_stop: "Play / Stop",
    play_from_start: "Play from Beginning",
    switch_language: "Switch Language (EN / 中文)",
    quit: "Quit Tacet",

    sidebar_open_tabs: "OPEN TABS",
    sidebar_recent_files: "RECENT FILES",
    sidebar_no_recent: "No recent files",
    sidebar_templates: "TEMPLATES",
    template_autumn: "Autumn Leaves Etude",
    template_ode: "Ode to Joy",
    template_minuet: "Minuet in G (2-Part)",
    untitled_composer: "Composer",

    mode_lily: "Lily-Relative",
    mode_jianpu: "Jianpu 首调",
    mode_vim: "Vim Step",
    theme_classic: "Classic Engraving (Bravura)",
    theme_realbook: "Real Book Jazz (Petaluma)",
    theme_midnight: "Midnight Studio",

    btn_cancel: "Cancel",
    btn_dont_save: "Don't Save",
    unsaved_prompt_detail: "Your unsaved edits in this tab will be lost if you don't save.",
    open_dialog_prompt: "Choose .tacet or .abc score files",
    about_subtitle: "The Typora of Musical Scores · Live WYSIWYM Studio",
    manual_toc_heading: "USER MANUAL",
};

/// Returns the static localized string table for `locale`.
pub fn tr(locale: Locale) -> &'static Strings {
    match locale {
        Locale::ZhCn => &ZH_CN,
        Locale::EnUs => &EN_US,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locale_tag_parsing_and_toggling_work() {
        assert_eq!(Locale::from_tag("zh"), Some(Locale::ZhCn));
        assert_eq!(Locale::from_tag("zh-CN"), Some(Locale::ZhCn));
        assert_eq!(Locale::from_tag("zh_Hans_CN"), Some(Locale::ZhCn));
        assert_eq!(Locale::from_tag("en"), Some(Locale::EnUs));
        assert_eq!(Locale::from_tag("en_US.UTF-8"), Some(Locale::EnUs));
        assert_eq!(Locale::from_tag("fr-FR"), None);
        assert_eq!(Locale::ZhCn.next(), Locale::EnUs);
        assert_eq!(Locale::EnUs.next(), Locale::ZhCn);
    }

    #[test]
    fn both_locales_populate_menu_and_manual_strings() {
        for loc in [Locale::ZhCn, Locale::EnUs] {
            let s = tr(loc);
            assert!(!s.about_tacet_manual.is_empty());
            assert!(!s.menu_file.is_empty());
            assert!(!s.menu_score.is_empty());
            assert!(!s.save.is_empty());
            assert!(!s.about_subtitle.is_empty());
            assert!(!loc.untitled_title(1).is_empty());
            assert!(!loc.unsaved_prompt_title("Demo").is_empty());
        }
    }
}
