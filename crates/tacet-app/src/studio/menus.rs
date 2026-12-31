use gpui::{App, Menu, MenuItem, OsAction};
use tacet_i18n::{bundle, Locale};

use crate::inline_input::{Copy, Cut, Paste, SelectAll};
use crate::theme::{StudioTheme, StudioThemeAppExt};

use super::actions::*;
use super::TacetStudio;

impl TacetStudio {
    /// Rebuilds the native macOS Menu Bar with localized labels and live checkmarks.
    pub(crate) fn refresh_app_menus(&self, cx: &mut App) {
        let b = bundle(self.locale);
        let mut language_items: Vec<MenuItem> = Locale::ALL
            .iter()
            .map(|&loc| {
                MenuItem::action(loc.native_name(), SelectLocaleAction(loc))
                    .checked(self.locale == loc)
            })
            .collect();
        language_items.push(MenuItem::separator());
        language_items.push(MenuItem::action(
            b.actions.switch_language.as_str(),
            ToggleLocaleAction,
        ));

        cx.set_menus([
            Menu::new("Tacet").items([
                MenuItem::action(
                    b.actions.about_tacet_manual.as_str(),
                    ToggleAboutManualAction,
                ),
                MenuItem::separator(),
                MenuItem::submenu(Menu::new(b.menus.language.as_str()).items(language_items)),
                MenuItem::submenu(
                    Menu::new(b.menus.theme.as_str()).items([
                        MenuItem::action(
                            StudioTheme::ClassicEngraving.localized_name(self.locale),
                            SetThemeClassicAction,
                        )
                        .checked(self.theme == StudioTheme::ClassicEngraving),
                        MenuItem::action(
                            StudioTheme::RealBookJazz.localized_name(self.locale),
                            SetThemeRealBookAction,
                        )
                        .checked(self.theme == StudioTheme::RealBookJazz),
                        MenuItem::action(
                            StudioTheme::MidnightStudio.localized_name(self.locale),
                            SetThemeMidnightAction,
                        )
                        .checked(self.theme == StudioTheme::MidnightStudio),
                        MenuItem::separator(),
                        MenuItem::action(b.actions.cycle_theme.as_str(), CycleTheme),
                    ]),
                ),
                MenuItem::separator(),
                MenuItem::action(b.actions.quit.as_str(), QuitApp),
            ]),
            Menu::new(b.menus.file.as_str()).items([
                MenuItem::action(b.actions.new_tab.as_str(), NewTabAction),
                MenuItem::submenu(Menu::new(b.menus.new_from_template.as_str()).items([
                    MenuItem::action(b.sidebar.template_autumn.as_str(), OpenTemplateAutumnAction),
                    MenuItem::action(b.sidebar.template_ode.as_str(), OpenTemplateOdeAction),
                    MenuItem::action(b.sidebar.template_minuet.as_str(), OpenTemplateMinuetAction),
                    MenuItem::separator(),
                    MenuItem::action(
                        b.sidebar.template_guitar_tab.as_str(),
                        OpenTemplateGuitarTabAction,
                    ),
                    MenuItem::action(
                        b.sidebar.template_drum_groove.as_str(),
                        OpenTemplateDrumGrooveAction,
                    ),
                ])),
                MenuItem::action(b.actions.open_file.as_str(), OpenFileAction),
                MenuItem::action(b.workbench.open_folder.as_str(), OpenFolderAction),
                MenuItem::action(b.workbench.close_folder.as_str(), CloseFolderAction),
                MenuItem::separator(),
                MenuItem::action(b.actions.save.as_str(), SaveTacetAction),
                MenuItem::action(b.actions.save_as.as_str(), SaveAsAction),
                MenuItem::separator(),
                MenuItem::action(b.actions.export_svg.as_str(), ExportSvgAction),
                MenuItem::action(b.actions.export_png.as_str(), ExportPngAction),
                MenuItem::action(b.actions.export_pdf.as_str(), ExportPdfAction),
                MenuItem::action(b.actions.export_parts_pdf.as_str(), ExportAllPartsPdfAction),
                MenuItem::action(b.actions.export_musicxml.as_str(), ExportMusicXmlAction),
                MenuItem::action(b.actions.export_mxl.as_str(), ExportMxlAction),
                MenuItem::action(b.actions.export_gp.as_str(), ExportGpAction),
                MenuItem::action(b.actions.export_gp5.as_str(), ExportGp5Action),
                MenuItem::action(b.actions.export_midi.as_str(), ExportMidiAction),
                MenuItem::action(b.actions.export_wav.as_str(), ExportWavAction),
                MenuItem::action(b.actions.export_abc.as_str(), ExportAbcAction),
                MenuItem::separator(),
                MenuItem::action(b.actions.reveal_in_finder.as_str(), RevealInFinderAction),
                MenuItem::action(b.workbench.copy_path.as_str(), CopyActivePathAction),
                MenuItem::separator(),
                MenuItem::action(
                    if self.active_tab().is_pinned {
                        b.workbench.unpin_tab.as_str()
                    } else {
                        b.workbench.pin_tab.as_str()
                    },
                    PinActiveTabAction,
                ),
                MenuItem::action(
                    b.workbench.reopen_closed_tab.as_str(),
                    ReopenClosedTabAction,
                ),
                MenuItem::action(b.actions.close_tab.as_str(), CloseTabAction),
                MenuItem::action(b.workbench.close_others.as_str(), CloseOtherTabsAction),
                MenuItem::action(b.workbench.close_saved.as_str(), CloseSavedTabsAction),
            ]),
            Menu::new(b.menus.edit.as_str()).items([
                MenuItem::os_action(b.actions.undo.as_str(), UndoAction, OsAction::Undo),
                MenuItem::os_action(b.actions.redo.as_str(), RedoAction, OsAction::Redo),
                MenuItem::separator(),
                MenuItem::os_action(b.actions.cut.as_str(), Cut, OsAction::Cut),
                MenuItem::os_action(b.actions.copy.as_str(), Copy, OsAction::Copy),
                MenuItem::os_action(b.actions.paste.as_str(), Paste, OsAction::Paste),
                MenuItem::os_action(
                    b.actions.select_all.as_str(),
                    SelectAll,
                    OsAction::SelectAll,
                ),
                MenuItem::separator(),
                MenuItem::action(b.actions.edit_metadata.as_str(), EditMetadataAction),
                MenuItem::action(b.actions.append_measure.as_str(), AppendMeasureAction),
                MenuItem::action(
                    b.actions.insert_measure_before.as_str(),
                    InsertMeasureBeforeAction,
                ),
                MenuItem::action(
                    b.actions.insert_measure_after.as_str(),
                    InsertMeasureAfterAction,
                ),
                MenuItem::action(
                    b.actions.delete_selected_measures.as_str(),
                    DeleteSelectedMeasuresAction,
                ),
                MenuItem::action(
                    b.actions.delete_last_measure.as_str(),
                    DeleteLastMeasureAction,
                ),
            ]),
            Menu::new(b.menus.score.as_str()).items([
                MenuItem::action(b.actions.transpose_step_up.as_str(), TransposeStepUp),
                MenuItem::action(b.actions.transpose_step_down.as_str(), TransposeStepDown),
                MenuItem::action(b.actions.transpose_octave_up.as_str(), TransposeOctaveUp),
                MenuItem::action(
                    b.actions.transpose_octave_down.as_str(),
                    TransposeOctaveDown,
                ),
                MenuItem::separator(),
                MenuItem::action(b.actions.cycle_duration.as_str(), CycleDurationAction),
                MenuItem::action(b.actions.toggle_dot.as_str(), ToggleDotAction),
                MenuItem::action(b.actions.toggle_tie.as_str(), ToggleTieAction),
                MenuItem::action(b.actions.toggle_lyrics.as_str(), ToggleLyricsRibbonAction)
                    .checked(self.lyrics_mode),
                MenuItem::separator(),
                MenuItem::action(b.actions.toggle_staccato.as_str(), ToggleStaccatoAction),
                MenuItem::action(b.actions.toggle_accent.as_str(), ToggleAccentAction),
                MenuItem::action(b.actions.toggle_tenuto.as_str(), ToggleTenutoAction),
                MenuItem::action(b.actions.toggle_fermata.as_str(), ToggleFermataAction),
                MenuItem::action(b.actions.cycle_dynamic.as_str(), CycleDynamicAction),
                MenuItem::separator(),
                MenuItem::action(b.actions.cycle_repeat.as_str(), CycleRepeatAction),
                MenuItem::action(b.actions.toggle_volta_1.as_str(), ToggleVolta1Action),
                MenuItem::action(b.actions.toggle_volta_2.as_str(), ToggleVolta2Action),
                MenuItem::separator(),
                MenuItem::action(b.actions.cycle_clef.as_str(), CycleClefAction),
                MenuItem::action(b.actions.add_staff_part.as_str(), AddStaffPartAction),
                MenuItem::action(b.actions.remove_last_part.as_str(), RemoveLastPartAction),
                MenuItem::action(b.actions.switch_voice.as_str(), SwitchVoiceAction),
                MenuItem::separator(),
                MenuItem::action(b.actions.key_fifths_up.as_str(), KeyFifthsUpAction),
                MenuItem::action(b.actions.key_fifths_down.as_str(), KeyFifthsDownAction),
                MenuItem::action(b.actions.cycle_meter.as_str(), CycleMeterAction),
                MenuItem::action(b.actions.tempo_up.as_str(), TempoUpAction),
                MenuItem::action(b.actions.tempo_down.as_str(), TempoDownAction),
            ]),
            Menu::new(b.menus.authoring.as_str()).items({
                let mut items: Vec<MenuItem> = self
                    .registry
                    .text_dialects()
                    .iter()
                    .map(|d| {
                        let caps = d.capabilities();
                        let id = caps.id.as_ref();
                        let label =
                            AuthoringMode::localized_dialect_label(id, self.locale, &self.registry);
                        let checked = self.authoring_mode.dialect_id() == Some(id);
                        MenuItem::action(label, SelectDialectAction(id.to_owned().into()))
                            .checked(checked)
                    })
                    .collect();
                items.push(
                    MenuItem::action(b.modes.vim.as_str(), SetModeVimAction)
                        .checked(self.authoring_mode == AuthoringMode::VimStep),
                );
                items.push(MenuItem::action(
                    b.actions.cycle_dialect.as_str(),
                    CycleAuthoringMode,
                ));
                items.push(MenuItem::separator());
                items.push(
                    MenuItem::action(
                        b.actions.toggle_octave_guard.as_str(),
                        ToggleOctaveGuardAction,
                    )
                    .checked(self.downstream_compensation),
                );
                items.push(MenuItem::action(
                    b.actions.reload_wasm_plugins.as_str(),
                    ReloadWasmPluginsAction,
                ));
                items
            }),
            Menu::new(b.menus.view.as_str()).items([
                MenuItem::action(b.workbench.quick_open_action.as_str(), OpenQuickOpenAction),
                MenuItem::action(
                    b.workbench.go_to_measure_action.as_str(),
                    OpenGoToMeasureAction,
                ),
                MenuItem::action(
                    b.workbench.go_to_symbol_action.as_str(),
                    OpenGoToSymbolAction,
                ),
                MenuItem::action(
                    b.workbench.find_in_score_action.as_str(),
                    ToggleFindInScoreAction,
                ),
                MenuItem::action(
                    b.actions.command_palette.as_str(),
                    ToggleCommandPaletteAction,
                ),
                MenuItem::separator(),
                MenuItem::action(
                    match self.notation_view {
                        tacet_engraving::NotationViewMode::Staff => {
                            b.actions.notation_view_staff.as_str()
                        }
                        tacet_engraving::NotationViewMode::Jianpu => {
                            b.actions.notation_view_jianpu.as_str()
                        }
                        tacet_engraving::NotationViewMode::Dual => {
                            b.actions.notation_view_dual.as_str()
                        }
                        tacet_engraving::NotationViewMode::StaffTab => {
                            b.actions.notation_view_staff_tab.as_str()
                        }
                    },
                    CycleNotationViewAction,
                ),
                MenuItem::action(
                    match self.active_tab().focused_part_idx {
                        None => b.actions.part_view_full.clone(),
                        Some(p_idx) => {
                            let pname = self
                                .active_tab()
                                .document
                                .parts
                                .get(p_idx)
                                .map(|p| p.name.as_str())
                                .unwrap_or("Part");
                            format!("{}: {} ({})", b.actions.part_view_prefix, pname, p_idx + 1)
                        }
                    },
                    CyclePartViewAction,
                ),
                MenuItem::action(
                    b.actions.toggle_concert_pitch.as_str(),
                    ToggleConcertPitchAction,
                )
                .checked(self.concert_pitch_mode),
                MenuItem::action(b.actions.toggle_source_view.as_str(), ToggleSourceView)
                    .checked(self.source_view_mode),
                MenuItem::action(b.actions.toggle_page_view.as_str(), TogglePageViewAction)
                    .checked(self.page_view_mode),
                MenuItem::action(b.actions.toggle_focus_mode.as_str(), ToggleFocusModeAction)
                    .checked(self.focus_mode),
                MenuItem::action(b.actions.toggle_sidebar.as_str(), ToggleSidebarAction)
                    .checked(self.sidebar_open),
                MenuItem::separator(),
                MenuItem::action(b.workbench.split_right.as_str(), SplitEditorRightAction),
                MenuItem::action(b.workbench.split_down.as_str(), SplitEditorDownAction),
                MenuItem::action(b.workbench.close_split_pane.as_str(), CloseSplitPaneAction),
                MenuItem::action(b.workbench.focus_next_pane.as_str(), CycleFocusPaneAction),
                MenuItem::separator(),
                MenuItem::action(b.actions.zoom_in.as_str(), ZoomInAction),
                MenuItem::action(b.actions.zoom_out.as_str(), ZoomOutAction),
                MenuItem::action(b.actions.zoom_reset.as_str(), ZoomResetAction),
            ]),
            Menu::new(b.menus.playback.as_str()).items({
                let mut items = vec![
                    MenuItem::action(b.actions.play_stop.as_str(), TogglePlayback),
                    MenuItem::action(b.actions.play_from_start.as_str(), PlayFromStartAction),
                    MenuItem::separator(),
                    MenuItem::action(
                        b.actions.toggle_loop_playback.as_str(),
                        ToggleLoopPlaybackAction,
                    )
                    .checked(self.audio.loop_enabled()),
                    MenuItem::action(b.actions.toggle_count_in.as_str(), ToggleCountInAction)
                        .checked(self.count_in_enabled),
                    MenuItem::action(
                        b.actions.playback_speed_down.as_str(),
                        PlaybackSpeedDownAction,
                    ),
                    MenuItem::action(b.actions.playback_speed_up.as_str(), PlaybackSpeedUpAction),
                    MenuItem::action(
                        b.actions.playback_speed_reset.as_str(),
                        PlaybackSpeedResetAction,
                    ),
                    MenuItem::separator(),
                    MenuItem::action(b.actions.toggle_metronome.as_str(), ToggleMetronomeAction)
                        .checked(self.audio.metronome_enabled()),
                    MenuItem::action(
                        b.actions.toggle_midi_record.as_str(),
                        ToggleMidiRecordAction,
                    )
                    .checked(self.recorder.is_recording()),
                    MenuItem::separator(),
                    MenuItem::action(b.actions.use_builtin_piano.as_str(), UseBuiltinPianoAction)
                        .checked(self.active_external_synth.is_none()),
                    MenuItem::action(b.actions.cycle_synth.as_str(), CycleSynthAction),
                ];
                let has_file_adapter = self
                    .synth_adapters
                    .iter()
                    .any(|a| !a.manifest.file_extensions.is_empty());
                for adapter in &self.synth_adapters {
                    if adapter.targets.is_empty() {
                        if adapter.manifest.supports_system_targets {
                            let is_active = self.active_external_synth.as_ref().is_some_and(|s| {
                                s.adapter_id == adapter.manifest.id && s.target.is_none()
                            });
                            items.push(
                                MenuItem::action(
                                    adapter.manifest.display_name.clone(),
                                    SelectExternalSynthAction {
                                        adapter_id: adapter.manifest.id.clone().into(),
                                        target: None,
                                        label: adapter.manifest.display_name.clone().into(),
                                    },
                                )
                                .checked(is_active),
                            );
                        }
                    } else {
                        for target in &adapter.targets {
                            let is_active = self.active_external_synth.as_ref().is_some_and(|s| {
                                s.adapter_id == adapter.manifest.id
                                    && s.target.as_deref() == Some(target.id.as_str())
                            });
                            let label = format!(
                                "{} · {}",
                                adapter.manifest.display_name, target.display_name
                            );
                            items.push(
                                MenuItem::action(
                                    label.clone(),
                                    SelectExternalSynthAction {
                                        adapter_id: adapter.manifest.id.clone().into(),
                                        target: Some(target.id.clone().into()),
                                        label: label.into(),
                                    },
                                )
                                .checked(is_active),
                            );
                        }
                    }
                }
                for recent in &self.prefs.recent_synth_targets {
                    if self
                        .synth_adapters
                        .iter()
                        .any(|a| a.manifest.id == recent.adapter_id)
                        && std::path::Path::new(&recent.target).is_file()
                    {
                        let is_active = self.active_external_synth.as_ref().is_some_and(|s| {
                            s.adapter_id == recent.adapter_id
                                && s.target.as_deref() == Some(recent.target.as_str())
                        });
                        items.push(
                            MenuItem::action(
                                recent.label.clone(),
                                SelectExternalSynthAction {
                                    adapter_id: recent.adapter_id.clone().into(),
                                    target: Some(recent.target.clone().into()),
                                    label: recent.label.clone().into(),
                                },
                            )
                            .checked(is_active),
                        );
                    }
                }
                if has_file_adapter {
                    items.push(MenuItem::action(
                        b.actions.load_synth_file.as_str(),
                        LoadSynthFileAction,
                    ));
                }
                items.push(MenuItem::action(
                    b.actions.reload_synth_adapters.as_str(),
                    ReloadSynthAdaptersAction,
                ));
                items.push(MenuItem::action(
                    b.actions.open_synth_adapters_dir.as_str(),
                    OpenSynthAdaptersDirAction,
                ));
                items.push(MenuItem::separator());
                items.push(
                    MenuItem::action(b.actions.midi_in_auto.as_str(), SelectMidiInputAction(None))
                        .checked(self.midi.preferred_port.is_none()),
                );
                for port in self.midi.available_ports() {
                    let checked = self.midi.port_name.as_deref() == Some(port.as_str());
                    items.push(
                        MenuItem::action(
                            format!("MIDI In: {port}"),
                            SelectMidiInputAction(Some(port.clone().into())),
                        )
                        .checked(checked),
                    );
                }
                items.push(MenuItem::separator());
                let cur_out = self.audio.selected_midi_output();
                items.push(
                    MenuItem::action(
                        b.actions.midi_out_disabled.as_str(),
                        SelectMidiOutputAction(None),
                    )
                    .checked(cur_out.is_none()),
                );
                #[cfg(not(target_os = "windows"))]
                items.push(
                    MenuItem::action(
                        b.actions.midi_out_virtual.as_str(),
                        SelectMidiOutputAction(Some(
                            tacet_audio::MidiOutputBridge::VIRTUAL_PORT_KEY.into(),
                        )),
                    )
                    .checked(
                        cur_out.as_deref() == Some(tacet_audio::MidiOutputBridge::VIRTUAL_PORT_KEY),
                    ),
                );
                for port in &self.midi_out_ports {
                    let checked = cur_out.as_deref() == Some(port.as_str());
                    items.push(
                        MenuItem::action(
                            format!("MIDI Out: {port}"),
                            SelectMidiOutputAction(Some(port.clone().into())),
                        )
                        .checked(checked),
                    );
                }
                items.push(MenuItem::separator());
                items.push(MenuItem::action(
                    b.actions.refresh_midi_ports.as_str(),
                    RefreshMidiPortsAction,
                ));
                items
            }),
            Menu::new(b.menus.help.as_str()).items([MenuItem::action(
                b.actions.about_tacet_manual.as_str(),
                ToggleAboutManualAction,
            )]),
        ]);
    }
}
