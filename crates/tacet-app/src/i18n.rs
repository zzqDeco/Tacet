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

    pub fn code(self) -> &'static str {
        match self {
            Self::ZhCn => "zh-CN",
            Self::EnUs => "en-US",
        }
    }

    pub fn badge(self) -> &'static str {
        match self {
            Self::ZhCn => "中文",
            Self::EnUs => "EN",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::ZhCn => "简体中文",
            Self::EnUs => "English",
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
            Self::ZhCn => format!("第 {current_1based}/{total} 小节"),
            Self::EnUs => format!("Bar {current_1based}/{total}"),
        }
    }

    pub fn ribbon_header(self, badge: &str, bar_1based: usize, time: &str, key: &str) -> String {
        match self {
            Self::ZhCn => format!("{badge} · 第 {bar_1based} 小节 ({time} · 1={key})"),
            Self::EnUs => format!("{badge} · M{bar_1based} ({time} · 1={key})"),
        }
    }

    pub fn score_subtitle(self, composer: &str, key: &str, time: &str, bpm: u16) -> String {
        match self {
            Self::ZhCn => format!("{composer} · {key} 调 · {time} 拍 · ♩= {bpm}"),
            Self::EnUs => format!("{composer} · Key of {key} · {time} · ♩= {bpm}"),
        }
    }

    pub fn part_header(self, idx_1based: usize, name: &str, clef: &str) -> String {
        match self {
            Self::ZhCn => format!("声部 {idx_1based}：{name}（{clef} 谱号）"),
            Self::EnUs => format!("Part {idx_1based}: {name} ({clef} clef)"),
        }
    }

    pub fn source_view_title(self, dialect_name: &str) -> String {
        match self {
            Self::ZhCn => {
                format!("全谱投影源码（{dialect_name}）— 点击任意小节跳回实时乐谱编辑")
            }
            Self::EnUs => {
                format!("Full Projected Source ({dialect_name}) — Click any bar to jump to live engraving")
            }
        }
    }

    pub fn unsaved_prompt_title(self, title: &str) -> String {
        match self {
            Self::ZhCn => format!("保存对“{title}”的更改吗？"),
            Self::EnUs => format!("Save changes to \"{title}\"?"),
        }
    }

    pub fn toast_ready(self, midi_port: Option<&str>) -> String {
        match (self, midi_port) {
            (Self::ZhCn, Some(p)) => {
                format!("就绪 · MIDI: {p} · 输入音符实时制谱，按 ⌘↵ 试听，⌘? 查看快捷键")
            }
            (Self::ZhCn, None) => {
                "就绪 · 未连接 MIDI · 输入音符实时制谱，按 ⌘↵ 试听，⌘? 查看快捷键".to_owned()
            }
            (Self::EnUs, Some(p)) => {
                format!("Ready · MIDI: {p} · Type notes live, ⌘↵ Play, ⌘? Shortcuts")
            }
            (Self::EnUs, None) => {
                "Ready · MIDI: none · Type notes live, ⌘↵ Play, ⌘? Shortcuts".to_owned()
            }
        }
    }

    pub fn toast_saved(self, path: &str) -> String {
        match self {
            Self::ZhCn => format!("已保存 -> {path}"),
            Self::EnUs => format!("Saved -> {path}"),
        }
    }

    pub fn toast_opened(self, path: &str) -> String {
        match self {
            Self::ZhCn => format!("已打开 -> {path}"),
            Self::EnUs => format!("Opened -> {path}"),
        }
    }

    pub fn toast_exported(self, kind: &str, path: &str) -> String {
        match self {
            Self::ZhCn => format!("已导出 {kind} -> {path}"),
            Self::EnUs => format!("Exported {kind} -> {path}"),
        }
    }

    pub fn toast_error(self, action: &str, err: &str) -> String {
        match self {
            Self::ZhCn => format!("{action}失败：{err}"),
            Self::EnUs => format!("{action} failed: {err}"),
        }
    }

    pub fn toast_playing(self, bar_1based: usize, bpm: u16) -> String {
        match self {
            Self::ZhCn => format!("正在从第 {bar_1based} 小节播放（♩= {bpm} BPM）"),
            Self::EnUs => format!("Playing from measure {bar_1based} ({bpm} BPM)"),
        }
    }

    pub fn toast_stopped(self) -> String {
        match self {
            Self::ZhCn => "已停止播放".to_owned(),
            Self::EnUs => "Playback stopped".to_owned(),
        }
    }

    pub fn toast_selected_note(self, bar_1based: usize, pitch: &str) -> String {
        match self {
            Self::ZhCn => {
                format!("已选中第 {bar_1based} 小节 · {pitch}（上下拖拽或 ⌥↑/↓ 移调）")
            }
            Self::EnUs => {
                format!("Selected M{bar_1based} · {pitch} (drag up/down or Alt+↑/↓ to transpose)")
            }
        }
    }

    pub fn toast_selected_bar(self, bar_1based: usize) -> String {
        match self {
            Self::ZhCn => format!("已选中第 {bar_1based} 小节"),
            Self::EnUs => format!("Selected measure {bar_1based}"),
        }
    }

    pub fn toast_transposed(self, pitch: &str) -> String {
        match self {
            Self::ZhCn => format!("已移调 -> {pitch}"),
            Self::EnUs => format!("Transposed note -> {pitch}"),
        }
    }

    pub fn toast_mode_switched(self, mode_name: &str, is_vim: bool) -> String {
        match (self, is_vim) {
            (Self::ZhCn, true) => {
                "已切换到 Vim 步进模式（h/l 移动、j/k 移调、a-g 输入音符、1/2/4/8 时值）"
                    .to_owned()
            }
            (Self::EnUs, true) => {
                "Switched to Vim / Step mode (h/l move, j/k transpose, a-g enter notes, 1/2/4/8 duration)".to_owned()
            }
            (Self::ZhCn, false) => format!("已切换输入方言 -> {mode_name}"),
            (Self::EnUs, false) => format!("Switched authoring dialect -> {mode_name}"),
        }
    }

    pub fn toast_theme_switched(self, theme_name: &str) -> String {
        match self {
            Self::ZhCn => format!("已切换主题 -> {theme_name}"),
            Self::EnUs => format!("Theme -> {theme_name}"),
        }
    }

    pub fn toast_lang_switched(self) -> String {
        match self {
            Self::ZhCn => format!("界面语言已切换为{} ({})", self.display_name(), self.code()),
            Self::EnUs => format!(
                "Language switched to {} ({})",
                self.display_name(),
                self.code()
            ),
        }
    }

    pub fn toast_bar_added(self, total: usize) -> String {
        match self {
            Self::ZhCn => format!("已新增第 {total} 小节"),
            Self::EnUs => format!("Added measure {total}"),
        }
    }

    pub fn toast_bar_removed(self, remaining: usize) -> String {
        match self {
            Self::ZhCn => format!("已删除末尾小节（剩余 {remaining} 小节）"),
            Self::EnUs => format!("Removed last bar ({remaining} measures remaining)"),
        }
    }

    pub fn toast_min_one_bar(self) -> String {
        match self {
            Self::ZhCn => "乐谱至少需要保留 1 个小节".to_owned(),
            Self::EnUs => "Score must keep at least 1 measure".to_owned(),
        }
    }

    pub fn toast_octave_comp(self) -> String {
        match self {
            Self::ZhCn => "八度防崩已自动补偿后续音符八度".to_owned(),
            Self::EnUs => "Downstream octave guard compensated successor token".to_owned(),
        }
    }

    pub fn toast_octave_guard(self, enabled: bool) -> String {
        match (self, enabled) {
            (Self::ZhCn, true) => "已开启下游八度防崩保护".to_owned(),
            (Self::ZhCn, false) => "已关闭下游八度防崩（纯相对音高）".to_owned(),
            (Self::EnUs, true) => "Downstream octave guard ENABLED".to_owned(),
            (Self::EnUs, false) => "Downstream octave guard DISABLED (pure relative)".to_owned(),
        }
    }

    pub fn toast_new_tab(self, title: &str) -> String {
        match self {
            Self::ZhCn => format!("已新建标签页：{title}"),
            Self::EnUs => format!("Created new tab: {title}"),
        }
    }

    pub fn toast_loaded_template(self, title: &str) -> String {
        match self {
            Self::ZhCn => format!("已在新标签页打开模板：{title}"),
            Self::EnUs => format!("Opened template in new tab: {title}"),
        }
    }

    pub fn toast_metadata_updated(self) -> String {
        match self {
            Self::ZhCn => "已更新乐谱属性".to_owned(),
            Self::EnUs => "Updated score metadata".to_owned(),
        }
    }

    pub fn audio_backend_display(self, raw: &str) -> String {
        match self {
            Self::ZhCn => {
                if raw == "Headless Silent Clock" {
                    "静音时钟".to_owned()
                } else if let Some(rest) = raw.strip_prefix("Built-in Piano ") {
                    format!("内置钢琴 {rest}")
                } else {
                    raw.to_owned()
                }
            }
            Self::EnUs => raw.to_owned(),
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

/// One group of keyboard shortcuts rendered in the `⌘?` cheatsheet modal.
pub struct ShortcutGroup {
    pub title: &'static str,
    pub items: &'static [(&'static str, &'static str)],
}

/// Exhaustive compile-time-checked static string catalog for one locale.
pub struct Strings {
    // Native macOS Menu bar
    pub menu_file: &'static str,
    pub menu_edit: &'static str,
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
    pub keyboard_shortcuts: &'static str,
    pub switch_language: &'static str,
    pub quit: &'static str,

    // Compact toolbar / tab bar labels
    pub btn_open: &'static str,
    pub btn_save: &'static str,
    pub btn_svg: &'static str,
    pub btn_abc: &'static str,
    pub btn_add_bar: &'static str,
    pub btn_del_bar: &'static str,
    pub btn_play: &'static str,
    pub btn_stop: &'static str,
    pub btn_source: &'static str,
    pub btn_score: &'static str,
    pub btn_zen: &'static str,
    pub btn_exit_zen: &'static str,
    pub btn_apply: &'static str,
    pub btn_cancel: &'static str,
    pub btn_dont_save: &'static str,
    pub btn_edit_title: &'static str,

    // Sidebar sections & inspector
    pub sidebar_open_tabs: &'static str,
    pub sidebar_recent_files: &'static str,
    pub sidebar_no_recent: &'static str,
    pub sidebar_templates: &'static str,
    pub sidebar_inspector: &'static str,
    pub template_autumn: &'static str,
    pub template_ode: &'static str,
    pub template_minuet: &'static str,
    pub label_title: &'static str,
    pub label_composer: &'static str,
    pub label_key: &'static str,
    pub label_time: &'static str,
    pub label_tempo: &'static str,
    pub untitled_composer: &'static str,

    // Modes & themes
    pub mode_lily: &'static str,
    pub mode_jianpu: &'static str,
    pub mode_vim: &'static str,
    pub theme_classic: &'static str,
    pub theme_realbook: &'static str,
    pub theme_midnight: &'static str,

    // Inline measure ribbon & metadata editor
    pub inline_placeholder_lily: &'static str,
    pub inline_placeholder_jianpu: &'static str,
    pub octave_guard_on: &'static str,
    pub octave_guard_off: &'static str,
    pub inline_quick_guide: &'static str,
    pub source_view_hint: &'static str,
    pub meta_title_placeholder: &'static str,
    pub meta_composer_placeholder: &'static str,

    // Status bar & dialogs
    pub status_unsaved: &'static str,
    pub status_saved: &'static str,
    pub status_untitled: &'static str,
    pub unsaved_prompt_detail: &'static str,
    pub open_dialog_prompt: &'static str,

    // Shortcuts modal
    pub shortcuts_modal_title: &'static str,
    pub shortcuts_modal_subtitle: &'static str,
    pub shortcuts_modal_close_hint: &'static str,
    pub shortcut_groups: &'static [ShortcutGroup],
}

static ZH_SHORTCUT_GROUPS: &[ShortcutGroup] = &[
    ShortcutGroup {
        title: "文件与标签页",
        items: &[
            ("⌘N / ⌘T", "新建空白乐谱标签页"),
            ("⌘O", "打开 .tacet / .abc 乐谱文件"),
            ("⌘S", "保存当前标签页"),
            ("⇧⌘S", "另存为新文件"),
            ("⌘E / ⇧⌘E", "导出矢量 SVG / ABC 文本谱"),
            ("⌘W", "关闭当前标签页"),
            ("⌃Tab / ⇧⌘]", "切换到下一个标签页"),
            ("⌃⇧Tab / ⇧⌘[", "切换到上一个标签页"),
            ("⌘1 – ⌘9", "快速切换到第 1–9 个标签页"),
        ],
    },
    ShortcutGroup {
        title: "编辑与小节",
        items: &[
            ("⌘Z / ⇧⌘Z", "撤销 / 重做"),
            ("⌘I", "编辑乐谱标题与作曲者"),
            ("⇧⌘M", "在末尾新增一个小节"),
            ("⇧⌘⌫", "删除最后一个小节"),
            ("⇧⌘G", "切换相对音高“八度防崩”"),
            ("Enter / Esc", "聚焦或收起内联小节输入条"),
            ("| 或 Tab", "输入条内跳至下一小节（末节自动追加）"),
            ("⇧Tab", "输入条内返回上一小节"),
        ],
    },
    ShortcutGroup {
        title: "音高与导航",
        items: &[
            ("⌥↑ / ⌥↓", "选中音符自然音阶上下移调"),
            ("⌘↑ / ⌘↓", "选中音符上下移动八度"),
            ("← / →", "画布模式切换上/下一个音符"),
            ("⌥← / ⌥→ 或 [ / ]", "画布模式切换上/下一个小节"),
            ("拖拽音符", "鼠标上下拖动直接改音高并实时试听"),
        ],
    },
    ShortcutGroup {
        title: "视图、语言与播放",
        items: &[
            ("⌘↵ / Space", "开始 / 停止播放（当前小节起）"),
            ("⇧⌘↵", "从第 1 小节从头播放"),
            ("⌘D / ⌃1 ⌃2 ⌃3", "循环或直达 LilyPond / 简谱 / Vim 模式"),
            ("⌘/", "切换实时五线谱与全谱投影源码"),
            ("⌘B", "展开 / 折叠左侧边栏与属性面板"),
            ("⇧⌘F", "切换沉浸式无干扰专注模式"),
            ("⌥⌘T", "切换古典 / 爵士 / 午夜主题"),
            ("⌘= / ⌘- / ⌘0", "放大 / 缩小 / 重置谱面缩放"),
            ("⇧⌘L", "实时切换 简体中文 / English"),
            ("⌘? / F1", "打开 / 关闭快捷键速查面板"),
        ],
    },
    ShortcutGroup {
        title: "Vim 步进模式（⌃3 进入）",
        items: &[
            ("h / l", "向左 / 向右移动光标音符"),
            ("j / k", "降低 / 升高一个自然音阶"),
            ("a – g / r", "直接输入音名或休止符"),
            (
                "1 / 2 / 4 / 8 / 6",
                "切换全 / 二分 / 四分 / 八分 / 十六分音符",
            ),
            (". / t", "切换附点 / 延音线"),
        ],
    },
];

static EN_SHORTCUT_GROUPS: &[ShortcutGroup] = &[
    ShortcutGroup {
        title: "Files & Tabs",
        items: &[
            ("⌘N / ⌘T", "New blank score tab"),
            ("⌘O", "Open .tacet / .abc file"),
            ("⌘S", "Save active tab"),
            ("⇧⌘S", "Save As…"),
            ("⌘E / ⇧⌘E", "Export vector SVG / ABC"),
            ("⌘W", "Close active tab"),
            ("⌃Tab / ⇧⌘]", "Next open tab"),
            ("⌃⇧Tab / ⇧⌘[", "Previous open tab"),
            ("⌘1 – ⌘9", "Jump to tab 1–9"),
        ],
    },
    ShortcutGroup {
        title: "Editing & Measures",
        items: &[
            ("⌘Z / ⇧⌘Z", "Undo / Redo"),
            ("⌘I", "Edit score title & composer"),
            ("⇧⌘M", "Append empty measure"),
            ("⇧⌘⌫", "Delete last measure"),
            ("⇧⌘G", "Toggle downstream octave guard"),
            ("Enter / Esc", "Open or dismiss inline measure ribbon"),
            ("| or Tab", "Advance to next bar (auto-appends at end)"),
            ("⇧Tab", "Jump to previous bar"),
        ],
    },
    ShortcutGroup {
        title: "Pitch & Navigation",
        items: &[
            ("⌥↑ / ⌥↓", "Transpose selected note up/down a step"),
            ("⌘↑ / ⌘↓", "Transpose selected note up/down an octave"),
            ("← / →", "Select previous / next note on canvas"),
            (
                "⌥← / ⌥→ or [ / ]",
                "Select previous / next measure on canvas",
            ),
            ("Drag Note", "Drag note vertically with live audio preview"),
        ],
    },
    ShortcutGroup {
        title: "View, Language & Playback",
        items: &[
            ("⌘↵ / Space", "Play / Stop from active measure"),
            ("⇧⌘↵", "Play from measure 1"),
            ("⌘D / ⌃1 ⌃2 ⌃3", "Cycle or jump to Lily / Jianpu / Vim"),
            ("⌘/", "Toggle WYSIWYM Score / Projected Source"),
            ("⌘B", "Toggle left sidebar & score inspector"),
            ("⇧⌘F", "Toggle distraction-free Focus Mode"),
            ("⌥⌘T", "Cycle Classic / Real Book / Midnight theme"),
            ("⌘= / ⌘- / ⌘0", "Zoom In / Zoom Out / Reset 100%"),
            ("⇧⌘L", "Toggle English / 简体中文 live"),
            ("⌘? / F1", "Open / close keyboard shortcuts guide"),
        ],
    },
    ShortcutGroup {
        title: "Vim Step Mode (⌃3)",
        items: &[
            ("h / l", "Move selection left / right"),
            ("j / k", "Transpose note down / up one diatonic step"),
            ("a – g / r", "Insert pitch or rest"),
            (
                "1 / 2 / 4 / 8 / 6",
                "Select whole / half / quarter / 8th / 16th",
            ),
            (". / t", "Toggle dot / tie"),
        ],
    },
];

static ZH_CN: Strings = Strings {
    menu_file: "文件",
    menu_edit: "编辑",
    menu_authoring: "制谱",
    menu_view: "视图",
    menu_playback: "播放",
    menu_help: "帮助",

    new_tab: "新建乐谱标签页",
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
    edit_metadata: "编辑标题与作者…",
    append_measure: "新增小节",
    delete_last_measure: "删除末尾小节",
    cycle_dialect: "切换输入方言",
    transpose_step_up: "升高自然音阶",
    transpose_step_down: "降低自然音阶",
    transpose_octave_up: "升高八度",
    transpose_octave_down: "降低八度",
    toggle_octave_guard: "切换八度防崩保护",
    toggle_sidebar: "显示 / 隐藏侧边栏",
    toggle_focus_mode: "专注模式",
    toggle_source_view: "切换源码视图",
    cycle_theme: "切换配色与字体主题",
    zoom_in: "放大谱面",
    zoom_out: "缩小谱面",
    zoom_reset: "重置为 100%",
    play_stop: "播放 / 停止",
    play_from_start: "从第 1 小节播放",
    keyboard_shortcuts: "快捷键速查…",
    switch_language: "切换语言 (中文 / English)",
    quit: "退出 Tacet",

    btn_open: "打开",
    btn_save: "保存",
    btn_svg: "SVG",
    btn_abc: "ABC",
    btn_add_bar: "+ 小节",
    btn_del_bar: "- 小节",
    btn_play: "▶ 播放",
    btn_stop: "■ 停止",
    btn_source: "源码 ⌘/",
    btn_score: "乐谱 ⌘/",
    btn_zen: "专注",
    btn_exit_zen: "退出专注模式 (⇧⌘F)",
    btn_apply: "应用",
    btn_cancel: "取消",
    btn_dont_save: "不保存",
    btn_edit_title: "✎ 编辑标题 / 作者",

    sidebar_open_tabs: "打开的标签页",
    sidebar_recent_files: "最近文件",
    sidebar_no_recent: "暂无最近打开的文件",
    sidebar_templates: "示例模板（新标签打开）",
    sidebar_inspector: "乐谱属性",
    template_autumn: "秋叶练习曲 (Autumn Leaves)",
    template_ode: "欢乐颂 (Ode to Joy)",
    template_minuet: "G大调小步舞曲（双声部）",
    label_title: "标题",
    label_composer: "作曲",
    label_key: "调号",
    label_time: "拍号",
    label_tempo: "速度",
    untitled_composer: "作曲者",

    mode_lily: "LilyPond 相对",
    mode_jianpu: "简谱 首调",
    mode_vim: "Vim 步进",
    theme_classic: "古典雕版",
    theme_realbook: "爵士手写",
    theme_midnight: "午夜工作台",

    inline_placeholder_lily: "输入相对音高（如 c4 d8 e f# g2 · 按 | 或 Tab 下一小节）",
    inline_placeholder_jianpu: "输入首调简谱（如 [C] 1 2 3_ 4_ 5 · 按 | 或 Tab 下一小节）",
    octave_guard_on: "八度防崩 开",
    octave_guard_off: "八度防崩 关",
    inline_quick_guide:
        "实时输入音符 · | / Tab 下一小节 · ⇧Tab 上一小节 · ⌘↵ 播放 · 拖拽或 ⌥↑/↓ 移调 · ⌘? 全部快捷键",
    source_view_hint: "⌘D 切换输入方言 · ⌘/ 返回实时乐谱 · 点击任意小节直接编辑",
    meta_title_placeholder: "输入乐谱标题…",
    meta_composer_placeholder: "输入作曲 / 编曲者…",

    status_unsaved: "● 未保存",
    status_saved: "✓ 已保存",
    status_untitled: "未保存文档",
    unsaved_prompt_detail: "如果不保存，该标签页中未写入磁盘的修改将会丢失。",
    open_dialog_prompt: "选择 .tacet 或 .abc 乐谱文件",

    shortcuts_modal_title: "快捷键速查",
    shortcuts_modal_subtitle: "所有编辑器命令同时支持顶部 macOS 菜单栏与全局快捷键",
    shortcuts_modal_close_hint: "按 Esc 或点击空白处关闭",
    shortcut_groups: ZH_SHORTCUT_GROUPS,
};

static EN_US: Strings = Strings {
    menu_file: "File",
    menu_edit: "Edit",
    menu_authoring: "Authoring",
    menu_view: "View",
    menu_playback: "Playback",
    menu_help: "Help",

    new_tab: "New Score Tab",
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
    edit_metadata: "Edit Title & Composer…",
    append_measure: "Append Measure",
    delete_last_measure: "Delete Last Measure",
    cycle_dialect: "Cycle Authoring Dialect",
    transpose_step_up: "Transpose Step Up",
    transpose_step_down: "Transpose Step Down",
    transpose_octave_up: "Transpose Octave Up",
    transpose_octave_down: "Transpose Octave Down",
    toggle_octave_guard: "Toggle Downstream Octave Guard",
    toggle_sidebar: "Toggle Sidebar",
    toggle_focus_mode: "Focus Mode",
    toggle_source_view: "Toggle Source View",
    cycle_theme: "Cycle Theme",
    zoom_in: "Zoom In",
    zoom_out: "Zoom Out",
    zoom_reset: "Actual Size (100%)",
    play_stop: "Play / Stop",
    play_from_start: "Play from Beginning",
    keyboard_shortcuts: "Keyboard Shortcuts…",
    switch_language: "Switch Language (EN / 中文)",
    quit: "Quit Tacet",

    btn_open: "Open",
    btn_save: "Save",
    btn_svg: "SVG",
    btn_abc: "ABC",
    btn_add_bar: "+ Bar",
    btn_del_bar: "- Bar",
    btn_play: "▶ Play",
    btn_stop: "■ Stop",
    btn_source: "Source ⌘/",
    btn_score: "Score ⌘/",
    btn_zen: "Focus",
    btn_exit_zen: "Exit Focus Mode (⇧⌘F)",
    btn_apply: "Apply",
    btn_cancel: "Cancel",
    btn_dont_save: "Don't Save",
    btn_edit_title: "✎ Edit Title / Composer",

    sidebar_open_tabs: "OPEN TABS",
    sidebar_recent_files: "RECENT FILES",
    sidebar_no_recent: "No recent files yet",
    sidebar_templates: "TEMPLATES (NEW TAB)",
    sidebar_inspector: "SCORE INSPECTOR",
    template_autumn: "Autumn Leaves Etude",
    template_ode: "Ode to Joy",
    template_minuet: "Minuet in G (2-Part)",
    label_title: "Title",
    label_composer: "Composer",
    label_key: "Key",
    label_time: "Meter",
    label_tempo: "Tempo",
    untitled_composer: "Composer",

    mode_lily: "Lily-Relative",
    mode_jianpu: "Jianpu 首调",
    mode_vim: "Vim / Step",
    theme_classic: "Classic",
    theme_realbook: "Real Book",
    theme_midnight: "Midnight",

    inline_placeholder_lily: "Type relative notes (e.g. c4 d8 e f# g2 · | or Tab next bar)",
    inline_placeholder_jianpu: "Type movable-do Jianpu (e.g. [C] 1 2 3_ 4_ 5 · | or Tab next bar)",
    octave_guard_on: "Octave Guard ON",
    octave_guard_off: "Octave Guard OFF",
    inline_quick_guide:
        "Type notes live · | / Tab next bar · ⇧Tab prev · ⌘↵ Play · Drag or ⌥↑/↓ transpose · ⌘? Shortcuts",
    source_view_hint: "⌘D switch dialect · ⌘/ back to WYSIWYM · Click any bar to edit",
    meta_title_placeholder: "Score title…",
    meta_composer_placeholder: "Composer / arranger…",

    status_unsaved: "● Unsaved",
    status_saved: "✓ Saved",
    status_untitled: "Unsaved draft",
    unsaved_prompt_detail: "Your unsaved edits in this tab will be lost if you don't save.",
    open_dialog_prompt: "Choose .tacet or .abc score files",

    shortcuts_modal_title: "Keyboard Shortcuts",
    shortcuts_modal_subtitle:
        "Every command is also available from the native macOS Menu Bar",
    shortcuts_modal_close_hint: "Press Esc or click outside to close",
    shortcut_groups: EN_SHORTCUT_GROUPS,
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
    fn both_locales_populate_complete_catalog_and_shortcuts() {
        for loc in [Locale::ZhCn, Locale::EnUs] {
            let s = tr(loc);
            assert!(!s.menu_file.is_empty());
            assert!(!s.new_tab.is_empty());
            assert!(!s.save.is_empty());
            assert!(!s.shortcuts_modal_title.is_empty());
            assert!(s.shortcut_groups.len() >= 5);
            for g in s.shortcut_groups {
                assert!(!g.title.is_empty());
                assert!(!g.items.is_empty());
                for (keys, desc) in g.items {
                    assert!(!keys.is_empty() && !desc.is_empty());
                }
            }
            assert!(!loc.untitled_title(1).is_empty());
            assert!(!loc.unsaved_prompt_title("Demo").is_empty());
        }
    }
}
