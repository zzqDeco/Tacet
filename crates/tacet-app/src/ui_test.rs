//! Real-window macOS AppKit + GPUI end-to-end automated UI self-test (`tacet --ui-self-test`).
//!
//! Exercises the live `NSWindow`, `GPUIView` (`NSTextInputClient` with adversarial `NULL`
//! `actualRange`, wrapped `NSRange`, and Chinese Pinyin IME composition), real AppKit
//! `NSEvent` `LeftMouseDown`/`LeftMouseDragged`/`LeftMouseUp` through `[NSApp sendEvent:]`,
//! and every interactive studio feature across rendered frames.

use std::fs;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gpui::{
    point, px, App, Entity, EntityInputHandler, KeyDownEvent, Keystroke, Modifiers, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, Window,
};

use tacet_engraving::{audit_engraved_score, engrave_score, visual_digest};
use tacet_i18n::{bundle, Locale};

use crate::autosave::AutosaveManager;
use crate::inline_input::{Copy, Paste, SelectAll};
use crate::prefs::UserPreferences;
use crate::session::{restore_workspace_tabs, WorkspaceSession};
use crate::studio::{
    AddStaffPartAction, AppendMeasureAction, AuthoringMode, ClearAllMuteSoloAction,
    CloseSavedTabsAction, CloseSplitPaneAction, CloseTabAction, CycleClefAction, CycleMeterAction,
    CycleRepeatAction, CycleSynthAction, CycleTheme, DeleteLastMeasureAction,
    DeleteSelectedMeasuresAction, DismissDiskConflictAction, DismissModalOrRibbon,
    EditMetadataAction, FocusPrimaryPaneAction, HeaderEditField, InsertMeasureAfterAction,
    InsertMeasureBeforeAction, KeyFifthsUpAction, MruNextTabAction, NewTabAction, NextTabAction,
    OpenGoToMeasureAction, OpenGoToSymbolAction, OpenQuickOpenAction, OpenTabMode,
    OpenTemplateDrumGrooveAction, OpenTemplateGuitarTabAction, OpenTemplateMinuetAction,
    OpenTemplateOdeAction, PaletteMode, PinActiveTabAction, PlayFromStartAction,
    PlaybackSpeedDownAction, PlaybackSpeedResetAction, PrevTabAction, RedoAction,
    ReloadFromDiskAction, RemoveLastPartAction, ReopenClosedTabAction, SamplePreset,
    SelectDialectAction, SelectLocaleAction, SelectNextMeasureAction, SelectPrevMeasureAction,
    SelectTab1, SplitDirection, SplitEditorRightAction, SwitchVoiceAction, TacetStudio,
    TempoUpAction, ToggleAboutManualAction, ToggleChordDiagramsAction, ToggleConcertPitchAction,
    ToggleCountInAction, ToggleFindInScoreAction, ToggleFocusModeAction, ToggleLocaleAction,
    ToggleLoopPlaybackAction, ToggleLyricsRibbonAction, ToggleMetronomeAction,
    TogglePageViewAction, TogglePartMuteAction, TogglePartSoloAction, TogglePlayback,
    ToggleSidebarAction, ToggleSourceView, ToggleStaccatoAction, TransposeOctaveDown,
    TransposeOctaveUp, TransposeStepDown, TransposeStepUp, UndoAction, ZoomInAction, ZoomOutAction,
    ZoomResetAction,
};
use crate::tab::compute_disambiguated_tab_titles;
use crate::theme::StudioTheme;
use crate::theme::StudioThemeAppExt;
use crate::workspace_fs::DiskConflictKind;

fn fail(msg: impl AsRef<str>) -> ! {
    eprintln!("tacet ui-self-test FAILED: {}", msg.as_ref());
    std::process::exit(1);
}

fn assert_cond(cond: bool, msg: impl AsRef<str>) {
    if !cond {
        fail(msg);
    }
}

fn assert_systems_fit_inside_paper(
    studio: &Entity<TacetStudio>,
    window: &Window,
    cx: &mut App,
    label: &str,
) {
    let vp_w: f32 = window.viewport_size().width.into();
    let engraved = studio.update(cx, |s, _| s.ensure_engraved(vp_w));
    let st = studio.read(cx);
    let doc = &st.active_tab().document;
    let violations = audit_engraved_score(doc, &engraved);
    assert_cond(
        violations.is_empty(),
        format!("[{label}] engraving 2D visual audit failed: {violations:#?}"),
    );

    // Live OS TextSystem (CoreText / DirectWrite / FreeType) exact shaped-width collision audit!
    let px_per_sp = st.px_per_sp;
    let ui_font_family = window.text_style().font().family;
    let live_font_violations = tacet_engraving::audit_engraved_score_with_measurer(
        doc,
        &engraved,
        |text, pos_sp, size_sp, bold, italic| {
            let run_label: gpui::SharedString = text.to_owned().into();
            let font_size = px(size_sp * px_per_sp);
            let family: gpui::SharedString = if crate::theme::prefers_serif_latin(text) {
                "Georgia".into()
            } else {
                ui_font_family.clone()
            };
            let run = gpui::TextRun {
                len: run_label.len(),
                font: gpui::Font {
                    family,
                    weight: if bold {
                        gpui::FontWeight::BOLD
                    } else {
                        gpui::FontWeight::NORMAL
                    },
                    style: if italic {
                        gpui::FontStyle::Italic
                    } else {
                        gpui::FontStyle::Normal
                    },
                    ..Default::default()
                },
                color: gpui::black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let shaped = window
                .text_system()
                .shape_line(run_label, font_size, &[run], None);
            let width_sp = (f32::from(shaped.width) / px_per_sp).max(0.35);
            tacet_engraving::RectSp::new(
                pos_sp.x,
                pos_sp.y - size_sp * 0.84,
                width_sp,
                size_sp * 1.08,
            )
        },
    );
    assert_cond(
        live_font_violations.is_empty(),
        format!("[{label}] live OS TextSystem font-box audit failed: {live_font_violations:#?}"),
    );
    let aesthetic_violations = tacet_engraving::audit_typographic_aesthetics(doc, &engraved);
    assert_cond(
        aesthetic_violations.is_empty(),
        format!("[{label}] Jianpu typographic aesthetics lint failed: {aesthetic_violations:#?}"),
    );

    let sidebar_px = if st.sidebar_open && !st.focus_mode {
        224.0
    } else {
        0.0
    };
    let expected_paper_w = (vp_w - sidebar_px - 56.0).clamp(360.0, 1160.0);
    let expected_inner_w = (expected_paper_w - 64.0).max(300.0);
    for sys in &engraved.systems {
        let sys_px_w = sys.width_sp * st.px_per_sp;
        assert_cond(
            sys_px_w <= expected_inner_w + 1.0,
            format!(
                "[{label}] system {} logical width {sys_px_w:.1}px exceeds paper inner width {expected_inner_w:.1}px",
                sys.system_idx
            ),
        );
    }

    let paper = st
        .last_paper_bounds
        .lock()
        .expect("last_paper_bounds lock")
        .unwrap_or_else(|| fail(format!("[{label}] score paper card bounds not recorded")));
    let sys_map = st.system_origins.lock().expect("system_origins lock");
    for sys in &engraved.systems {
        if let Some(sb) = sys_map.get(&sys.system_idx) {
            let p_left = f32::from(paper.origin.x);
            let p_right = p_left + f32::from(paper.size.width);
            let s_left = f32::from(sb.origin.x);
            let s_right = s_left + f32::from(sb.size.width);
            assert_cond(
                s_left >= p_left + 8.0 && s_right <= p_right - 8.0,
                format!(
                    "[{label}] system {} horizontal overflow! sys=[{s_left:.1}..{s_right:.1}] vs paper=[{p_left:.1}..{p_right:.1}]",
                    sys.system_idx
                ),
            );
        }
    }
}

fn dispatch_studio_action(
    studio: &Entity<TacetStudio>,
    action: &dyn gpui::Action,
    window: &mut Window,
    cx: &mut App,
) {
    let fh = studio.read(cx).canvas_focus.clone();
    fh.dispatch_action(action, window, cx);
}

/// Schedules the end-to-end UI self-test on the live GPUI `Window`.
pub fn spawn_ui_self_test(studio: Entity<TacetStudio>, window: &mut Window, cx: &mut App) {
    window
        .spawn(cx, async move |cx| {
            // Allow the initial window frame & Metal pass to finish painting.
            cx.background_executor()
                .timer(Duration::from_millis(120))
                .await;

            // 1. Verify initial layout, paint, system bounds recording, and auto-focused inline editor.
            let (sys0_bounds, input_bounds, initial_m1_pitch, note_click_pt) = cx
                .update(|window, cx| {
                    let st = studio.read(cx);
                    let map = st.system_origins.lock().expect("system_origins lock");
                    let s0 = map
                        .get(&0)
                        .copied()
                        .unwrap_or_else(|| fail("system 0 bounds were not painted"));
                    assert_cond(
                        f32::from(s0.size.width) > 200.0 && f32::from(s0.size.height) > 60.0,
                        "system 0 painted bounds too small",
                    );
                    let inp = st.inline_input.read(cx);
                    assert_cond(inp.has_layout(), "inline_input missing shaped layout");
                    let ib = inp
                        .last_bounds()
                        .unwrap_or_else(|| fail("inline_input missing painted bounds"));
                    assert_cond(
                        inp.focus_handle.is_focused(window),
                        "inline_input should be focused on startup",
                    );
                    assert_cond(
                        inp.placeholder.is_empty(),
                        "inline_input should have empty placeholder (no guide bloat)",
                    );
                    assert_cond(
                        st.status_toast.is_empty(),
                        "status_toast should be empty on startup (no guide chatter)",
                    );
                    assert_cond(
                        !st.sidebar_open,
                        "sidebar should default to closed for minimalist paper-first layout",
                    );
                    // Measure 1 event 1 is E4 (event 0 is quarter rest) in Autumn Leaves Etude.
                    let tab = st.active_tab();
                    let ev1 = tab.document.parts[0].measures[0].voices[0].events[1];
                    let p1 = tab.document.events[ev1]
                        .kind
                        .primary_pitch()
                        .unwrap_or_else(|| fail("expected pitched event at M1 event 1"));
                    drop(map);

                    let vp_w: f32 = window.viewport_size().width.into();
                    let px_per_sp = st.px_per_sp;
                    let engraved = studio.update(cx, |s, _| s.ensure_engraved(vp_w));
                    let ev_rect_sp = engraved.systems[0]
                        .event_bounds(ev1)
                        .unwrap_or_else(|| fail("missing event_bounds for M1 E4"));
                    let click_pt = point(
                        s0.origin.x + px((ev_rect_sp.x + ev_rect_sp.w * 0.5) * px_per_sp),
                        s0.origin.y + px((ev_rect_sp.y + ev_rect_sp.h * 0.5) * px_per_sp),
                    );
                    assert_systems_fit_inside_paper(&studio, window, cx, "startup-autumn");
                    (s0, ib, p1, click_pt)
                })
                .unwrap_or_else(|e| fail(format!("stage 1 update error: {e}")));

            let _ = sys0_bounds;

            // 2. macOS real AppKit NSTextInputClient torture test (NULL actualRange, wrapped NSRange,
            //    Chinese IME marked text) + real `[NSApp sendEvent:]` LeftMouseDown/Dragged/Up!
            //    CRITICAL: Runs on the main thread OUTSIDE `cx.update(...)` so zero GPUI borrows are
            //    held, matching real AppKit NSRunLoop event delivery 100%!
            #[cfg(target_os = "macos")]
            {
                let input_center = point(
                    input_bounds.origin.x + input_bounds.size.width * 0.5,
                    input_bounds.origin.y + input_bounds.size.height * 0.5,
                );
                macos_appkit_torture_test(input_center, note_click_pt, cx).await;

                // Verify that the 3px jitter stayed untouched while the multi-step upward drag transposed M1 event 1,
                // and a SINGLE Undo restores the exact initial pitch (coalesced drag undo!).
                cx.update(|window, cx| {
                    let st = studio.read(cx);
                    let tab = st.active_tab();
                    let ev1 = tab.document.parts[0].measures[0].voices[0].events[1];
                    let after_pitch = tab.document.events[ev1]
                        .kind
                        .primary_pitch()
                        .unwrap_or_else(|| fail("M1 event 1 lost pitch after drag"));
                    assert_cond(
                        after_pitch.diatonic_index() > initial_m1_pitch.diatonic_index() + 1,
                        format!(
                            "expected multi-step upward drag to raise pitch >=2 steps above {initial_m1_pitch}, got {after_pitch}"
                        ),
                    );
                    dispatch_studio_action(&studio, &UndoAction, window, cx);
                    let undone_pitch = studio.read(cx).active_tab().document.events[ev1]
                        .kind
                        .primary_pitch();
                    assert_cond(
                        undone_pitch == Some(initial_m1_pitch),
                        format!(
                            "single Undo after multi-step drag must restore exact {initial_m1_pitch}, got {undone_pitch:?}"
                        ),
                    );
                    window.refresh();
                })
                .unwrap_or_else(|e| fail(format!("post-drag coalesced undo verify error: {e}")));
                cx.background_executor()
                    .timer(Duration::from_millis(60))
                    .await;

                // 2b. Verify direct score mouse gestures on M1 event 1:
                //     Right-click cycles duration, Double-click toggles dot, Option+Click toggles tie.
                cx.update(|window, cx| {
                    let ev1 = studio.read(cx).active_tab().document.parts[0].measures[0].voices[0]
                        .events[1];
                    let orig_dur = studio.read(cx).active_tab().document.events[ev1].duration;
                    let orig_dots = studio.read(cx).active_tab().document.events[ev1].dots;
                    let orig_tie = studio.read(cx).active_tab().document.events[ev1].tie_to_next;

                    // Right-click note -> cycle duration
                    window.dispatch_event(
                        PlatformInput::MouseDown(MouseDownEvent {
                            button: MouseButton::Right,
                            position: note_click_pt,
                            modifiers: Modifiers::default(),
                            click_count: 1,
                            first_mouse: false,
                        }),
                        cx,
                    );
                    assert_cond(
                        studio.read(cx).active_tab().document.events[ev1].duration != orig_dur,
                        "right-clicking note should cycle its rhythmic duration",
                    );

                    // Double-click note -> toggle dot
                    window.dispatch_event(
                        PlatformInput::MouseDown(MouseDownEvent {
                            button: MouseButton::Left,
                            position: note_click_pt,
                            modifiers: Modifiers::default(),
                            click_count: 2,
                            first_mouse: false,
                        }),
                        cx,
                    );
                    assert_cond(
                        studio.read(cx).active_tab().document.events[ev1].dots != orig_dots,
                        "double-clicking note should toggle dotted duration",
                    );

                    // Option+Click note -> toggle tie
                    window.dispatch_event(
                        PlatformInput::MouseDown(MouseDownEvent {
                            button: MouseButton::Left,
                            position: note_click_pt,
                            modifiers: Modifiers {
                                alt: true,
                                ..Default::default()
                            },
                            click_count: 1,
                            first_mouse: false,
                        }),
                        cx,
                    );
                    assert_cond(
                        studio.read(cx).active_tab().document.events[ev1].tie_to_next != orig_tie,
                        "Option+clicking note should toggle tie_to_next",
                    );

                    // Undo all 3 direct gestures back to clean Autumn Leaves M1.
                    dispatch_studio_action(&studio, &UndoAction, window, cx);
                    dispatch_studio_action(&studio, &UndoAction, window, cx);
                    dispatch_studio_action(&studio, &UndoAction, window, cx);
                    window.refresh();
                })
                .unwrap_or_else(|e| fail(format!("direct note gestures error: {e}")));
                cx.background_executor()
                    .timer(Duration::from_millis(60))
                    .await;
            }
            #[cfg(not(target_os = "macos"))]
            {
                let _ = (input_bounds, initial_m1_pitch, note_click_pt);
            }

            // 3. Test live dialect editing + `|` barline advance in InlineTextInput, and assert
            //    the incremental engraving cache updates `visual_digest` live on edit and Undo.
            let pre_edit_digest = cx
                .update(|window, cx| {
                    let vp_w: f32 = window.viewport_size().width.into();
                    let pre_engraved = studio.update(cx, |s, _| s.ensure_engraved(vp_w));
                    let pre_digest = visual_digest(&pre_engraved);
                    let inline = studio.read(cx).inline_input.clone();
                    inline.update(cx, |inp, cx| {
                        let full_len = inp.utf16_len();
                        inp.replace_text_in_range(Some(0..full_len), "c4 d8 e f# g2", window, cx);
                    });
                    window.refresh();
                    pre_digest
                })
                .unwrap_or_else(|e| fail(format!("inline edit error: {e}")));
            cx.background_executor()
                .timer(Duration::from_millis(60))
                .await;

            cx.update(|window, cx| {
                let vp_w: f32 = window.viewport_size().width.into();
                let post_engraved = studio.update(cx, |s, _| s.ensure_engraved(vp_w));
                let post_digest = visual_digest(&post_engraved);
                let fresh_full = {
                    let st = studio.read(cx);
                    engrave_score(
                        &st.active_tab().document,
                        st.theme.music_font_theme(),
                        post_engraved.viewport_width_sp,
                    )
                };
                assert_cond(
                    post_digest != pre_edit_digest,
                    "incremental engraving visual_digest must update immediately after inline typing",
                );
                assert_cond(
                    post_digest == visual_digest(&fresh_full),
                    "incremental engraving visual_digest after inline typing must match fresh full engrave",
                );

                // Verify Undo restores the exact pre-edit visual digest, then Redo restores the edited bar.
                dispatch_studio_action(&studio, &UndoAction, window, cx);
                let undone_engraved = studio.update(cx, |s, _| s.ensure_engraved(vp_w));
                assert_cond(
                    visual_digest(&undone_engraved) == pre_edit_digest,
                    "Undo after inline typing must restore exact pre-edit visual_digest",
                );
                dispatch_studio_action(&studio, &RedoAction, window, cx);
                let redone_engraved = studio.update(cx, |s, _| s.ensure_engraved(vp_w));
                assert_cond(
                    visual_digest(&redone_engraved) == post_digest,
                    "Redo after inline typing must restore exact post-edit visual_digest",
                );

                let ev_count = studio.read(cx).active_tab().document.parts[0].measures[0].voices[0]
                    .events
                    .len();
                assert_cond(
                    ev_count == 5,
                    format!("expected 5 notes in M1 after live edit, got {ev_count}"),
                );
                let inline = studio.read(cx).inline_input.clone();
                inline.update(cx, |inp, cx| {
                    inp.replace_text_in_range(None, "|", window, cx);
                });
                window.refresh();
            })
            .unwrap_or_else(|e| fail(format!("barline advance error: {e}")));
            cx.background_executor()
                .timer(Duration::from_millis(60))
                .await;

            cx.update(|_window, cx| {
                assert_cond(
                    studio.read(cx).active_tab().selection.measure_idx == 1,
                    "typing '|' should advance to measure 2 (index 1)",
                );
            })
            .unwrap_or_else(|e| fail(format!("verify barline advance error: {e}")));

            // 4. Cycle all 4 presets across real rendered frames (including BlankScore + empty-input queries).
            for preset in [
                SamplePreset::BlankScore,
                SamplePreset::OdeToJoy,
                SamplePreset::MinuetTwoPart,
                SamplePreset::AutumnLeaves,
            ] {
                cx.update(|window, cx| {
                    studio.update(cx, |s, cx| s.load_preset(preset, window, cx));
                    window.refresh();
                })
                .unwrap_or_else(|e| fail(format!("load preset {preset:?} error: {e}")));
                cx.background_executor()
                    .timer(Duration::from_millis(70))
                    .await;

                if preset == SamplePreset::BlankScore {
                    // Clear inline buffer completely, render placeholder, and exercise empty text_for_range.
                    cx.update(|window, cx| {
                        let inline = studio.read(cx).inline_input.clone();
                        inline.update(cx, |inp, cx| {
                            let u16_len = inp.utf16_len();
                            inp.replace_text_in_range(Some(0..u16_len), "", window, cx);
                            let mut actual = None;
                            assert_cond(
                                inp.text_for_range(0..100, &mut actual, window, cx).is_none(),
                                "empty input text_for_range should return None",
                            );
                        });
                        window.refresh();
                    })
                    .unwrap_or_else(|e| fail(format!("empty buffer test error: {e}")));
                    cx.background_executor()
                        .timer(Duration::from_millis(60))
                        .await;

                    #[cfg(target_os = "macos")]
                    macos_probe_empty_input_queries();

                    cx.update(|window, cx| {
                        let inline = studio.read(cx).inline_input.clone();
                        inline.update(cx, |inp, cx| {
                            inp.replace_text_in_range(None, "c4 e g c'", window, cx);
                        });
                        window.refresh();
                    })
                    .unwrap_or_else(|e| fail(format!("blank score type error: {e}")));
                    cx.background_executor()
                        .timer(Duration::from_millis(60))
                        .await;
                }
            }

            // 5. Switch through Jianpu 首调 and Vim / Step authoring modes.
            cx.update(|window, cx| {
                studio.update(cx, |s, cx| {
                    s.set_authoring_mode(AuthoringMode::JianpuMovableDo, window, cx);
                });
                window.refresh();
            })
            .unwrap_or_else(|e| fail(format!("switch jianpu error: {e}")));
            cx.background_executor()
                .timer(Duration::from_millis(60))
                .await;

            cx.update(|window, cx| {
                let inline = studio.read(cx).inline_input.clone();
                inline.update(cx, |inp, cx| {
                    let u16_len = inp.utf16_len();
                    inp.replace_text_in_range(Some(0..u16_len), "[Am7] 1 2 3_ 4_ 5", window, cx);
                });
                window.refresh();
            })
            .unwrap_or_else(|e| fail(format!("jianpu edit error: {e}")));
            cx.background_executor()
                .timer(Duration::from_millis(60))
                .await;

            cx.update(|window, cx| {
                studio.update(cx, |s, cx| {
                    s.set_authoring_mode(AuthoringMode::VimStep, window, cx);
                });
                window.refresh();
            })
            .unwrap_or_else(|e| fail(format!("switch vim error: {e}")));
            cx.background_executor()
                .timer(Duration::from_millis(60))
                .await;

            for key in ["l", "k", "j", "8", "c", ".", "t", "h"] {
                cx.update(|window, cx| {
                    let ks = Keystroke {
                        modifiers: Modifiers::default(),
                        key: key.to_owned(),
                        key_char: Some(key.to_owned()),
                    };
                    window.dispatch_event(
                        PlatformInput::KeyDown(KeyDownEvent {
                            keystroke: ks,
                            is_held: false,
                            prefer_character_input: false,
                        }),
                        cx,
                    );
                    window.refresh();
                })
                .unwrap_or_else(|e| fail(format!("vim key '{key}' error: {e}")));
            }
            cx.background_executor()
                .timer(Duration::from_millis(60))
                .await;

            // 6. Switch back to LilyRelative (render one frame so InlineTextInput joins dispatch_tree),
            //    then toggle Source View (Cmd+/) ON -> render -> click M02 -> return to live Score View.
            cx.update(|window, cx| {
                studio.update(cx, |s, cx| {
                    s.set_authoring_mode(AuthoringMode::LilyRelative, window, cx);
                });
                window.refresh();
            })
            .unwrap_or_else(|e| fail(format!("switch back to lily error: {e}")));
            cx.background_executor()
                .timer(Duration::from_millis(70))
                .await;

            cx.update(|window, cx| {
                dispatch_studio_action(&studio, &ToggleSourceView, window, cx);
                window.refresh();
            })
            .unwrap_or_else(|e| fail(format!("open source view error: {e}")));
            cx.background_executor()
                .timer(Duration::from_millis(70))
                .await;

            cx.update(|window, cx| {
                assert_cond(
                    studio.read(cx).source_view_mode,
                    "ToggleSourceView should enter source_view_mode",
                );
                assert_cond(
                    studio.read(cx).canvas_focus.is_focused(window),
                    "entering source_view_mode should focus canvas_focus so shortcuts stay live",
                );
                // Test exiting Source View via real Cmd+/ keyboard shortcut dispatch.
                window.dispatch_event(
                    PlatformInput::KeyDown(KeyDownEvent {
                        keystroke: Keystroke {
                            modifiers: Modifiers {
                                platform: true,
                                ..Default::default()
                            },
                            key: "/".to_owned(),
                            key_char: None,
                        },
                        is_held: false,
                        prefer_character_input: false,
                    }),
                    cx,
                );
                assert_cond(
                    !studio.read(cx).source_view_mode,
                    "Cmd+/ shortcut should exit source_view_mode cleanly",
                );
                // Re-enter Source View and click a measure row to verify mouse jump-back too.
                dispatch_studio_action(&studio, &ToggleSourceView, window, cx);
                window.refresh();
            })
            .unwrap_or_else(|e| fail(format!("verify source view shortcut error: {e}")));
            cx.background_executor()
                .timer(Duration::from_millis(70))
                .await;

            cx.update(|window, cx| {
                window.dispatch_event(
                    PlatformInput::MouseDown(MouseDownEvent {
                        button: MouseButton::Left,
                        position: point(px(400.0), px(258.0)),
                        modifiers: Modifiers::default(),
                        click_count: 1,
                        first_mouse: false,
                    }),
                    cx,
                );
                window.dispatch_event(
                    PlatformInput::MouseUp(MouseUpEvent {
                        button: MouseButton::Left,
                        position: point(px(400.0), px(258.0)),
                        modifiers: Modifiers::default(),
                        click_count: 1,
                    }),
                    cx,
                );
                if studio.read(cx).source_view_mode {
                    dispatch_studio_action(&studio, &ToggleSourceView, window, cx);
                }
                window.refresh();
            })
            .unwrap_or_else(|e| fail(format!("exit source view error: {e}")));
            cx.background_executor()
                .timer(Duration::from_millis(70))
                .await;

            // 7. Cycle all 3 themes (Bravura Classic, Petaluma Real Book, Midnight Studio) across real Metal frames.
            for expected_theme in [
                StudioTheme::RealBookJazz,
                StudioTheme::MidnightStudio,
                StudioTheme::ClassicEngraving,
            ] {
                cx.update(|window, cx| {
                    dispatch_studio_action(&studio, &CycleTheme, window, cx);
                    assert_cond(
                        studio.read(cx).theme == expected_theme,
                        format!("expected theme {expected_theme:?}"),
                    );
                    window.refresh();
                })
                .unwrap_or_else(|e| fail(format!("cycle theme {expected_theme:?} error: {e}")));
                cx.background_executor()
                    .timer(Duration::from_millis(70))
                    .await;
            }

            // 8. Exercise + Bar, - Bar, Undo/Redo, Zoom In/Out/Reset, Playback animation, and temp exports.
            cx.update(|window, cx| {
                let before_bars = studio.read(cx).active_tab().document.measure_count();
                dispatch_studio_action(&studio, &AppendMeasureAction, window, cx);
                assert_cond(
                    studio.read(cx).active_tab().document.measure_count() == before_bars + 1,
                    "AppendMeasureAction should add 1 bar",
                );
                dispatch_studio_action(&studio, &DeleteLastMeasureAction, window, cx);
                assert_cond(
                    studio.read(cx).active_tab().document.measure_count() == before_bars,
                    "DeleteLastMeasureAction should remove last bar",
                );
                dispatch_studio_action(&studio, &UndoAction, window, cx);
                dispatch_studio_action(&studio, &RedoAction, window, cx);
                dispatch_studio_action(&studio, &ZoomInAction, window, cx);
                dispatch_studio_action(&studio, &ZoomOutAction, window, cx);
                dispatch_studio_action(&studio, &ZoomResetAction, window, cx);
                dispatch_studio_action(&studio, &TransposeStepUp, window, cx);
                dispatch_studio_action(&studio, &TransposeStepDown, window, cx);
                dispatch_studio_action(&studio, &TransposeOctaveUp, window, cx);
                dispatch_studio_action(&studio, &TransposeOctaveDown, window, cx);
                dispatch_studio_action(&studio, &TogglePlayback, window, cx);
                assert_cond(
                    studio.read(cx).audio.playback_snapshot().is_playing,
                    "TogglePlayback should start playback without panicking",
                );
                window.refresh();
            })
            .unwrap_or_else(|e| fail(format!("actions + playback start error: {e}")));
            cx.background_executor()
                .timer(Duration::from_millis(220))
                .await;

            let (tmp_dir, abc_path) = cx
                .update(|window, cx| {
                    let snap = studio.read(cx).audio.playback_snapshot();
                    assert_cond(
                        snap.is_playing && snap.current_quarter_beat > 0.0,
                        format!(
                            "playback cursor should advance across animation frames (is_playing={}, beat={})",
                            snap.is_playing, snap.current_quarter_beat
                        ),
                    );
                    dispatch_studio_action(&studio, &TogglePlayback, window, cx);
                    assert_cond(
                        !studio.read(cx).audio.playback_snapshot().is_playing,
                        "second TogglePlayback should stop playback cleanly",
                    );
                    dispatch_studio_action(&studio, &CycleSynthAction, window, cx);
                    assert_cond(
                        !studio.read(cx).filtered_palette_entries("synth").is_empty(),
                        "command palette should surface synth switching commands",
                    );

                    let stamp = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map(|d| d.as_nanos())
                        .unwrap_or(0);
                    let tmp_dir = std::env::temp_dir().join(format!("tacet-ui-test-{stamp}"));
                    fs::create_dir_all(&tmp_dir)
                        .unwrap_or_else(|e| fail(format!("create temp dir error: {e}")));

                    let tacet_path = studio
                        .update(cx, |s, cx| s.save_tacet_to_dir(&tmp_dir, window, cx))
                        .unwrap_or_else(|| fail("save_tacet_to_dir failed"));
                    let svg_path = studio
                        .update(cx, |s, cx| s.export_svg_to_dir(&tmp_dir, window, cx))
                        .unwrap_or_else(|| fail("export_svg_to_dir failed"));
                    let abc_path = studio
                        .update(cx, |s, cx| s.export_abc_to_dir(&tmp_dir, cx))
                        .unwrap_or_else(|| fail("export_abc_to_dir failed"));

                    let svg_text = fs::read_to_string(&svg_path)
                        .unwrap_or_else(|e| fail(format!("read svg failed: {e}")));
                    assert_cond(
                        svg_text.contains("<svg")
                            && svg_text.contains("fill-rule=\"nonzero\"")
                            && svg_text.contains("</svg>"),
                        "exported SVG missing vector NonZero paths",
                    );
                    assert_cond(
                        fs::metadata(&tacet_path).map(|m| m.len()).unwrap_or(0) > 64,
                        "exported .tacet file unexpectedly small",
                    );
                    assert_cond(
                        fs::metadata(&abc_path).map(|m| m.len()).unwrap_or(0) > 32,
                        "exported .abc file unexpectedly small",
                    );
                    (tmp_dir, abc_path)
                })
                .unwrap_or_else(|e| fail(format!("stage 8 export verify error: {e}")));

            // 9. Multi-Tab Lifecycle, Dirty Fingerprinting (Undo-to-clean), Save & Deduplicated Open.
            cx.update(|window, cx| {
                dispatch_studio_action(&studio, &NewTabAction, window, cx);
                assert_cond(
                    studio.read(cx).tabs.len() == 2 && studio.read(cx).active_tab_idx == 1,
                    "NewTabAction should create and activate tab 2",
                );
                assert_cond(
                    !studio.read(cx).active_tab().is_dirty(),
                    "fresh blank tab should start clean",
                );
                let inline = studio.read(cx).inline_input.clone();
                inline.update(cx, |inp, cx| {
                    let u16_len = inp.utf16_len();
                    inp.replace_text_in_range(Some(0..u16_len), "c4 d e g", window, cx);
                });
                window.refresh();
            })
            .unwrap_or_else(|e| fail(format!("stage 9 new tab & edit error: {e}")));
            cx.background_executor()
                .timer(Duration::from_millis(60))
                .await;

            cx.update(|window, cx| {
                assert_cond(
                    studio.read(cx).active_tab().is_dirty(),
                    "editing tab 2 should mark it dirty",
                );
                dispatch_studio_action(&studio, &UndoAction, window, cx);
                assert_cond(
                    !studio.read(cx).active_tab().is_dirty(),
                    "undoing back to saved state should clear dirty flag",
                );
                dispatch_studio_action(&studio, &RedoAction, window, cx);
                assert_cond(
                    studio.read(cx).active_tab().is_dirty(),
                    "redoing edit should mark tab dirty again",
                );
                let saved_tab2 = tmp_dir.join("tab2-saved.tacet");
                studio
                    .update(cx, |s, cx| s.save_active_tab_to_path(saved_tab2, window, cx))
                    .unwrap_or_else(|e| fail(format!("save_active_tab_to_path failed: {e}")));
                assert_cond(
                    !studio.read(cx).active_tab().is_dirty()
                        && studio.read(cx).active_tab().file_path.is_some(),
                    "saving tab 2 should clear dirty flag and bind file_path",
                );

                // Open exported ABC in tab 3, and verify re-opening same file deduplicates tabs!
                studio
                    .update(cx, |s, cx| s.open_path_in_tab(abc_path.clone(), window, cx))
                    .unwrap_or_else(|e| fail(format!("open_path_in_tab abc failed: {e}")));
                assert_cond(
                    studio.read(cx).tabs.len() == 3 && studio.read(cx).active_tab_idx == 2,
                    "opening abc should create tab 3",
                );
                dispatch_studio_action(&studio, &PrevTabAction, window, cx);
                assert_cond(
                    studio.read(cx).active_tab_idx == 1,
                    "PrevTabAction should switch back to tab 2",
                );
                studio
                    .update(cx, |s, cx| s.open_path_in_tab(abc_path.clone(), window, cx))
                    .unwrap_or_else(|e| fail(format!("re-open deduplicate failed: {e}")));
                assert_cond(
                    studio.read(cx).tabs.len() == 3 && studio.read(cx).active_tab_idx == 2,
                    "re-opening an already open file should focus existing tab instead of duplicating",
                );
                dispatch_studio_action(&studio, &NextTabAction, window, cx);
                assert_cond(
                    studio.read(cx).active_tab_idx == 0,
                    "NextTabAction from last tab should wrap to tab 1",
                );
                dispatch_studio_action(&studio, &SelectTab1, window, cx);
                window.refresh();
            })
            .unwrap_or_else(|e| fail(format!("stage 9 tabs/save error: {e}")));
            cx.background_executor()
                .timer(Duration::from_millis(70))
                .await;

            // Close extra tabs cleanly.
            cx.update(|window, cx| {
                studio.update(cx, |s, cx| s.close_tab_force(2, window, cx));
                studio.update(cx, |s, cx| s.close_tab_force(1, window, cx));
                assert_cond(
                    studio.read(cx).tabs.len() == 1,
                    "closing tabs 3 and 2 should leave 1 tab",
                );
                window.refresh();
            })
            .unwrap_or_else(|e| fail(format!("stage 9 close tabs error: {e}")));
            cx.background_executor()
                .timer(Duration::from_millis(60))
                .await;

            // 10. Live 6-Language i18n, Semantic Localized Diagnostics, Sidebar, Focus Mode,
            //     CJK Metadata Edit & 7-Chapter About User Manual across all 6 locales.
            let initial_locale = cx
                .update(|window, cx| {
                    let initial_locale = studio.read(cx).locale;
                    // Trigger an incomplete-measure diagnostic so inline ribbon renders localized DiagnosticKind.
                    let inline = studio.read(cx).inline_input.clone();
                    inline.update(cx, |inp, cx| {
                        let u16_len = inp.utf16_len();
                        inp.replace_text_in_range(Some(0..u16_len), "c4", window, cx);
                    });
                    dispatch_studio_action(&studio, &ToggleLocaleAction, window, cx);
                    assert_cond(
                        studio.read(cx).locale == initial_locale.next(),
                        "ToggleLocaleAction should advance locale live",
                    );
                    dispatch_studio_action(&studio, &ToggleSidebarAction, window, cx);
                    dispatch_studio_action(&studio, &ToggleSidebarAction, window, cx);
                    dispatch_studio_action(&studio, &ToggleFocusModeAction, window, cx);
                    assert_cond(
                        studio.read(cx).focus_mode,
                        "ToggleFocusModeAction should enable focus_mode",
                    );
                    window.refresh();
                    initial_locale
                })
                .unwrap_or_else(|e| fail(format!("stage 10 i18n/focus on error: {e}")));
            cx.background_executor()
                .timer(Duration::from_millis(70))
                .await;

            cx.update(|window, cx| {
                dispatch_studio_action(&studio, &ToggleFocusModeAction, window, cx);
                assert_cond(
                    !studio.read(cx).focus_mode,
                    "second ToggleFocusModeAction should exit focus_mode",
                );

                // Verify the incomplete measure produced a semantic diagnostic that localizes cleanly.
                let sess_has_diag = studio
                    .read(cx)
                    .active_tab()
                    .inline_session
                    .as_ref()
                    .map(|s| !s.parsed.diagnostics.is_empty())
                    .unwrap_or(false);
                assert_cond(
                    sess_has_diag,
                    "incomplete measure should emit a semantic DiagnosticKind",
                );

                // Exercise keyboard shortcuts for key signature, meter, and tempo.
                let orig_fifths = studio.read(cx).active_tab().document.meta.initial_key.fifths;
                let orig_time = studio.read(cx).active_tab().document.meta.initial_time;
                let orig_bpm = studio.read(cx).active_tab().document.meta.initial_tempo_bpm;
                dispatch_studio_action(&studio, &KeyFifthsUpAction, window, cx);
                dispatch_studio_action(&studio, &CycleMeterAction, window, cx);
                dispatch_studio_action(&studio, &TempoUpAction, window, cx);
                assert_cond(
                    studio.read(cx).active_tab().document.meta.initial_key.fifths != orig_fifths
                        && studio.read(cx).active_tab().document.meta.initial_time != orig_time
                        && studio.read(cx).active_tab().document.meta.initial_tempo_bpm != orig_bpm,
                    "key/meter/tempo shortcuts should mutate score metadata",
                );

                // Exercise buttonless in-place CJK header Title edit.
                dispatch_studio_action(&studio, &EditMetadataAction, window, cx);
                assert_cond(
                    studio.read(cx).header_edit == Some(HeaderEditField::Title),
                    "EditMetadataAction should open inline header title editor",
                );
                let title_inp = studio.read(cx).title_input.clone();
                title_inp.update(cx, |inp, cx| {
                    let u16_len = inp.utf16_len();
                    inp.replace_text_in_range(Some(0..u16_len), "月光练习曲", window, cx);
                });
                studio.update(cx, |s, cx| s.commit_header_edit(window, cx));
                assert_cond(
                    studio.read(cx).header_edit.is_none()
                        && studio.read(cx).active_tab().document.meta.title == "月光练习曲",
                    "committing header edit should update CJK score title via ScoreOp::SetMetadata",
                );

                // Open About Tacet & 7-Chapter User Manual.
                dispatch_studio_action(&studio, &ToggleAboutManualAction, window, cx);
                assert_cond(
                    studio.read(cx).about_manual_open,
                    "ToggleAboutManualAction should open About & User Manual modal",
                );
                window.refresh();
            })
            .unwrap_or_else(|e| fail(format!("stage 10 header/manual open error: {e}")));
            cx.background_executor()
                .timer(Duration::from_millis(60))
                .await;

            // Render all 6 locales (zh-CN, en-US, ja-JP, ko-KR, fr-FR, de-DE) across the
            // About User Manual modal, macOS Menu Bar, and localized inline diagnostic ribbon!
            for (loc_idx, &loc) in Locale::ALL.iter().enumerate() {
                cx.update(|window, cx| {
                    dispatch_studio_action(&studio, &SelectLocaleAction(loc), window, cx);
                    assert_cond(
                        studio.read(cx).locale == loc,
                        format!("SelectLocaleAction should switch live to {}", loc.code()),
                    );
                    assert_cond(
                        bundle(loc).manual.len() == 7,
                        format!("locale {} must have 7 manual chapters", loc.code()),
                    );
                    studio.update(cx, |s, cx| {
                        s.manual_chapter_idx = loc_idx % 7;
                        cx.notify();
                    });
                    window.refresh();
                })
                .unwrap_or_else(|e| fail(format!("render locale {} error: {e}", loc.code())));
                cx.background_executor()
                    .timer(Duration::from_millis(35))
                    .await;
            }

            // Render remaining chapters 0..7 in the active locale as well.
            for ch in 0..7 {
                cx.update(|window, cx| {
                    studio.update(cx, |s, cx| {
                        s.manual_chapter_idx = ch;
                        cx.notify();
                    });
                    window.refresh();
                })
                .unwrap_or_else(|e| fail(format!("render manual chapter {ch} error: {e}")));
                cx.background_executor()
                    .timer(Duration::from_millis(25))
                    .await;
            }

            cx.update(|window, cx| {
                dispatch_studio_action(&studio, &DismissModalOrRibbon, window, cx);
                assert_cond(
                    !studio.read(cx).about_manual_open,
                    "DismissModalOrRibbon (Esc) should close About & User Manual modal",
                );
                dispatch_studio_action(&studio, &SelectLocaleAction(initial_locale), window, cx);
                window.refresh();
            })
            .unwrap_or_else(|e| fail(format!("stage 10 close manual error: {e}")));

            // 11. v0.4.0 End-to-End Verification (Directions A + B + C + D):
            //     A: Clef cycle, Grand Staff add/remove, Voice 2, Repeat, Lyrics, Auto-split tie, Range clipboard
            //     B: A4 Paginated Print View, PDF, MusicXML, MXL, MIDI export & re-import
            //     C: Sandboxed `wasmi` Fixed-Do WASM dialect plugin execution in G major
            //     D: Metronome toggle, offline WAV render, macOS .iconset PNG generation
            cx.update(|window, cx| {
                // Reset cleanly to a fresh blank score in C major.
                studio.update(cx, |s, cx| {
                    s.load_preset(SamplePreset::BlankScore, window, cx);
                    s.set_authoring_mode(AuthoringMode::LilyRelative, window, cx);
                });
                // Direction A: Clef cycling (Treble -> Bass -> Alto -> Percussion -> Tab -> Treble)
                let c0 = studio.read(cx).active_tab().document.parts[0].initial_clef;
                dispatch_studio_action(&studio, &CycleClefAction, window, cx);
                dispatch_studio_action(&studio, &CycleClefAction, window, cx);
                assert_cond(
                    studio.read(cx).active_tab().document.parts[0].initial_clef == c0.next().next(),
                    "CycleClefAction twice should advance Treble -> Bass -> Alto",
                );
                dispatch_studio_action(&studio, &CycleClefAction, window, cx);
                assert_cond(
                    studio.read(cx).active_tab().document.parts[0].initial_clef
                        == tacet_ir::Clef::Percussion,
                    "third CycleClefAction should advance Alto -> Percussion",
                );
                dispatch_studio_action(&studio, &CycleClefAction, window, cx);
                assert_cond(
                    studio.read(cx).active_tab().document.parts[0].initial_clef
                        == tacet_ir::Clef::Tab,
                    "fourth CycleClefAction should advance Percussion -> Tab",
                );
                dispatch_studio_action(&studio, &CycleClefAction, window, cx);
                assert_cond(
                    studio.read(cx).active_tab().document.parts[0].initial_clef == c0,
                    "fifth CycleClefAction should wrap Tab -> Treble",
                );
                // Add Grand Staff part & remove it
                dispatch_studio_action(&studio, &AddStaffPartAction, window, cx);
                assert_cond(
                    studio.read(cx).active_tab().document.parts.len() == 2,
                    "AddStaffPartAction should create Grand Staff part 2",
                );
                dispatch_studio_action(&studio, &RemoveLastPartAction, window, cx);
                assert_cond(
                    studio.read(cx).active_tab().document.parts.len() == 1,
                    "RemoveLastPartAction should restore single part",
                );
                // Repeat & Voice 2
                dispatch_studio_action(&studio, &CycleRepeatAction, window, cx);
                assert_cond(
                    studio.read(cx).active_tab().document.parts[0].measures[0]
                        .repeat
                        .start,
                    "CycleRepeatAction should enable repeat start barline",
                );
                dispatch_studio_action(&studio, &SwitchVoiceAction, window, cx);
                assert_cond(
                    studio.read(cx).active_tab().selection.voice_idx == 1,
                    "SwitchVoiceAction should select Voice 2",
                );
                dispatch_studio_action(&studio, &SwitchVoiceAction, window, cx);
                // Cross-measure auto-split & tie overflow (c4 d e g2 = 5 beats in 4/4 -> g4~ tied to M2 g4)
                let inline = studio.read(cx).inline_input.clone();
                inline.update(cx, |inp, cx| {
                    let u16_len = inp.utf16_len();
                    inp.replace_text_in_range(Some(0..u16_len), "c4 d e g2", window, cx);
                });
                window.refresh();
            })
            .unwrap_or_else(|e| fail(format!("stage 11A setup error: {e}")));
            cx.background_executor()
                .timer(Duration::from_millis(50))
                .await;

            cx.update(|window, cx| {
                let inline = studio.read(cx).inline_input.clone();
                inline.update(cx, |inp, cx| {
                    inp.replace_text_in_range(None, "|", window, cx);
                });
                window.refresh();
            })
            .unwrap_or_else(|e| fail(format!("stage 11A auto-split trigger error: {e}")));
            cx.background_executor()
                .timer(Duration::from_millis(50))
                .await;

            cx.update(|window, cx| {
                let st = studio.read(cx);
                let m0_evs = &st.active_tab().document.parts[0].measures[0].voices[0].events;
                let last_m0 = *m0_evs.last().unwrap_or_else(|| fail("M1 empty after split"));
                assert_cond(
                    st.active_tab().document.events[last_m0].tie_to_next,
                    "overflowing g2 at barline must auto-split and set tie_to_next=true on M1 last note",
                );
                // Multi-measure range selection, range transposition & phrase copy/paste (on canvas focus)
                dispatch_studio_action(&studio, &DismissModalOrRibbon, window, cx);
                let first_m0_ev = studio.read(cx).active_tab().document.parts[0].measures[0].voices
                    [0]
                .events[0];
                let orig_midi = studio.read(cx).active_tab().document.events[first_m0_ev]
                    .kind
                    .primary_pitch()
                    .map(|p| p.to_midi())
                    .unwrap_or_else(|| fail("M1 first event missing pitch"));
                dispatch_studio_action(&studio, &SelectAll, window, cx);
                assert_cond(
                    studio.read(cx).active_tab().range_anchor == Some(0),
                    "SelectAll should anchor range selection at Measure 1",
                );
                dispatch_studio_action(&studio, &TransposeOctaveUp, window, cx);
                let up_midi = studio.read(cx).active_tab().document.events[first_m0_ev]
                    .kind
                    .primary_pitch()
                    .map(|p| p.to_midi());
                assert_cond(
                    up_midi == Some(orig_midi + 12),
                    format!(
                        "range TransposeOctaveUp should shift M1 pitch +12 semitones ({orig_midi} -> {up_midi:?})"
                    ),
                );
                dispatch_studio_action(&studio, &TransposeOctaveDown, window, cx);
                dispatch_studio_action(&studio, &Copy, window, cx);
                assert_cond(
                    !studio.read(cx).clipboard_measures.is_empty(),
                    "Copy should populate phrase measure clipboard",
                );
                dispatch_studio_action(&studio, &SelectNextMeasureAction, window, cx);
                let prev_bars = studio.read(cx).active_tab().document.measure_count();
                dispatch_studio_action(&studio, &Paste, window, cx);
                assert_cond(
                    studio.read(cx).active_tab().document.measure_count() >= prev_bars,
                    "Paste should paste phrase measures cleanly",
                );
                dispatch_studio_action(&studio, &SelectPrevMeasureAction, window, cx);
                // Inline CJK lyrics ribbon (⌘L)
                dispatch_studio_action(&studio, &ToggleLyricsRibbonAction, window, cx);
                let inp = studio.read(cx).inline_input.clone();
                inp.update(cx, |i, cx| {
                    let u16_len = i.utf16_len();
                    i.replace_text_in_range(Some(0..u16_len), "春眠不觉", window, cx);
                });
                window.refresh();
            })
            .unwrap_or_else(|e| fail(format!("stage 11A lyrics error: {e}")));
            cx.background_executor()
                .timer(Duration::from_millis(45))
                .await;

            cx.update(|window, cx| {
                // Direction C: Live WASM Fixed-Do execution inside G major!
                dispatch_studio_action(&studio, &ToggleLyricsRibbonAction, window, cx);
                dispatch_studio_action(&studio, &KeyFifthsUpAction, window, cx);
                dispatch_studio_action(
                    &studio,
                    &SelectDialectAction("fixed-do-wasm".into()),
                    window,
                    cx,
                );
                let inp = studio.read(cx).inline_input.clone();
                inp.update(cx, |i, cx| {
                    let u16_len = i.utf16_len();
                    i.replace_text_in_range(Some(0..u16_len), "1 2 3 4", window, cx);
                });
                window.refresh();
            })
            .unwrap_or_else(|e| fail(format!("stage 11C wasm edit error: {e}")));
            cx.background_executor()
                .timer(Duration::from_millis(50))
                .await;

            cx.update(|window, cx| {
                let st = studio.read(cx);
                let m_idx = st.active_tab().selection.measure_idx;
                let ev0 = st.active_tab().document.parts[0].measures[m_idx].voices[0].events[0];
                let p0 = st.active_tab().document.events[ev0].kind.primary_pitch();
                assert_cond(
                    p0 == Some(tacet_ir::Pitch::new(tacet_ir::DiatonicStep::C, 0, 4)),
                    format!("fixed-do-wasm in G major must map '1' to C4, got {p0:?}"),
                );

                // Direction B: A4 Paginated Print View across a Metal frame + PDF/MusicXML/MXL/MIDI exports
                dispatch_studio_action(&studio, &TogglePageViewAction, window, cx);
                assert_cond(
                    studio.read(cx).page_view_mode,
                    "TogglePageViewAction should enable A4 paginated view",
                );
                window.refresh();
            })
            .unwrap_or_else(|e| fail(format!("stage 11B page view error: {e}")));
            cx.background_executor()
                .timer(Duration::from_millis(55))
                .await;

            cx.update(|window, cx| {
                dispatch_studio_action(&studio, &TogglePageViewAction, window, cx);
                let doc = studio.read(cx).active_tab().document.clone();
                let theme = studio.read(cx).theme.music_font_theme();
                let pdf = tacet_engraving::render_to_pdf(
                    &doc,
                    theme,
                    tacet_engraving::PageLayoutConfig::default(),
                );
                assert_cond(pdf.starts_with(b"%PDF-1.4\n"), "invalid PDF header");
                let xml = tacet_format::export_musicxml(&doc);
                let mxl = tacet_format::export_mxl(&doc)
                    .unwrap_or_else(|e| fail(format!("export_mxl error: {e}")));
                let mid = tacet_format::export_midi(&doc);
                let xml_path = studio
                    .update(cx, |s, cx| {
                        s.export_bytes_to_dir("musicxml", "MusicXML", xml.into_bytes(), &tmp_dir, cx)
                    })
                    .unwrap_or_else(|| fail("write musicxml failed"));
                let _mxl_path = studio
                    .update(cx, |s, cx| {
                        s.export_bytes_to_dir("mxl", "MXL", mxl, &tmp_dir, cx)
                    })
                    .unwrap_or_else(|| fail("write mxl failed"));
                let mid_path = studio
                    .update(cx, |s, cx| {
                        s.export_bytes_to_dir("mid", "MIDI", mid, &tmp_dir, cx)
                    })
                    .unwrap_or_else(|| fail("write midi failed"));
                studio
                    .update(cx, |s, cx| s.open_path_in_tab(xml_path, window, cx))
                    .unwrap_or_else(|e| fail(format!("open musicxml failed: {e}")));
                studio
                    .update(cx, |s, cx| s.open_path_in_tab(mid_path, window, cx))
                    .unwrap_or_else(|e| fail(format!("open midi failed: {e}")));

                // Direction D: Metronome toggle, WAV export, and macOS iconset PNG generation
                dispatch_studio_action(&studio, &ToggleMetronomeAction, window, cx);
                assert_cond(
                    studio.read(cx).audio.metronome_enabled(),
                    "ToggleMetronomeAction should enable metronome",
                );
                dispatch_studio_action(&studio, &ToggleMetronomeAction, window, cx);
                let wav = tacet_audio::render_score_to_wav(&doc, None, 22_050, true)
                    .unwrap_or_else(|e| fail(format!("render wav failed: {e}")));
                assert_cond(wav.starts_with(b"RIFF") && wav.len() > 10_000, "invalid WAV output");
                let icon_dir = tmp_dir.join("Tacet.iconset");
                crate::icon_gen::generate_macos_iconset(&icon_dir)
                    .unwrap_or_else(|e| fail(format!("generate iconset failed: {e}")));
                assert_cond(
                    icon_dir.join("icon_512x512@2x.png").exists(),
                    "missing icon_512x512@2x.png in generated iconset",
                );

                // 12. Visual, Bounds & UX Regression Checks (Paper Containment under Zoom/Sidebar/Themes,
                //     Long-Text Input Scroll, Lyrics Mode Navigation Isolation, Articulation Sync, Esc A4 Exit).
                studio.update(cx, |s, cx| {
                    s.load_preset(SamplePreset::MinuetTwoPart, window, cx);
                    s.set_authoring_mode(AuthoringMode::LilyRelative, window, cx);
                });
                window.refresh();
            })
            .unwrap_or_else(|e| fail(format!("stage 11 finish / stage 12 setup error: {e}")));
            cx.background_executor()
                .timer(Duration::from_millis(70))
                .await;

            // Check paper containment & 0 visual violations across Zoom In, Zoom Out, Sidebar Open, and all 3 Themes!
            for (step_label, act_idx) in [
                ("minuet-default", 0usize),
                ("minuet-zoom-in-1", 1),
                ("minuet-zoom-in-2", 1),
                ("minuet-sidebar-open", 2),
                ("minuet-theme-realbook", 3),
                ("minuet-theme-midnight", 3),
                ("minuet-zoom-out", 4),
            ] {
                cx.update(|window, cx| {
                    match act_idx {
                        1 => dispatch_studio_action(&studio, &ZoomInAction, window, cx),
                        2 => dispatch_studio_action(&studio, &ToggleSidebarAction, window, cx),
                        3 => dispatch_studio_action(&studio, &CycleTheme, window, cx),
                        4 => {
                            dispatch_studio_action(&studio, &ZoomResetAction, window, cx);
                            dispatch_studio_action(&studio, &ZoomOutAction, window, cx);
                            dispatch_studio_action(&studio, &ToggleSidebarAction, window, cx);
                            dispatch_studio_action(&studio, &CycleTheme, window, cx);
                        }
                        _ => {}
                    }
                    window.refresh();
                })
                .unwrap_or_else(|e| fail(format!("stage 12 {step_label} dispatch error: {e}")));
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
                cx.update(|window, cx| {
                    assert_systems_fit_inside_paper(&studio, window, cx, step_label);
                })
                .unwrap_or_else(|e| fail(format!("stage 12 {step_label} assert error: {e}")));
            }

            // Long-text inline input horizontal scroll & clipping, articulation live sync, lyrics Tab/Shift-Tab/Esc, and A4 Esc exit.
            cx.update(|window, cx| {
                dispatch_studio_action(&studio, &ZoomResetAction, window, cx);
                studio.update(cx, |s, cx| {
                    s.load_preset(SamplePreset::OdeToJoy, window, cx);
                    s.set_authoring_mode(AuthoringMode::LilyRelative, window, cx);
                });
                let inline = studio.read(cx).inline_input.clone();
                let long_buf = "c16 d e f g f e d c d e f g f e d c d e f g f e d c d e f g f e d c d e f g f e d c d e f g f e d c d e f g f e d c d e f g f e d c d e f g f e d c d e f g f e d c d e f g f e d c d e f g f e d c d e f g f e d";
                inline.update(cx, |inp, cx| {
                    let u16_len = inp.utf16_len();
                    inp.replace_text_in_range(Some(0..u16_len), long_buf, window, cx);
                });
                window.refresh();
            })
            .unwrap_or_else(|e| fail(format!("stage 12 long-input edit error: {e}")));
            cx.background_executor()
                .timer(Duration::from_millis(45))
                .await;

            cx.update(|window, cx| {
                let inline = studio.read(cx).inline_input.clone();
                let (scroll_x, bounds_ok, dbg_info) = inline.update(cx, |inp, cx| {
                    let b = inp
                        .last_bounds()
                        .unwrap_or_else(|| fail("long input missing bounds"));
                    let u16_end = inp.utf16_len();
                    let caret_b = inp
                        .bounds_for_range(u16_end..u16_end, b, window, cx)
                        .unwrap_or_else(|| fail("long input missing caret bounds"));
                    let inside = caret_b.origin.x >= b.origin.x
                        && caret_b.origin.x + caret_b.size.width <= b.origin.x + b.size.width + px(1.0);
                    let dbg = format!(
                        "len={} cursor={} bounds_w={:?} caret_x={:?}",
                        inp.content.len(),
                        inp.cursor_offset(),
                        b.size.width,
                        caret_b.origin.x - b.origin.x
                    );
                    (inp.scroll_offset_x(), inside, dbg)
                });
                assert_cond(
                    f32::from(scroll_x) > 0.0 && bounds_ok,
                    format!(
                        "long inline text must scroll horizontally inside input box (scroll_x={scroll_x:?}, inside={bounds_ok}, {dbg_info})"
                    ),
                );

                // Restore clean Ode to Joy, verify ToggleStaccatoAction (`⌥S`) toggles staccato AND
                // subsequent live inline ribbon edits preserve it non-destructively via LensMask!
                studio.update(cx, |s, cx| {
                    s.load_preset(SamplePreset::OdeToJoy, window, cx);
                    s.set_authoring_mode(AuthoringMode::LilyRelative, window, cx);
                });
                let ev0_id = studio.read(cx).active_tab().document.parts[0].measures[0].voices[0]
                    .events[0];
                dispatch_studio_action(&studio, &ToggleStaccatoAction, window, cx);
                assert_cond(
                    studio.read(cx).active_tab().document.events[ev0_id]
                        .articulations
                        .contains(tacet_ir::ArticulationSet::STACCATO),
                    "ToggleStaccatoAction should set STACCATO on selected event",
                );
                let inline_art = studio.read(cx).inline_input.clone();
                inline_art.update(cx, |inp, cx| {
                    let u16_len = inp.utf16_len();
                    inp.replace_text_in_range(Some(0..u16_len), "[C] e4/4 d f g", window, cx);
                });
                let ev0_after = studio.read(cx).active_tab().document.parts[0].measures[0].voices
                    [0]
                .events[0];
                assert_cond(
                    studio.read(cx).active_tab().document.events[ev0_after]
                        .articulations
                        .contains(tacet_ir::ArticulationSet::STACCATO),
                    "non-destructive LensMask editing must preserve STACCATO on Event 0",
                );

                // Enter Lyrics Mode and edit M1 in its own event turn so `TextEdited` flushes cleanly.
                dispatch_studio_action(&studio, &ToggleLyricsRibbonAction, window, cx);
                assert_cond(
                    studio.read(cx).lyrics_mode,
                    "ToggleLyricsRibbonAction should enable lyrics_mode",
                );
                let inp = studio.read(cx).inline_input.clone();
                inp.update(cx, |i, cx| {
                    let u16_len = i.utf16_len();
                    i.replace_text_in_range(Some(0..u16_len), "春眠不觉", window, cx);
                });
            })
            .unwrap_or_else(|e| fail(format!("stage 12 lyrics M1 edit error: {e}")));

            cx.update(|window, cx| {
                dispatch_studio_action(&studio, &SelectNextMeasureAction, window, cx);
                let inp = studio.read(cx).inline_input.clone();
                inp.update(cx, |i, cx| {
                    let u16_len = i.utf16_len();
                    i.replace_text_in_range(Some(0..u16_len), "处处闻啼", window, cx);
                });
            })
            .unwrap_or_else(|e| fail(format!("stage 12 lyrics M2 edit error: {e}")));

            cx.update(|window, cx| {
                dispatch_studio_action(&studio, &SelectPrevMeasureAction, window, cx);
                let m1_lyrics_buf = studio.read(cx).inline_input.read(cx).content.to_string();
                assert_cond(
                    studio.read(cx).lyrics_mode && m1_lyrics_buf == "春 眠 不 觉",
                    format!(
                        "stepping back in lyrics_mode must preserve lyrics buffer '春 眠 不 觉', got '{m1_lyrics_buf}'"
                    ),
                );
                dispatch_studio_action(&studio, &DismissModalOrRibbon, window, cx);
                assert_cond(
                    !studio.read(cx).lyrics_mode && studio.read(cx).ribbon_open,
                    "Esc from lyrics_mode should return cleanly to note ribbon",
                );

                // Verify Esc exits Paginated A4 View cleanly!
                dispatch_studio_action(&studio, &TogglePageViewAction, window, cx);
                assert_cond(studio.read(cx).page_view_mode, "expected page_view_mode enabled");
                dispatch_studio_action(&studio, &DismissModalOrRibbon, window, cx);
                assert_cond(
                    !studio.read(cx).page_view_mode,
                    "Esc (DismissModalOrRibbon) should exit Paginated A4 View",
                );

                // Stage 13: Unified Command Palette (`⌘K`) + full canvas HitTarget coverage (#29)
                dispatch_studio_action(
                    &studio,
                    &crate::studio::ToggleCommandPaletteAction,
                    window,
                    cx,
                );
                assert_cond(studio.read(cx).palette_open, "⌘K must open Command Palette");
                dispatch_studio_action(&studio, &DismissModalOrRibbon, window, cx);
                assert_cond(!studio.read(cx).palette_open, "Esc must close Command Palette");
                let before_m_count = studio.read(cx).active_tab().document.measure_count();
                studio.update(cx, |s, cx| {
                    s.execute_palette_command("orn_trill", window, cx);
                    s.execute_palette_command("spanner_cresc", window, cx);
                    s.execute_palette_command("measure_insert_here", window, cx);
                });
                let after_ins = studio.read(cx).active_tab().document.measure_count();
                assert_cond(
                    after_ins == before_m_count + 1,
                    "Command Palette 'measure_insert_here' must insert a measure",
                );
                studio.update(cx, |s, cx| {
                    s.execute_palette_command("measure_delete_here", window, cx);
                });
                assert_cond(
                    studio.read(cx).active_tab().document.measure_count() == before_m_count,
                    "Command Palette 'measure_delete_here' must restore measure count",
                );
                // Confirm KeySignature & TimeSignature HitTargets are present in engraved system 0.
                let eng = studio.update(cx, |s, _| s.ensure_engraved(1200.0));
                let has_key_hit = eng.systems[0]
                    .hit_regions
                    .iter()
                    .any(|(_, t)| matches!(t, tacet_engraving::HitTarget::KeySignature { .. }));
                let has_time_hit = eng.systems[0]
                    .hit_regions
                    .iter()
                    .any(|(_, t)| matches!(t, tacet_engraving::HitTarget::TimeSignature { .. }));
                assert_cond(
                    has_key_hit && has_time_hit,
                    "Engraved system must expose KeySignature and TimeSignature HitTargets",
                );

                // Stage 14: Native Jianpu & Dual View live layout, hover-guard, and mouse/drag UX (#26)
                assert_cond(
                    studio.read(cx).notation_view == tacet_engraving::NotationViewMode::Staff,
                    "default notation view must be Staff",
                );
                dispatch_studio_action(
                    &studio,
                    &crate::studio::CycleNotationViewAction,
                    window,
                    cx,
                );
                assert_cond(
                    studio.read(cx).notation_view == tacet_engraving::NotationViewMode::Jianpu,
                    "first CycleNotationViewAction must switch to Jianpu",
                );
                window.refresh();
            })
            .unwrap_or_else(|e| fail(format!("stage 14 enter jianpu error: {e}")));
            cx.background_executor()
                .timer(Duration::from_millis(60))
                .await;

            // 14a. Pure Jianpu view: live paper fit + 2D audit + click/drag/right-click/double-click/Option-click + rest hover guard
            cx.update(|window, cx| {
                assert_systems_fit_inside_paper(&studio, window, cx, "stage14-jianpu");
                let vp_w: f32 = window.viewport_size().width.into();
                let eng_jianpu = studio.update(cx, |s, _| s.ensure_engraved(vp_w));
                assert_cond(
                    !eng_jianpu.systems.is_empty() && !eng_jianpu.systems[0].hit_regions.is_empty(),
                    "Jianpu view must produce systems and HitTargets",
                );
                let (px_per_sp, ev1_id, orig_pitch, orig_dur, orig_dots, orig_tie) = {
                    let st = studio.read(cx);
                    let ev1 = st.active_tab().document.parts[0].measures[0].voices[0].events[1];
                    let ev = &st.active_tab().document.events[ev1];
                    (
                        st.px_per_sp,
                        ev1,
                        ev.kind
                            .primary_pitch()
                            .unwrap_or_else(|| fail("stage14-jianpu: expected pitched M1 event 1")),
                        ev.duration,
                        ev.dots,
                        ev.tie_to_next,
                    )
                };
                let ev1_rect = eng_jianpu.systems[0]
                    .event_bounds(ev1_id)
                    .unwrap_or_else(|| fail("stage14-jianpu: missing hit bounds for M1 event 1"));
                let ev1_local = point(
                    px((ev1_rect.x + ev1_rect.w * 0.5) * px_per_sp),
                    px((ev1_rect.y + ev1_rect.h * 0.5) * px_per_sp),
                );

                // Left-click selects event 1, vertical drag transposes diatonically, single Undo restores exact pitch.
                studio.update(cx, |s, cx| {
                    s.handle_system_click(0, ev1_local, 1, false, false, window, cx);
                });
                assert_cond(
                    studio.read(cx).active_tab().selection.event_idx == Some(1),
                    "stage14-jianpu: left-clicking numeral must select event 1",
                );
                let drag_up_local = point(ev1_local.x, ev1_local.y - px(3.5 * px_per_sp));
                studio.update(cx, |s, cx| {
                    s.handle_system_mouse_move(drag_up_local, false, window, cx);
                    s.active_drag = None;
                });
                let dragged_pitch = studio.read(cx).active_tab().document.events[ev1_id]
                    .kind
                    .primary_pitch()
                    .unwrap_or_else(|| fail("stage14-jianpu: missing pitch after drag"));
                assert_cond(
                    dragged_pitch.diatonic_index() > orig_pitch.diatonic_index(),
                    format!(
                        "stage14-jianpu: upward drag must raise pitch above {orig_pitch}, got {dragged_pitch}"
                    ),
                );
                dispatch_studio_action(&studio, &UndoAction, window, cx);
                assert_cond(
                    studio.read(cx).active_tab().document.events[ev1_id]
                        .kind
                        .primary_pitch()
                        == Some(orig_pitch),
                    "stage14-jianpu: single Undo must restore exact pre-drag pitch",
                );

                // Right-click cycles duration, double-click toggles dot, Option+Click toggles tie.
                studio.update(cx, |s, cx| {
                    s.handle_system_right_click(0, ev1_local, false, window, cx);
                });
                assert_cond(
                    studio.read(cx).active_tab().document.events[ev1_id].duration != orig_dur,
                    "stage14-jianpu: right-click on Jianpu numeral must cycle duration",
                );
                dispatch_studio_action(&studio, &UndoAction, window, cx);

                studio.update(cx, |s, cx| {
                    s.handle_system_click(0, ev1_local, 2, false, false, window, cx);
                    s.active_drag = None;
                });
                assert_cond(
                    studio.read(cx).active_tab().document.events[ev1_id].dots != orig_dots,
                    "stage14-jianpu: double-click on Jianpu numeral must toggle augmentation dot",
                );
                dispatch_studio_action(&studio, &UndoAction, window, cx);

                studio.update(cx, |s, cx| {
                    s.handle_system_click(0, ev1_local, 1, true, false, window, cx);
                    s.active_drag = None;
                });
                assert_cond(
                    studio.read(cx).active_tab().document.events[ev1_id].tie_to_next != orig_tie,
                    "stage14-jianpu: Option+Click on Jianpu numeral must toggle tie",
                );
                dispatch_studio_action(&studio, &UndoAction, window, cx);

                // Hovering over a rest '0' in pure Jianpu must NEVER show a 5-line GhostNotePreview.
                studio.update(cx, |s, cx| {
                    s.handle_canvas_key_down(
                        &KeyDownEvent {
                            keystroke: Keystroke {
                                modifiers: Modifiers::default(),
                                key: "backspace".to_owned(),
                                key_char: None,
                            },
                            is_held: false,
                            prefer_character_input: false,
                        },
                        window,
                        cx,
                    );
                    s.handle_system_hover(0, ev1_local, window, cx);
                });
                assert_cond(
                    studio.read(cx).hover_ghost.is_none(),
                    "stage14-jianpu: hovering over rest '0' in pure Jianpu must not show 5-line ghost notehead",
                );
                dispatch_studio_action(&studio, &UndoAction, window, cx);

                // Cycle to Dual View and repaint.
                dispatch_studio_action(
                    &studio,
                    &crate::studio::CycleNotationViewAction,
                    window,
                    cx,
                );
                assert_cond(
                    studio.read(cx).notation_view == tacet_engraving::NotationViewMode::Dual,
                    "second CycleNotationViewAction must switch to Dual",
                );
                window.refresh();
            })
            .unwrap_or_else(|e| fail(format!("stage 14 jianpu interaction error: {e}")));
            cx.background_executor()
                .timer(Duration::from_millis(60))
                .await;

            // 14b. Dual View: live paper fit + 2D audit + clicking lower Jianpu strip selects matching event
            cx.update(|window, cx| {
                assert_systems_fit_inside_paper(&studio, window, cx, "stage14-dual");
                let vp_w: f32 = window.viewport_size().width.into();
                let eng_dual = studio.update(cx, |s, _| s.ensure_engraved(vp_w));
                assert_cond(
                    !eng_dual.systems.is_empty() && !eng_dual.systems[0].beat_anchors.is_empty(),
                    "Dual view must produce systems and BeatAnchors",
                );
                let px_per_sp = studio.read(cx).px_per_sp;
                let ev2_hits: Vec<tacet_engraving::RectSp> = eng_dual.systems[0]
                    .hit_regions
                    .iter()
                    .filter_map(|(r, t)| match *t {
                        tacet_engraving::HitTarget::Note {
                            part_idx: 0,
                            measure_idx: 0,
                            event_idx: 2,
                            ..
                        } => Some(*r),
                        _ => None,
                    })
                    .collect();
                assert_cond(
                    ev2_hits.len() >= 2,
                    format!(
                        "stage14-dual: expected both staff and lower Jianpu HitTargets for event 2, got {}",
                        ev2_hits.len()
                    ),
                );
                let lower_jianpu_rect = ev2_hits
                    .into_iter()
                    .max_by(|a, b| a.y.total_cmp(&b.y))
                    .unwrap();
                let lower_local = point(
                    px((lower_jianpu_rect.x + lower_jianpu_rect.w * 0.5) * px_per_sp),
                    px((lower_jianpu_rect.y + lower_jianpu_rect.h * 0.5) * px_per_sp),
                );
                studio.update(cx, |s, cx| {
                    s.handle_system_click(0, lower_local, 1, false, false, window, cx);
                    s.active_drag = None;
                });
                assert_cond(
                    studio.read(cx).active_tab().selection.event_idx == Some(2),
                    "stage14-dual: clicking lower Jianpu numeral strip must select event 2",
                );

                dispatch_studio_action(
                    &studio,
                    &crate::studio::CycleNotationViewAction,
                    window,
                    cx,
                );
                assert_cond(
                    studio.read(cx).notation_view == tacet_engraving::NotationViewMode::StaffTab,
                    "third CycleNotationViewAction must enter StaffTab dual view",
                );
                assert_systems_fit_inside_paper(&studio, window, cx, "stage14-staff-tab");

                dispatch_studio_action(
                    &studio,
                    &crate::studio::CycleNotationViewAction,
                    window,
                    cx,
                );
                assert_cond(
                    studio.read(cx).notation_view == tacet_engraving::NotationViewMode::Staff,
                    "fourth CycleNotationViewAction must wrap back to Staff",
                );
                window.refresh();
            })
            .unwrap_or_else(|e| fail(format!("stage 14 dual interaction error: {e}")));
            cx.background_executor()
                .timer(Duration::from_millis(50))
                .await;

            cx.update(|window, cx| {
                assert_systems_fit_inside_paper(&studio, window, cx, "stage14-back-to-staff");

                // Stage 15: Per-part GM program assignment via Command Palette (#28)
                studio.update(cx, |s, cx| {
                    s.execute_palette_command("gm_violin", window, cx);
                });
                assert_cond(
                    studio.read(cx).active_tab().document.parts[0].gm_program == Some(40),
                    "Command Palette 'gm_violin' must set active part GM program to 40",
                );

                // Stage 16: Wave A — Rehearsal mark, Tremolo, Glissando & Part Extraction cycling
                studio.update(cx, |s, cx| {
                    s.execute_palette_command("rehearsal_a", window, cx);
                    s.execute_palette_command("orn_tremolo", window, cx);
                    s.execute_palette_command("orn_glissando", window, cx);
                });
                assert_cond(
                    studio.read(cx).active_tab().document.parts[0].measures[0]
                        .rehearsal_mark
                        .as_deref()
                        == Some("A"),
                    "Command Palette 'rehearsal_a' must set rehearsal mark A",
                );
                dispatch_studio_action(
                    &studio,
                    &crate::studio::CyclePartViewAction,
                    window,
                    cx,
                );
                assert_cond(
                    studio.read(cx).active_tab().focused_part_idx == Some(0),
                    "CyclePartViewAction must focus part 0",
                );
                let _eng_part = studio.update(cx, |s, _| s.ensure_engraved(1200.0));
                dispatch_studio_action(
                    &studio,
                    &crate::studio::CyclePartViewAction,
                    window,
                    cx,
                );

                // Stage 17: Wave B — MIDI recording toggle, Part Mute/Solo & Sidebar drawer
                dispatch_studio_action(
                    &studio,
                    &crate::studio::ToggleMidiRecordAction,
                    window,
                    cx,
                );
                assert_cond(
                    studio.read(cx).recorder.is_recording(),
                    "ToggleMidiRecordAction must enter recording state",
                );
                dispatch_studio_action(
                    &studio,
                    &crate::studio::ToggleMidiRecordAction,
                    window,
                    cx,
                );
                assert_cond(
                    !studio.read(cx).recorder.is_recording(),
                    "second ToggleMidiRecordAction must exit recording state",
                );
                window.refresh();
            })
            .unwrap_or_else(|e| fail(format!("stage 17 midi record error: {e}")));
            cx.background_executor()
                .timer(Duration::from_millis(60))
                .await;

            // Stage 18: Dual-Workflow UX Overhaul verification
            // (a) Blank tab opens with empty "" ribbon (no "r1") + atomic multi-measure `|` paste & single Undo
            // (b) Direct click-on-rest pitched note insertion + canvas focus + ↑ diatonic / ⇧↑ chromatic / ⌫ rest
            // (c) Live in-place editable Source View (`Cmd+/`)
            cx.update(|window, cx| {
                dispatch_studio_action(&studio, &NewTabAction, window, cx);
                let st = studio.read(cx);
                let buf = st.inline_input.read(cx).content.to_string();
                assert_cond(
                    buf.is_empty(),
                    format!("new blank tab must open with empty ribbon buffer, got '{buf}'"),
                );
                assert_cond(
                    st.active_tab()
                        .document
                        .is_untouched_placeholder_rest_measure(0, 0, 0),
                    "new blank tab M1 IR must remain a clean full-measure rest",
                );

                // Multi-measure `|` paste across M1 and M2 (event flushes on cx.update exit)
                let inline = st.inline_input.clone();
                inline.update(cx, |inp, cx| {
                    inp.replace_text_in_range(None, "c4 d e f | g4 a b c'", window, cx);
                });
                window.refresh();
            })
            .unwrap_or_else(|e| fail(format!("stage 18a blank & multi-bar paste error: {e}")));
            cx.background_executor()
                .timer(Duration::from_millis(60))
                .await;

            cx.update(|window, cx| {
                {
                    let tab = studio.read(cx).active_tab();
                    let m1_len = tab.document.parts[0].measures[0].voices[0].events.len();
                    let m2_len = tab.document.parts[0].measures[1].voices[0].events.len();
                    assert_cond(
                        m1_len == 4 && m2_len == 4,
                        format!(
                            "multi-measure `|` paste must populate 4 notes in both M1 and M2, got ({m1_len}, {m2_len})"
                        ),
                    );
                }
                dispatch_studio_action(&studio, &UndoAction, window, cx);
                {
                    let tab = studio.read(cx).active_tab();
                    assert_cond(
                        tab.document.is_untouched_placeholder_rest_measure(0, 0, 0)
                            && tab.document.is_untouched_placeholder_rest_measure(0, 1, 0),
                        "single Undo after multi-measure `|` paste must restore both M1 and M2 rests",
                    );
                }
                window.refresh();
            })
            .unwrap_or_else(|e| fail(format!("stage 18a verify & undo error: {e}")));
            cx.background_executor()
                .timer(Duration::from_millis(70))
                .await;

            cx.update(|window, cx| {
                // Hover & click M1 whole rest at top staff line (staff_pos = 8 -> F5) using
                // system-local coordinates so this never triggers out-of-band Metal draws on
                // headless CI runners.
                let vp_w: f32 = window.viewport_size().width.into();
                let engraved = studio.update(cx, |s, _| s.ensure_engraved(vp_w));
                let (px_per_sp, ev0) = {
                    let st = studio.read(cx);
                    (
                        st.px_per_sp,
                        st.active_tab().document.parts[0].measures[0].voices[0].events[0],
                    )
                };
                let frame = engraved.systems[0]
                    .measure_frame(0, 0)
                    .unwrap_or_else(|| fail("blank tab M1 measure_frame missing"));
                let ev_rect = engraved.systems[0]
                    .event_bounds(ev0)
                    .unwrap_or_else(|| fail("blank tab M1 rest bounds missing"));
                let local_rest_pt = point(
                    px((ev_rect.x + ev_rect.w * 0.5) * px_per_sp),
                    px(frame.staff_top_y_sp * px_per_sp),
                );
                studio.update(cx, |s, cx| {
                    s.handle_system_hover(0, local_rest_pt, window, cx);
                });
                assert_cond(
                    studio
                        .read(cx)
                        .hover_ghost
                        .is_some_and(|g| g.staff_pos == 8),
                    "hovering over M1 rest at top staff line must display F5 (staff_pos=8) ghost notehead",
                );
                studio.update(cx, |s, cx| {
                    s.handle_system_click(0, local_rest_pt, 1, false, false, window, cx);
                    s.active_drag = None;
                });

                {
                    let st = studio.read(cx);
                    assert_cond(
                        st.canvas_focus.is_focused(window),
                        "clicking rest to insert note must focus canvas_focus for direct single-key editing",
                    );
                    let m0 = &st.active_tab().document.parts[0].measures[0];
                    assert_cond(
                        m0.voices[0].events.len() >= 2,
                        "clicking whole rest with quarter duration must split remaining rest beats",
                    );
                    let inserted_pitch = st.active_tab().document.events[m0.voices[0].events[0]]
                        .kind
                        .primary_pitch();
                    assert_cond(
                        inserted_pitch
                            == Some(tacet_ir::Pitch::new(tacet_ir::DiatonicStep::F, 0, 5)),
                        format!("clicking top treble line must insert F5, got {inserted_pitch:?}"),
                    );
                }

                // Direct canvas single-key editing on clicked note: Up -> G5, Shift+Up -> G#5, Backspace -> Rest!
                studio.update(cx, |s, cx| {
                    s.handle_canvas_key_down(
                        &KeyDownEvent {
                            keystroke: Keystroke {
                                modifiers: Modifiers::default(),
                                key: "up".to_owned(),
                                key_char: None,
                            },
                            is_held: false,
                            prefer_character_input: false,
                        },
                        window,
                        cx,
                    );
                });
                {
                    let tab = studio.read(cx).active_tab();
                    let ev_id = tab.document.parts[0].measures[0].voices[0].events[0];
                    assert_cond(
                        tab.document.events[ev_id].kind.primary_pitch()
                            == Some(tacet_ir::Pitch::new(tacet_ir::DiatonicStep::G, 0, 5)),
                        "Up key on canvas must transpose F5 diatonically to G5",
                    );
                }
                studio.update(cx, |s, cx| {
                    s.handle_canvas_key_down(
                        &KeyDownEvent {
                            keystroke: Keystroke {
                                modifiers: Modifiers {
                                    shift: true,
                                    ..Default::default()
                                },
                                key: "up".to_owned(),
                                key_char: None,
                            },
                            is_held: false,
                            prefer_character_input: false,
                        },
                        window,
                        cx,
                    );
                });
                {
                    let tab = studio.read(cx).active_tab();
                    let ev_id = tab.document.parts[0].measures[0].voices[0].events[0];
                    assert_cond(
                        tab.document.events[ev_id].kind.primary_pitch()
                            == Some(tacet_ir::Pitch::new(tacet_ir::DiatonicStep::G, 1, 5)),
                        "Shift+Up key on canvas must transpose G5 chromatically to G#5",
                    );
                }
                studio.update(cx, |s, cx| {
                    s.handle_canvas_key_down(
                        &KeyDownEvent {
                            keystroke: Keystroke {
                                modifiers: Modifiers::default(),
                                key: "backspace".to_owned(),
                                key_char: None,
                            },
                            is_held: false,
                            prefer_character_input: false,
                        },
                        window,
                        cx,
                    );
                });
                {
                    let tab = studio.read(cx).active_tab();
                    let ev_id = tab.document.parts[0].measures[0].voices[0].events[0];
                    assert_cond(
                        matches!(tab.document.events[ev_id].kind, tacet_ir::EventKind::Rest)
                            && tab.document.measure_voice_duration(0, 0, 0)
                                == num_rational::Ratio::new(1, 1),
                        "Backspace on canvas must turn selected note into equal-duration rest preserving 4/4 rhythm",
                    );
                }

                // Live in-place editable Source View (`Cmd+/`)
                dispatch_studio_action(&studio, &ToggleSourceView, window, cx);
                assert_cond(
                    studio.read(cx).source_view_mode && !studio.read(cx).source_editing_active,
                    "entering Source View should start with canvas_focus and source_editing_active=false",
                );
                dispatch_studio_action(&studio, &crate::studio::OpenInlineRibbon, window, cx);
                assert_cond(
                    studio.read(cx).source_view_mode && studio.read(cx).source_editing_active,
                    "Enter in Source View must activate in-place row editing",
                );
                let inline = studio.read(cx).inline_input.clone();
                inline.update(cx, |inp, cx| {
                    let len = inp.utf16_len();
                    inp.replace_text_in_range(Some(0..len), "e4 f g a", window, cx);
                });
                window.refresh();
            })
            .unwrap_or_else(|e| fail(format!("stage 18b canvas & source edit error: {e}")));
            cx.background_executor()
                .timer(Duration::from_millis(60))
                .await;

            cx.update(|window, cx| {
                {
                    let tab = studio.read(cx).active_tab();
                    assert_cond(
                        tab.document.parts[0].measures[0].voices[0].events.len() == 4,
                        "in-place Source View edit must update canonical IR live",
                    );
                }
                dispatch_studio_action(&studio, &ToggleSourceView, window, cx);
                assert_cond(
                    !studio.read(cx).source_view_mode && !studio.read(cx).source_editing_active,
                    "exiting Source View must return cleanly to engraved staff",
                );

                // Stage 19: Automatic Playback Page-Turn & Scroll Follow (Continuous + A4 Paginated)
                // Build a 64-measure note-populated 2-part score in memory (independent of CWD)
                // so total engraved height far exceeds the viewport in both views.
                studio.update(cx, |s, cx| {
                    s.load_preset(SamplePreset::MinuetTwoPart, window, cx);
                    {
                        let doc = &mut s.active_tab_mut().document;
                        let template_len = doc.measure_count().max(1);
                        let part_count = doc.parts.len();
                        while doc.measure_count() < 64 {
                            for src_idx in 0..template_len {
                                if doc.measure_count() >= 64 {
                                    break;
                                }
                                for p_idx in 0..part_count {
                                    let voice_events: Vec<Vec<_>> = doc.parts[p_idx].measures
                                        [src_idx]
                                        .voices
                                        .iter()
                                        .map(|v| {
                                            v.events
                                                .iter()
                                                .filter_map(|&eid| doc.events.get(eid).cloned())
                                                .collect()
                                        })
                                        .collect();
                                    let _ = doc.alloc_measure(p_idx);
                                    let new_m_idx = doc.parts[p_idx].measures.len() - 1;
                                    for (v_idx, evs) in voice_events.into_iter().enumerate() {
                                        for ev in evs {
                                            doc.push_event(p_idx, new_m_idx, v_idx, ev);
                                        }
                                    }
                                }
                            }
                        }
                        doc.renumber_measures();
                    }
                    s.bump_doc_revision(window);
                    s.pending_scroll_to_selection = false;
                    s.score_scroll_handle.set_offset(point(px(0.0), px(0.0)));
                    cx.notify();
                });
                window.refresh();
            })
            .unwrap_or_else(|e| fail(format!("stage 19 setup error: {e}")));
            wait_ui_test_frames(cx, 3).await;

            // 19a: Start playback near the bottom of the score while viewport is at top (y == 0)
            // -> continuous view must smoothly scroll downward to follow playback.
            cx.update(|window, cx| {
                let st = studio.read(cx);
                let max_off_y = f32::from(st.score_scroll_handle.max_offset().y);
                let vp_b = st.score_scroll_handle.bounds();
                let child0_b = st.score_scroll_handle.bounds_for_item(0);
                let m_count = st.active_tab().document.measure_count();
                let sys_len = st.system_origins.lock().map(|m| m.len()).unwrap_or(0);
                assert_cond(
                    max_off_y > 120.0,
                    format!(
                        "stage 19a multi-system score must overflow viewport vertically (max_off_y={max_off_y}, measures={m_count}, sys_origins={sys_len}, vp={vp_b:?}, child0={child0_b:?})"
                    ),
                );
                studio.update(cx, |s, _| {
                    let target_m = s.active_tab().document.measure_count().saturating_sub(3);
                    s.active_tab_mut().selection.measure_idx = target_m;
                    s.pending_scroll_to_selection = false;
                    s.score_scroll_handle.set_offset(point(px(0.0), px(0.0)));
                });
                dispatch_studio_action(&studio, &TogglePlayback, window, cx);
                assert_cond(
                    studio.read(cx).audio.playback_snapshot().is_playing,
                    "stage 19a TogglePlayback must start playback",
                );
                window.refresh();
            })
            .unwrap_or_else(|e| fail(format!("stage 19a playback start error: {e}")));
            wait_ui_test_frames(cx, 15).await;

            // Verify continuous auto-scroll moved downward, then trigger PlayFromStartAction -> must scroll back to top!
            cx.update(|window, cx| {
                let st = studio.read(cx);
                let y_down = f32::from(st.score_scroll_handle.offset().y);
                let max_off_y = f32::from(st.score_scroll_handle.max_offset().y);
                let snap = st.audio.playback_snapshot();
                assert_cond(
                    y_down < -40.0,
                    format!(
                        "continuous playback must auto-scroll downward to active system (got offset.y={y_down}, max_off_y={max_off_y}, playing={}, beat={}, target_y={:?})",
                        snap.is_playing, snap.current_quarter_beat, st.playback_scroll.target_y
                    ),
                );
                dispatch_studio_action(&studio, &PlayFromStartAction, window, cx);
                window.refresh();
            })
            .unwrap_or_else(|e| fail(format!("stage 19a verify & play-from-start error: {e}")));
            wait_ui_test_frames(cx, 15).await;

            // Verify PlayFromStart scrolled back near top, then switch to A4 Paginated View and verify page-turn!
            cx.update(|window, cx| {
                let y_top = f32::from(studio.read(cx).score_scroll_handle.offset().y);
                assert_cond(
                    y_top > -20.0,
                    format!(
                        "PlayFromStart must auto-scroll back toward top of score (got offset.y={y_top})"
                    ),
                );
                dispatch_studio_action(&studio, &TogglePlayback, window, cx);
                assert_cond(
                    !studio.read(cx).audio.playback_snapshot().is_playing,
                    "stage 19a stop playback cleanly",
                );

                // 19b: Enter A4 Paginated View and allow 1 frame for prepaint to capture page system bounds.
                dispatch_studio_action(&studio, &TogglePageViewAction, window, cx);
                assert_cond(
                    studio.read(cx).page_view_mode,
                    "stage 19b must enter A4 paginated view",
                );
                studio.update(cx, |s, _| {
                    s.score_scroll_handle.set_offset(point(px(0.0), px(0.0)));
                });
                window.refresh();
            })
            .unwrap_or_else(|e| fail(format!("stage 19b enter A4 view error: {e}")));
            wait_ui_test_frames(cx, 3).await;

            cx.update(|window, cx| {
                studio.update(cx, |s, _| {
                    let target_m = s.active_tab().document.measure_count().saturating_sub(3);
                    s.active_tab_mut().selection.measure_idx = target_m;
                    s.score_scroll_handle.set_offset(point(px(0.0), px(0.0)));
                });
                dispatch_studio_action(&studio, &TogglePlayback, window, cx);
                window.refresh();
            })
            .unwrap_or_else(|e| fail(format!("stage 19b A4 playback start error: {e}")));
            wait_ui_test_frames(cx, 15).await;

            cx.update(|window, cx| {
                let st = studio.read(cx);
                let y_a4 = f32::from(st.score_scroll_handle.offset().y);
                let max_off_y = f32::from(st.score_scroll_handle.max_offset().y);
                let snap = st.audio.playback_snapshot();
                assert_cond(
                    y_a4 < -40.0,
                    format!(
                        "A4 paginated playback must auto-turn pages downward to active system (got offset.y={y_a4}, max_off_y={max_off_y}, playing={}, beat={}, target_y={:?})",
                        snap.is_playing, snap.current_quarter_beat, st.playback_scroll.target_y
                    ),
                );
                dispatch_studio_action(&studio, &TogglePlayback, window, cx);
                dispatch_studio_action(&studio, &TogglePageViewAction, window, cx);
                window.refresh();
            })
            .unwrap_or_else(|e| fail(format!("stage 19b teardown error: {e}")));
            wait_ui_test_frames(cx, 2).await;

            // 20. Zed-Style Full Workspace & Hot-Exit Session Persistence + Per-Tab Scroll Isolation:
            let session_dir = tmp_dir.join("session-test");
            let _ = fs::create_dir_all(&session_dir);
            let prefs_path = session_dir.join("preferences.json");
            let session_path = session_dir.join("session.json");
            let autosave_dir = session_dir.join("autosave");
            let saved_score_path = session_dir.join("session-score.tacet");
            let expected_scroll_y_cell = std::rc::Rc::new(std::cell::Cell::new(0.0f32));
            let expected_bars_after_edit_cell = std::rc::Rc::new(std::cell::Cell::new(0usize));

            {
                let saved_score_path_c = saved_score_path.clone();
                let expected_scroll_y_c = expected_scroll_y_cell.clone();
                let expected_bars_c = expected_bars_after_edit_cell.clone();
                cx.update(|window, cx| {
                    // Ensure clean 2-tab layout: Tab 0 is our long 64-bar score saved to disk,
                    // then mutated so it becomes dirty (hot-exit test!), scrolled down; Tab 1 is blank.
                    studio.update(cx, |s, cx| {
                        while s.tabs.len() > 1 {
                            let drop_idx = if s.active_tab_idx == 0 { 1 } else { 0 };
                            s.close_tab_force(drop_idx, window, cx);
                        }
                        assert_cond(
                            s.active_tab().document.measure_count() >= 32,
                            format!(
                                "stage 20 Tab 0 must retain multi-system score (got {} bars)",
                                s.active_tab().document.measure_count()
                            ),
                        );
                        s.save_active_tab_to_path(saved_score_path_c, window, cx)
                            .unwrap_or_else(|e| {
                                fail(format!("stage 20 save_active_tab_to_path failed: {e}"))
                            });
                        assert_cond(
                            !s.active_tab().is_dirty(),
                            "stage 20 Tab 0 must be clean immediately after saving to disk",
                        );
                    });
                    dispatch_studio_action(&studio, &AppendMeasureAction, window, cx);
                    studio.update(cx, |s, cx| {
                        assert_cond(
                            s.active_tab().is_dirty(),
                            "stage 20 Tab 0 must become dirty after appending unsaved measure",
                        );
                        expected_bars_c.set(s.active_tab().document.measure_count());
                        s.active_tab_mut().selection.part_idx = 1;
                        s.active_tab_mut().selection.measure_idx = 8;
                        s.active_tab_mut().selection.event_idx = Some(0);
                        s.set_authoring_mode(AuthoringMode::JianpuMovableDo, window, cx);
                        s.px_per_sp = 14.5;
                    });
                    if !studio.read(cx).audio.metronome_enabled() {
                        dispatch_studio_action(&studio, &ToggleMetronomeAction, window, cx);
                    }
                    if !studio.read(cx).concert_pitch_mode {
                        dispatch_studio_action(&studio, &ToggleConcertPitchAction, window, cx);
                    }
                    window.refresh();
                })
                .unwrap_or_else(|e| fail(format!("stage 20 setup error: {e}")));
                let _ = expected_scroll_y_c;
            }
            wait_ui_test_frames(cx, 3).await;

            // Scroll Tab 0 downward, switch to a new Tab 1 (scroll = 0), switch back to Tab 0,
            // and verify GPUI preserves Tab 0's exact scroll offset across tab switches & prepaint!
            {
                let expected_scroll_y_c = expected_scroll_y_cell.clone();
                cx.update(|window, cx| {
                    studio.update(cx, |s, cx| {
                        let max_y = f32::from(s.score_scroll_handle.max_offset().y);
                        assert_cond(
                            max_y > 120.0,
                            format!("stage 20 Tab 0 must be scrollable (max_y={max_y})"),
                        );
                        let target_y = -(max_y * 0.4).clamp(80.0, 240.0);
                        s.score_scroll_handle
                            .set_offset(point(px(0.0), px(target_y)));
                        expected_scroll_y_c.set(target_y);
                        s.new_blank_tab(window, cx);
                        assert_cond(
                            s.tabs.len() == 2 && s.active_tab_idx == 1,
                            "stage 20 must have 2 open tabs with Tab 1 active",
                        );
                        let tab1_y = f32::from(s.score_scroll_handle.offset().y);
                        assert_cond(
                            tab1_y.abs() < 1.0,
                            format!("stage 20 fresh Tab 1 must start at top (got y={tab1_y})"),
                        );
                        s.switch_to_tab(0, window, cx);
                    });
                    window.refresh();
                })
                .unwrap_or_else(|e| fail(format!("stage 20 tab-scroll switch error: {e}")));
            }
            wait_ui_test_frames(cx, 2).await;

            {
                let prefs_path_c = prefs_path.clone();
                let session_path_c = session_path.clone();
                let autosave_dir_c = autosave_dir.clone();
                let saved_score_path_c = saved_score_path.clone();
                let expected_scroll_y_c = expected_scroll_y_cell.clone();
                let expected_bars_c = expected_bars_after_edit_cell.clone();
                cx.update(|window, cx| {
                    let expected_y = expected_scroll_y_c.get();
                    let actual_y = f32::from(studio.read(cx).score_scroll_handle.offset().y);
                    assert_cond(
                        (actual_y - expected_y).abs() <= 4.0,
                        format!(
                            "stage 20 switching back to Tab 0 must preserve exact scroll offset after GPUI prepaint (expected {expected_y}, got {actual_y})"
                        ),
                    );

                    // Save complete workspace state to isolated directory and verify full round-trip!
                    let autosave_mgr = AutosaveManager::with_dir(autosave_dir_c);
                    studio.update(cx, |s, _| {
                        s.save_workspace_state_to(
                            &prefs_path_c,
                            &session_path_c,
                            &autosave_mgr,
                            Some(window),
                        )
                        .unwrap_or_else(|e| fail(format!("stage 20 save_workspace_state_to failed: {e}")));
                    });

                    let loaded_prefs = UserPreferences::load_from(&prefs_path_c);
                    let loaded_sess = WorkspaceSession::load_from(&session_path_c)
                        .unwrap_or_else(|| fail("stage 20 session.json failed to reload"));
                    assert_cond(
                        loaded_prefs.authoring_mode == "jianpu",
                        format!("stage 20 prefs authoring_mode mismatch: {}", loaded_prefs.authoring_mode),
                    );
                    assert_cond(
                        loaded_sess.tabs.len() == 2
                            && loaded_sess.active_tab_idx == 0
                            && (loaded_sess.px_per_sp - 14.5).abs() < 0.01
                            && loaded_sess.metronome_enabled
                            && loaded_sess.concert_pitch_mode
                            && loaded_sess
                                .window_bounds
                                .as_ref()
                                .and_then(|wb| wb.to_gpui())
                                .is_some(),
                        format!("stage 20 reloaded session metadata mismatch: {loaded_sess:?}"),
                    );

                    let restored = restore_workspace_tabs(
                        &loaded_prefs,
                        Some(&loaded_sess),
                        &autosave_mgr,
                        None,
                        tacet_ir::ScoreDocument::sample_autumn_leaves_etude(),
                        studio.read(cx).locale,
                    );
                    assert_cond(
                        restored.tabs.len() == 2 && restored.active_tab_idx == 0,
                        "stage 20 restored workspace must have 2 tabs with Tab 0 active",
                    );
                    assert_cond(
                        restored.tabs[0].is_dirty()
                            && restored.tabs[0].file_path.as_deref()
                                == Some(saved_score_path_c.as_path())
                            && restored.tabs[0].document.measure_count() == expected_bars_c.get()
                            && restored.tabs[0].selection.part_idx == 1
                            && restored.tabs[0].selection.measure_idx == 8
                            && (restored.tabs[0].scroll_offset_y - expected_y).abs() <= 4.0,
                        format!(
                            "stage 20 Tab 0 hot-exit restoration mismatch: dirty={}, bars={}, sel={:?}, scroll_y={}",
                            restored.tabs[0].is_dirty(),
                            restored.tabs[0].document.measure_count(),
                            restored.tabs[0].selection,
                            restored.tabs[0].scroll_offset_y
                        ),
                    );
                    assert_cond(
                        restored.tabs[1].file_path.is_none()
                            && restored.tabs[1].untitled_num.is_some(),
                        "stage 20 Tab 1 untitled tab must restore cleanly",
                    );

                    // Reset transient studio modes cleanly before Stage 21.
                    if studio.read(cx).audio.metronome_enabled() {
                        dispatch_studio_action(&studio, &ToggleMetronomeAction, window, cx);
                    }
                    if studio.read(cx).concert_pitch_mode {
                        dispatch_studio_action(&studio, &ToggleConcertPitchAction, window, cx);
                    }
                    studio.update(cx, |s, cx| {
                        s.px_per_sp = 11.5;
                        s.set_authoring_mode(AuthoringMode::LilyRelative, window, cx);
                    });

                    let _ = fs::remove_dir_all(&tmp_dir);

                    // Stage 21: VS Code / Zed-grade Tab System (disambiguation, preview slot reuse,
                    // pinned protection, per-tab independent view state, ⇧⌘T reopen closed, MRU).
                    let stage21_stamp = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map(|d| d.as_nanos())
                        .unwrap_or(0);
                    let stage21_dir =
                        tmp_dir.with_file_name(format!("tacet-stage21-{stage21_stamp}"));
                    let dir_a = stage21_dir.join("draft");
                    let dir_b = stage21_dir.join("final");
                    let _ = fs::create_dir_all(&dir_a);
                    let _ = fs::create_dir_all(&dir_b);
                    let file_a = dir_a.join("etude.tacet");
                    let file_b = dir_b.join("etude.tacet");
                    let file_c = dir_b.join("preview_c.tacet");
                    let _ = fs::write(
                        &file_a,
                        tacet_format::to_tacet_string(&tacet_ir::ScoreDocument::sample_ode_to_joy())
                            .expect("serialize file_a"),
                    );
                    let _ = fs::write(
                        &file_b,
                        tacet_format::to_tacet_string(
                            &tacet_ir::ScoreDocument::sample_minuet_two_part(),
                        )
                        .expect("serialize file_b"),
                    );
                    let _ = fs::write(
                        &file_c,
                        tacet_format::to_tacet_string(
                            &tacet_ir::ScoreDocument::sample_autumn_leaves_etude(),
                        )
                        .expect("serialize file_c"),
                    );
                    let file_a = fs::canonicalize(&file_a).unwrap_or(file_a);
                    let file_b = fs::canonicalize(&file_b).unwrap_or(file_b);
                    let file_c = fs::canonicalize(&file_c).unwrap_or(file_c);

                    studio.update(cx, |s, cx| {
                        while s.tabs.len() > 1 {
                            s.close_tab_force(s.tabs.len() - 1, window, cx);
                        }
                        s.closed_tabs.clear();
                        let _ = s.open_path_in_tab_with_mode(
                            file_a.clone(),
                            OpenTabMode::Permanent,
                            window,
                            cx,
                        );
                        let _ = s.open_path_in_tab_with_mode(
                            file_b.clone(),
                            OpenTabMode::Preview,
                            window,
                            cx,
                        );
                    });

                    // 21A: Disambiguated tab titles for draft/etude.tacet vs final/etude.tacet.
                    {
                        let s = studio.read(cx);
                        let titles = compute_disambiguated_tab_titles(&s.tabs, s.locale);
                        assert_cond(
                            titles.iter().any(|t| t == "etude.tacet — draft")
                                && titles.iter().any(|t| t == "etude.tacet — final"),
                            format!("stage 21A expected disambiguated titles, got {titles:?}"),
                        );
                        assert_cond(
                            s.active_tab().is_preview,
                            "stage 21A file_b should open as Preview tab",
                        );
                    }

                    // 21B: Opening another file in Preview mode reuses the same Preview slot.
                    let tabs_before_preview = studio.read(cx).tabs.len();
                    studio.update(cx, |s, cx| {
                        let _ = s.open_path_in_tab_with_mode(
                            file_c.clone(),
                            OpenTabMode::Preview,
                            window,
                            cx,
                        );
                    });
                    assert_cond(
                        studio.read(cx).tabs.len() == tabs_before_preview
                            && studio.read(cx).active_tab().is_preview,
                        "stage 21B Preview mode must reuse existing clean Preview tab slot",
                    );

                    // Editing promotes Preview tab to Permanent automatically.
                    dispatch_studio_action(&studio, &AppendMeasureAction, window, cx);
                    assert_cond(
                        !studio.read(cx).active_tab().is_preview && studio.read(cx).active_tab().is_dirty(),
                        "stage 21B edit must auto-promote Preview tab to Permanent",
                    );

                    // 21C: Per-tab independent view state (Jianpu + 16.0 px/sp on file_c vs Staff + A4 on file_a).
                    studio.update(cx, |s, cx| {
                        s.notation_view = tacet_engraving::NotationViewMode::Jianpu;
                        s.px_per_sp = 16.0;
                        s.page_view_mode = false;
                        // Switch to file_a and set Staff + A4 + 11.5 px/sp.
                        let idx_a = s
                            .tabs
                            .iter()
                            .position(|t| t.file_path.as_deref() == Some(file_a.as_path()))
                            .unwrap_or(0);
                        s.switch_to_tab(idx_a, window, cx);
                        s.notation_view = tacet_engraving::NotationViewMode::Staff;
                        s.px_per_sp = 11.5;
                        s.page_view_mode = true;
                    });
                    // MRU Ctrl+Tab switches right back to file_c with its independent Jianpu + 16.0 state!
                    dispatch_studio_action(&studio, &MruNextTabAction, window, cx);
                    {
                        let s = studio.read(cx);
                        assert_cond(
                            s.active_tab().file_path.as_deref() == Some(file_c.as_path())
                                && s.notation_view == tacet_engraving::NotationViewMode::Jianpu
                                && (s.px_per_sp - 16.0).abs() < 0.01
                                && !s.page_view_mode,
                            format!(
                                "stage 21C MRU + per-tab view state mismatch: view={:?}, px={}, page={}",
                                s.notation_view, s.px_per_sp, s.page_view_mode
                            ),
                        );
                    }
                    // Switch back to file_a via MRU and verify A4 + Staff + 11.5 restored!
                    dispatch_studio_action(&studio, &MruNextTabAction, window, cx);
                    {
                        let s = studio.read(cx);
                        assert_cond(
                            s.active_tab().file_path.as_deref() == Some(file_a.as_path())
                                && s.notation_view == tacet_engraving::NotationViewMode::Staff
                                && (s.px_per_sp - 11.5).abs() < 0.01
                                && s.page_view_mode,
                            "stage 21C switching back to file_a must restore its Staff + A4 view state",
                        );
                    }

                    // 21D: Pinned tab moves to index 0, is protected from ⌘W & Close Saved.
                    dispatch_studio_action(&studio, &PinActiveTabAction, window, cx);
                    assert_cond(
                        studio.read(cx).tabs[0].is_pinned
                            && studio.read(cx).tabs[0].file_path.as_deref() == Some(file_a.as_path()),
                        "stage 21D pinning active tab must move it to pinned left partition (idx 0)",
                    );
                    let count_before_pin_close = studio.read(cx).tabs.len();
                    dispatch_studio_action(&studio, &CloseTabAction, window, cx);
                    assert_cond(
                        studio.read(cx).tabs.len() == count_before_pin_close
                            && studio.read(cx).tabs[0].is_pinned,
                        "stage 21D CloseTabAction (⌘W) must protect pinned tab",
                    );
                    dispatch_studio_action(&studio, &CloseSavedTabsAction, window, cx);
                    assert_cond(
                        studio.read(cx).tabs[0].is_pinned
                            && studio.read(cx).tabs[0].file_path.as_deref() == Some(file_a.as_path()),
                        "stage 21D CloseSavedTabsAction must keep pinned clean tabs",
                    );

                    // 21E: Close dirty file_c and restore it losslessly with ⇧⌘T (ReopenClosedTabAction)!
                    let (expected_c_bars, expected_c_idx) = {
                        let s = studio.read(cx);
                        let i = s
                            .tabs
                            .iter()
                            .position(|t| t.file_path.as_deref() == Some(file_c.as_path()))
                            .expect("file_c still open");
                        (s.tabs[i].document.measure_count(), i)
                    };
                    studio.update(cx, |s, cx| {
                        s.close_tab_force(expected_c_idx, window, cx);
                    });
                    dispatch_studio_action(&studio, &ReopenClosedTabAction, window, cx);
                    {
                        let s = studio.read(cx);
                        assert_cond(
                            s.active_tab().file_path.as_deref() == Some(file_c.as_path())
                                && s.active_tab().is_dirty()
                                && s.active_tab().document.measure_count() == expected_c_bars
                                && s.notation_view == tacet_engraving::NotationViewMode::Jianpu
                                && (s.px_per_sp - 16.0).abs() < 0.01,
                            "stage 21E ⇧⌘T must restore closed dirty tab, measure count, and per-tab view config",
                        );
                    }

                    // Clean up Stage 21 temp directory & restore clean view defaults.
                    studio.update(cx, |s, cx| {
                        if s.tabs[0].is_pinned {
                            let id = s.tabs[0].id;
                            s.toggle_pin_tab(id, window, cx);
                        }
                        s.notation_view = tacet_engraving::NotationViewMode::Staff;
                        s.page_view_mode = false;
                        s.px_per_sp = 11.5;
                    });
                    let _ = fs::remove_dir_all(&stage21_dir);

                    // Stage 22: Unified `⌘P` Quick Open, `:bar` Go-to-Measure, `@symbol` Go-to-Symbol,
                    // Breadcrumbs, and `⌘F` Find in Score.
                    studio.update(cx, |s, cx| {
                        s.load_preset(SamplePreset::AutumnLeaves, window, cx);
                        // Annotate bar 5 (idx 4) with rehearsal [Bridge] and bar 6 (idx 5) with lyric + chord.
                        let tab = s.active_tab_mut();
                        if tab.document.parts[0].measures.len() > 5 {
                            tab.document.parts[0].measures[4].rehearsal_mark =
                                Some("Bridge".to_owned());
                            tab.document.parts[0].measures[5].lyrics.push(
                                tacet_ir::LyricToken::new(0, "Autumn", false, 1),
                            );
                            tab.document.parts[0].measures[5].chords.push(
                                tacet_ir::AnchoredChordSymbol::new(
                                    num_rational::Ratio::new(0, 1),
                                    "Cmaj7",
                                ),
                            );
                            tab.bump_revision();
                        }
                    });

                    // 22A: `⌘P` Quick Open opens in Files mode and lists open tabs.
                    dispatch_studio_action(&studio, &OpenQuickOpenAction, window, cx);
                    {
                        let s = studio.read(cx);
                        assert_cond(
                            s.palette_open && s.palette_mode == PaletteMode::Files,
                            "stage 22A OpenQuickOpenAction must open palette in Files mode",
                        );
                        let entries = s.filtered_palette_entries("");
                        assert_cond(
                            !entries.is_empty(),
                            "stage 22A Quick Open must list open tabs",
                        );
                    }

                    // 22B: `:6` Go-to-Measure jumps directly to measure_idx == 5.
                    dispatch_studio_action(&studio, &OpenGoToMeasureAction, window, cx);
                    studio.update(cx, |s, cx| {
                        let entries = s.filtered_palette_entries(":6");
                        assert_cond(
                            !entries.is_empty(),
                            "stage 22B ':6' must yield GoToMeasure entry",
                        );
                        s.execute_palette_entry(entries[0].clone(), window, cx);
                    });
                    assert_cond(
                        studio.read(cx).active_tab().selection.measure_idx == 5
                            && !studio.read(cx).palette_open,
                        "stage 22B executing ':6' must jump to measure_idx 5 and close palette",
                    );

                    // 22C: `@Bridge` Go-to-Symbol jumps to rehearsal mark [Bridge] at measure_idx == 4.
                    dispatch_studio_action(&studio, &OpenGoToSymbolAction, window, cx);
                    studio.update(cx, |s, cx| {
                        let entries = s.filtered_palette_entries("@Bridge");
                        assert_cond(
                            !entries.is_empty(),
                            "stage 22C '@Bridge' must match rehearsal mark [Bridge]",
                        );
                        s.execute_palette_entry(entries[0].clone(), window, cx);
                    });
                    assert_cond(
                        studio.read(cx).active_tab().selection.measure_idx == 4,
                        "stage 22C executing '@Bridge' must jump to measure_idx 4",
                    );

                    // 22D: `⌘F` Find in Score finds lyric "Autumn" (bar 6) and chord "Cmaj7".
                    dispatch_studio_action(&studio, &ToggleFindInScoreAction, window, cx);
                    assert_cond(
                        studio.read(cx).find_open,
                        "stage 22D ToggleFindInScoreAction must open Find in Score bar",
                    );
                    studio.update(cx, |s, cx| {
                        s.update_find_query("Autumn", window, cx);
                    });
                    assert_cond(
                        studio.read(cx).find_matches.len() == 1
                            && studio.read(cx).active_tab().selection.measure_idx == 5,
                        "stage 22D Find in Score must match lyric 'Autumn' at measure_idx 5",
                    );
                    studio.update(cx, |s, cx| {
                        s.update_find_query("cmaj7", window, cx);
                    });
                    assert_cond(
                        studio.read(cx).find_matches.len() >= 2
                            && studio
                                .read(cx)
                                .find_matches
                                .iter()
                                .any(|h| h.measure_idx == 5),
                        "stage 22D Find in Score must match multiple 'cmaj7' chords including measure_idx 5",
                    );
                    let first_hit_bar = studio.read(cx).active_tab().selection.measure_idx;
                    studio.update(cx, |s, cx| {
                        s.find_next_match(window, cx);
                    });
                    assert_cond(
                        studio.read(cx).active_tab().selection.measure_idx != first_hit_bar,
                        "stage 22D find_next_match must advance to next chord hit",
                    );
                    studio.update(cx, |s, cx| {
                        s.find_prev_match(window, cx);
                    });
                    assert_cond(
                        studio.read(cx).active_tab().selection.measure_idx == first_hit_bar,
                        "stage 22D find_prev_match must step back to first chord hit",
                    );
                    dispatch_studio_action(&studio, &DismissModalOrRibbon, window, cx);
                    assert_cond(
                        !studio.read(cx).find_open,
                        "stage 22D Esc must close Find in Score bar",
                    );

                    // Stage 23: Split Editor Panes (`⌘\`), Independent Per-Pane Views, Zero-Latency
                    // Shared-Buffer Propagation, Smart Dirty Close Guard & Split Session Persistence.
                    let bars_before_split = studio.read(cx).active_tab().document.measure_count();
                    dispatch_studio_action(&studio, &SplitEditorRightAction, window, cx);
                    {
                        let s = studio.read(cx);
                        let p0_idx = s.pane_active_tab_index(0).expect("pane 0 tab");
                        let p1_idx = s.pane_active_tab_index(1).expect("pane 1 tab");
                        assert_cond(
                            s.split_direction == Some(SplitDirection::Horizontal)
                                && s.focused_pane == 1
                                && s.tabs[p0_idx].buffer_group_id == s.tabs[p1_idx].buffer_group_id,
                            "stage 23A SplitEditorRightAction must open Horizontal pane 1 sharing buffer_group_id",
                        );
                    }

                    // Set Pane 1 to Projected Source View while Pane 0 stays Engraved Staff View.
                    dispatch_studio_action(&studio, &ToggleSourceView, window, cx);
                    assert_cond(
                        studio.read(cx).source_view_mode,
                        "stage 23B Pane 1 should switch to source_view_mode",
                    );
                    dispatch_studio_action(&studio, &FocusPrimaryPaneAction, window, cx);
                    {
                        let s = studio.read(cx);
                        let p1_idx = s.pane_active_tab_index(1).expect("pane 1 tab");
                        assert_cond(
                            s.focused_pane == 0
                                && !s.source_view_mode
                                && s.tabs[p1_idx].view.source_view_mode,
                            "stage 23B Pane 0 and Pane 1 must maintain independent source_view_mode simultaneously",
                        );
                    }

                    // Mutating score in Pane 0 immediately updates Pane 1 via `propagate_shared_buffer`!
                    dispatch_studio_action(&studio, &AppendMeasureAction, window, cx);
                    {
                        let s = studio.read(cx);
                        let p0_idx = s.pane_active_tab_index(0).expect("pane 0 tab");
                        let p1_idx = s.pane_active_tab_index(1).expect("pane 1 tab");
                        assert_cond(
                            s.tabs[p0_idx].document.measure_count() == bars_before_split + 1
                                && s.tabs[p1_idx].document.measure_count() == bars_before_split + 1
                                && s.tabs[p1_idx].is_dirty(),
                            "stage 23C editing Pane 0 must immediately sync document & dirty flag to Pane 1 sibling",
                        );
                    }

                    // Split session roundtrip check.
                    let stage23_stamp = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map(|d| d.as_nanos())
                        .unwrap_or(0);
                    let stage23_dir =
                        tmp_dir.with_file_name(format!("tacet-stage23-{stage23_stamp}"));
                    let s23_prefs = stage23_dir.join("prefs.json");
                    let s23_sess = stage23_dir.join("session.json");
                    let s23_auto = AutosaveManager::with_dir(stage23_dir.join("autosave"));
                    studio.update(cx, |s, _| {
                        s.split_ratio = 0.62;
                        s.save_workspace_state_to(&s23_prefs, &s23_sess, &s23_auto, Some(window))
                            .expect("stage 23 save split session");
                    });
                    let loaded_s23 =
                        WorkspaceSession::load_from(&s23_sess).expect("load stage 23 session");
                    assert_cond(
                        loaded_s23.split_direction.as_deref() == Some("horizontal")
                            && (loaded_s23.split_ratio - 0.62).abs() < 0.01
                            && loaded_s23.tabs.iter().any(|t| t.pane_idx == 1),
                        "stage 23D WorkspaceSession must persist split_direction, split_ratio & pane_idx",
                    );
                    let _ = fs::remove_dir_all(&stage23_dir);

                    // Smart dirty close guard: closing dirty linked tab in Pane 1 closes immediately
                    // without prompting and collapses split view cleanly while Pane 0 keeps the edit!
                    studio.update(cx, |s, cx| {
                        let p1_idx = s.pane_active_tab_index(1).expect("pane 1 tab");
                        s.request_close_tab(p1_idx, window, cx);
                    });
                    assert_cond(
                        studio.read(cx).split_direction.is_none()
                            && studio.read(cx).focused_pane == 0
                            && studio.read(cx).active_tab().document.measure_count()
                                == bars_before_split + 1,
                        "stage 23E closing linked dirty sibling must skip modal, collapse split, and keep edits in Pane 0",
                    );

                    // Also verify CloseSplitPaneAction works cleanly from a fresh split.
                    dispatch_studio_action(&studio, &SplitEditorRightAction, window, cx);
                    assert_cond(
                        studio.read(cx).split_direction.is_some(),
                        "stage 23F re-split should succeed",
                    );
                    dispatch_studio_action(&studio, &CloseSplitPaneAction, window, cx);
                    assert_cond(
                        studio.read(cx).split_direction.is_none(),
                        "stage 23F CloseSplitPaneAction must collapse split cleanly",
                    );

                    // Stage 24: Workspace Folder Tree, `⌘P` Project File Index & External Disk
                    // Change Watcher (silent clean hot-reload, dirty conflict banner, keep/reload,
                    // and DeletedOnDisk buffer protection).
                    let stage24_stamp = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map(|d| d.as_nanos())
                        .unwrap_or(0);
                    let proj_dir =
                        tmp_dir.with_file_name(format!("tacet-stage24-{stage24_stamp}"));
                    fs::create_dir_all(proj_dir.join("movements"))
                        .expect("stage 24 mkdir movements");
                    fs::create_dir_all(proj_dir.join(".git")).expect("stage 24 mkdir .git");
                    fs::create_dir_all(proj_dir.join("empty_folder"))
                        .expect("stage 24 mkdir empty_folder");

                    let minuet_doc = tacet_ir::ScoreDocument::sample_minuet_two_part();
                    let ode_doc = tacet_ir::ScoreDocument::sample_ode_to_joy();
                    let autumn_doc = tacet_ir::ScoreDocument::sample_autumn_leaves_etude();
                    let ode_bars = ode_doc.measure_count();
                    let autumn_bars = autumn_doc.measure_count();

                    let raw_intro = proj_dir.join("movements/01_intro.tacet");
                    let raw_coda = proj_dir.join("movements/02_coda.tacet");
                    let raw_sketch = proj_dir.join("sketch.abc");
                    fs::write(
                        &raw_intro,
                        tacet_format::to_tacet_string(&minuet_doc).expect("encode minuet"),
                    )
                    .expect("write 01_intro.tacet");
                    fs::write(
                        &raw_coda,
                        tacet_format::to_tacet_string(&ode_doc).expect("encode ode"),
                    )
                    .expect("write 02_coda.tacet");
                    fs::write(&raw_sketch, tacet_format::export_abc(&ode_doc))
                        .expect("write sketch.abc");
                    fs::write(
                        proj_dir.join(".git/ignored.tacet"),
                        tacet_format::to_tacet_string(&ode_doc).expect("encode ignored"),
                    )
                    .expect("write ignored.tacet");
                    let intro_path = fs::canonicalize(&raw_intro).unwrap_or(raw_intro);

                    // 24A: Workspace folder scan prunes .git & empty_folder, indexes 3 scores,
                    // and surfaces project files in `⌘P` Quick Open.
                    studio.update(cx, |s, cx| {
                        let opened = s.open_workspace_folder(proj_dir.clone(), cx);
                        assert_cond(opened, "stage 24A open_workspace_folder must succeed");
                        let pruned_ok = s
                            .workspace_folder
                            .as_ref()
                            .map(|w| {
                                w.visible_tree
                                    .iter()
                                    .all(|n| n.name != "empty_folder" && n.name != ".git")
                            })
                            .unwrap_or(false);
                        s.palette_mode = PaletteMode::Files;
                        let hits = s.filtered_palette_entries("02_coda");
                        assert_cond(
                            s.workspace_files.len() == 3 && pruned_ok && !hits.is_empty(),
                            "stage 24A workspace scanner must index 3 score files, prune .git/empty_folder, and expose 02_coda in Cmd+P",
                        );
                    });

                    // 24B: Open project file and capture initial disk stamp.
                    studio
                        .update(cx, |s, cx| s.open_path_in_tab(intro_path.clone(), window, cx))
                        .unwrap_or_else(|e| fail(format!("stage 24B open intro_path failed: {e}")));
                    assert_cond(
                        studio.read(cx).active_tab().disk_stamp.is_some()
                            && !studio.read(cx).active_tab().is_dirty(),
                        "stage 24B opened project file must capture disk_stamp and start clean",
                    );

                    // 24C: External disk write on a clean tab silently hot-reloads in place.
                    fs::write(
                        &intro_path,
                        tacet_format::to_tacet_string(&ode_doc).expect("encode ode reload"),
                    )
                    .expect("stage 24C external write ode");
                    studio.update(cx, |s, cx| s.poll_disk_changes_now(window, cx));
                    {
                        let tab = studio.read(cx).active_tab();
                        assert_cond(
                            tab.document.measure_count() == ode_bars
                                && tab.document.meta.title == ode_doc.meta.title
                                && !tab.is_dirty()
                                && tab.disk_conflict.is_none(),
                            "stage 24C clean tab must silently hot-reload when modified externally on disk",
                        );
                    }

                    // 24D: External disk write on a dirty tab preserves local edits and raises
                    // `DiskConflictKind::ModifiedOnDisk`.
                    dispatch_studio_action(&studio, &AppendMeasureAction, window, cx);
                    assert_cond(
                        studio.read(cx).active_tab().is_dirty(),
                        "stage 24D AppendMeasureAction must mark tab dirty",
                    );
                    fs::write(
                        &intro_path,
                        tacet_format::to_tacet_string(&autumn_doc).expect("encode autumn"),
                    )
                    .expect("stage 24D external write autumn");
                    studio.update(cx, |s, cx| s.poll_disk_changes_now(window, cx));
                    {
                        let tab = studio.read(cx).active_tab();
                        assert_cond(
                            tab.document.measure_count() == ode_bars + 1
                                && tab.document.meta.title == ode_doc.meta.title
                                && tab.disk_conflict == Some(DiskConflictKind::ModifiedOnDisk),
                            "stage 24D dirty tab must preserve unsaved edits and surface ModifiedOnDisk conflict",
                        );
                    }

                    // 24E: Dismiss ("Keep Mine") clears banner while staying dirty; Reload from
                    // Disk adopts disk contents cleanly.
                    dispatch_studio_action(&studio, &DismissDiskConflictAction, window, cx);
                    assert_cond(
                        studio.read(cx).active_tab().disk_conflict.is_none()
                            && studio.read(cx).active_tab().is_dirty(),
                        "stage 24E DismissDiskConflictAction must clear banner and keep buffer dirty",
                    );
                    dispatch_studio_action(&studio, &ReloadFromDiskAction, window, cx);
                    {
                        let tab = studio.read(cx).active_tab();
                        assert_cond(
                            tab.document.meta.title == autumn_doc.meta.title
                                && tab.document.measure_count() == autumn_bars
                                && !tab.is_dirty()
                                && tab.disk_conflict.is_none(),
                            "stage 24E ReloadFromDiskAction must load disk file cleanly and clear dirty flag",
                        );
                    }

                    // 24F: External file deletion raises `DeletedOnDisk` and marks buffer dirty
                    // so hot-exit autosave protects the user's score; then clean up.
                    fs::remove_file(&intro_path).expect("stage 24F remove intro_path");
                    studio.update(cx, |s, cx| s.poll_disk_changes_now(window, cx));
                    {
                        let tab = studio.read(cx).active_tab();
                        assert_cond(
                            tab.disk_conflict == Some(DiskConflictKind::DeletedOnDisk)
                                && tab.is_dirty(),
                            "stage 24F deleting open file on disk must raise DeletedOnDisk and mark dirty",
                        );
                    }
                    studio.update(cx, |s, cx| {
                        s.dismiss_active_disk_conflict(window, cx);
                        s.close_workspace_folder(cx);
                    });
                    assert_cond(
                        studio.read(cx).workspace_folder.is_none()
                            && studio.read(cx).workspace_files.is_empty(),
                        "stage 24F close_workspace_folder must clear workspace state",
                    );
                    let _ = fs::remove_dir_all(&proj_dir);

                    // Stage 25 setup: ensure at least 3 unpinned tabs in Pane 0 and repaint so
                    // real tab pill bounds are captured for live mouse drag-reorder verification.
                    studio.update(cx, |s, cx| {
                        s.focus_mode = false;
                        let pinned_ids: Vec<u64> = s
                            .tabs
                            .iter()
                            .filter(|t| t.is_pinned)
                            .map(|t| t.id)
                            .collect();
                        for pid in pinned_ids {
                            s.toggle_pin_tab(pid, window, cx);
                        }
                        while s.tabs.len() < 3 {
                            s.new_blank_tab(window, cx);
                        }
                    });
                    window.refresh();
                })
                .unwrap_or_else(|e| fail(format!("stage 20-24 verify & stage 25 setup error: {e}")));
            }
            wait_ui_test_frames(cx, 2).await;

            // Stage 25: Real-window live mouse tab drag-reordering (horizontal midpoint swap with
            // vertical cursor drift tolerance into breadcrumbs, plus reverse drag back).
            let stage25_ids_b0 = cx.update(|window, cx| {
                let (id0, id1, id2, b0, b1, b2) = {
                    let s = studio.read(cx);
                    assert_cond(
                        s.tabs.len() >= 3,
                        "stage 25 requires at least 3 open tabs",
                    );
                    let id0 = s.tabs[0].id;
                    let id1 = s.tabs[1].id;
                    let id2 = s.tabs[2].id;
                    let map = s.tab_pill_bounds.lock().expect("stage 25 tab_pill_bounds lock");
                    let b0 = map
                        .get(&id0)
                        .map(|&(_, b)| b)
                        .unwrap_or_else(|| fail("stage 25 missing rendered bounds for tab 0"));
                    let b1 = map
                        .get(&id1)
                        .map(|&(_, b)| b)
                        .unwrap_or_else(|| fail("stage 25 missing rendered bounds for tab 1"));
                    let b2 = map
                        .get(&id2)
                        .map(|&(_, b)| b)
                        .unwrap_or_else(|| fail("stage 25 missing rendered bounds for tab 2"));
                    (id0, id1, id2, b0, b1, b2)
                };
                assert_cond(
                    b0.origin.x < b1.origin.x && b1.origin.x < b2.origin.x,
                    format!("stage 25 tab pill bounds must be strictly left-to-right: b0={b0:?}, b1={b1:?}, b2={b2:?}"),
                );
                assert_cond(
                    (f32::from(b0.size.height) - 36.0).abs() < 1.5
                        && (f32::from(b0.size.height) - f32::from(b1.size.height)).abs() < 0.5,
                    format!(
                        "stage 25 flush tabs must share uniform 36px height without height jump (b0={b0:?}, b1={b1:?})"
                    ),
                );
                #[cfg(target_os = "macos")]
                {
                    if !studio.read(cx).sidebar_open && !window.is_fullscreen() {
                        assert_cond(
                            b0.origin.x >= px(74.0),
                            format!(
                                "stage 25 macOS integrated titlebar must clear traffic lights before Tab 0 (expected x >= 74px, got {:?})",
                                b0.origin.x
                            ),
                        );
                    }
                    macos_assert_integrated_titlebar();
                }

                // Drag Tab 0 right across Tab 1 and Tab 2 while drifting +18px vertically into breadcrumbs!
                let p_start = b0.center();
                let p_mid = point(b1.center().x + px(12.0), b1.center().y + px(18.0));
                let p_end = point(b2.center().x + px(16.0), b2.center().y + px(18.0));
                window.dispatch_event(
                    PlatformInput::MouseDown(MouseDownEvent {
                        button: MouseButton::Left,
                        position: p_start,
                        modifiers: Modifiers::default(),
                        click_count: 1,
                        first_mouse: false,
                    }),
                    cx,
                );
                window.dispatch_event(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position: p_mid,
                        pressed_button: Some(MouseButton::Left),
                        modifiers: Modifiers::default(),
                    }),
                    cx,
                );
                window.dispatch_event(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position: p_end,
                        pressed_button: Some(MouseButton::Left),
                        modifiers: Modifiers::default(),
                    }),
                    cx,
                );
                window.dispatch_event(
                    PlatformInput::MouseUp(MouseUpEvent {
                        button: MouseButton::Left,
                        position: p_end,
                        modifiers: Modifiers::default(),
                        click_count: 1,
                    }),
                    cx,
                );

                let order_after_right: Vec<u64> = studio
                    .read(cx)
                    .tabs
                    .iter()
                    .take(3)
                    .map(|t| t.id)
                    .collect();
                assert_cond(
                    order_after_right == vec![id1, id2, id0]
                        && studio.read(cx).tab_drag.is_none(),
                    format!(
                        "stage 25 dragging tab 0 right past tab 2 must yield [{id1}, {id2}, {id0}], got {order_after_right:?}"
                    ),
                );
                window.refresh();
                (id0, id1, id2, b0)
            })
            .unwrap_or_else(|e| fail(format!("stage 25 forward drag error: {e}")));
            wait_ui_test_frames(cx, 2).await;

            // Stage 25B: Drag id0 (now rendered in the rightmost slot) back left to slot 0!
            cx.update(|window, cx| {
                let (id0, id1, id2, b0) = stage25_ids_b0;
                let id0_new_bounds = studio
                    .read(cx)
                    .tab_pill_bounds
                    .lock()
                    .expect("stage 25 lock 2")
                    .get(&id0)
                    .map(|&(_, b)| b)
                    .unwrap_or_else(|| fail("stage 25 missing updated bounds for id0"));
                let p_back_start = id0_new_bounds.center();
                let p_back_end = point(b0.origin.x + px(6.0), b0.center().y);
                window.dispatch_event(
                    PlatformInput::MouseDown(MouseDownEvent {
                        button: MouseButton::Left,
                        position: p_back_start,
                        modifiers: Modifiers::default(),
                        click_count: 1,
                        first_mouse: false,
                    }),
                    cx,
                );
                window.dispatch_event(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position: p_back_end,
                        pressed_button: Some(MouseButton::Left),
                        modifiers: Modifiers::default(),
                    }),
                    cx,
                );
                window.dispatch_event(
                    PlatformInput::MouseUp(MouseUpEvent {
                        button: MouseButton::Left,
                        position: p_back_end,
                        modifiers: Modifiers::default(),
                        click_count: 1,
                    }),
                    cx,
                );

                let order_after_left: Vec<u64> = studio
                    .read(cx)
                    .tabs
                    .iter()
                    .take(3)
                    .map(|t| t.id)
                    .collect();
                assert_cond(
                    order_after_left == vec![id0, id1, id2]
                        && studio.read(cx).tab_drag.is_none(),
                    format!(
                        "stage 25 dragging id0 back left must restore [{id0}, {id1}, {id2}], got {order_after_left:?}"
                    ),
                );

                // Stage 26A: Verify 300-DPI PNG export respects NotationViewMode & Concert Pitch.
                let png_dir = std::env::temp_dir().join("tacet-ui-test-png");
                let _ = fs::remove_dir_all(&png_dir);
                let _ = fs::create_dir_all(&png_dir);
                let png_path = studio
                    .update(cx, |s, cx| {
                        s.notation_view = tacet_engraving::NotationViewMode::Jianpu;
                        s.concert_pitch_mode = true;
                        s.export_png_to_dir(&png_dir, cx)
                    })
                    .unwrap_or_else(|| fail("stage 26A export_png_to_dir returned None"));
                let png_bytes = fs::read(&png_path)
                    .unwrap_or_else(|e| fail(format!("stage 26A read exported PNG: {e}")));
                assert_cond(
                    png_bytes.starts_with(b"\x89PNG\r\n\x1a\n") && png_bytes.len() > 20_000,
                    format!(
                        "stage 26A exported PNG invalid ({} bytes)",
                        png_bytes.len()
                    ),
                );
                studio.update(cx, |s, _| {
                    s.notation_view = tacet_engraving::NotationViewMode::Staff;
                    s.concert_pitch_mode = false;
                });
                let _ = fs::remove_dir_all(&png_dir);

                // Stage 26B: Mid-score measure insert/delete + atomic Undo, A–B loop, Count-in,
                // practice playback speed, and live mid-playback seek.
                dispatch_studio_action(&studio, &OpenTemplateOdeAction, window, cx);
                let orig_bars = studio.read(cx).active_tab().document.measure_count();
                studio.update(cx, |s, _| {
                    s.active_tab_mut().selection.measure_idx = 2;
                    s.active_tab_mut().range_anchor = None;
                });
                dispatch_studio_action(&studio, &InsertMeasureBeforeAction, window, cx);
                assert_cond(
                    studio.read(cx).active_tab().document.measure_count() == orig_bars + 1
                        && studio.read(cx).active_tab().selection.measure_idx == 2,
                    "stage 26B InsertMeasureBeforeAction must insert at cursor and keep cursor at M3",
                );
                dispatch_studio_action(&studio, &InsertMeasureAfterAction, window, cx);
                assert_cond(
                    studio.read(cx).active_tab().document.measure_count() == orig_bars + 2
                        && studio.read(cx).active_tab().selection.measure_idx == 3,
                    "stage 26B InsertMeasureAfterAction must insert after cursor and select M4",
                );
                // Select range M3..=M4 (2 bars) and delete in one atomic transaction.
                studio.update(cx, |s, _| {
                    let tab = s.active_tab_mut();
                    tab.range_anchor = Some(2);
                    tab.selection.measure_idx = 3;
                });
                dispatch_studio_action(&studio, &DeleteSelectedMeasuresAction, window, cx);
                assert_cond(
                    studio.read(cx).active_tab().document.measure_count() == orig_bars
                        && studio.read(cx).active_tab().range_anchor.is_none(),
                    "stage 26B DeleteSelectedMeasuresAction must remove selected 2-bar range atomically",
                );
                // Single Undo must restore BOTH deleted bars in one step!
                dispatch_studio_action(&studio, &UndoAction, window, cx);
                assert_cond(
                    studio.read(cx).active_tab().document.measure_count() == orig_bars + 2,
                    "stage 26B single Undo must restore entire deleted measure range",
                );

                // Practice transport: A–B loop range (M2..=M4), Count-in, Speed (0.75x -> 1.0x), and live seek.
                studio.update(cx, |s, _| {
                    let tab = s.active_tab_mut();
                    tab.range_anchor = Some(1);
                    tab.selection.measure_idx = 3;
                });
                dispatch_studio_action(&studio, &ToggleLoopPlaybackAction, window, cx);
                assert_cond(
                    studio.read(cx).audio.loop_enabled()
                        && studio.read(cx).loop_range == Some((1, 3)),
                    "stage 26B ToggleLoopPlaybackAction must lock A–B loop range to M2..=M4",
                );
                dispatch_studio_action(&studio, &ToggleCountInAction, window, cx);
                assert_cond(
                    studio.read(cx).count_in_enabled,
                    "stage 26B ToggleCountInAction must enable count-in bar",
                );
                dispatch_studio_action(&studio, &PlaybackSpeedDownAction, window, cx);
                dispatch_studio_action(&studio, &PlaybackSpeedDownAction, window, cx);
                assert_cond(
                    (studio.read(cx).playback_speed - 0.75).abs() < 1e-6
                        && (studio.read(cx).audio.playback_speed() - 0.75).abs() < 1e-6,
                    "stage 26B two PlaybackSpeedDown steps from 1.0x must reach 0.75x live",
                );
                dispatch_studio_action(&studio, &TogglePlayback, window, cx);
                assert_cond(
                    studio.read(cx).audio.playback_snapshot().is_playing,
                    "stage 26B TogglePlayback must start playback in A–B loop + count-in mode",
                );
                // Live seek mid-playback to M6 (outside loop range clears A–B clamp and seeks to beat 20.0).
                studio.update(cx, |s, cx| s.seek_live_playback(5, window, cx));
                assert_cond(
                    studio.read(cx).audio.playback_snapshot().is_playing
                        && (studio.read(cx).audio.playback_snapshot().current_quarter_beat - 20.0)
                            .abs()
                            < 0.5
                        && studio.read(cx).loop_range.is_none(),
                    "stage 26B seek_live_playback must seamlessly seek playing stream to M6 (beat 20.0)",
                );
                dispatch_studio_action(&studio, &TogglePlayback, window, cx);
                dispatch_studio_action(&studio, &PlaybackSpeedResetAction, window, cx);
                dispatch_studio_action(&studio, &ToggleCountInAction, window, cx);
                dispatch_studio_action(&studio, &ToggleLoopPlaybackAction, window, cx);
                assert_cond(
                    !studio.read(cx).audio.playback_snapshot().is_playing
                        && !studio.read(cx).audio.loop_enabled()
                        && !studio.read(cx).count_in_enabled
                        && (studio.read(cx).playback_speed - 1.0).abs() < 1e-6,
                    "stage 26B transport reset checks must restore clean default state",
                );

                // Stage 27: Native 6-String Guitar TAB, Synchronized Staff + TAB Dual View,
                // Percussion Clef / SMuFL Drum Kit Engraving, WASM Dialects & Ch-9 Playback.
                // 27A: Guitar TAB template + live CoreText audit + guitar-tab-wasm edit
                dispatch_studio_action(&studio, &OpenTemplateGuitarTabAction, window, cx);
                assert_cond(
                    studio.read(cx).active_tab().document.parts[0].initial_clef
                        == tacet_ir::Clef::Tab
                        && studio.read(cx).authoring_mode
                            == AuthoringMode::ExternalWasm("guitar-tab-wasm".to_owned()),
                    "stage 27A OpenTemplateGuitarTabAction must open Clef::Tab with guitar-tab-wasm dialect",
                );
                assert_systems_fit_inside_paper(&studio, window, cx, "stage27a-guitar-tab");
                let tab_inline = studio.read(cx).inline_input.clone();
                tab_inline.update(cx, |inp, cx| {
                    let u16_len = inp.utf16_len();
                    inp.replace_text_in_range(
                        Some(0..u16_len),
                        "2:5_ 1:0_ 6:0+5:2+4:2+3:1+2:0+1:0/2",
                        window,
                        cx,
                    );
                });
                window.refresh();
            })
            .unwrap_or_else(|e| fail(format!("stage 25/26/27A setup error: {e}")));
            wait_ui_test_frames(cx, 1).await;

            // Stage 27A verify + Stage 27B (Staff+TAB Dual) + Stage 27C setup (Drum Kit)
            cx.update(|window, cx| {
                {
                    let doc = &studio.read(cx).active_tab().document;
                    let m0_evs = &doc.parts[0].measures[0].voices[0].events;
                    assert_cond(
                        m0_evs.len() == 3,
                        format!("stage 27A expected 3 edited TAB events, got {}", m0_evs.len()),
                    );
                    let ev0 = doc.events.get(m0_evs[0]).expect("tab ev0");
                    let ev2 = doc.events.get(m0_evs[2]).expect("tab ev2");
                    let fret_ok = matches!(
                        &ev0.kind,
                        tacet_ir::EventKind::Note(n)
                            if n.fretted == Some(tacet_ir::FretPosition { string: 2, fret: 5 })
                    );
                    let chord_ok = matches!(
                        &ev2.kind,
                        tacet_ir::EventKind::Chord(ns) if ns.len() == 6
                    );
                    assert_cond(
                        fret_ok && chord_ok,
                        "stage 27A guitar-tab-wasm must preserve explicit FretPosition(2, 5) and 6-string chord",
                    );
                }
                assert_systems_fit_inside_paper(&studio, window, cx, "stage27a-guitar-tab-edited");

                // 27A-dual: Directly switch the Clef::Tab Guitar TAB tab into Staff+TAB dual view
                // and verify both GClef8Vb + 6-string TAB clef render cleanly with live CoreText audit.
                studio.update(cx, |s, cx| {
                    s.execute_palette_command("view_staff_tab", window, cx);
                });
                assert_cond(
                    studio.read(cx).notation_view == tacet_engraving::NotationViewMode::StaffTab,
                    "stage 27A palette 'view_staff_tab' on Clef::Tab must activate StaffTab dual view",
                );
                {
                    let vp_w: f32 = window.viewport_size().width.into();
                    let eng = studio.update(cx, |s, _| s.ensure_engraved(vp_w));
                    let has_g8vb = eng.systems[0].primitives.iter().any(|p| {
                        matches!(
                            p,
                            tacet_engraving::DrawPrimitive::SmuflGlyph {
                                codepoint: '\u{E052}', // SMuFL gClef8vb
                                ..
                            }
                        )
                    });
                    let has_tab_clef = eng.systems[0].primitives.iter().any(|p| {
                        matches!(
                            p,
                            tacet_engraving::DrawPrimitive::SmuflGlyph {
                                codepoint: '\u{E06D}', // SMuFL 6stringTabClef
                                ..
                            }
                        )
                    });
                    assert_cond(
                        has_g8vb && has_tab_clef,
                        format!(
                            "stage 27A StaffTab on Clef::Tab must render both GClef8Vb ({has_g8vb}) and 6-string TAB clef ({has_tab_clef})"
                        ),
                    );
                }
                assert_systems_fit_inside_paper(
                    &studio,
                    window,
                    cx,
                    "stage27a-guitar-tab-staff-tab",
                );
                studio.update(cx, |s, cx| {
                    s.execute_palette_command("view_staff", window, cx);
                });

                // 27B: Synchronized Staff + Guitar TAB Dual View + lower TAB HitTarget click
                studio.update(cx, |s, cx| {
                    s.load_preset(SamplePreset::AutumnLeaves, window, cx);
                    s.execute_palette_command("view_staff_tab", window, cx);
                });
                assert_cond(
                    studio.read(cx).notation_view == tacet_engraving::NotationViewMode::StaffTab,
                    "stage 27B palette 'view_staff_tab' must activate StaffTab dual view",
                );
                assert_systems_fit_inside_paper(&studio, window, cx, "stage27b-staff-tab");
                let (tab_dual_hits, tab_px_per_sp) = {
                    let vp_w: f32 = window.viewport_size().width.into();
                    let eng = studio.update(cx, |s, _| s.ensure_engraved(vp_w));
                    let hits: Vec<_> = eng.systems[0]
                        .hit_regions
                        .iter()
                        .filter_map(|(rect, target)| match *target {
                            tacet_engraving::HitTarget::Note {
                                part_idx: 0,
                                measure_idx: 0,
                                event_idx: 1,
                                ..
                            } => Some(*rect),
                            _ => None,
                        })
                        .collect();
                    (hits, studio.read(cx).px_per_sp)
                };
                assert_cond(
                    tab_dual_hits.len() >= 2,
                    format!(
                        "stage 27B Staff+TAB dual must emit upper staff and lower TAB HitTargets for M1 event 1, got {}",
                        tab_dual_hits.len()
                    ),
                );
                let lower_tab_rect = tab_dual_hits
                    .into_iter()
                    .max_by(|a, b| a.y.total_cmp(&b.y))
                    .unwrap();
                let lower_tab_pt = point(
                    px((lower_tab_rect.x + lower_tab_rect.w * 0.5) * tab_px_per_sp),
                    px((lower_tab_rect.y + lower_tab_rect.h * 0.5) * tab_px_per_sp),
                );
                studio.update(cx, |s, cx| {
                    s.active_tab_mut().selection.event_idx = Some(0);
                    s.handle_system_click(0, lower_tab_pt, 1, false, false, window, cx);
                    s.active_drag = None;
                });
                assert_cond(
                    studio.read(cx).active_tab().selection.event_idx == Some(1),
                    "stage 27B clicking lower TAB fret HitTarget must select event 1",
                );
                studio.update(cx, |s, cx| {
                    s.execute_palette_command("view_staff", window, cx);
                });

                // 27C: Percussion Clef / SMuFL Drum Kit + drum-grid-wasm + Ch-9 Playback
                dispatch_studio_action(&studio, &OpenTemplateDrumGrooveAction, window, cx);
                {
                    let s = studio.read(cx);
                    let part0 = &s.active_tab().document.parts[0];
                    assert_cond(
                        part0.initial_clef == tacet_ir::Clef::Percussion
                            && part0.effective_midi_channel(0) == 9
                            && s.authoring_mode
                                == AuthoringMode::ExternalWasm("drum-grid-wasm".to_owned()),
                        "stage 27C OpenTemplateDrumGrooveAction must open Clef::Percussion on ch 9 with drum-grid-wasm",
                    );
                }
                assert_systems_fit_inside_paper(&studio, window, cx, "stage27c-drum-groove");
                let drum_inline = studio.read(cx).inline_input.clone();
                drum_inline.update(cx, |inp, cx| {
                    let u16_len = inp.utf16_len();
                    inp.replace_text_in_range(
                        Some(0..u16_len),
                        "bd+cr_ hh_ sn+hh_ oh_ ht= mt= lt= sn=",
                        window,
                        cx,
                    );
                });
                window.refresh();
            })
            .unwrap_or_else(|e| fail(format!("stage 27B/27C setup error: {e}")));
            wait_ui_test_frames(cx, 1).await;

            // Stage 27C verify + finish
            cx.update(|window, cx| {
                {
                    let doc = &studio.read(cx).active_tab().document;
                    let m0_evs = &doc.parts[0].measures[0].voices[0].events;
                    assert_cond(
                        m0_evs.len() == 8,
                        format!("stage 27C expected 8 drum-grid events, got {}", m0_evs.len()),
                    );
                    let ev0 = doc.events.get(m0_evs[0]).expect("drum ev0");
                    assert_cond(
                        matches!(&ev0.kind, tacet_ir::EventKind::Chord(ns) if ns.len() == 2),
                        "stage 27C bd+cr_ must produce simultaneous 2-limb drum chord",
                    );
                }
                assert_systems_fit_inside_paper(&studio, window, cx, "stage27c-drum-groove-edited");
                dispatch_studio_action(&studio, &TogglePlayback, window, cx);
                assert_cond(
                    studio.read(cx).audio.playback_snapshot().is_playing,
                    "stage 27C Drum Kit playback must start cleanly on channel 9",
                );
                dispatch_studio_action(&studio, &TogglePlayback, window, cx);
                assert_cond(
                    !studio.read(cx).audio.playback_snapshot().is_playing,
                    "stage 27C Drum Kit playback must stop cleanly",
                );

                // Stage 28: Direct Canvas Guitar TAB Fret Entry (`0`–`29`, `↑`/`↓` string cursor,
                // chord stacking, single-key `b`/`o`/`m`/`x` techniques, per-string `Backspace`)
                // + Native `.gp5` & `.gp` Guitar Pro multi-track loading & live CoreText audit.
                dispatch_studio_action(&studio, &OpenTemplateGuitarTabAction, window, cx);
                let make_key = |k: &str, shift: bool| gpui::KeyDownEvent {
                    keystroke: gpui::Keystroke {
                        modifiers: Modifiers {
                            shift,
                            ..Modifiers::default()
                        },
                        key: k.to_owned(),
                        key_char: None,
                    },
                    is_held: false,
                    prefer_character_input: false,
                };
                studio.update(cx, |s, cx| {
                    s.ribbon_open = false;
                    s.active_tab_mut().selection = tacet_authoring_api::ScoreSelection {
                        part_idx: 0,
                        measure_idx: 0,
                        voice_idx: 0,
                        event_idx: Some(0),
                    };
                    s.active_tab_string = 1;
                    s.tab_digit_accumulator = None;
                    window.focus(&s.canvas_focus, cx);

                    // Type two-digit fret `1` then `2` within 380ms -> fret 12 on String 1!
                    s.handle_canvas_key_down(&make_key("1", false), window, cx);
                    s.handle_canvas_key_down(&make_key("2", false), window, cx);
                });
                {
                    let doc = &studio.read(cx).active_tab().document;
                    let ev0_id = doc.parts[0].measures[0].voices[0].events[0];
                    let ev0 = doc.events.get(ev0_id).expect("stage 28 ev0");
                    let has_1_12 = match &ev0.kind {
                        tacet_ir::EventKind::Note(n) => {
                            n.fretted == Some(tacet_ir::FretPosition::new(1, 12))
                        }
                        tacet_ir::EventKind::Chord(ns) => ns
                            .iter()
                            .any(|n| n.fretted == Some(tacet_ir::FretPosition::new(1, 12))),
                        tacet_ir::EventKind::Rest => false,
                    };
                    assert_cond(
                        has_1_12,
                        format!("stage 28A typing '1' then '2' on String 1 must set fret 12, got {:?}", ev0.kind),
                    );
                }

                // Move down to String 2, type `1` + `3` -> stack chord `{1:12, 2:13}`, then toggle b/o/m/x
                studio.update(cx, |s, cx| {
                    s.handle_canvas_key_down(&make_key("down", false), window, cx);
                    assert_cond(
                        s.active_tab_string == 2,
                        format!("stage 28B 'down' must arm String 2, got {}", s.active_tab_string),
                    );
                    s.handle_canvas_key_down(&make_key("1", false), window, cx);
                    s.handle_canvas_key_down(&make_key("3", false), window, cx);
                    s.handle_canvas_key_down(&make_key("b", false), window, cx);
                    s.handle_canvas_key_down(&make_key("o", false), window, cx);
                    s.handle_canvas_key_down(&make_key("m", false), window, cx);
                    s.handle_canvas_key_down(&make_key("x", false), window, cx);
                });
                {
                    let doc = &studio.read(cx).active_tab().document;
                    let ev0_id = doc.parts[0].measures[0].voices[0].events[0];
                    let ev0 = doc.events.get(ev0_id).expect("stage 28B ev0");
                    let ok_28b = match &ev0.kind {
                        tacet_ir::EventKind::Chord(ns) => {
                            let s1 = ns
                                .iter()
                                .any(|n| n.fretted == Some(tacet_ir::FretPosition::new(1, 12)));
                            let s2 = ns.iter().find(|n| {
                                n.fretted == Some(tacet_ir::FretPosition::new(2, 13))
                            });
                            s1 && s2.is_some_and(|n| {
                                n.technique.bend_quarter_tones == 2
                                    && n.technique.harmonic
                                        == Some(tacet_ir::GuitarHarmonicKind::Natural)
                                    && n.technique.palm_mute
                                    && n.technique.dead_note
                            })
                        }
                        _ => false,
                    };
                    assert_cond(
                        ok_28b,
                        format!(
                            "stage 28B String 2 fret 13 + b/o/m/x must produce annotated chord, got {:?}",
                            ev0.kind
                        ),
                    );
                }

                // Per-string Backspace removes ONLY String 2, preserving String 1 (`1:12`), and Undo restores String 2!
                studio.update(cx, |s, cx| {
                    s.handle_canvas_key_down(&make_key("backspace", false), window, cx);
                });
                {
                    let doc = &studio.read(cx).active_tab().document;
                    let ev0_id = doc.parts[0].measures[0].voices[0].events[0];
                    let ev0 = doc.events.get(ev0_id).expect("stage 28C ev0");
                    let ok_28c = match &ev0.kind {
                        tacet_ir::EventKind::Note(n) => {
                            n.fretted == Some(tacet_ir::FretPosition::new(1, 12))
                        }
                        tacet_ir::EventKind::Chord(ns) => {
                            ns.iter()
                                .any(|n| n.fretted == Some(tacet_ir::FretPosition::new(1, 12)))
                                && !ns
                                    .iter()
                                    .any(|n| n.fretted.is_some_and(|fp| fp.string == 2))
                        }
                        tacet_ir::EventKind::Rest => false,
                    };
                    assert_cond(
                        ok_28c,
                        format!(
                            "stage 28C per-string Backspace on String 2 must leave String 1 (1:12) intact, got {:?}",
                            ev0.kind
                        ),
                    );
                }
                dispatch_studio_action(&studio, &UndoAction, window, cx);
                {
                    let doc = &studio.read(cx).active_tab().document;
                    let ev0_id = doc.parts[0].measures[0].voices[0].events[0];
                    let has_s2_back = match &doc.events[ev0_id].kind {
                        tacet_ir::EventKind::Chord(ns) => ns
                            .iter()
                            .any(|n| n.fretted == Some(tacet_ir::FretPosition::new(2, 13))),
                        _ => false,
                    };
                    assert_cond(
                        has_s2_back,
                        "stage 28C Undo must restore deleted String 2 chord note",
                    );
                }
                assert_systems_fit_inside_paper(&studio, window, cx, "stage28-direct-tab-edit");

                // 28D: Native `.gp5` and `.gp` Guitar Pro multi-track loading + CoreText paper audit
                let gt_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .join("../../tests/ground_truth");
                let gp5_path = gt_dir.join("144_blues_bends_slides_lead_tab.gp5");
                let gp7_path = gt_dir.join("151_full_band_lead_rhythm_bass_drums.gp");
                if gp5_path.exists() {
                    studio
                        .update(cx, |s, cx| s.open_path_in_tab(gp5_path.clone(), window, cx))
                        .unwrap_or_else(|e| fail(format!("stage 28D open .gp5 failed: {e}")));
                    {
                        let s = studio.read(cx);
                        let doc = &s.active_tab().document;
                        assert_cond(
                            doc.measure_count() == 12
                                && doc.parts[0].initial_clef == tacet_ir::Clef::Tab
                                && doc.parts[0].show_chord_diagrams
                                && s.authoring_mode
                                    == AuthoringMode::ExternalWasm("guitar-tab-wasm".to_owned()),
                            "stage 28D .gp5 must load 12-bar Guitar TAB with chord diagrams & guitar-tab-wasm",
                        );
                    }
                    assert_systems_fit_inside_paper(&studio, window, cx, "stage28d-gp5-blues");
                }
                if gp7_path.exists() {
                    studio
                        .update(cx, |s, cx| s.open_path_in_tab(gp7_path.clone(), window, cx))
                        .unwrap_or_else(|e| fail(format!("stage 28D open .gp failed: {e}")));
                    {
                        let doc = &studio.read(cx).active_tab().document;
                        assert_cond(
                            doc.parts.len() == 4
                                && doc.measure_count() == 12
                                && doc.parts[2].effective_string_count() == 4
                                && doc.parts[3].initial_clef == tacet_ir::Clef::Percussion,
                            format!(
                                "stage 28D .gp full band must load 4 parts (incl. 4-string bass + drums), got {} parts",
                                doc.parts.len()
                            ),
                        );
                    }
                    assert_systems_fit_inside_paper(&studio, window, cx, "stage28d-gp7-full-band");
                }

                // Stage 29: v0.11.0 Guitar Setup, GP/GP5 Export Round-Trip, Multi-Track Live Mixer
                // & Direct Canvas Drum Kit Entry
                // 29A: Guitar Setup (Drop D, Capo II, Chord Fretboards Auto-Fill) + new TAB keys
                // (`v`, `t`, `l`, `g`, `d`, `u`) + deterministic `.gp` & `.gp5` export round-trip
                dispatch_studio_action(&studio, &OpenTemplateGuitarTabAction, window, cx);
                studio.update(cx, |s, cx| {
                    s.execute_palette_command("guitar_tuning_drop_d", window, cx);
                    s.execute_palette_command("guitar_capo_2", window, cx);
                    // Ensure at least one chord symbol exists without fretboard so toggle auto-fills it
                    let m0_id = s.active_tab().document.parts[0].measures[0].id;
                    s.active_tab_mut().apply_transaction(
                        tacet_ir::ScoreTransaction::new(
                            "Seed chord symbol",
                            tacet_ir::EditOrigin::CanvasInteraction,
                            vec![tacet_ir::ScoreOp::SetChordSymbols {
                                measure: m0_id,
                                chords: vec![tacet_ir::AnchoredChordSymbol {
                                    beat_offset: num_rational::Ratio::new(0, 1),
                                    text: "Em".to_owned(),
                                    fretboard: None,
                                }],
                            }],
                        ),
                    );
                    if s.active_tab().document.parts[0].show_chord_diagrams {
                        s.execute_palette_command("guitar_toggle_chord_diagrams", window, cx);
                    }
                    s.execute_palette_command("guitar_toggle_chord_diagrams", window, cx);
                });
                {
                    let part0 = &studio.read(cx).active_tab().document.parts[0];
                    assert_cond(
                        part0.effective_string_tuning().last() == Some(&38)
                            && part0.capo_fret == 2
                            && part0.show_chord_diagrams
                            && part0.measures[0]
                                .chords
                                .first()
                                .is_some_and(|c| c.fretboard.is_some()),
                        "stage 29A Drop-D tuning, Capo II & auto-filled chord fretboard diagram must apply",
                    );
                }
                dispatch_studio_action(&studio, &ToggleChordDiagramsAction, window, cx);
                assert_cond(
                    !studio.read(cx).active_tab().document.parts[0].show_chord_diagrams,
                    "stage 29A ToggleChordDiagramsAction must toggle chord diagrams off",
                );
                dispatch_studio_action(&studio, &ToggleChordDiagramsAction, window, cx);
                studio.update(cx, |s, cx| {
                    s.ribbon_open = false;
                    s.active_tab_mut().selection = tacet_authoring_api::ScoreSelection {
                        part_idx: 0,
                        measure_idx: 0,
                        voice_idx: 0,
                        event_idx: Some(0),
                    };
                    s.active_tab_string = 1;
                    window.focus(&s.canvas_focus, cx);
                    for k in ["v", "t", "l", "g", "d", "u"] {
                        s.handle_canvas_key_down(&make_key(k, false), window, cx);
                    }
                });
                {
                    let doc = &studio.read(cx).active_tab().document;
                    let part0 = &doc.parts[0];
                    let ev0 = &doc.events[part0.measures[0].voices[0].events[0]];
                    let n1 = match &ev0.kind {
                        tacet_ir::EventKind::Note(n) => *n,
                        tacet_ir::EventKind::Chord(ns) => {
                            let fps = tacet_ir::resolve_guitar_tab_frets_for_tuning(
                                ns,
                                part0.effective_string_tuning(),
                                part0.capo_fret,
                            );
                            let idx = fps.iter().position(|fp| fp.string == 1).unwrap_or(0);
                            ns[idx]
                        }
                        tacet_ir::EventKind::Rest => fail("stage 29A ev0 unexpectedly rest"),
                    };
                    assert_cond(
                        n1.technique.vibrato
                            && n1.technique.tap
                            && n1.technique.let_ring
                            && n1.technique.ghost_note
                            && n1.technique.brush == Some(tacet_ir::GuitarBrushDirection::Up),
                        format!(
                            "stage 29A TAB keys v/t/l/g/d/u must set vibrato, tap, let_ring, ghost_note & brush Up on String 1, got {:?}",
                            n1.technique
                        ),
                    );
                }
                {
                    let exp_dir = std::env::temp_dir().join(format!(
                        "tacet-stage29-gp-{}",
                        SystemTime::now()
                            .duration_since(UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_nanos()
                    ));
                    let _ = fs::create_dir_all(&exp_dir);
                    let (gp_out, gp5_out) = studio.update(cx, |s, cx| {
                        (
                            s.export_gp_to_dir(&exp_dir, cx),
                            s.export_gp5_to_dir(&exp_dir, cx),
                        )
                    });
                    let gp_path = gp_out.unwrap_or_else(|| fail("stage 29A export_gp_to_dir failed"));
                    let gp5_path = gp5_out.unwrap_or_else(|| fail("stage 29A export_gp5_to_dir failed"));
                    let gp_doc = tacet_format::import_guitar_pro(
                        &fs::read(&gp_path).expect("read exported .gp"),
                    )
                    .unwrap_or_else(|e| fail(format!("stage 29A import exported .gp failed: {e}")));
                    let gp5_doc = tacet_format::import_guitar_pro(
                        &fs::read(&gp5_path).expect("read exported .gp5"),
                    )
                    .unwrap_or_else(|e| fail(format!("stage 29A import exported .gp5 failed: {e}")));
                    assert_cond(
                        gp_doc.measure_count() == studio.read(cx).active_tab().document.measure_count()
                            && gp5_doc.measure_count()
                                == studio.read(cx).active_tab().document.measure_count(),
                        "stage 29A exported .gp and .gp5 must round-trip measure count cleanly",
                    );
                    let _ = fs::remove_dir_all(&exp_dir);
                }

                // 29B: Multi-Track Live Mixer + Mid-Playback Hot-Swap
                dispatch_studio_action(&studio, &OpenTemplateMinuetAction, window, cx);
                dispatch_studio_action(&studio, &TogglePlayback, window, cx);
                assert_cond(
                    studio.read(cx).audio.playback_snapshot().is_playing,
                    "stage 29B playback must start before live mixer hot-swap",
                );
                dispatch_studio_action(&studio, &TogglePartSoloAction, window, cx);
                dispatch_studio_action(&studio, &TogglePartMuteAction, window, cx);
                studio.update(cx, |s, cx| {
                    s.execute_palette_command("mixer_vol_down", window, cx);
                    s.execute_palette_command("mixer_pan_left", window, cx);
                });
                {
                    let s = studio.read(cx);
                    let p0 = &s.active_tab().document.parts[0];
                    assert_cond(
                        s.audio.playback_snapshot().is_playing
                            && p0.solo
                            && p0.muted
                            && p0.volume < 100
                            && p0.pan < 64,
                        format!(
                            "stage 29B live mixer edits must preserve active playback & update part state (solo={} muted={} vol={} pan={})",
                            p0.solo, p0.muted, p0.volume, p0.pan
                        ),
                    );
                }
                dispatch_studio_action(&studio, &ClearAllMuteSoloAction, window, cx);
                {
                    let p0 = &studio.read(cx).active_tab().document.parts[0];
                    assert_cond(
                        !p0.solo && !p0.muted,
                        "stage 29B ClearAllMuteSoloAction must clear solo & mute",
                    );
                }
                dispatch_studio_action(&studio, &TogglePlayback, window, cx);

                // 29C: Direct Canvas Drum Kit Entry (`k`/`h` chord, `s`/`g`/`a` ghost+accent, toggle off & Undo)
                dispatch_studio_action(&studio, &OpenTemplateDrumGrooveAction, window, cx);
                studio.update(cx, |s, cx| {
                    s.ribbon_open = false;
                    s.active_tab_mut().selection = tacet_authoring_api::ScoreSelection {
                        part_idx: 0,
                        measure_idx: 0,
                        voice_idx: 0,
                        event_idx: Some(0),
                    };
                    window.focus(&s.canvas_focus, cx);
                    // Clear event 0 -> rest, then press `k` (Kick 36) + `h` (Closed Hi-Hat 42)
                    s.handle_canvas_key_down(&make_key("backspace", false), window, cx);
                    s.handle_canvas_key_down(&make_key("k", false), window, cx);
                    s.handle_canvas_key_down(&make_key("h", false), window, cx);
                });
                {
                    let doc = &studio.read(cx).active_tab().document;
                    let ev0 = &doc.events[doc.parts[0].measures[0].voices[0].events[0]];
                    let midis: Vec<u8> = match &ev0.kind {
                        tacet_ir::EventKind::Chord(ns) => ns.iter().map(|n| n.pitch.to_midi()).collect(),
                        _ => Vec::new(),
                    };
                    assert_cond(
                        midis == vec![36, 42],
                        format!("stage 29C k+h on Percussion canvas must produce Kick+HH [36, 42], got {midis:?}"),
                    );
                }
                studio.update(cx, |s, cx| {
                    s.active_tab_mut().selection.event_idx = Some(1);
                    s.handle_canvas_key_down(&make_key("backspace", false), window, cx);
                    s.handle_canvas_key_down(&make_key("s", false), window, cx);
                    s.handle_canvas_key_down(&make_key("g", false), window, cx);
                    s.handle_canvas_key_down(&make_key("a", false), window, cx);
                });
                {
                    let doc = &studio.read(cx).active_tab().document;
                    let ev1 = &doc.events[doc.parts[0].measures[0].voices[0].events[1]];
                    let ok_sn = matches!(
                        &ev1.kind,
                        tacet_ir::EventKind::Note(n)
                            if n.pitch.to_midi() == 38 && n.technique.ghost_note
                    ) && ev1.articulations.contains(tacet_ir::ArticulationSet::ACCENT);
                    assert_cond(
                        ok_sn,
                        format!("stage 29C s+g+a must produce accented ghost snare, got {:?}", ev1),
                    );
                }
                // Toggle snare off -> Rest, then Undo -> restored!
                studio.update(cx, |s, cx| {
                    s.handle_canvas_key_down(&make_key("s", false), window, cx);
                });
                {
                    let doc = &studio.read(cx).active_tab().document;
                    let ev1 = &doc.events[doc.parts[0].measures[0].voices[0].events[1]];
                    assert_cond(
                        matches!(ev1.kind, tacet_ir::EventKind::Rest),
                        "stage 29C pressing 's' again must toggle Snare off to Rest",
                    );
                }
                dispatch_studio_action(&studio, &UndoAction, window, cx);
                {
                    let doc = &studio.read(cx).active_tab().document;
                    let ev1 = &doc.events[doc.parts[0].measures[0].voices[0].events[1]];
                    assert_cond(
                        matches!(
                            &ev1.kind,
                            tacet_ir::EventKind::Note(n)
                                if n.pitch.to_midi() == 38 && n.technique.ghost_note
                        ),
                        "stage 29C Undo must restore ghost snare",
                    );
                }
                assert_systems_fit_inside_paper(&studio, window, cx, "stage29c-direct-drum-canvas");

                println!(
                    "tacet {} ui-self-test OK: NSWindow/NSTextInputClient + live paper bounds & 2D collision audit + long-input scroll + lyrics/drag UX + multi-tab + 6-lang i18n + A/B/C/D + Dual-Workflow UX + playback auto-scroll + workspace session persistence + Stage 21 tabs + Stage 22 Quick Open/Breadcrumbs/Find + Stage 23 Split Panes + Stage 24 Workspace Folder & Disk Watcher + Stage 25 Live Tab Drag-Reorder + Stage 26 300-DPI PNG, A-B Loop, Count-in, Speed, Live Seek & Mid-Score Measures + Stage 27 Guitar TAB, Staff+TAB Dual & Percussion Drum Kit + Stage 28 Direct Canvas TAB Entry & Native Guitar Pro (.gp5/.gp) + Stage 29 Guitar Setup, GP Export, Live Mixer & Direct Drum Canvas verified",
                    env!("CARGO_PKG_VERSION")
                );
                cx.quit();
            })
            .unwrap_or_else(|e| fail(format!("stage 27C verify error: {e}")));
        })
        .detach();
}

async fn wait_ui_test_frames(cx: &gpui::AsyncWindowContext, ticks: usize) {
    for _ in 0..ticks {
        cx.background_executor()
            .timer(Duration::from_millis(42))
            .await;
        #[cfg(target_os = "macos")]
        macos_pump_occluded_frame_if_needed();
    }
}

#[cfg(target_os = "macos")]
fn macos_pump_occluded_frame_if_needed() {
    use objc2::runtime::AnyObject;
    use objc2::{msg_send, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSWindowOcclusionState};

    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    let windows = app.windows();
    if windows.is_empty() {
        return;
    }
    let ns_window = windows.objectAtIndex(0);
    if ns_window
        .occlusionState()
        .contains(NSWindowOcclusionState::Visible)
    {
        return;
    }
    let Some(content_view) = ns_window.contentView() else {
        return;
    };
    let Some(view_ptr) = find_gpui_view(&content_view) else {
        return;
    };
    // SAFETY: Invoked on the main AppKit UI thread strictly outside `cx.update` (so `App` is not
    // borrowed) only when macOS has paused `CADisplayLink` due to window occlusion. `GPUIView`
    // implements `CALayerDelegate::displayLayer:`, driving one GPUI layout + prepaint + paint pass.
    unsafe {
        let layer: *mut AnyObject = msg_send![view_ptr, layer];
        if !layer.is_null() {
            let _: () = msg_send![view_ptr, displayLayer: layer];
        }
    }
}

#[cfg(target_os = "macos")]
fn find_gpui_view(root: &objc2_app_kit::NSView) -> Option<*const objc2::runtime::AnyObject> {
    use objc2::msg_send;
    use objc2::runtime::{AnyClass, AnyObject, Bool};

    let gpui_cls = AnyClass::get(c"GPUIView")?;
    let root_ptr: *const AnyObject = root as *const _ as *const AnyObject;
    // SAFETY: `root_ptr` is a live `NSView` reference on the main AppKit thread and `gpui_cls` is
    // a valid registered Objective-C class pointer.
    unsafe {
        let is_gpui: Bool = msg_send![root_ptr, isKindOfClass: gpui_cls];
        if is_gpui.as_bool() {
            return Some(root_ptr);
        }
    }
    let subviews = root.subviews();
    for i in 0..subviews.len() {
        let child = subviews.objectAtIndex(i);
        if let Some(found) = find_gpui_view(&child) {
            return Some(found);
        }
    }
    None
}

#[cfg(target_os = "macos")]
async fn macos_appkit_torture_test(
    input_center: gpui::Point<gpui::Pixels>,
    note_click_pt: gpui::Point<gpui::Pixels>,
    cx: &gpui::AsyncWindowContext,
) {
    use std::ptr;

    use objc2::runtime::{AnyObject, Bool};
    use objc2::{class, msg_send, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSEventType};
    use objc2_foundation::{NSPoint, NSRange, NSRect, NSString};

    use crate::macos_guard::NS_NOT_FOUND;

    let mtm = MainThreadMarker::new().unwrap_or_else(|| fail("ui-self-test not on main thread"));
    let app = NSApplication::sharedApplication(mtm);
    let windows = app.windows();
    assert_cond(
        !windows.is_empty(),
        "NSApplication.windows() empty during ui-self-test",
    );
    let ns_window = windows.objectAtIndex(0);
    let win_num = ns_window.windowNumber();
    let content_view = ns_window
        .contentView()
        .unwrap_or_else(|| fail("NSWindow has no contentView"));
    let view_frame = content_view.frame();
    let content_h = view_frame.size.height;
    let view_ptr = find_gpui_view(&content_view)
        .unwrap_or_else(|| fail("could not locate GPUIView inside NSWindow subviews"));

    // SAFETY: Executed on the main AppKit UI thread (`MainThreadMarker`) against live `ns_window`
    // and `GPUIView` pointers implementing `NSTextInputClient`.
    unsafe {
        let _: Bool = msg_send![&*ns_window, makeFirstResponder: view_ptr];

        // A. Direct adversarial NSTextInputClient queries (AutoFill / UIIntelligence / IME vectors):
        let mut actual = NSRange::new(0, 0);
        let _s1: *mut AnyObject = msg_send![
            view_ptr,
            attributedSubstringForProposedRange: NSRange::new(0, 8),
            actualRange: &mut actual as *mut NSRange
        ];
        // NULL actualRange with out-of-bounds length (Safari AutoFill probe!)
        let _s2: *mut AnyObject = msg_send![
            view_ptr,
            attributedSubstringForProposedRange: NSRange::new(0, 4096),
            actualRange: ptr::null_mut::<NSRange>()
        ];
        // Wrapped NSRange (`5 + usize::MAX`) + NULL actualRange!
        let _s3: *mut AnyObject = msg_send![
            view_ptr,
            attributedSubstringForProposedRange: NSRange::new(5, usize::MAX),
            actualRange: ptr::null_mut::<NSRange>()
        ];
        // Location past end + NULL actualRange
        let _s4: *mut AnyObject = msg_send![
            view_ptr,
            attributedSubstringForProposedRange: NSRange::new(999, 64),
            actualRange: ptr::null_mut::<NSRange>()
        ];
        // NSNotFound range + NULL actualRange
        let _s5: *mut AnyObject = msg_send![
            view_ptr,
            attributedSubstringForProposedRange: NSRange::new(NS_NOT_FOUND, 0),
            actualRange: ptr::null_mut::<NSRange>()
        ];

        // firstRectForCharacterRange with wrapped range and NULL actualRange
        let _r1: NSRect = msg_send![
            view_ptr,
            firstRectForCharacterRange: NSRange::new(0, 4),
            actualRange: ptr::null_mut::<NSRange>()
        ];
        let _r2: NSRect = msg_send![
            view_ptr,
            firstRectForCharacterRange: NSRange::new(5, usize::MAX),
            actualRange: ptr::null_mut::<NSRange>()
        ];
        let _r3: NSRect = msg_send![
            view_ptr,
            firstRectForCharacterRange: NSRange::new(NS_NOT_FOUND, 0),
            actualRange: ptr::null_mut::<NSRange>()
        ];

        // characterIndexForPoint, selectedRange, markedRange, hasMarkedText
        let _: usize = msg_send![view_ptr, characterIndexForPoint: NSPoint::new(0.0, 0.0)];
        let _: usize = msg_send![view_ptr, characterIndexForPoint: NSPoint::new(500.0, 450.0)];
        let _: usize = msg_send![view_ptr, characterIndexForPoint: NSPoint::new(-50.0, 9999.0)];
        let _: NSRange = msg_send![view_ptr, selectedRange];
        let _: NSRange = msg_send![view_ptr, markedRange];
        let _: Bool = msg_send![view_ptr, hasMarkedText];

        // B. Chinese IME composition (`setMarkedText` with multibyte CJK + fullwidth punctuation)
        let marked_str = NSString::from_str("zhong文，");
        let marked_ptr: *const AnyObject = &*marked_str as *const _ as *const AnyObject;
        let _: () = msg_send![
            view_ptr,
            setMarkedText: marked_ptr,
            selectedRange: NSRange::new(7, 0),
            replacementRange: NSRange::new(NS_NOT_FOUND, 0)
        ];
    }

    // Let GPUI paint the underlined Chinese marked text frame!
    cx.background_executor()
        .timer(Duration::from_millis(60))
        .await;

    // C. Real AppKit `[NSApp sendEvent:]` LeftMouseDown -> LeftMouseUp inside inline editor while
    //    marked text is active (exercises `handle_view_event` + `[inputContext handleEvent:]` +
    //    `discardMarkedText` + `unmark_text` + `InlineTextInput::on_mouse_down`!).
    let gpui_to_appkit = |pt: gpui::Point<gpui::Pixels>| -> NSPoint {
        NSPoint::new(f32::from(pt.x) as f64, content_h - (f32::from(pt.y) as f64))
    };

    let send_mouse = |ev_type: NSEventType, pt: NSPoint, ev_num: isize| {
        // SAFETY: Called on the main AppKit UI thread with a valid `NSApplication` and live
        // `windowNumber`; `NSEvent` factory arguments match AppKit's Objective-C selector signature.
        unsafe {
            let ev: *mut AnyObject = msg_send![
                class!(NSEvent),
                mouseEventWithType: ev_type.0,
                location: pt,
                modifierFlags: 0usize,
                timestamp: 0.0f64,
                windowNumber: win_num,
                context: ptr::null_mut::<AnyObject>(),
                eventNumber: ev_num,
                clickCount: 1isize,
                pressure: 1.0f32
            ];
            assert_cond(!ev.is_null(), "failed to construct AppKit NSEvent");
            let _: () = msg_send![&*app, sendEvent: ev];
        }
    };

    let inp_pt = gpui_to_appkit(input_center);
    send_mouse(NSEventType::LeftMouseDown, inp_pt, 100);
    send_mouse(NSEventType::LeftMouseUp, inp_pt, 101);

    cx.background_executor()
        .timer(Duration::from_millis(60))
        .await;

    // D. Real AppKit `[NSApp sendEvent:]` 1) micro-jitter click (+3px, must NOT engage drag)
    //    followed by 2) multi-step LeftMouseDown -> LeftMouseDragged (+12px -> +24px) -> LeftMouseUp
    //    on System 0 Measure 1 E4 notehead!
    let note_start = gpui_to_appkit(note_click_pt);
    let note_jitter = NSPoint::new(note_start.x, note_start.y + 3.0);
    send_mouse(NSEventType::LeftMouseDown, note_start, 195);
    send_mouse(NSEventType::LeftMouseDragged, note_jitter, 196);
    send_mouse(NSEventType::LeftMouseUp, note_jitter, 197);

    cx.background_executor()
        .timer(Duration::from_millis(40))
        .await;

    let note_drag_mid = NSPoint::new(note_start.x, note_start.y + 12.0);
    let note_dragged = NSPoint::new(note_start.x, note_start.y + 24.0); // +Y is UP in AppKit coordinates
    send_mouse(NSEventType::LeftMouseDown, note_start, 200);
    send_mouse(NSEventType::LeftMouseDragged, note_drag_mid, 201);
    send_mouse(NSEventType::LeftMouseDragged, note_dragged, 202);
    send_mouse(NSEventType::LeftMouseUp, note_dragged, 203);

    cx.background_executor()
        .timer(Duration::from_millis(70))
        .await;
}

#[cfg(target_os = "macos")]
fn macos_assert_integrated_titlebar() {
    use objc2::runtime::Bool;
    use objc2::{msg_send, MainThreadMarker};
    use objc2_app_kit::NSApplication;
    use objc2_foundation::NSRect;

    let Some(mtm) = MainThreadMarker::new() else {
        fail("macos_assert_integrated_titlebar must run on main thread");
    };
    let app = NSApplication::sharedApplication(mtm);
    let windows = app.windows();
    assert_cond(
        !windows.is_empty(),
        "macos_assert_integrated_titlebar expected an open NSWindow",
    );
    let ns_window = windows.objectAtIndex(0);
    let content_view = ns_window
        .contentView()
        .unwrap_or_else(|| fail("NSWindow missing contentView"));
    // SAFETY: Called on the main AppKit thread against a live `NSWindow` and its `contentView`
    // using standard AppKit property selectors (`styleMask`, `titlebarAppearsTransparent`, `frame`).
    let (style_mask, transparent, win_frame, content_frame): (usize, Bool, NSRect, NSRect) = unsafe {
        (
            msg_send![&*ns_window, styleMask],
            msg_send![&*ns_window, titlebarAppearsTransparent],
            msg_send![&*ns_window, frame],
            msg_send![&*content_view, frame],
        )
    };
    const NS_WINDOW_STYLE_MASK_FULL_SIZE_CONTENT_VIEW: usize = 1 << 15;
    assert_cond(
        (style_mask & NS_WINDOW_STYLE_MASK_FULL_SIZE_CONTENT_VIEW) != 0,
        format!("NSWindow must enable FullSizeContentView (styleMask=0x{style_mask:x})"),
    );
    assert_cond(
        transparent.as_bool(),
        "NSWindow must set titlebarAppearsTransparent = YES for seamless unified chrome",
    );
    assert_cond(
        (content_frame.size.height - win_frame.size.height).abs() < 1.0,
        format!(
            "NSWindow contentView must span full window height with zero opaque titlebar strip (content_h={}, win_h={})",
            content_frame.size.height, win_frame.size.height
        ),
    );
}

#[cfg(target_os = "macos")]
fn macos_probe_empty_input_queries() {
    use std::ptr;

    use objc2::runtime::AnyObject;
    use objc2::{msg_send, MainThreadMarker};
    use objc2_app_kit::NSApplication;
    use objc2_foundation::{NSRange, NSRect};

    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    let windows = app.windows();
    if windows.is_empty() {
        return;
    }
    let ns_window = windows.objectAtIndex(0);
    let Some(content_view) = ns_window.contentView() else {
        return;
    };
    let Some(view_ptr) = find_gpui_view(&content_view) else {
        return;
    };
    // SAFETY: Called on the main AppKit UI thread (`MainThreadMarker`) against a live `GPUIView`
    // that implements `NSTextInputClient`.
    unsafe {
        let _s: *mut AnyObject = msg_send![
            view_ptr,
            attributedSubstringForProposedRange: NSRange::new(0, 128),
            actualRange: ptr::null_mut::<NSRange>()
        ];
        let _r: NSRect = msg_send![
            view_ptr,
            firstRectForCharacterRange: NSRange::new(0, 1),
            actualRange: ptr::null_mut::<NSRange>()
        ];
    }
}
