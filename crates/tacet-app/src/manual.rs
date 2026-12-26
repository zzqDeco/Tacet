//! Complete chapter-organized bilingual (`zh-CN` & `en-US`) User Manual
//! housed inside macOS Menu Bar `Tacet -> 关于 Tacet（用户手册）…` / `About Tacet (User Manual)…`.

use crate::i18n::Locale;

/// One structured section inside a User Manual chapter.
pub struct ManualSection {
    pub heading: &'static str,
    pub paragraphs: &'static [&'static str],
    pub table: &'static [(&'static str, &'static str)],
    pub code_example: Option<&'static str>,
}

/// One top-level chapter rendered in the About & User Manual reader.
pub struct ManualChapter {
    pub number: &'static str,
    pub title: &'static str,
    pub subtitle: &'static str,
    pub sections: &'static [ManualSection],
}

static ZH_CHAPTERS: &[ManualChapter] = &[
    ManualChapter {
        number: "第一章",
        title: "设计理念与极简工作区",
        subtitle: "像 Typora 一样写作乐谱：零编辑按钮、零排版跳动、专注音符本身",
        sections: &[
            ManualSection {
                heading: "所写即所见，零布局跳动（WYSIWYM）",
                paragraphs: &[
                    "Tacet 将传统乐谱软件中繁杂的工具栏、属性面板和引导文案全部移除，仅保留顶部的多文档标签栏、居中的高精雕版谱纸与底部极简状态行。",
                    "当光标落入任意小节时，五线谱本身绝不会塌缩为原始源码，而是在当前谱行正下方平滑浮现单行内联输入条，输入每个音符的瞬间上方五线谱即以 120 FPS 矢量重排。",
                ],
                table: &[
                    ("顶部标签栏", "管理多个同时打开的乐谱；未保存的修改以实心圆点 ● 标记，撤销回已保存状态时圆点自动消失。"),
                    ("中央雕版谱纸", "内嵌 Bravura 与 Petaluma 两套 SMuFL 矢量字体，所有编辑均可通过直接点击谱面或快捷键完成。"),
                    ("专注模式 (⇧⌘F)", "隐藏标签栏与状态行，进入纯粹无干扰的纸面写作视图；按 Esc 或 ⇧⌘F 退出。"),
                    ("全谱源码视图 (⌘/)", "按当前输入方言即时投影整首乐谱的可编辑小节列表，点击任意小节即可跳回五线谱对应位置。"),
                    ("文件侧边栏 (⌘B)", "默认收起；需要时按 ⌘B 呼出，快速切换打开的标签页、最近文件与示例模板。"),
                ],
                code_example: None,
            },
            ManualSection {
                heading: "双语界面与主题配色",
                paragraphs: &[
                    "Tacet 内置简体中文与 English 完整双语支持，默认自动跟随 macOS 系统语言，也可通过顶部菜单栏「Tacet → 语言」或快捷键 ⇧⌘L 实时无重启切换。",
                    "主题配色与乐谱字体联动：古典雕版（Bravura）、爵士手写（Petaluma）、午夜工作台（暗色 Bravura），均可在菜单栏「Tacet → 主题」或按 ⌥⌘T 切换并自动持久化。",
                ],
                table: &[],
                code_example: None,
            },
        ],
    },
    ManualChapter {
        number: "第二章",
        title: "乐谱直接点击与鼠标手势",
        subtitle: "无需寻找工具栏按钮，直接在五线谱与谱头元素上完成全部微调",
        sections: &[
            ManualSection {
                heading: "音符与小节交互",
                paragraphs: &[
                    "五线谱上的每一个音符头与小节区域都可以直接响应点击、拖拽、右键与修饰键手势，每次修改均自动进入原子撤销栈（⌘Z / ⇧⌘Z）并同步更新内联文本。",
                ],
                table: &[
                    ("左键单击音符", "选中音符、钢琴即时发声试听，并在当前行下方打开内联输入条且将光标精准对齐到该音符词元。"),
                    ("上下拖拽音符", "沿当前调号自然音阶实时拖拽移调，五线谱与钢琴音高同步反馈。"),
                    ("右键单击音符", "循环切换当前音符的基础时值：四分 → 八分 → 二分 → 十六分 → 全音符（保留附点）。"),
                    ("左键双击音符", "为该音符开启或取消附点时值（.）。"),
                    ("⌥ + 左键单击音符", "为该音符开启或取消连接到下一个同音高音符的延音线（~）。"),
                    ("单击小节空白处", "将光标定位至该小节并展开内联输入条。"),
                    ("单击谱纸四周留白", "自动提交表头修改并收起内联输入条，回归纯粹的乐谱阅读状态。"),
                ],
                code_example: None,
            },
            ManualSection {
                heading: "谱头信息原地交互（标题、作曲、调号、拍号、速度）",
                paragraphs: &[
                    "乐谱顶部居中的标题、作曲者、调号、拍号与速度标记全部支持原地点击编辑，无需弹窗或确认按钮。",
                ],
                table: &[
                    ("单击乐谱标题 / 作曲者", "原地进入无框文本编辑；按 Tab / ⇧Tab 在标题、作曲、速度间流转，Enter 或点击谱纸空白处提交，Esc 取消。"),
                    ("单击调号 (如 1=G)", "左键沿五度圈向升号方向切换（C→G→D…），右键或 ⇧+左键向降号方向切换（C→F→B♭…）。"),
                    ("单击拍号 (如 4/4)", "左键正向循环常用拍号（4/4、3/4、2/4、6/8、12/8、5/4），右键或 ⇧+左键反向循环。"),
                    ("单击速度 (如 ♩=116)", "左键原地输入精确 BPM 数值（30–280）后按 Enter 提交；右键减慢 4 BPM，⇧+右键加快 4 BPM。"),
                ],
                code_example: None,
            },
        ],
    },
    ManualChapter {
        number: "第三章",
        title: "LilyPond 相对音高方言 (⌃1)",
        subtitle: "高效键盘制谱核心：就近四度规则、内联绝对八度锚点与下游八度防崩",
        sections: &[
            ManualSection {
                heading: "相对音高与防八度雪崩机制",
                paragraphs: &[
                    "LilyPond 相对音高模式根据前一个音符自动选择距离在四度以内的最近八度，大幅减少八度标记输入。需要跨越高八度或低八度时，分别在音名后加单引号 ' 或逗号 ,。",
                    "随时可写入显式绝对八度锚点（如 c5、g3）强行钉住参考音高。开启「下游八度防崩保护 (⇧⌘G)」后，当你回改小节中段某个音符导致跨度变化时，引擎会自动为紧随其后的音符补上 ' 或 , 补偿，确保后文所有小节绝不发生连锁跑偏。",
                ],
                table: &[
                    ("c d e f g a b", "相对前音就近四度定音；后接 ' 升八度、, 降八度。"),
                    ("c5 / f#3 / bb4", "内联绝对八度锚点，显式锁定该音符与后续参考八度。"),
                    ("# / is、b / es、n", "升号、降号与还原号。"),
                    ("1 2 4 8 16 32 与 .", "全/二/四/八/十六/三十二分音符与附点；省略数字时自动沿用上一音符时值。"),
                    ("r4 / <c e g>2", "休止符与柱式和弦。"),
                    ("[Am7] / ~ / ( ... )", "上方和弦标记、延音线与连音线（圆滑线）。"),
                    ("| 或 Tab 或 Enter", "跳至下一小节；位于全曲最后小节时自动追加一个新空白小节。"),
                    ("⇧Tab", "返回上一小节继续编辑。"),
                ],
                code_example: Some(
                    "M1: [Am7] r4 e4/4( f# g)   |   M2: [D7] c'2. b8 a\n\
                     M3: [Gmaj7] b2 g4 e        |   M4: [Cmaj7] a1",
                ),
            },
        ],
    },
    ManualChapter {
        number: "第四章",
        title: "首调简谱方言 (⌃2)",
        subtitle: "按当前调号自然音级输入 1–7，与五线谱双向无损互转",
        sections: &[
            ManualSection {
                heading: "语法规则与无损镜头融合",
                paragraphs: &[
                    "首调简谱模式根据当前乐谱调号（如 1=G 或 1=C）将 1–7 实时映射为对应调式的音高并直接雕版为标准五线谱，同时保留未在简谱文本中展开的力度记号、奏法标记与其他声部数据。",
                ],
                table: &[
                    ("1 2 3 4 5 6 7", "当前调式的自然音级（Do Re Mi Fa Sol La Si）。"),
                    ("0 与 -", "0 为四分休止符；音符后加空格与 - 表示延长一拍（如 5 - 为二分音符）。"),
                    ("_ 与 __ 与 .", "下划线 _ 表示八分音符，__ 表示十六分音符，. 表示附点。"),
                    ("' 与 ,", "高八度点与低八度点（可叠写如 1''）。"),
                    ("#1 / b3 / 4#", "临时升降变音记号。"),
                    ("[Cmaj7] / [Dm7]", "附着于该拍位置上方的爵士/流行和弦标记。"),
                ],
                code_example: Some(
                    "1=C (4/4):  [C] 3 3 4 5   |   [G] 5 4 3 2   |   [Am] 1 1 2 3   |   [G] 3. 2_ 2 -",
                ),
            },
        ],
    },
    ManualChapter {
        number: "第五章",
        title: "Vim 步进模式与 MIDI 录入 (⌃3)",
        subtitle: "纯单键模态步进编辑与 USB-MIDI 键盘即插即用",
        sections: &[
            ManualSection {
                heading: "Vim 步进键盘命令",
                paragraphs: &[
                    "按 ⌃3（或 ⌘D 循环）切换到 Vim 步进模式后，内联输入条自动收起，焦点落在五线谱画布上，所有单键命令直接作用于当前高亮的音符光标。",
                ],
                table: &[
                    ("h / l", "向左 / 向右移动选中音符（跨小节连续移动）。"),
                    ("[ / ] 或 ⌥← / ⌥→", "跳转至上一小节 / 下一小节。"),
                    ("j / k", "将选中音符沿调号降低 / 升高一个自然音阶。"),
                    ("a – g / r", "按当前预设时值直接填入对应音名或休止符。"),
                    ("1 / 2 / 4 / 8 / 6", "切换当前录入时值：全 / 二分 / 四分 / 八分 / 十六分音符。"),
                    (". / t", "为选中音符切换附点或延音线。"),
                ],
                code_example: None,
            },
            ManualSection {
                heading: "硬件 MIDI 键盘步进输入",
                paragraphs: &[
                    "Tacet 启动时会自动侦测首个可用的 CoreMIDI 输入端口。在 Vim 步进模式下弹奏实体 MIDI 键盘即可实时听见内置钢琴试听音色并将音高直接写入光标位置。",
                ],
                table: &[],
                code_example: None,
            },
        ],
    },
    ManualChapter {
        number: "第六章",
        title: "多标签、文件格式与命令行",
        subtitle: "无损规范格式 .tacet、ABC 互操作与矢量出版级 SVG 导出",
        sections: &[
            ManualSection {
                heading: "多标签文档管理",
                paragraphs: &[
                    "每个标签页维护独立的乐谱文档、撤销栈与修改指纹。保存过的文件按 ⌘S 原地写入，新建未命名标签页首次保存时弹出原生 macOS 保存对话框；关闭存在未保存改动的标签页前会弹出系统确认框。",
                ],
                table: &[
                    (".tacet（默认规范格式）", "完整无损保存多声部、和弦、连线、力度、奏法与调拍元数据的文本格式，友好适配 Git 版本管理。"),
                    (".abc（ABC 乐谱格式）", "支持 ⌘O 直接导入与 ⇧⌘E 导出，便于与其他开源乐谱工具交换。"),
                    (".svg（独立矢量导出）", "通过 ⌘E 导出；所有 SMuFL 音符字形均已转换为纯矢量路径，任意浏览器与排版软件无需安装字体即可高清打开。"),
                ],
                code_example: Some(
                    "# 命令行打开指定乐谱或强制语言\n\
                     tacet score.tacet --lang zh-CN\n\n\
                     # 无头命令行直接导出出版级矢量 SVG\n\
                     tacet --export-svg score.tacet output.svg",
                ),
            },
            ManualSection {
                heading: "偏好设置与诊断日志",
                paragraphs: &[
                    "语言、主题、默认输入方言、八度防崩开关与最近文件列表自动保存于 ~/Library/Application Support/Tacet/preferences.json；若发生异常，诊断堆栈会记录在 ~/Library/Logs/Tacet/panic.log。",
                ],
                table: &[],
                code_example: None,
            },
        ],
    },
    ManualChapter {
        number: "第七章",
        title: "全量快捷键速查表",
        subtitle: "所有命令同时收录于顶部 macOS 原生菜单栏",
        sections: &[
            ManualSection {
                heading: "文件与多标签页",
                paragraphs: &[],
                table: &[
                    ("⌘N / ⌘T", "新建空白乐谱标签页"),
                    ("⌘O", "打开 .tacet / .abc 文件（已打开文件自动聚焦去重）"),
                    ("⌘S / ⇧⌘S", "保存 / 另存为…"),
                    ("⌘E / ⇧⌘E", "导出矢量 SVG / 导出 ABC 文本谱"),
                    ("⌥⌘R", "在 Finder 中显示当前文件"),
                    ("⌘W", "关闭当前标签页"),
                    ("⌃Tab / ⇧⌘]", "切换到下一个标签页"),
                    ("⌃⇧Tab / ⇧⌘[", "切换到上一个标签页"),
                    ("⌘1 – ⌘9", "快速跳转到第 1–9 个标签页（⌘9 跳至末页）"),
                ],
                code_example: None,
            },
            ManualSection {
                heading: "乐谱编辑、音高与谱头属性",
                paragraphs: &[],
                table: &[
                    ("⌘Z / ⇧⌘Z (⌘Y)", "撤销 / 重做"),
                    ("⌘I", "原地编辑乐谱标题、作曲者与速度"),
                    ("⇧⌘M / ⇧⌘⌫", "末尾新增小节 / 删除最后一个小节"),
                    ("⌥↑ / ⌥↓", "选中音符沿调号升高 / 降低自然音阶"),
                    ("⌘↑ / ⌘↓", "选中音符升高 / 降低八度"),
                    ("⌥D", "循环切换选中音符时值（四分/八分/二分/十六分/全音符）"),
                    ("⌥. / ⌥T", "为选中音符切换附点 / 延音线"),
                    ("⌃⌥↑ / ⌃⌥↓", "调号沿五度圈升号 (+♯) / 降号 (+♭) 移调"),
                    ("⌃⌥M", "循环切换拍号（4/4、3/4、2/4、6/8、12/8、5/4）"),
                    ("⌃⌥= / ⌃⌥-", "速度加快 / 减慢 4 BPM"),
                    ("← / → 与 [ / ]", "画布模式下切换上/下一个音符与上/下一个小节"),
                    ("Enter / Esc", "打开内联输入条 / 逐层收起弹窗、输入条或专注模式"),
                ],
                code_example: None,
            },
            ManualSection {
                heading: "输入模式、视图、播放与系统",
                paragraphs: &[],
                table: &[
                    ("⌘↵ / Space", "从当前小节开始播放 / 停止播放"),
                    ("⇧⌘↵", "从第 1 小节从头播放"),
                    ("⌘D / ⌃1 ⌃2 ⌃3", "循环或直达 LilyPond / 首调简谱 / Vim 步进"),
                    ("⇧⌘G", "开启 / 关闭下游八度防崩保护"),
                    ("⌘/", "切换实时五线谱与全谱投影源码视图"),
                    ("⇧⌘F / ⌘B", "切换专注模式 / 切换左侧文件侧边栏"),
                    ("⌥⌘T", "切换古典雕版 / 爵士手写 / 午夜工作台主题"),
                    ("⌘= / ⌘- / ⌘0", "放大 / 缩小 / 重置 100% 谱面缩放"),
                    ("⇧⌘L", "实时切换 简体中文 / English"),
                    ("⌘? / F1", "打开 / 关闭「关于 Tacet 与用户手册」"),
                    ("⌘Q", "退出 Tacet"),
                ],
                code_example: None,
            },
        ],
    },
];

static EN_CHAPTERS: &[ManualChapter] = &[
    ManualChapter {
        number: "Chapter 1",
        title: "Philosophy & Minimalist Workspace",
        subtitle: "Score writing inspired by Typora: zero editing buttons, zero layout shift",
        sections: &[
            ManualSection {
                heading: "Zero-Layout-Shift WYSIWYM",
                paragraphs: &[
                    "Tacet strips away cluttered ribbons, property buttons, and tutorial banners, leaving only a clean multi-document tab strip, centered high-resolution engraved paper, and a whisper-quiet footer.",
                    "When you focus any measure, the engraved staff never collapses into raw text. A compact single-line inline input appears cleanly beneath the active system while the staff above re-engraves live at 120 FPS.",
                ],
                table: &[
                    ("Tab Strip", "Work across multiple open scores. Unsaved edits show a ● dot that clears automatically if you undo back to the saved state."),
                    ("Engraved Sheet", "Embedded Bravura and Petaluma SMuFL vector fonts. Edit directly by clicking/dragging the score or via keyboard shortcuts."),
                    ("Focus Mode (⇧⌘F)", "Hides tabs and footer for pure edge-to-edge sheet music. Press Esc or ⇧⌘F to exit."),
                    ("Source View (⌘/)", "Projects every measure in your active authoring dialect. Click any row to jump back to live engraving."),
                    ("File Drawer (⌘B)", "Hidden by default; press ⌘B to browse open tabs, recent files, and starter templates."),
                ],
                code_example: None,
            },
            ManualSection {
                heading: "Bilingual Localization & Themes",
                paragraphs: &[
                    "Tacet supports complete Simplified Chinese and English localization, auto-detecting your macOS preferred language on launch. Switch live at any time from Menu Bar 'Tacet → Language' or with ⇧⌘L.",
                    "Choose from Classic Engraving (Bravura), Real Book Jazz (Petaluma), and Midnight Studio (dark Bravura) via 'Tacet → Theme' or ⌥⌘T.",
                ],
                table: &[],
                code_example: None,
            },
        ],
    },
    ManualChapter {
        number: "Chapter 2",
        title: "Direct Score Click & Mouse Gestures",
        subtitle: "Sculpt pitches, rhythms, and score metadata directly on the sheet music",
        sections: &[
            ManualSection {
                heading: "Staff, Measure & Note Gestures",
                paragraphs: &[
                    "Every notehead and measure on the engraved paper responds directly to pointer interactions. Every gesture records an atomic undoable transaction (⌘Z / ⇧⌘Z) and keeps the inline text synchronized.",
                ],
                table: &[
                    ("Left-Click Note", "Selects the note, plays a piano preview, and opens the inline input aligned to that note's token."),
                    ("Vertical Drag Note", "Scrubs pitch diatonically step-by-step in the active key with live engraving and audio preview."),
                    ("Right-Click Note", "Cycles base rhythmic duration: Quarter → Eighth → Half → Sixteenth → Whole (preserving dots)."),
                    ("Double-Click Note", "Toggles dotted duration (.) on the clicked note."),
                    ("⌥ + Left-Click Note", "Toggles a tie (~) to the following note."),
                    ("Click Empty Measure", "Focuses that bar and opens its inline measure input."),
                    ("Click Paper Margin", "Commits any inline header edit and dismisses the inline input for unobstructed reading."),
                ],
                code_example: None,
            },
            ManualSection {
                heading: "In-Place Score Header Editing",
                paragraphs: &[
                    "Click directly on any element of the centered score header—Title, Composer, Key, Meter, or Tempo—to edit in place without dialogs or buttons.",
                ],
                table: &[
                    ("Click Title / Composer", "Edits inline in place. Tab / ⇧Tab cycles Title → Composer → Tempo; Enter or clicking outside commits; Esc cancels."),
                    ("Click Key (e.g. 1=G)", "Left-click steps +♯ around the circle of fifths; Right-click or ⇧+Left-click steps +♭."),
                    ("Click Meter (e.g. 4/4)", "Left-click cycles common meters (4/4, 3/4, 2/4, 6/8, 12/8, 5/4); Right-click or ⇧+Click reverses."),
                    ("Click Tempo (♩=116)", "Left-click edits exact BPM inline (30–280) + Enter; Right-click steps −4 BPM, ⇧+Right-click steps +4 BPM."),
                ],
                code_example: None,
            },
        ],
    },
    ManualChapter {
        number: "Chapter 3",
        title: "LilyPond Relative Pitch (⌃1)",
        subtitle: "Fast keyboard entry with nearest-fourth resolution & downstream octave guard",
        sections: &[
            ManualSection {
                heading: "Anchored Relative Pitch & Downstream Guard",
                paragraphs: &[
                    "Each pitch resolves to the nearest fourth relative to the previous note, minimizing octave marks. Use ' to raise an octave or , to lower an octave.",
                    "Write an inline absolute octave anchor (such as c5 or g3) anytime to pin an exact octave. With Downstream Octave Guard (⇧⌘G) enabled, mid-measure edits automatically insert ' or , compensation on the following note so downstream measures never shift octaves unexpectedly.",
                ],
                table: &[
                    ("c d e f g a b", "Relative pitch within a fourth; append ' (up) or , (down) for octave leaps."),
                    ("c5 / f#3 / bb4", "Inline absolute octave anchor pinning pitch and downstream reference."),
                    ("# / is, b / es, n", "Sharp, flat, and natural accidentals."),
                    ("1 2 4 8 16 32 & .", "Whole through 32nd durations and dot; omit digit to reuse previous duration."),
                    ("r4 / <c e g>2", "Rests and simultaneous chords."),
                    ("[Am7] / ~ / ( ... )", "Chord symbols, ties, and phrasing slurs."),
                    ("| or Tab or Enter", "Jump to next measure; auto-appends a new bar when on the last measure."),
                    ("⇧Tab", "Jump to previous measure."),
                ],
                code_example: Some(
                    "M1: [Am7] r4 e4/4( f# g)   |   M2: [D7] c'2. b8 a\n\
                     M3: [Gmaj7] b2 g4 e        |   M4: [Cmaj7] a1",
                ),
            },
        ],
    },
    ManualChapter {
        number: "Chapter 4",
        title: "Movable-Do Jianpu Dialect (⌃2)",
        subtitle: "Write scale degrees 1–7 relative to the active key with live staff engraving",
        sections: &[
            ManualSection {
                heading: "Syntax & Non-Destructive Lens Merging",
                paragraphs: &[
                    "Jianpu maps scale degrees 1–7 through the active key signature directly onto standard staff notation. Non-destructive LensMask merging preserves dynamics, articulations, and secondary voices even when editing in simplified Jianpu.",
                ],
                table: &[
                    ("1 2 3 4 5 6 7", "Diatonic scale degrees relative to the active key (1=G, 1=C, etc.)."),
                    ("0 and -", "0 for rest; space + - sustains the preceding note by one beat."),
                    ("_ , __ , and .", "Single underline for 8th, double for 16th, dot for dotted duration."),
                    ("' and ,", "High and low octave markers."),
                    ("#1 / b3 / 4#", "Chromatic sharp and flat alterations."),
                    ("[Cmaj7] / [Dm7]", "Lead-sheet chord symbols anchored above the beat."),
                ],
                code_example: Some(
                    "1=C (4/4):  [C] 3 3 4 5   |   [G] 5 4 3 2   |   [Am] 1 1 2 3   |   [G] 3. 2_ 2 -",
                ),
            },
        ],
    },
    ManualChapter {
        number: "Chapter 5",
        title: "Vim Step Mode & Hardware MIDI (⌃3)",
        subtitle: "Modal single-key step editing and plug-and-play USB-MIDI keyboards",
        sections: &[
            ManualSection {
                heading: "Vim Step Commands",
                paragraphs: &[
                    "Switch to Vim Step mode with ⌃3 (or ⌘D). The inline ribbon hides and single-key commands operate directly on the highlighted note cursor.",
                ],
                table: &[
                    ("h / l", "Move note selection left / right continuously across bars."),
                    ("[ / ] or ⌥← / ⌥→", "Jump to previous / next measure."),
                    ("j / k", "Transpose selected note down / up one diatonic step."),
                    ("a – g / r", "Insert pitch or rest using the active step duration."),
                    ("1 / 2 / 4 / 8 / 6", "Select whole / half / quarter / 8th / 16th duration."),
                    (". / t", "Toggle dot or tie on the selected note."),
                ],
                code_example: None,
            },
            ManualSection {
                heading: "USB-MIDI Keyboard Entry",
                paragraphs: &[
                    "Tacet automatically connects to the first available CoreMIDI input device on launch. Play notes on your MIDI keyboard in Vim Step mode for instant built-in piano monitoring and step notation entry.",
                ],
                table: &[],
                code_example: None,
            },
        ],
    },
    ManualChapter {
        number: "Chapter 6",
        title: "Multi-Tab Files, Formats & CLI",
        subtitle: "Lossless .tacet documents, ABC interchange, and publication-grade SVG",
        sections: &[
            ManualSection {
                heading: "Document Lifecycle & Formats",
                paragraphs: &[
                    "Each tab maintains independent undo history and a canonical content-hash dirty state. Saved files overwrite in place with ⌘S, untitled drafts prompt a native macOS Save panel, and closing a dirty tab prompts before discarding edits.",
                ],
                table: &[
                    (".tacet (Canonical IR)", "Lossless text serialization preserving multi-part staves, chords, slurs, dynamics, articulations, and metadata—ideal for Git."),
                    (".abc (ABC Notation)", "Open directly via ⌘O or export via ⇧⌘E for broad ecosystem interchange."),
                    (".svg (Vector Engraving)", "Export via ⌘E with embedded SMuFL vector paths—renders sharply anywhere without installing music fonts."),
                ],
                code_example: Some(
                    "# Launch with a score file or explicit locale\n\
                     tacet score.tacet --lang en-US\n\n\
                     # Headless CLI vector SVG engraving\n\
                     tacet --export-svg score.tacet output.svg",
                ),
            },
            ManualSection {
                heading: "Preferences & Diagnostics",
                paragraphs: &[
                    "Locale, theme, default authoring dialect, octave guard, and recent files persist in ~/Library/Application Support/Tacet/preferences.json. Any unexpected runtime panic logs a full backtrace to ~/Library/Logs/Tacet/panic.log.",
                ],
                table: &[],
                code_example: None,
            },
        ],
    },
    ManualChapter {
        number: "Chapter 7",
        title: "Complete Keyboard Shortcuts",
        subtitle: "Every command is also available from the native macOS Menu Bar",
        sections: &[
            ManualSection {
                heading: "Files & Tabs",
                paragraphs: &[],
                table: &[
                    ("⌘N / ⌘T", "New blank score tab"),
                    ("⌘O", "Open .tacet / .abc file (deduplicates already-open tabs)"),
                    ("⌘S / ⇧⌘S", "Save / Save As…"),
                    ("⌘E / ⇧⌘E", "Export Vector SVG / Export ABC"),
                    ("⌥⌘R", "Reveal active file in Finder"),
                    ("⌘W", "Close active tab"),
                    ("⌃Tab / ⇧⌘]", "Next open tab"),
                    ("⌃⇧Tab / ⇧⌘[", "Previous open tab"),
                    ("⌘1 – ⌘9", "Jump to tab 1–9 (⌘9 selects last tab)"),
                ],
                code_example: None,
            },
            ManualSection {
                heading: "Score, Pitch & Header Editing",
                paragraphs: &[],
                table: &[
                    ("⌘Z / ⇧⌘Z (⌘Y)", "Undo / Redo"),
                    ("⌘I", "Edit score title, composer, and tempo inline"),
                    ("⇧⌘M / ⇧⌘⌫", "Append empty measure / Delete last measure"),
                    ("⌥↑ / ⌥↓", "Transpose selected note up / down one diatonic step"),
                    ("⌘↑ / ⌘↓", "Transpose selected note up / down one octave"),
                    ("⌥D", "Cycle selected note duration (quarter/8th/half/16th/whole)"),
                    ("⌥. / ⌥T", "Toggle dot / tie on selected note"),
                    ("⌃⌥↑ / ⌃⌥↓", "Shift key signature +♯ / +♭ around circle of fifths"),
                    ("⌃⌥M", "Cycle time signature (4/4, 3/4, 2/4, 6/8, 12/8, 5/4)"),
                    ("⌃⌥= / ⌃⌥-", "Increase / decrease tempo by 4 BPM"),
                    ("← / → & [ / ]", "Navigate notes and measures on canvas"),
                    ("Enter / Esc", "Open inline input / Dismiss modal, ribbon, or Focus Mode"),
                ],
                code_example: None,
            },
            ManualSection {
                heading: "Authoring, View, Playback & App",
                paragraphs: &[],
                table: &[
                    ("⌘↵ / Space", "Play / Stop from active measure"),
                    ("⇧⌘↵", "Play from Measure 1"),
                    ("⌘D / ⌃1 ⌃2 ⌃3", "Cycle or jump directly to Lily / Jianpu / Vim"),
                    ("⇧⌘G", "Toggle Downstream Octave Guard"),
                    ("⌘/", "Toggle Live Score / Projected Source View"),
                    ("⇧⌘F / ⌘B", "Toggle Focus Mode / Toggle File Drawer"),
                    ("⌥⌘T", "Cycle Classic / Real Book / Midnight theme"),
                    ("⌘= / ⌘- / ⌘0", "Zoom In / Zoom Out / Reset 100%"),
                    ("⇧⌘L", "Toggle English / 简体中文 live"),
                    ("⌘? / F1", "Open / close About Tacet & User Manual"),
                    ("⌘Q", "Quit Tacet"),
                ],
                code_example: None,
            },
        ],
    },
];

/// Returns all 7 User Manual chapters localized for `locale`.
pub fn manual_chapters(locale: Locale) -> &'static [ManualChapter] {
    match locale {
        Locale::ZhCn => ZH_CHAPTERS,
        Locale::EnUs => EN_CHAPTERS,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_chapters_populated_in_both_locales() {
        for loc in [Locale::ZhCn, Locale::EnUs] {
            let chapters = manual_chapters(loc);
            assert_eq!(chapters.len(), 7);
            for ch in chapters {
                assert!(!ch.number.is_empty());
                assert!(!ch.title.is_empty());
                assert!(!ch.subtitle.is_empty());
                assert!(!ch.sections.is_empty());
                for sec in ch.sections {
                    assert!(!sec.heading.is_empty());
                    assert!(
                        !sec.paragraphs.is_empty() || !sec.table.is_empty(),
                        "section '{}' has neither paragraphs nor table",
                        sec.heading
                    );
                }
            }
        }
    }
}
