//! Built-in authoring dialects (`lily-relative`, `jianpu-movable-do`) and modal controllers (`vim-step`).

pub mod jianpu;
pub mod lily_relative;
pub mod vim_step;
pub mod wasm_plugin;

use std::path::Path;
use std::sync::Arc;

use tacet_authoring_api::{ModalInputController, TextDialect};

pub use jianpu::JianpuDialect;
pub use lily_relative::LilyRelativeDialect;
pub use vim_step::VimStepController;
pub use wasm_plugin::{
    default_plugin_dir, seed_default_plugins_in_dir, WasmDialectPlugin, WasmPluginManifest,
};

/// Number of built-in authoring modules shipped natively.
pub const BUILTIN_AUTHORING_MODULES: usize = 3;

/// Registry of pluggable text dialects (native + sandboxed `wasmi` WASM plugins).
pub struct DialectRegistry {
    text_dialects: Vec<Arc<dyn TextDialect>>,
    load_errors: Vec<(std::path::PathBuf, String)>,
}

impl DialectRegistry {
    pub fn with_builtins() -> Self {
        Self {
            text_dialects: vec![Arc::new(LilyRelativeDialect), Arc::new(JianpuDialect)],
            load_errors: Vec::new(),
        }
    }

    /// Creates a registry containing native dialects plus all 3 bundled WASM plugins
    /// (`fixed-do-wasm`, `guitar-tab-wasm`, `drum-grid-wasm`).
    pub fn with_builtins_and_bundled_wasm() -> Self {
        let mut reg = Self::with_builtins();
        for plugin in [
            WasmDialectPlugin::bundled_fixed_do(),
            WasmDialectPlugin::bundled_guitar_tab(),
            WasmDialectPlugin::bundled_drum_grid(),
        ]
        .into_iter()
        .flatten()
        {
            reg.register_or_replace(Arc::new(plugin));
        }
        reg
    }

    pub fn load_errors(&self) -> &[(std::path::PathBuf, String)] {
        &self.load_errors
    }

    pub fn register_or_replace(&mut self, dialect: Arc<dyn TextDialect>) {
        let id = dialect.capabilities().id;
        if let Some(slot) = self
            .text_dialects
            .iter_mut()
            .find(|d| d.capabilities().id == id)
        {
            *slot = dialect;
        } else {
            self.text_dialects.push(dialect);
        }
    }

    /// Reloads all `.wasm` and `.wat` plugins from `dir` into the registry, keeping native dialects
    /// and returning the number of successfully loaded external plugins.
    pub fn reload_wasm_plugins_from_dir(&mut self, dir: &Path) -> usize {
        self.text_dialects = vec![Arc::new(LilyRelativeDialect), Arc::new(JianpuDialect)];
        self.load_errors.clear();
        let mut count = 0usize;
        if let Ok(entries) = std::fs::read_dir(dir) {
            let mut paths: Vec<_> = entries
                .filter_map(|e| e.ok().map(|de| de.path()))
                .filter(|p| {
                    matches!(
                        p.extension().and_then(|s| s.to_str()),
                        Some("wasm") | Some("wat")
                    )
                })
                .collect();
            paths.sort();
            for path in paths {
                match WasmDialectPlugin::from_path(&path) {
                    Ok(plugin) => {
                        self.register_or_replace(Arc::new(plugin));
                        count += 1;
                    }
                    Err(err) => {
                        self.load_errors.push((path, err));
                    }
                }
            }
        }
        for (id, factory) in [
            (
                "fixed-do-wasm",
                WasmDialectPlugin::bundled_fixed_do as fn() -> Result<WasmDialectPlugin, String>,
            ),
            (
                "guitar-tab-wasm",
                WasmDialectPlugin::bundled_guitar_tab as fn() -> Result<WasmDialectPlugin, String>,
            ),
            (
                "drum-grid-wasm",
                WasmDialectPlugin::bundled_drum_grid as fn() -> Result<WasmDialectPlugin, String>,
            ),
        ] {
            if self.get_text_dialect(id).is_none() {
                if let Ok(plugin) = factory() {
                    self.register_or_replace(Arc::new(plugin));
                }
            }
        }
        count
    }

    pub fn text_dialects(&self) -> &[Arc<dyn TextDialect>] {
        &self.text_dialects
    }

    pub fn get_text_dialect(&self, id: &str) -> Option<Arc<dyn TextDialect>> {
        self.text_dialects
            .iter()
            .find(|d| d.capabilities().id == id)
            .cloned()
    }

    pub fn new_vim_controller() -> Box<dyn ModalInputController> {
        Box::new(VimStepController::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tacet_authoring_api::{
        DialectContext, InlineSessionState, KeystrokeInput, ScoreSelection, TextDialect,
    };
    use tacet_ir::{
        ArticulationSet, Clef, DiatonicStep, DocumentHistory, DynamicMark, KeySignature, Pitch,
        ScoreDocument, TimeSignature,
    };

    fn c_major_ctx() -> DialectContext {
        DialectContext {
            active_clef: Clef::Treble,
            active_key: KeySignature::new(0),
            active_time: TimeSignature::new(4, 4),
            prev_ending_pitch: None,
            downstream_compensation: true,
            is_pickup: false,
        }
    }

    #[test]
    fn lily_relative_climbs_octaves_without_modifiers_and_supports_inline_anchor() {
        let dialect = LilyRelativeDialect;
        let ctx = c_major_ctx();
        let parsed = dialect.parse_measure(&ctx, "c4 d e f g a b c d5 c");
        assert!(parsed.diagnostics.is_empty() || parsed.events.len() == 10);
        let pitches: Vec<Pitch> = parsed
            .events
            .iter()
            .filter_map(|e| e.kind.primary_pitch())
            .collect();
        // Starting from default C4 seed: C4 D4 E4 F4 G4 A4 B4 C5, then inline anchor D5 -> C5
        assert_eq!(pitches[0], Pitch::new(DiatonicStep::C, 0, 4));
        assert_eq!(pitches[7], Pitch::new(DiatonicStep::C, 0, 5));
        assert_eq!(pitches[8], Pitch::new(DiatonicStep::D, 0, 5));
        assert_eq!(pitches[9], Pitch::new(DiatonicStep::C, 0, 5));
    }

    #[test]
    fn lily_relative_downstream_compensation_prevents_octave_avalanche() {
        let dialect = LilyRelativeDialect;
        let ctx = DialectContext {
            active_clef: Clef::Treble,
            active_key: KeySignature::new(0),
            active_time: TimeSignature::new(4, 4),
            prev_ending_pitch: Some(Pitch::new(DiatonicStep::G, 0, 4)),
            downstream_compensation: true,
            is_pickup: false,
        };

        // Original measure: `g4 c d e` -> G4, C5, D5, E5 (C5 is a 4th above G4!)
        let old_src = "g4 c d e";
        let prev = dialect.parse_measure(&ctx, old_src);
        let old_pitches: Vec<Pitch> = prev
            .events
            .iter()
            .filter_map(|e| e.kind.primary_pitch())
            .collect();
        assert_eq!(
            old_pitches,
            vec![
                Pitch::new(DiatonicStep::G, 0, 4),
                Pitch::new(DiatonicStep::C, 0, 5),
                Pitch::new(DiatonicStep::D, 0, 5),
                Pitch::new(DiatonicStep::E, 0, 5),
            ]
        );

        // User edits first note from `g4` to `e4`! Without compensation, `c` after `e4` would drop to C4!
        let new_src = "e4 c d e";
        let (compensated, cursor) = dialect
            .on_midstream_edit(&ctx, old_src, new_src, 1, &prev)
            .expect("mid-stream edit crossing fourth boundary must trigger compensation");
        assert_eq!(compensated, "e4 c' d e");
        assert_eq!(cursor, 1);

        let after = dialect.parse_measure(&ctx, &compensated);
        let new_pitches: Vec<Pitch> = after
            .events
            .iter()
            .filter_map(|e| e.kind.primary_pitch())
            .collect();
        // Downstream notes C5, D5, E5 stayed 100% invariant!
        assert_eq!(
            new_pitches,
            vec![
                Pitch::new(DiatonicStep::E, 0, 4),
                Pitch::new(DiatonicStep::C, 0, 5),
                Pitch::new(DiatonicStep::D, 0, 5),
                Pitch::new(DiatonicStep::E, 0, 5),
            ]
        );
    }

    #[test]
    fn jianpu_movable_do_roundtrips_in_g_major_and_c_major() {
        let jianpu = JianpuDialect;
        let g_ctx = DialectContext {
            active_clef: Clef::Treble,
            active_key: KeySignature::from_name("G").unwrap(),
            active_time: TimeSignature::new(4, 4),
            prev_ending_pitch: None,
            downstream_compensation: false,
            is_pickup: false,
        };

        // In G major: `1 3_ #4_ 5 -` -> G4/4 (1 beat) + B4/8 (0.5) + C#5/8 (0.5) + D5/2 (2 beats) = 4/4!
        let parsed = jianpu.parse_measure(&g_ctx, "[G] 1 3_ #4_ 5 -");
        assert!(
            parsed.diagnostics.is_empty(),
            "diagnostics: {:?}",
            parsed.diagnostics
        );
        assert_eq!(parsed.events.len(), 4);
        assert_eq!(parsed.chords.as_ref().unwrap()[0].text, "G");
        assert_eq!(
            parsed.events[0].kind.primary_pitch(),
            Some(Pitch::new(DiatonicStep::G, 0, 4))
        );
        assert_eq!(
            parsed.events[2].kind.primary_pitch(),
            Some(Pitch::new(DiatonicStep::C, 1, 5))
        );
        assert_eq!(
            parsed.events[3].kind.primary_pitch(),
            Some(Pitch::new(DiatonicStep::D, 0, 5))
        );
        assert_eq!(parsed.events[3].duration, tacet_ir::half());
    }

    #[test]
    fn cross_dialect_editing_preserves_unprojected_dynamics_and_articulations() {
        let mut doc = ScoreDocument::sample_ode_to_joy();
        let mut history = DocumentHistory::default();
        let lily = LilyRelativeDialect;
        let jianpu = JianpuDialect;

        // Measure 0 has MF on event 0 and TENUTO on event 3.
        let orig_ev0 = doc.parts[0].measures[0].voices[0].events[0];
        let orig_ev3 = doc.parts[0].measures[0].voices[0].events[3];
        assert_eq!(doc.events[orig_ev0].dynamic, Some(DynamicMark::MF));
        assert!(doc.events[orig_ev3]
            .articulations
            .contains(ArticulationSet::TENUTO));

        // 1. Alice edits Measure 0 using Jianpu movable-do (`3 3 4 5` -> `[C] 3 4 5 6`)
        let mut j_session = InlineSessionState::open(&jianpu, &doc, 0, 0, 0, true).unwrap();
        assert!(j_session.raw_buffer.contains("[C]"));
        assert!(j_session.raw_buffer.contains("3 3 4 5"));

        let (_, _, tx_opt, preview) =
            j_session.apply_user_edit(&jianpu, &doc, "[C] 3 4 5 6".to_owned(), 11, true);
        assert!(preview.is_some());
        history.apply(&mut doc, tx_opt.unwrap()).unwrap();

        // 2. Bob opens the exact same Measure 0 using Lily-Relative and sees `\mf` & `--` projected back!
        let l_session = InlineSessionState::open(&lily, &doc, 0, 0, 0, true).unwrap();
        assert!(
            l_session.raw_buffer.contains("e4/4\\mf") && l_session.raw_buffer.contains("a--"),
            "unexpected bidirectional lily projection: {}",
            l_session.raw_buffer
        );

        // 3. Unprojected MF & TENUTO survived intact across Jianpu -> IR -> Lily-Relative!
        assert_eq!(doc.events[orig_ev0].dynamic, Some(DynamicMark::MF));
        assert!(doc.events[orig_ev3]
            .articulations
            .contains(ArticulationSet::TENUTO));

        // 4. Charlie uses VimStepController to transpose event 0 up a step (`k`)
        let mut vim = VimStepController::default();
        let mut sel = ScoreSelection {
            part_idx: 0,
            measure_idx: 0,
            voice_idx: 0,
            event_idx: Some(0),
        };
        let outcome = vim.handle_key(
            &KeystrokeInput {
                key: "k".to_owned(),
                shift: false,
                alt: false,
                cmd_or_ctrl: false,
            },
            &mut sel,
            &doc,
        );
        assert!(outcome.handled);
        history
            .apply(&mut doc, outcome.transaction.unwrap())
            .unwrap();
        assert_eq!(
            doc.events[orig_ev0].kind.primary_pitch(),
            Some(Pitch::new(DiatonicStep::F, 0, 4))
        );
    }

    #[test]
    fn wave4_dialect_parity_jianpu_chords_lily_directives_and_vim_chromatics() {
        let jianpu = JianpuDialect;
        let lily = LilyRelativeDialect;
        let ctx = c_major_ctx();

        // 1. Jianpu `<1 3 5>` chord round-trip preserves all 3 chord tones.
        let jp = jianpu.parse_measure(&ctx, "<1 3 5> 2 3 4");
        assert_eq!(jp.events.len(), 4);
        assert_eq!(jp.events[0].kind.pitches().len(), 3);
        let mut doc = ScoreDocument::sample_ode_to_joy();
        let tx = tacet_authoring_api::build_measure_patch_transaction(
            jianpu.capabilities(),
            &doc.parts[0].measures[0],
            0,
            &jp,
        );
        DocumentHistory::default().apply(&mut doc, tx).unwrap();
        let re_j = jianpu.project_measure(&ctx, &doc.parts[0].measures[0], &doc, 0);
        assert!(
            re_j.text.contains("<1 3 5>"),
            "expected chord preserved in Jianpu: {}",
            re_j.text
        );

        // 2. Lily inline measure directives (`@key:G @time:3/4 @pickup @segno`) & ornament/dynamic round-trip.
        let lp = lily.parse_measure(&ctx, "@key:G @time:3/4 @pickup @segno g4/4-.\\tr\\mf");
        assert_eq!(lp.is_pickup, Some(true));
        assert_eq!(
            lp.attributes_change.unwrap().key,
            Some(KeySignature::new(1))
        );
        assert_eq!(
            lp.attributes_change.unwrap().time,
            Some(TimeSignature::new(3, 4))
        );
        assert!(lp
            .navigation
            .unwrap()
            .contains(&tacet_ir::NavigationMark::Segno));
        assert!(lp.diagnostics.is_empty(), "pickup bar should not warn");

        // 3. Vim chromatic accidental (`#`, `=`), slur (`s`), and insert rest (`i`).
        let mut vim = VimStepController::default();
        let mut sel = ScoreSelection {
            part_idx: 0,
            measure_idx: 0,
            voice_idx: 0,
            event_idx: Some(0),
        };
        let out_sharp = vim.handle_key(
            &KeystrokeInput {
                key: "#".to_owned(),
                shift: false,
                alt: false,
                cmd_or_ctrl: false,
            },
            &mut sel,
            &doc,
        );
        assert!(out_sharp.handled && out_sharp.transaction.is_some());
        let out_ins = vim.handle_key(
            &KeystrokeInput {
                key: "i".to_owned(),
                shift: false,
                alt: false,
                cmd_or_ctrl: false,
            },
            &mut sel,
            &doc,
        );
        assert!(out_ins.handled && out_ins.transaction.is_some());
    }

    #[test]
    fn all_sample_scores_roundtrip_through_lily_and_jianpu_dialects() {
        let registry = DialectRegistry::with_builtins();
        for doc in [
            ScoreDocument::sample_ode_to_joy(),
            ScoreDocument::sample_autumn_leaves_etude(),
            ScoreDocument::sample_minuet_two_part(),
        ] {
            for dialect in registry.text_dialects() {
                for p_idx in 0..doc.parts.len() {
                    for m_idx in 0..doc.parts[p_idx].measures.len() {
                        let ctx = DialectContext::from_document(&doc, p_idx, m_idx, 0, true);
                        let measure = &doc.parts[p_idx].measures[m_idx];
                        let proj = dialect.project_measure(&ctx, measure, &doc, 0);
                        let parsed = dialect.parse_measure(&ctx, &proj.text);
                        let expected_pitches: Vec<Option<Pitch>> = measure.voices[0]
                            .events
                            .iter()
                            .map(|id| doc.events[*id].kind.primary_pitch())
                            .collect();
                        let actual_pitches: Vec<Option<Pitch>> = parsed
                            .events
                            .iter()
                            .map(|e| e.kind.primary_pitch())
                            .collect();
                        assert_eq!(
                            actual_pitches,
                            expected_pitches,
                            "roundtrip mismatch in {} M{} ({}) -> '{}'",
                            doc.meta.title,
                            m_idx + 1,
                            dialect.capabilities().id,
                            proj.text
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn handles_multibyte_chinese_ime_input_without_panicking() {
        let lily = LilyRelativeDialect;
        let jianpu = JianpuDialect;
        let ctx = DialectContext {
            active_clef: Clef::Treble,
            active_key: KeySignature::new(0),
            active_time: TimeSignature::new(4, 4),
            prev_ending_pitch: Some(Pitch::new(DiatonicStep::G, 0, 4)),
            downstream_compensation: true,
            is_pickup: false,
        };

        let messy_lily = "c4 中文， d（ e【Am7】 f";
        let parsed = lily.parse_measure(&ctx, messy_lily);
        assert!(!parsed.diagnostics.is_empty());
        let prev = lily.parse_measure(&ctx, "g4 c d e");
        let _ = lily.on_midstream_edit(&ctx, "g4 c d e", "e4 中文 d e", 1, &prev);

        let messy_jianpu = "1 2 ， 3 。 【G】 5";
        let j_parsed = jianpu.parse_measure(&ctx, messy_jianpu);
        assert!(!j_parsed.diagnostics.is_empty());
        assert!(!j_parsed.events.is_empty());
    }

    #[test]
    fn wasm_fixed_do_plugin_executes_in_wasmi_sandbox_and_catches_infinite_loops() {
        let plugin = WasmDialectPlugin::bundled_fixed_do().expect("compile fixed-do.wat");
        let g_ctx = DialectContext {
            active_clef: Clef::Treble,
            active_key: KeySignature::from_name("G").unwrap(),
            active_time: TimeSignature::new(4, 4),
            prev_ending_pitch: None,
            downstream_compensation: false,
            is_pickup: false,
        };
        // Fixed-Do: `1` MUST stay C4 even inside G major! (1 + 0.5 + 0.5 + 2 = 4 beats)
        let parsed = plugin.parse_measure(&g_ctx, "1 #2_ 3_ 5 -");
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        assert_eq!(
            parsed.events[0].kind.primary_pitch(),
            Some(Pitch::new(DiatonicStep::C, 0, 4))
        );
        assert_eq!(
            parsed.events[1].kind.primary_pitch(),
            Some(Pitch::new(DiatonicStep::D, 1, 4))
        );
        assert_eq!(parsed.events[3].duration, tacet_ir::half());

        // Project back through the WASM plugin
        let mut doc = ScoreDocument::sample_ode_to_joy();
        let proj = plugin.project_measure(&g_ctx, &doc.parts[0].measures[0], &doc, 0);
        assert_eq!(proj.text, "3 3 4 5");
        let _ = &mut doc;

        // Fuel-metering guard catches malicious infinite loop safely without panicking!
        let infinite_wat = r#"(module (func (export "tacet_parse_host") (loop $l (br $l))))"#;
        let bad = WasmDialectPlugin::from_bytes(
            infinite_wat.as_bytes(),
            WasmPluginManifest {
                id: "evil-loop".to_owned(),
                display_name: "Evil Loop".to_owned(),
                short_badge: "LOOP".to_owned(),
                chords: false,
            },
        )
        .expect("compile loop wat");
        let res = bad.parse_measure(&g_ctx, "1 2 3 4");
        assert!(res.diagnostics.iter().any(|d| matches!(
            d.kind,
            tacet_authoring_api::DiagnosticKind::WasmPluginFuelExhausted { .. }
        )));
    }

    #[test]
    fn lily_and_jianpu_roundtrip_tuplets_and_repeats() {
        let lily = LilyRelativeDialect;
        let jianpu = JianpuDialect;
        let ctx = c_major_ctx();
        let parsed = lily.parse_measure(&ctx, "|: [1. c4 3{d8 e f} g2 :|");
        assert!(parsed.repeat.unwrap().start);
        assert!(parsed.repeat.unwrap().end);
        assert_eq!(parsed.repeat.unwrap().volta, Some(1));
        assert_eq!(parsed.events.len(), 5);
        assert_eq!(parsed.total_duration, tacet_ir::whole());

        let jp = jianpu.parse_measure(&ctx, "|: 1 3{2_ 3_ 4_} 5 - :|");
        assert!(jp.repeat.unwrap().start && jp.repeat.unwrap().end);
        assert_eq!(jp.events.len(), 5);
        assert_eq!(jp.total_duration, tacet_ir::whole());
    }

    #[test]
    fn wasm_guitar_tab_and_drum_grid_plugins_roundtrip_and_load_errors_report() {
        let ctx = c_major_ctx();
        let tab = WasmDialectPlugin::bundled_guitar_tab().expect("compile guitar-tab.wat");
        let t_res = tab.parse_measure(&ctx, "1:0 2:1 3:2 4:0");
        assert!(t_res.diagnostics.is_empty(), "{:?}", t_res.diagnostics);
        assert_eq!(
            t_res.events[0].kind.primary_pitch().map(|p| p.to_midi()),
            Some(64)
        ); // high e open
        assert_eq!(
            t_res.events[1].kind.primary_pitch().map(|p| p.to_midi()),
            Some(60)
        ); // B string fret 1 = C4
        assert_eq!(
            t_res.events[2].kind.primary_pitch().map(|p| p.to_midi()),
            Some(57)
        ); // G string fret 2 = A3
        assert_eq!(
            t_res.events[3].kind.primary_pitch().map(|p| p.to_midi()),
            Some(50)
        ); // D string open
        let mut doc = ScoreDocument::sample_ode_to_joy();
        let tab_proj = tab.project_measure(&ctx, &doc.parts[0].measures[0], &doc, 0);
        assert_eq!(tab_proj.text, "1:0 1:0 1:1 1:3");

        // Verify guitar-tab.wat parses & projects dead notes, harmonics, bends, slides, H/P, palm mute.
        let tech_res = tab.parse_measure(&ctx, "1:x 1:<12> 2:8b4 3:5h");
        assert!(
            tech_res.diagnostics.is_empty(),
            "{:?}",
            tech_res.diagnostics
        );
        assert_eq!(tech_res.events.len(), 4);
        if let tacet_ir::EventKind::Note(n0) = &tech_res.events[0].kind {
            assert!(n0.technique.dead_note);
        } else {
            panic!("expected dead note");
        }
        if let tacet_ir::EventKind::Note(n1) = &tech_res.events[1].kind {
            assert!(n1.technique.harmonic.is_some());
            assert_eq!(n1.fretted, Some(tacet_ir::FretPosition::new(1, 12)));
        } else {
            panic!("expected harmonic note");
        }
        if let tacet_ir::EventKind::Note(n2) = &tech_res.events[2].kind {
            assert_eq!(n2.technique.bend_quarter_tones, 4);
        } else {
            panic!("expected bend note");
        }
        if let tacet_ir::EventKind::Note(n3) = &tech_res.events[3].kind {
            assert!(n3.technique.hammer_pull);
        } else {
            panic!("expected hammer-on note");
        }
        let tech_tx = tacet_authoring_api::build_measure_patch_transaction(
            tab.capabilities(),
            &doc.parts[0].measures[0],
            0,
            &tech_res,
        );
        DocumentHistory::default().apply(&mut doc, tech_tx).unwrap();
        let tech_proj = tab.project_measure(&ctx, &doc.parts[0].measures[0], &doc, 0);
        assert_eq!(tech_proj.text, "1:x 1:<12> 2:8b4 3:5h");

        let drums = WasmDialectPlugin::bundled_drum_grid().expect("compile drum-grid.wat");
        let d_res = drums.parse_measure(&ctx, "bd sn hh oh");
        assert!(d_res.diagnostics.is_empty(), "{:?}", d_res.diagnostics);
        assert_eq!(
            d_res.events[0].kind.primary_pitch().map(|p| p.to_midi()),
            Some(36)
        );
        assert_eq!(
            d_res.events[1].kind.primary_pitch().map(|p| p.to_midi()),
            Some(38)
        );
        assert_eq!(
            d_res.events[2].kind.primary_pitch().map(|p| p.to_midi()),
            Some(42)
        );
        assert_eq!(
            d_res.events[3].kind.primary_pitch().map(|p| p.to_midi()),
            Some(46)
        );
        let tx = tacet_authoring_api::build_measure_patch_transaction(
            drums.capabilities(),
            &doc.parts[0].measures[0],
            0,
            &d_res,
        );
        DocumentHistory::default().apply(&mut doc, tx).unwrap();
        let d_proj = drums.project_measure(&ctx, &doc.parts[0].measures[0], &doc, 0);
        assert_eq!(d_proj.text, "bd sn hh oh");

        // Verify load_errors surfaces broken external .wat plugins.
        let tmp = std::env::temp_dir().join(format!(
            "tacet-bad-wasm-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&tmp).unwrap();
        std::fs::write(tmp.join("broken.wat"), "(module (invalid syntax").unwrap();
        let mut reg = DialectRegistry::with_builtins();
        let _ = reg.reload_wasm_plugins_from_dir(&tmp);
        assert_eq!(reg.load_errors().len(), 1);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn wasm_abi2_linear_memory_json_parse_project_and_trap_handling() {
        let json_resp = r#"{"events":[{"step":0,"alter":0,"octave":4,"numer":1,"denom":4,"dots":0,"tie":false,"span_start":0,"span_end":2},{"step":2,"alter":0,"octave":4,"numer":1,"denom":4,"dots":0,"tie":false,"span_start":3,"span_end":5},{"step":4,"alter":0,"octave":4,"numer":1,"denom":2,"dots":0,"tie":false,"span_start":6,"span_end":8}],"errors":[]}"#;
        let json_len = json_resp.len();
        let proj_text = "C4 E4 G4";
        let proj_len = proj_text.len();
        let abi2_wat = format!(
            r#"(module
                (memory (export "memory") 2)
                (data (i32.const 4096) "{json_esc}")
                (data (i32.const 8192) "{proj_text}")
                (func (export "tacet_alloc") (param $len i32) (result i32)
                    (i32.const 1024))
                (func (export "tacet_parse_measure") (param $ptr i32) (param $len i32) (result i64)
                    (i64.or (i64.shl (i64.const 4096) (i64.const 32)) (i64.const {json_len})))
                (func (export "tacet_project_measure") (param $ptr i32) (param $len i32) (result i64)
                    (i64.or (i64.shl (i64.const 8192) (i64.const 32)) (i64.const {proj_len})))
            )"#,
            json_esc = json_resp.replace('\\', "\\\\").replace('"', "\\\""),
        );

        let plugin = WasmDialectPlugin::from_bytes(
            abi2_wat.as_bytes(),
            WasmPluginManifest {
                id: "abi2-json-test".to_owned(),
                display_name: "ABI2 JSON Test".to_owned(),
                short_badge: "JSON".to_owned(),
                chords: false,
            },
        )
        .expect("compile ABI 2 linear-memory JSON plugin");

        let ctx = c_major_ctx();
        let parsed = plugin.parse_measure(&ctx, "c4 e4 g2");
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        assert_eq!(parsed.events.len(), 3);
        assert_eq!(
            parsed.events[0].kind.primary_pitch(),
            Some(Pitch::new(DiatonicStep::C, 0, 4))
        );
        assert_eq!(
            parsed.events[2].kind.primary_pitch(),
            Some(Pitch::new(DiatonicStep::G, 0, 4))
        );
        assert_eq!(parsed.total_duration, tacet_ir::whole());

        let doc = ScoreDocument::sample_ode_to_joy();
        let projected = plugin.project_measure(&ctx, &doc.parts[0].measures[0], &doc, 0);
        assert_eq!(projected.text, proj_text);

        // Explicit WebAssembly `unreachable` trap must report `DiagnosticKind::WasmPluginTrap`.
        let trap_wat = r#"(module (func (export "tacet_parse_host") (unreachable)))"#;
        let trap_plugin = WasmDialectPlugin::from_bytes(
            trap_wat.as_bytes(),
            WasmPluginManifest {
                id: "trap-test".to_owned(),
                display_name: "Trap Test".to_owned(),
                short_badge: "TRAP".to_owned(),
                chords: false,
            },
        )
        .expect("compile trap plugin");
        let trap_out = trap_plugin.parse_measure(&ctx, "1 2 3 4");
        assert!(trap_out.diagnostics.iter().any(|d| matches!(
            d.kind,
            tacet_authoring_api::DiagnosticKind::WasmPluginTrap { .. }
        )));
    }

    #[test]
    fn vim_step_controller_covers_navigation_mutation_insert_and_midi_input() {
        let mut doc = ScoreDocument::sample_ode_to_joy();
        let mut hist = DocumentHistory::default();
        let mut vim = VimStepController::default();
        let mut sel = ScoreSelection {
            part_idx: 0,
            measure_idx: 0,
            voice_idx: 0,
            event_idx: Some(0),
        };
        let key = |k: &str, shift: bool| KeystrokeInput {
            key: k.to_owned(),
            shift,
            alt: false,
            cmd_or_ctrl: false,
        };

        assert_eq!(vim.id(), "vim-step");
        assert!(!vim.display_name().is_empty());
        assert!(vim.status_badge().contains("1/4"));

        assert!(vim.handle_key(&key("l", false), &mut sel, &doc).handled);
        assert_eq!(sel.event_idx, Some(1));
        assert!(vim.handle_key(&key("h", false), &mut sel, &doc).handled);
        assert_eq!(sel.event_idx, Some(0));
        assert!(vim.handle_key(&key("w", false), &mut sel, &doc).handled);
        assert_eq!(sel.measure_idx, 1);
        assert!(vim.handle_key(&key("b", false), &mut sel, &doc).handled);
        assert_eq!(sel.measure_idx, 0);

        for (k, sh) in [
            ("k", false),
            ("j", false),
            ("k", true),
            ("j", true),
            ("8", false),
            (".", false),
            ("t", false),
            ("#", false),
            ("-", false),
            ("=", false),
            ("s", false),
            ("r", false),
            ("c", false),
            ("i", false),
            ("a", true),
        ] {
            let out = vim.handle_key(&key(k, sh), &mut sel, &doc);
            assert!(out.handled, "key '{k}' (shift={sh}) should be handled");
            if let Some(tx) = out.transaction {
                hist.apply(&mut doc, tx).expect("apply vim tx");
            }
        }

        let midi_out = vim.handle_midi_note_on(64, 96, &mut sel, &doc);
        assert!(midi_out.handled);
        let midi_tx = midi_out.transaction.expect("midi step tx");
        hist.apply(&mut doc, midi_tx).expect("apply midi tx");
    }

    #[test]
    fn jianpu_dialect_tuplet_chords_partial_chord_ties_and_all_15_keys_roundtrip() {
        let jianpu = JianpuDialect;
        let ctx = c_major_ctx();

        // 1. Tuplet chords with slurs must preserve ALL chord tones and slur roles across round-trip!
        let src_tuplet = "3{<1 3 5>_( <2 4 6>_ <3 5 1'>_)} 5 - -";
        let parsed = jianpu.parse_measure(&ctx, src_tuplet);
        assert!(
            parsed.diagnostics.is_empty(),
            "tuplet chord diagnostics: {:?}",
            parsed.diagnostics
        );
        assert_eq!(parsed.events.len(), 4);
        assert_eq!(parsed.events[0].kind.pitches().len(), 3);
        assert_eq!(parsed.events[1].kind.pitches().len(), 3);
        assert_eq!(parsed.events[2].kind.pitches().len(), 3);
        assert_eq!(parsed.events[0].slur, tacet_ir::SlurRole::Start);
        assert_eq!(parsed.events[2].slur, tacet_ir::SlurRole::End);

        let mut doc = ScoreDocument::sample_blank_lead_sheet();
        let tx = tacet_authoring_api::build_measure_patch_transaction(
            jianpu.capabilities(),
            &doc.parts[0].measures[0],
            0,
            &parsed,
        );
        DocumentHistory::default().apply(&mut doc, tx).unwrap();
        let proj = jianpu.project_measure(&ctx, &doc.parts[0].measures[0], &doc, 0);
        assert!(
            proj.text.contains("3{<1 3 5>_( <2 4 6>_ <3 5 1'>_)}"),
            "expected tuplet chords + slurs preserved, got: {}",
            proj.text
        );

        // 2. Partial chord ties (`<1~ 3 5> <1 4 6>` and sustained `<1~ 3 5> - <1 4 6>`) round-trip!
        for src in ["<1~ 3 5> <1 4 6> 5 -", "<1~ 3 5> - <1 4 6> 5"] {
            let p_tie = jianpu.parse_measure(&ctx, src);
            assert!(
                p_tie.diagnostics.is_empty(),
                "partial tie diagnostics for '{src}': {:?}",
                p_tie.diagnostics
            );
            let tacet_ir::EventKind::Chord(ref notes) = p_tie.events[0].kind else {
                panic!("expected chord event for '{src}'");
            };
            assert!(notes[0].tie_to_next, "bottom chord tone must be tied");
            assert!(!notes[1].tie_to_next, "middle chord tone must not be tied");
            assert!(!notes[2].tie_to_next, "top chord tone must not be tied");
            assert!(!p_tie.events[0].tie_to_next, "not all chord tones are tied");

            let tx2 = tacet_authoring_api::build_measure_patch_transaction(
                jianpu.capabilities(),
                &doc.parts[0].measures[1],
                0,
                &p_tie,
            );
            DocumentHistory::default().apply(&mut doc, tx2).unwrap();
            let proj2 = jianpu.project_measure(&ctx, &doc.parts[0].measures[1], &doc, 0);
            assert!(
                proj2.text.contains("<1~ 3 5>"),
                "expected partial chord tie '<1~ 3 5>' in '{proj2:?}'"
            );
        }

        // 3. All 15 key signatures (`-7..=+7`) round-trip multi-octave chromatic degrees cleanly.
        for fifths in -7i8..=7i8 {
            let kctx = DialectContext {
                active_clef: Clef::Treble,
                active_key: KeySignature::new(fifths),
                active_time: TimeSignature::new(5, 4),
                prev_ending_pitch: None,
                downstream_compensation: false,
                is_pickup: false,
            };
            let p = jianpu.parse_measure(&kctx, "bb3,, b7, 1 #4' ##5''");
            assert!(
                p.diagnostics.is_empty(),
                "key fifths={fifths} diagnostics: {:?}",
                p.diagnostics
            );
            let txk = tacet_authoring_api::build_measure_patch_transaction(
                jianpu.capabilities(),
                &doc.parts[0].measures[2],
                0,
                &p,
            );
            DocumentHistory::default().apply(&mut doc, txk).unwrap();
            let projk = jianpu.project_measure(&kctx, &doc.parts[0].measures[2], &doc, 0);
            let reparsed = jianpu.parse_measure(&kctx, &projk.text);
            let orig_pitches: Vec<_> = p.events.iter().map(|e| e.kind.primary_pitch()).collect();
            let round_pitches: Vec<_> = reparsed
                .events
                .iter()
                .map(|e| e.kind.primary_pitch())
                .collect();
            assert_eq!(
                round_pitches, orig_pitches,
                "key fifths={fifths} pitch roundtrip mismatch via '{}'",
                projk.text
            );
        }
    }

    #[test]
    fn wasm_guitar_tab_and_drum_grid_preserve_frets_and_chords_roundtrip() {
        let tab = WasmDialectPlugin::bundled_guitar_tab().expect("bundled guitar-tab");
        let drums = WasmDialectPlugin::bundled_drum_grid().expect("bundled drum-grid");

        // 1. Guitar TAB: explicit 2:5 (E4 on B string fret 5) vs 1:0 (E4 open) + 6-string chord + rhythm suffixes.
        let tab_ctx = DialectContext {
            active_clef: Clef::Tab,
            active_key: KeySignature::new(1),
            active_time: TimeSignature::new(4, 4),
            prev_ending_pitch: None,
            downstream_compensation: false,
            is_pickup: false,
        };
        let src_tab = "2:5_ 1:0_ 6:0+5:2+4:2+3:1+2:0+1:0/2 0";
        let parsed_tab = tab.parse_measure(&tab_ctx, src_tab);
        assert!(
            parsed_tab.diagnostics.is_empty(),
            "guitar-tab diagnostics: {:?}",
            parsed_tab.diagnostics
        );
        assert_eq!(parsed_tab.events.len(), 4);
        match &parsed_tab.events[0].kind {
            tacet_ir::EventKind::Note(n) => {
                assert_eq!(n.pitch.to_midi(), 64);
                assert_eq!(n.fretted, Some(tacet_ir::FretPosition::new(2, 5)));
            }
            other => panic!("expected fretted note 2:5, got {other:?}"),
        }
        match &parsed_tab.events[2].kind {
            tacet_ir::EventKind::Chord(notes) => {
                assert_eq!(notes.len(), 6);
                assert_eq!(notes[0].fretted, Some(tacet_ir::FretPosition::new(6, 0)));
                assert_eq!(notes[5].fretted, Some(tacet_ir::FretPosition::new(1, 0)));
            }
            other => panic!("expected 6-string guitar chord, got {other:?}"),
        }
        let mut tab_doc = ScoreDocument::sample_blank_lead_sheet();
        tab_doc.parts[0].initial_clef = Clef::Tab;
        let tx = tacet_authoring_api::build_measure_patch_transaction(
            tab.capabilities(),
            &tab_doc.parts[0].measures[0],
            0,
            &parsed_tab,
        );
        DocumentHistory::default().apply(&mut tab_doc, tx).unwrap();
        let proj_tab = tab.project_measure(&tab_ctx, &tab_doc.parts[0].measures[0], &tab_doc, 0);
        assert_eq!(
            proj_tab.text, src_tab,
            "guitar-tab must preserve explicit string:fret and '+' chords losslessly"
        );

        // 2. Drum Grid: simultaneous multi-limb hits (`bd+cr_`, `sn+hh_`, `oh_`, 16th tom fills).
        let drum_ctx = DialectContext {
            active_clef: Clef::Percussion,
            active_key: KeySignature::new(0),
            active_time: TimeSignature::new(4, 4),
            prev_ending_pitch: None,
            downstream_compensation: false,
            is_pickup: false,
        };
        let src_drums = "bd+cr_ hh_ sn+hh_ oh_ ht= mt= lt= sn= bd+hh";
        let parsed_drums = drums.parse_measure(&drum_ctx, src_drums);
        assert!(
            parsed_drums.diagnostics.is_empty(),
            "drum-grid diagnostics: {:?}",
            parsed_drums.diagnostics
        );
        assert_eq!(parsed_drums.events.len(), 9);
        assert_eq!(
            parsed_drums.events[0]
                .kind
                .pitches()
                .iter()
                .map(|p| p.to_midi())
                .collect::<Vec<_>>(),
            vec![36, 49]
        );
        assert_eq!(
            parsed_drums.events[2]
                .kind
                .pitches()
                .iter()
                .map(|p| p.to_midi())
                .collect::<Vec<_>>(),
            vec![38, 42]
        );
        let mut drum_doc = ScoreDocument::sample_blank_lead_sheet();
        drum_doc.parts[0].initial_clef = Clef::Percussion;
        let dtx = tacet_authoring_api::build_measure_patch_transaction(
            drums.capabilities(),
            &drum_doc.parts[0].measures[0],
            0,
            &parsed_drums,
        );
        DocumentHistory::default()
            .apply(&mut drum_doc, dtx)
            .unwrap();
        let proj_drums =
            drums.project_measure(&drum_ctx, &drum_doc.parts[0].measures[0], &drum_doc, 0);
        assert_eq!(
            proj_drums.text, src_drums,
            "drum-grid must preserve '+' multi-limb hits and 8th/16th rhythms losslessly"
        );
    }

    #[test]
    fn wasm_guitar_tab_and_drum_grid_v011_vibrato_tap_letring_brush_and_ghost_roundtrip() {
        let tab = WasmDialectPlugin::bundled_guitar_tab().expect("bundled guitar-tab");
        let drums = WasmDialectPlugin::bundled_drum_grid().expect("bundled drum-grid");

        let tab_ctx = DialectContext {
            active_clef: Clef::Tab,
            active_key: KeySignature::new(0),
            active_time: TimeSignature::new(4, 4),
            prev_ending_pitch: None,
            downstream_compensation: false,
            is_pickup: false,
        };
        let src_tab = "1:12v 1:15tr 2:(7) 6:0d+5:2d";
        let parsed_tab = tab.parse_measure(&tab_ctx, src_tab);
        assert!(
            parsed_tab.diagnostics.is_empty(),
            "diagnostics: {:?}",
            parsed_tab.diagnostics
        );
        assert_eq!(parsed_tab.events.len(), 4);
        assert!(matches!(
            &parsed_tab.events[0].kind,
            tacet_ir::EventKind::Note(n) if n.technique.vibrato
        ));
        assert!(matches!(
            &parsed_tab.events[1].kind,
            tacet_ir::EventKind::Note(n) if n.technique.tap && n.technique.let_ring
        ));
        assert!(matches!(
            &parsed_tab.events[2].kind,
            tacet_ir::EventKind::Note(n) if n.technique.ghost_note
        ));
        assert!(matches!(
            &parsed_tab.events[3].kind,
            tacet_ir::EventKind::Chord(ns) if ns[0].technique.brush == Some(tacet_ir::GuitarBrushDirection::Down)
        ));

        let mut tab_doc = ScoreDocument::sample_blank_lead_sheet();
        tab_doc.parts[0].initial_clef = Clef::Tab;
        let tx = tacet_authoring_api::build_measure_patch_transaction(
            tab.capabilities(),
            &tab_doc.parts[0].measures[0],
            0,
            &parsed_tab,
        );
        DocumentHistory::default().apply(&mut tab_doc, tx).unwrap();
        let proj_tab = tab.project_measure(&tab_ctx, &tab_doc.parts[0].measures[0], &tab_doc, 0);
        assert_eq!(proj_tab.text, src_tab);

        let drum_ctx = DialectContext {
            active_clef: Clef::Percussion,
            active_key: KeySignature::new(0),
            active_time: TimeSignature::new(4, 4),
            prev_ending_pitch: None,
            downstream_compensation: false,
            is_pickup: false,
        };
        let src_drums = "bd+hh_ (sn)_ sn+hh_ (sn)+hh_ bd_ hh_ sn_ hh_";
        let parsed_drums = drums.parse_measure(&drum_ctx, src_drums);
        assert!(
            parsed_drums.diagnostics.is_empty(),
            "drum ghost diagnostics: {:?}",
            parsed_drums.diagnostics
        );
        assert!(matches!(
            &parsed_drums.events[1].kind,
            tacet_ir::EventKind::Note(n) if n.technique.ghost_note
        ));
        assert!(matches!(
            &parsed_drums.events[3].kind,
            tacet_ir::EventKind::Chord(ns) if ns[0].technique.ghost_note && !ns[1].technique.ghost_note
        ));
        let mut drum_doc = ScoreDocument::sample_blank_lead_sheet();
        drum_doc.parts[0].initial_clef = Clef::Percussion;
        let dtx = tacet_authoring_api::build_measure_patch_transaction(
            drums.capabilities(),
            &drum_doc.parts[0].measures[0],
            0,
            &parsed_drums,
        );
        DocumentHistory::default()
            .apply(&mut drum_doc, dtx)
            .unwrap();
        let proj_drums =
            drums.project_measure(&drum_ctx, &drum_doc.parts[0].measures[0], &drum_doc, 0);
        assert_eq!(proj_drums.text, src_drums);
    }
}
