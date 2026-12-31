//! Pure-Rust SMuFL music engraving engine, DisplayList, HitMap, and SVG renderer.

pub mod fonts;
pub mod jianpu_layout;
pub mod layout;
pub mod pagination;
pub mod pdf;
pub mod png_render;
pub mod svg;
pub mod types;
pub mod visual_regression;

/// Standard number of staff spaces per SMuFL em.
pub const STAFF_SPACES_PER_EM: f32 = 4.0;

pub use fonts::{
    digit_optical_center_ratio, measure_embedded_text_advance_sp, measure_embedded_text_bbox_sp,
    outline_embedded_text_glyphs, outline_smufl_glyph, smufl_glyph_bbox, smufl_metadata,
    with_smufl_unit_outline, EngravingMetrics, EMBEDDED_TEXT_TTF,
};
pub use jianpu_layout::{
    engrave_dual_score, engrave_jianpu_score, engrave_score_with_options, engrave_score_with_view,
    engrave_staff_tab_score,
};
pub use layout::{
    engrave_score, engrave_score_incremental, engrave_score_with_mm_rests, IncrementalEngraveCache,
};
pub use pagination::{
    paginate_score, paginate_score_with_options, paginate_score_with_view, EngravedPage,
    PageLayoutConfig, PageSize,
};
pub use pdf::{render_to_pdf, render_to_pdf_with_options, render_to_pdf_with_view};
pub use png_render::{
    render_document_to_png_sheet_with_options, render_pages_to_png_with_options, render_to_png,
    render_to_png_sheet, render_to_png_sheet_with_view, PRINT_DPI_DEFAULT,
};
pub use svg::render_to_svg;
pub use types::{
    BeatAnchorSp, ColorRole, DrawPrimitive, EngraveOptions, EngravedScore, EngravedSystem,
    HitTarget, MeasureFrameSp, MusicFontTheme, NotationViewMode, PathCmdSp, PointSp, RectSp,
};
pub use visual_regression::{
    audit_engraved_score, audit_engraved_score_with_measurer, audit_paginated_score,
    audit_paginated_score_with_measurer, audit_typographic_aesthetics, build_visual_torture_score,
    visual_digest, VisualViolation,
};

#[cfg(test)]
mod tests {
    use super::*;
    use smufl::Glyph;
    use tacet_ir::ScoreDocument;

    #[test]
    fn loads_embedded_bravura_and_petaluma_smufl_metadata() {
        let bravura = EngravingMetrics::from_theme(MusicFontTheme::Bravura);
        assert!(bravura.staff_line_thickness > 0.05 && bravura.staff_line_thickness < 0.3);
        assert!(bravura.notehead_black_width > 1.0);
        assert!(bravura.stem_up_se.0 > 0.8);

        let petaluma = EngravingMetrics::from_theme(MusicFontTheme::Petaluma);
        assert!(petaluma.staff_line_thickness > 0.05);
        assert!(petaluma.notehead_black_width > 1.0);
    }

    #[test]
    fn engraves_ode_to_joy_across_responsive_widths() {
        let doc = ScoreDocument::sample_ode_to_joy();
        let wide = engrave_score(&doc, MusicFontTheme::Bravura, 110.0);
        let narrow = engrave_score(&doc, MusicFontTheme::Bravura, 55.0);

        assert!(!wide.systems.is_empty());
        assert!(narrow.systems.len() >= wide.systems.len());
        assert_eq!(wide.systems.last().unwrap().measure_range.end, 8);
        assert_eq!(narrow.systems.last().unwrap().measure_range.end, 8);

        // Ensure lyrics and chords are present as TextLabels.
        let has_chord = wide.systems[0].primitives.iter().any(|p| {
            matches!(p, DrawPrimitive::TextLabel { role: ColorRole::ChordSymbol, text, .. } if text == "C")
        });
        assert!(has_chord);
    }

    #[test]
    fn autumn_leaves_emits_beams_ties_slurs_and_explicit_d_sharp() {
        let doc = ScoreDocument::sample_autumn_leaves_etude();
        let engraved = engrave_score(&doc, MusicFontTheme::Petaluma, 92.0);
        assert_eq!(engraved.font_theme, MusicFontTheme::Petaluma);

        let filled_paths: usize = engraved
            .systems
            .iter()
            .flat_map(|s| &s.primitives)
            .filter(|p| matches!(p, DrawPrimitive::FilledPath { .. }))
            .count();
        assert!(
            filled_paths >= 4,
            "expected beamed groups, tie, and slur paths"
        );

        // Measure 7 has D#4 outside G major key signature -> must draw AccidentalSharp.
        let m6_sys = engraved.system_index_for_measure(6).unwrap();
        let has_sharp_on_note = engraved.systems[m6_sys].primitives.iter().any(|p| {
            matches!(
                p,
                DrawPrimitive::SmuflGlyph {
                    glyph: Glyph::AccidentalSharp,
                    event_id: Some(_),
                    ..
                }
            )
        });
        assert!(has_sharp_on_note);
    }

    #[test]
    fn two_part_minuet_engraves_grand_staff_with_treble_and_bass_clefs() {
        let doc = ScoreDocument::sample_minuet_two_part();
        let engraved = engrave_score(&doc, MusicFontTheme::Bravura, 95.0);
        let sys0 = &engraved.systems[0];

        let has_g_clef = sys0.primitives.iter().any(|p| {
            matches!(
                p,
                DrawPrimitive::SmuflGlyph {
                    glyph: Glyph::GClef,
                    ..
                }
            )
        });
        let has_f_clef = sys0.primitives.iter().any(|p| {
            matches!(
                p,
                DrawPrimitive::SmuflGlyph {
                    glyph: Glyph::FClef,
                    ..
                }
            )
        });
        assert!(has_g_clef && has_f_clef);
        assert!(sys0.height_sp > 18.0);
    }

    #[test]
    fn hit_testing_and_playback_cursor_interpolation_work() {
        let doc = ScoreDocument::sample_ode_to_joy();
        let engraved = engrave_score(&doc, MusicFontTheme::Bravura, 95.0);
        let first_event = doc.parts[0].measures[0].voices[0].events[0];

        let bounds = engraved.systems[0]
            .event_bounds(first_event)
            .expect("first note must have hit region");
        let center = PointSp::new(bounds.x + bounds.w * 0.5, bounds.y + bounds.h * 0.5);
        match engraved.systems[0].hit_test(center) {
            Some(HitTarget::Note { event_id, .. }) => assert_eq!(event_id, first_event),
            other => panic!("expected HitTarget::Note, got {other:?}"),
        }

        let (sys_idx, cursor_rect) = engraved
            .cursor_for_global_quarter_beat(2.5)
            .expect("beat 2.5 should map inside system 0");
        assert_eq!(sys_idx, 0);
        assert!(cursor_rect.x > 0.0 && cursor_rect.h > 4.0);
    }

    #[test]
    fn standalone_svg_renderer_produces_valid_svg() {
        let doc = ScoreDocument::sample_autumn_leaves_etude();
        let engraved = engrave_score(&doc, MusicFontTheme::Bravura, 90.0);
        let svg = render_to_svg(&engraved, 11.0);
        assert!(svg.starts_with("<?xml"));
        assert!(svg.contains("<svg"));
        assert!(svg.contains("Autumn Leaves Etude"));
        assert!(svg.contains("<path"));
        assert!(svg.contains("fill-rule=\"nonzero\""));
        assert!(svg.contains("</svg>"));
    }

    #[test]
    fn paginates_and_exports_multipage_vector_pdf() {
        let doc = ScoreDocument::sample_minuet_two_part();
        let pages = paginate_score(&doc, MusicFontTheme::Bravura, PageLayoutConfig::default());
        assert!(!pages.is_empty());
        assert_eq!(pages[0].page_number, 1);
        assert_eq!(pages[0].total_pages, pages.len());

        let pdf = render_to_pdf(&doc, MusicFontTheme::Bravura, PageLayoutConfig::default());
        assert!(pdf.starts_with(b"%PDF-1.4\n"));
        assert!(pdf.windows(5).any(|w| w == b"%%EOF"));
        assert!(pdf.len() > 2_000, "unexpectedly small PDF: {}", pdf.len());
    }

    #[test]
    fn engraves_alto_clef_tuplets_and_repeat_barlines() {
        use tacet_ir::{tuplet_duration, Clef, DiatonicStep, MeasureRepeat, Pitch, TimedEvent};

        let mut doc = ScoreDocument::sample_blank_lead_sheet();
        doc.parts[0].initial_clef = Clef::Alto;
        doc.parts[0].measures[0].repeat = MeasureRepeat {
            start: true,
            end: true,
            volta: Some(1),
        };
        let first_m = doc.parts[0].measures[0].id;
        doc.parts[0].measures[0].voices[0].events.clear();
        let _ = first_m;
        for step in [DiatonicStep::C, DiatonicStep::D, DiatonicStep::E] {
            doc.push_event(
                0,
                0,
                0,
                TimedEvent {
                    duration: tuplet_duration(8, 0, 3, 2),
                    dots: 0,
                    kind: tacet_ir::EventKind::Note(tacet_ir::NoteData::new(Pitch::new(
                        step, 0, 4,
                    ))),
                    articulations: tacet_ir::ArticulationSet::empty(),
                    ornaments: tacet_ir::OrnamentSet::empty(),
                    grace_notes: Vec::new(),
                    dynamic: None,
                    tie_to_next: false,
                    slur: tacet_ir::SlurRole::None,
                },
            );
        }
        let engraved = engrave_score(&doc, MusicFontTheme::Bravura, 90.0);
        let sys0 = &engraved.systems[0];
        let has_c_clef = sys0.primitives.iter().any(|p| {
            matches!(
                p,
                DrawPrimitive::SmuflGlyph {
                    glyph: Glyph::CClef,
                    ..
                }
            )
        });
        let has_tuplet3 = sys0.primitives.iter().any(|p| {
            matches!(
                p,
                DrawPrimitive::SmuflGlyph {
                    glyph: Glyph::Tuplet3,
                    ..
                }
            )
        });
        let has_repeat_dot = sys0.primitives.iter().any(|p| {
            matches!(
                p,
                DrawPrimitive::SmuflGlyph {
                    glyph: Glyph::RepeatDot,
                    ..
                }
            )
        });
        let has_clef_hit = sys0.hit_regions.iter().any(|(_, t)| {
            matches!(
                t,
                HitTarget::Clef {
                    clef: Clef::Alto,
                    ..
                }
            )
        });
        assert!(has_c_clef && has_tuplet3 && has_repeat_dot && has_clef_hit);
    }

    #[test]
    fn visual_regression_audit_passes_across_all_samples_torture_themes_widths_and_a4_pages() {
        let scores = [
            ("blank", ScoreDocument::sample_blank_lead_sheet()),
            ("autumn", ScoreDocument::sample_autumn_leaves_etude()),
            ("ode", ScoreDocument::sample_ode_to_joy()),
            ("minuet", ScoreDocument::sample_minuet_two_part()),
            ("torture", build_visual_torture_score()),
        ];
        for (name, doc) in &scores {
            for theme in [MusicFontTheme::Bravura, MusicFontTheme::Petaluma] {
                for width_sp in [44.0f32, 58.0, 74.0, 92.0, 112.0] {
                    let engraved = engrave_score(doc, theme, width_sp);
                    let violations = audit_engraved_score(doc, &engraved);
                    assert!(
                        violations.is_empty(),
                        "visual regression failed for {name} ({theme:?} @ {width_sp}sp): {violations:#?}"
                    );
                }
                let pages = paginate_score(doc, theme, PageLayoutConfig::default());
                let page_violations = audit_paginated_score(doc, &pages);
                assert!(
                    page_violations.is_empty(),
                    "paginated A4 visual regression failed for {name} ({theme:?}): {page_violations:#?}"
                );
            }
        }
    }

    #[test]
    fn extracts_smufl_vector_outlines_for_bravura_and_petaluma() {
        let required_glyphs = [
            Glyph::GClef,
            Glyph::FClef,
            Glyph::NoteheadBlack,
            Glyph::NoteheadHalf,
            Glyph::NoteheadWhole,
            Glyph::AccidentalSharp,
            Glyph::AccidentalFlat,
            Glyph::RestQuarter,
            Glyph::Flag8thUp,
            Glyph::TimeSig4,
        ];

        for theme in [MusicFontTheme::Bravura, MusicFontTheme::Petaluma] {
            for glyph in required_glyphs {
                let cmds =
                    outline_smufl_glyph(theme, glyph.codepoint(), PointSp::new(10.0, 6.0), 1.0)
                        .unwrap_or_else(|| panic!("expected outline for {glyph:?} in {theme:?}"));
                assert!(
                    cmds.iter().any(|c| matches!(c, PathCmdSp::MoveTo(_))),
                    "outline for {glyph:?} in {theme:?} must contain MoveTo"
                );
                let close_count = cmds
                    .iter()
                    .filter(|c| matches!(c, PathCmdSp::Close))
                    .count();
                assert!(
                    close_count >= 1,
                    "outline for {glyph:?} in {theme:?} must close at least one contour"
                );
                if matches!(glyph, Glyph::NoteheadHalf | Glyph::NoteheadWhole) {
                    assert!(
                        close_count >= 2,
                        "hollow glyph {glyph:?} in {theme:?} must have outer and inner contours"
                    );
                }
            }
        }
    }

    #[test]
    fn jianpu_and_dual_view_engrave_and_export_svg_pdf_cleanly() {
        let doc = ScoreDocument::sample_ode_to_joy();
        let j_score = engrave_score_with_view(
            &doc,
            MusicFontTheme::Bravura,
            92.0,
            NotationViewMode::Jianpu,
        );
        assert!(!j_score.systems.is_empty());
        assert!(j_score.systems[0].primitives.iter().any(|p| matches!(
            p,
            DrawPrimitive::TextLabel { text, .. } if text == "1 = C"
        )));
        let j_svg = render_to_svg(&j_score, 11.0);
        assert!(j_svg.contains("1 = C"));

        let d_score =
            engrave_score_with_view(&doc, MusicFontTheme::Bravura, 92.0, NotationViewMode::Dual);
        assert_eq!(d_score.systems[0].measure_range.start, 0);
        assert!(
            d_score.systems[0].height_sp > j_score.systems[0].height_sp,
            "Dual view stacks Jianpu underneath staff"
        );
        let d_pdf = render_to_pdf_with_view(
            &doc,
            MusicFontTheme::Bravura,
            PageLayoutConfig::default(),
            NotationViewMode::Dual,
        );
        assert!(d_pdf.starts_with(b"%PDF-1.4"));
    }

    #[test]
    fn cjk_pdf_font_candidates_include_platform_and_env_override() {
        let base = pdf::cjk_font_candidates();
        assert!(
            !base.is_empty(),
            "platform must supply CJK PDF fallback font candidates"
        );
        let override_path = std::env::temp_dir().join("custom-cjk-test.ttc");
        std::env::set_var("TACET_CJK_FONT", &override_path);
        let overridden = pdf::cjk_font_candidates();
        std::env::remove_var("TACET_CJK_FONT");
        assert_eq!(overridden.first(), Some(&override_path));

        let mut doc = ScoreDocument::sample_ode_to_joy();
        doc.meta.title = "月光练习曲".to_owned();
        doc.parts[0].measures[0]
            .lyrics
            .push(tacet_ir::LyricToken::new(0, "春眠不觉晓", false, 1));
        let pdf_bytes = render_to_pdf(&doc, MusicFontTheme::Bravura, PageLayoutConfig::default());
        assert!(pdf_bytes.starts_with(b"%PDF-1.4\n"));
        assert!(pdf_bytes.len() > 2_000);
    }

    #[test]
    fn multimeasure_rests_collapse_and_rehearsal_box_renders_cleanly() {
        use tacet_ir::{
            Clef, DiatonicStep, KeySignature, Pitch, ScoreMetadata, TimeSignature, TimedEvent,
        };

        let mut doc = ScoreDocument::new(ScoreMetadata {
            title: "Part Rest Test".to_owned(),
            composer: String::new(),
            initial_key: KeySignature::new(0),
            initial_time: TimeSignature::new(4, 4),
            initial_tempo_bpm: 112,
        });
        doc.add_part("p1", "Trumpet", Clef::Treble);
        for m in 0..4 {
            doc.alloc_measure(0);
            if m == 0 {
                doc.parts[0].measures[m].rehearsal_mark = Some("B".to_owned());
                doc.push_event(
                    0,
                    m,
                    0,
                    TimedEvent::note(Pitch::new(DiatonicStep::G, 0, 4), 1, 0),
                );
            } else {
                doc.push_event(0, m, 0, TimedEvent::rest(1, 0));
            }
        }
        let eng = engrave_score_with_options(
            &doc,
            MusicFontTheme::Bravura,
            92.0,
            EngraveOptions {
                view_mode: NotationViewMode::Staff,
                collapse_multimeasure_rests: true,
            },
        );
        let has_count_3 = eng.systems[0]
            .primitives
            .iter()
            .any(|p| matches!(p, DrawPrimitive::TextLabel { text, .. } if text == "3"));
        let has_reh_b = eng.systems[0]
            .primitives
            .iter()
            .any(|p| matches!(p, DrawPrimitive::TextLabel { text, .. } if text == "B"));
        assert!(
            has_count_3,
            "expected collapsed 3-bar multi-measure rest label"
        );
        assert!(has_reh_b, "expected boxed rehearsal mark B");
    }

    #[test]
    fn incremental_engraving_matches_full_rebuild_on_128_measure_4_part_score() {
        use std::collections::HashSet;
        use tacet_ir::{
            Clef, DiatonicStep, KeySignature, Pitch, ScoreMetadata, TimeSignature, TimedEvent,
        };

        let mut doc = ScoreDocument::new(ScoreMetadata {
            title: "Symphony Bench".to_owned(),
            composer: String::new(),
            initial_key: KeySignature::new(0),
            initial_time: TimeSignature::new(4, 4),
            initial_tempo_bpm: 120,
        });
        let clefs = [Clef::Treble, Clef::Treble, Clef::Alto, Clef::Bass];
        for (p, &c) in clefs.iter().enumerate() {
            doc.add_part(format!("p{p}"), format!("Part {p}"), c);
            for m in 0..128 {
                doc.alloc_measure(p);
                for b in 0..4 {
                    let step = match (m + b + p) % 7 {
                        0 => DiatonicStep::C,
                        1 => DiatonicStep::D,
                        2 => DiatonicStep::E,
                        3 => DiatonicStep::F,
                        4 => DiatonicStep::G,
                        5 => DiatonicStep::A,
                        _ => DiatonicStep::B,
                    };
                    let oct = if c == Clef::Bass { 3 } else { 4 };
                    doc.push_event(p, m, 0, TimedEvent::note(Pitch::new(step, 0, oct), 4, 0));
                }
            }
        }
        let mut cache = IncrementalEngraveCache::default();
        let initial = engrave_score_incremental(
            &doc,
            MusicFontTheme::Bravura,
            92.0,
            false,
            &HashSet::new(),
            &mut cache,
        );
        let ev0 = doc.parts[0].measures[42].voices[0].events[0];
        if let Some(ev) = doc.events.get_mut(ev0) {
            ev.kind = tacet_ir::EventKind::Note(tacet_ir::NoteData::new(Pitch::new(
                DiatonicStep::A,
                1,
                5,
            )));
        }
        let mut dirty = HashSet::new();
        dirty.insert(42);
        let inc = engrave_score_incremental(
            &doc,
            MusicFontTheme::Bravura,
            92.0,
            false,
            &dirty,
            &mut cache,
        );
        let full = engrave_score(&doc, MusicFontTheme::Bravura, 92.0);
        assert_eq!(inc.systems.len(), full.systems.len());
        assert!(initial.systems.len() >= 16);
        for (si, (isys, fsys)) in inc.systems.iter().zip(&full.systems).enumerate() {
            assert_eq!(
                isys.measure_range, fsys.measure_range,
                "sys {si} range mismatch"
            );
            assert_eq!(
                isys.primitives.len(),
                fsys.primitives.len(),
                "sys {si} primitive count mismatch"
            );
            assert!(
                (isys.height_sp - fsys.height_sp).abs() < 1e-4,
                "sys {si} height mismatch"
            );
        }
    }

    #[test]
    fn visual_digest_is_deterministic_across_views_and_extracted_parts() {
        let ode = ScoreDocument::sample_ode_to_joy();
        let minuet = ScoreDocument::sample_minuet_two_part();
        let torture = build_visual_torture_score();

        for doc in [&ode, &minuet, &torture] {
            for mode in [
                NotationViewMode::Staff,
                NotationViewMode::Jianpu,
                NotationViewMode::Dual,
            ] {
                let a = engrave_score_with_view(doc, MusicFontTheme::Bravura, 92.0, mode);
                let b = engrave_score_with_view(doc, MusicFontTheme::Bravura, 92.0, mode);
                assert_eq!(visual_digest(&a), visual_digest(&b));
                if mode == NotationViewMode::Staff {
                    assert!(audit_engraved_score(doc, &a).is_empty());
                }
            }
        }
        let extracted = minuet.extract_part(1).expect("extract bass part");
        let p_a = engrave_score_with_options(
            &extracted,
            MusicFontTheme::Bravura,
            92.0,
            EngraveOptions {
                view_mode: NotationViewMode::Staff,
                collapse_multimeasure_rests: true,
            },
        );
        let p_b = engrave_score_with_options(
            &extracted,
            MusicFontTheme::Bravura,
            92.0,
            EngraveOptions {
                view_mode: NotationViewMode::Staff,
                collapse_multimeasure_rests: true,
            },
        );
        assert_eq!(visual_digest(&p_a), visual_digest(&p_b));
        assert!(audit_engraved_score(&extracted, &p_a).is_empty());
    }

    #[test]
    fn incremental_engrave_self_validates_empty_dirty_set_and_structural_changes() {
        use std::collections::HashSet;
        use tacet_ir::{
            Clef, DiatonicStep, DocumentHistory, EditOrigin, KeySignature, MeasureAttributes,
            Pitch, ScoreOp, ScoreSpanner, ScoreTransaction, SpannerKind,
        };

        let mut doc = ScoreDocument::sample_autumn_leaves_etude();
        let mut cache = IncrementalEngraveCache::default();
        let empty = HashSet::new();

        let baseline = engrave_score_incremental(
            &doc,
            MusicFontTheme::Bravura,
            92.0,
            false,
            &empty,
            &mut cache,
        );
        let baseline_digest = visual_digest(&baseline);
        let mut history = DocumentHistory::default();

        // 1. Mutate a note pitch and call incremental engrave with an EMPTY dirty set:
        //    must STILL re-engrave the changed system and match a fresh full engrave!
        let m0_id = doc.parts[0].measures[0].id;
        let ev1 = doc.parts[0].measures[0].voices[0].events[1];
        history
            .apply(
                &mut doc,
                ScoreTransaction::new(
                    "Mutate M1 pitch",
                    EditOrigin::CanvasInteraction,
                    vec![ScoreOp::MutatePitch {
                        measure: m0_id,
                        event: ev1,
                        note_idx: 0,
                        new_pitch: Pitch::new(DiatonicStep::B, 0, 4),
                    }],
                ),
            )
            .unwrap();

        let inc_after_note = engrave_score_incremental(
            &doc,
            MusicFontTheme::Bravura,
            92.0,
            false,
            &empty,
            &mut cache,
        );
        let full_after_note = engrave_score(&doc, MusicFontTheme::Bravura, 92.0);
        assert_ne!(visual_digest(&inc_after_note), baseline_digest);
        assert_eq!(
            visual_digest(&inc_after_note),
            visual_digest(&full_after_note)
        );

        // 2. Structural change: SetMetadata (initial key signature) cascades to all systems.
        let mut next_meta = doc.meta.clone();
        next_meta.initial_key = KeySignature::new(-3);
        history
            .apply(
                &mut doc,
                ScoreTransaction::new(
                    "Change key",
                    EditOrigin::CanvasInteraction,
                    vec![ScoreOp::SetMetadata(next_meta)],
                ),
            )
            .unwrap();
        let inc_after_key = engrave_score_incremental(
            &doc,
            MusicFontTheme::Bravura,
            92.0,
            false,
            &empty,
            &mut cache,
        );
        let full_after_key = engrave_score(&doc, MusicFontTheme::Bravura, 92.0);
        assert_eq!(
            visual_digest(&inc_after_key),
            visual_digest(&full_after_key)
        );

        // 3. Structural change: mid-score clef attribute change + spanner addition.
        let m2_id = doc.parts[0].measures[2].id;
        let m4_id = doc.parts[0].measures[4].id;
        history
            .apply(
                &mut doc,
                ScoreTransaction::new(
                    "Mid-score clef & hairpin",
                    EditOrigin::CanvasInteraction,
                    vec![
                        ScoreOp::SetMeasureAttributes {
                            measure: m2_id,
                            attributes: Some(MeasureAttributes {
                                clef: Some(Clef::Bass),
                                ..Default::default()
                            }),
                        },
                        ScoreOp::AddSpanner(ScoreSpanner {
                            id: 0,
                            kind: SpannerKind::HairpinCrescendo,
                            part_idx: 0,
                            start_measure: m2_id,
                            start_beat: num_rational::Ratio::new(0, 1),
                            end_measure: m4_id,
                            end_beat: num_rational::Ratio::new(1, 1),
                            written_ottava: false,
                        }),
                    ],
                ),
            )
            .unwrap();
        let inc_after_struct = engrave_score_incremental(
            &doc,
            MusicFontTheme::Bravura,
            92.0,
            false,
            &empty,
            &mut cache,
        );
        let full_after_struct = engrave_score(&doc, MusicFontTheme::Bravura, 92.0);
        assert_eq!(
            visual_digest(&inc_after_struct),
            visual_digest(&full_after_struct)
        );

        // 4. Undo all the way back to baseline must match exact original visual_digest.
        history.undo(&mut doc).unwrap();
        history.undo(&mut doc).unwrap();
        history.undo(&mut doc).unwrap();
        let inc_restored = engrave_score_incremental(
            &doc,
            MusicFontTheme::Bravura,
            92.0,
            false,
            &empty,
            &mut cache,
        );
        assert_eq!(visual_digest(&inc_restored), baseline_digest);
    }

    #[test]
    fn underfilled_non_pickup_measure_keeps_beat_one_stable_and_passes_audit() {
        use tacet_ir::{
            DiatonicStep, DocumentHistory, EditOrigin, EventKind, NoteData, Pitch, ScoreOp,
            ScoreTransaction, VoiceEventSpec,
        };
        let mut doc = ScoreDocument::sample_blank_lead_sheet();
        let m0 = doc.parts[0].measures[0].id;
        let mut hist = DocumentHistory::default();

        // Fill only beat 1 of M1 (1/4 of 4/4), then fill all 4 beats, and assert M1 width stays stable.
        hist.apply(
            &mut doc,
            ScoreTransaction::new(
                "Beat 1",
                EditOrigin::DialectBuffer,
                vec![ScoreOp::PatchMeasureVoice {
                    measure: m0,
                    voice_idx: 0,
                    specs: vec![VoiceEventSpec::simple(
                        None,
                        tacet_ir::quarter(),
                        0,
                        EventKind::Note(NoteData::new(Pitch::new(DiatonicStep::C, 0, 4))),
                    )],
                }],
            ),
        )
        .unwrap();
        let eng_1beat = engrave_score(&doc, MusicFontTheme::Bravura, 92.0);
        assert!(audit_engraved_score(&doc, &eng_1beat).is_empty());
        let w_1beat = eng_1beat.systems[0]
            .measure_frame(0, 0)
            .unwrap()
            .bounds_sp
            .w;

        hist.apply(
            &mut doc,
            ScoreTransaction::new(
                "4 beats",
                EditOrigin::DialectBuffer,
                vec![ScoreOp::PatchMeasureVoice {
                    measure: m0,
                    voice_idx: 0,
                    specs: [
                        DiatonicStep::C,
                        DiatonicStep::D,
                        DiatonicStep::E,
                        DiatonicStep::F,
                    ]
                    .into_iter()
                    .map(|step| {
                        VoiceEventSpec::simple(
                            None,
                            tacet_ir::quarter(),
                            0,
                            EventKind::Note(NoteData::new(Pitch::new(step, 0, 4))),
                        )
                    })
                    .collect(),
                }],
            ),
        )
        .unwrap();
        let eng_4beat = engrave_score(&doc, MusicFontTheme::Bravura, 92.0);
        assert!(audit_engraved_score(&doc, &eng_4beat).is_empty());
        let w_4beat = eng_4beat.systems[0]
            .measure_frame(0, 0)
            .unwrap()
            .bounds_sp
            .w;
        assert!(
            (w_1beat - w_4beat).abs() < 0.01,
            "1-beat underfilled bar width ({w_1beat}) should stay aligned with 4-beat bar ({w_4beat})"
        );
    }

    #[test]
    fn split_half_bar_pedals_and_ritardando_spanner_engrave_without_collisions() {
        use tacet_ir::{
            Clef, DiatonicStep, KeySignature, Pitch, ScoreMetadata, SpannerKind, TimeSignature,
            TimedEvent,
        };

        let mut doc = ScoreDocument::new(ScoreMetadata {
            title: "Split Pedal & Rit".to_owned(),
            composer: String::new(),
            initial_key: KeySignature::new(0),
            initial_time: TimeSignature::new(4, 4),
            initial_tempo_bpm: 148,
        });
        doc.add_part("rh", "Right Hand", Clef::Treble);
        doc.add_part("lh", "Left Hand", Clef::Bass);
        let rh_m0 = doc.alloc_measure(0);
        let rh_m1 = doc.alloc_measure(0);
        let lh_m0 = doc.alloc_measure(1);
        let lh_m1 = doc.alloc_measure(1);

        for m in 0..2 {
            for _ in 0..4 {
                doc.push_event(
                    0,
                    m,
                    0,
                    TimedEvent::note(Pitch::new(DiatonicStep::E, 0, 5), 4, 0),
                );
                doc.push_event(
                    1,
                    m,
                    0,
                    TimedEvent::note(Pitch::new(DiatonicStep::C, 0, 3), 4, 0),
                );
            }
        }
        // Bar 0: non-note beat 5/16 release + beat 1/2 re-pedal.
        doc.add_spanner(
            SpannerKind::Pedal,
            1,
            lh_m0,
            num_rational::Ratio::new(0, 1),
            lh_m0,
            num_rational::Ratio::new(5, 16),
            false,
        );
        doc.add_spanner(
            SpannerKind::Pedal,
            1,
            lh_m0,
            num_rational::Ratio::new(1, 2),
            lh_m0,
            num_rational::Ratio::new(7, 8),
            false,
        );
        // Bar 1: exact back-to-back [0/1..1/2] + [1/2..1/1] pedals + Ritardando on RH.
        doc.add_spanner(
            SpannerKind::Pedal,
            1,
            lh_m1,
            num_rational::Ratio::new(0, 1),
            lh_m1,
            num_rational::Ratio::new(1, 2),
            false,
        );
        doc.add_spanner(
            SpannerKind::Pedal,
            1,
            lh_m1,
            num_rational::Ratio::new(1, 2),
            lh_m1,
            num_rational::Ratio::new(1, 1),
            false,
        );
        doc.add_spanner(
            SpannerKind::Ritardando,
            0,
            rh_m0,
            num_rational::Ratio::new(0, 1),
            rh_m1,
            num_rational::Ratio::new(1, 1),
            false,
        );

        let eng = engrave_score(&doc, MusicFontTheme::Bravura, 56.0);
        let violations = audit_engraved_score(&doc, &eng);
        assert!(
            violations.is_empty(),
            "expected zero engraving violations on narrow split-pedal + rit. score, got: {violations:?}"
        );
        let has_rit = eng.systems.iter().any(|s| {
            s.primitives
                .iter()
                .any(|p| matches!(p, DrawPrimitive::TextLabel { text, .. } if text == "rit."))
        });
        assert!(
            has_rit,
            "expected engraved 'rit.' label in tempo spanner lane"
        );
    }

    #[test]
    fn jianpu_and_dual_engraving_multi_part_beaming_ties_rests_and_zero_collisions() {
        use tacet_ir::{
            ArticulationSet, Clef, DiatonicStep, DynamicMark, EventKind, KeySignature, NoteData,
            OrnamentSet, Pitch, ScoreMetadata, SlurRole, SpannerKind, TimeSignature, TimedEvent,
        };

        // Build a rich polyphonic 2-hand piano stress score specifically exercising Jianpu features:
        // multi-part, 2 voices in RH, dotted-8th + 16th beamed groups, cross-barline ties,
        // whole & half rests (expanded to 4 / 2 '0's), 4-note 2-octave chords & low 3-octave bass,
        // grace notes, articulations, fermata, arpeggio, dynamics, hairpins, and sustain pedals.
        let mut piano = ScoreDocument::new(ScoreMetadata {
            title: "Jianpu Polyphonic Piano Audit".to_owned(),
            composer: "Tacet QA".to_owned(),
            initial_key: KeySignature::new(2), // D major (1 = D)
            initial_time: TimeSignature::new(4, 4),
            initial_tempo_bpm: 96,
        });
        piano.add_part("rh", "Right Hand", Clef::Treble);
        piano.add_part("lh", "Left Hand", Clef::Bass);
        let rh_m0 = piano.alloc_measure(0);
        let rh_m1 = piano.alloc_measure(0);
        let rh_m2 = piano.alloc_measure(0);
        let lh_m0 = piano.alloc_measure(1);
        let lh_m1 = piano.alloc_measure(1);
        let lh_m2 = piano.alloc_measure(1);

        // Bar 1 RH Voice 0: dotted-8th + 16th + quarter chord (4 notes, 2 octaves) + half tied across barline.
        let mut grace_ev = TimedEvent::note(Pitch::new(DiatonicStep::F, 1, 5), 8, 1);
        grace_ev.grace_notes = vec![tacet_ir::GraceNote::acciaccatura(Pitch::new(
            DiatonicStep::E,
            0,
            5,
        ))];
        grace_ev.dynamic = Some(DynamicMark::MF);
        grace_ev.slur = SlurRole::Start;
        piano.push_event(0, 0, 0, grace_ev);

        let mut e16 = TimedEvent::note(Pitch::new(DiatonicStep::G, 0, 5), 16, 0);
        e16.slur = SlurRole::End;
        piano.push_event(0, 0, 0, e16);

        let mut chord4 = TimedEvent::rest(4, 0);
        chord4.kind = EventKind::Chord(
            [
                Pitch::new(DiatonicStep::F, 1, 5),
                Pitch::new(DiatonicStep::B, 0, 5),
                Pitch::new(DiatonicStep::D, 0, 6),
                Pitch::new(DiatonicStep::F, 1, 6),
            ]
            .into_iter()
            .map(NoteData::new)
            .collect(),
        );
        chord4.ornaments = OrnamentSet::ARPEGGIO;
        chord4.articulations = ArticulationSet::ACCENT;
        piano.push_event(0, 0, 0, chord4);

        let mut tied_half = TimedEvent::note(Pitch::new(DiatonicStep::A, 0, 5), 2, 0);
        tied_half.tie_to_next = true;
        piano.push_event(0, 0, 0, tied_half);

        // Bar 1 RH Voice 1 (secondary voice): half note + half rest.
        piano.parts[0].measures[0]
            .voices
            .push(tacet_ir::Voice::default());
        piano.push_event(
            0,
            0,
            1,
            TimedEvent::note(Pitch::new(DiatonicStep::D, 0, 4), 2, 0),
        );
        piano.push_event(0, 0, 1, TimedEvent::rest(2, 0));

        // Bar 1 LH: deep 3-octave bass chord + whole-bar sustain.
        let mut bass_chord = TimedEvent::rest(1, 0);
        bass_chord.kind = EventKind::Chord(
            [
                Pitch::new(DiatonicStep::G, 0, 1),
                Pitch::new(DiatonicStep::D, 0, 2),
                Pitch::new(DiatonicStep::G, 0, 2),
            ]
            .into_iter()
            .map(NoteData::new)
            .collect(),
        );
        bass_chord.articulations = ArticulationSet::TENUTO;
        piano.push_event(1, 0, 0, bass_chord);

        // Bar 2 RH: tied arrival quarter + quarter staccato + half rest.
        let mut arrival = TimedEvent::note(Pitch::new(DiatonicStep::A, 0, 5), 4, 0);
        arrival.articulations = ArticulationSet::STACCATO;
        piano.push_event(0, 1, 0, arrival);
        let mut fermata_q = TimedEvent::note(Pitch::new(DiatonicStep::B, 0, 4), 4, 0);
        fermata_q.articulations = ArticulationSet::FERMATA;
        fermata_q.ornaments = OrnamentSet::TRILL;
        piano.push_event(0, 1, 0, fermata_q);
        piano.push_event(0, 1, 0, TimedEvent::rest(2, 0));

        // Bar 2 LH: whole rest (must expand to four '0' rests in 4/4).
        piano.push_event(1, 1, 0, TimedEvent::rest(1, 0));

        // Bar 3 RH & LH: whole note (must emit 3 sustain dashes) & 4 quarters.
        piano.push_event(
            0,
            2,
            0,
            TimedEvent::note(Pitch::new(DiatonicStep::D, 0, 5), 1, 0),
        );
        for step in [
            DiatonicStep::D,
            DiatonicStep::A,
            DiatonicStep::F,
            DiatonicStep::D,
        ] {
            let alter = if step == DiatonicStep::F { 1 } else { 0 };
            piano.push_event(
                1,
                2,
                0,
                TimedEvent {
                    duration: tacet_ir::quarter(),
                    dots: 0,
                    kind: EventKind::Note(NoteData::new(Pitch::new(step, alter, 3))),
                    articulations: ArticulationSet::empty(),
                    ornaments: OrnamentSet::empty(),
                    grace_notes: Vec::new(),
                    dynamic: None,
                    tie_to_next: false,
                    slur: SlurRole::None,
                },
            );
        }
        piano.add_spanner(
            SpannerKind::HairpinCrescendo,
            0,
            rh_m0,
            num_rational::Ratio::new(0, 1),
            rh_m1,
            num_rational::Ratio::new(1, 2),
            false,
        );
        piano.add_spanner(
            SpannerKind::Pedal,
            1,
            lh_m0,
            num_rational::Ratio::new(0, 1),
            lh_m2,
            num_rational::Ratio::new(1, 1),
            false,
        );
        let _ = (rh_m2, lh_m1);

        // 1. Structural assertions on Jianpu rendering of the polyphonic piano score.
        let j_piano = engrave_score_with_view(
            &piano,
            MusicFontTheme::Bravura,
            88.0,
            NotationViewMode::Jianpu,
        );
        let part0_note_hits = j_piano
            .systems
            .iter()
            .flat_map(|s| &s.hit_regions)
            .filter(|(_, t)| matches!(t, HitTarget::Note { part_idx: 0, .. }))
            .count();
        let part1_note_hits = j_piano
            .systems
            .iter()
            .flat_map(|s| &s.hit_regions)
            .filter(|(_, t)| matches!(t, HitTarget::Note { part_idx: 1, .. }))
            .count();
        let voice1_note_hits = j_piano
            .systems
            .iter()
            .flat_map(|s| &s.hit_regions)
            .filter(|(_, t)| {
                matches!(
                    t,
                    HitTarget::Note {
                        part_idx: 0,
                        voice_idx: 1,
                        ..
                    }
                )
            })
            .count();
        assert!(part0_note_hits >= 5, "expected RH note hits in Jianpu");
        assert!(part1_note_hits >= 5, "expected LH note hits in Jianpu");
        assert!(
            voice1_note_hits >= 1,
            "expected secondary voice (part 0, voice 1) hit region in Jianpu"
        );

        let zero_rest_labels = j_piano
            .systems
            .iter()
            .flat_map(|s| &s.primitives)
            .filter(|p| matches!(p, DrawPrimitive::TextLabel { text, .. } if text == "0"))
            .count();
        // M1 V1 half rest (2) + M2 RH half rest (2) + M2 LH whole rest (4) = 8 '0' rest glyphs.
        assert!(
            zero_rest_labels >= 8,
            "expected beat-expanded '0' rest glyphs (>=8), got {zero_rest_labels}"
        );

        let sustain_dashes = j_piano
            .systems
            .iter()
            .flat_map(|s| &s.primitives)
            .filter(|p| {
                matches!(
                    p,
                    DrawPrimitive::Rect {
                        rect_sp,
                        role: ColorRole::Ink,
                        ..
                    } if (rect_sp.h - 0.10).abs() < 0.015 && (0.23..=0.65).contains(&rect_sp.w)
                )
            })
            .count();
        // M1 RH half (1) + M1 V1 half (1) + M1 LH whole (3) + M3 RH whole (3) = 8 dashes.
        assert!(
            sustain_dashes >= 8,
            "expected beat-aligned sustain dashes (>=8), got {sustain_dashes}"
        );

        let filled_paths = j_piano
            .systems
            .iter()
            .flat_map(|s| &s.primitives)
            .filter(|p| matches!(p, DrawPrimitive::FilledPath { .. }))
            .count();
        assert!(
            filled_paths >= 6,
            "expected circular octave/aug dots, brace, ties, and slurs as FilledPath, got {filled_paths}"
        );

        // 2. Dual view alignment check: Part 0 & Part 1 Jianpu note hits must align with staff noteheads.
        let d_piano = engrave_score_with_view(
            &piano,
            MusicFontTheme::Bravura,
            88.0,
            NotationViewMode::Dual,
        );
        for part_idx in [0usize, 1usize] {
            let first_ev = piano.parts[part_idx].measures[0].voices[0].events[0];
            let hits: Vec<RectSp> = d_piano.systems[0]
                .hit_regions
                .iter()
                .filter_map(|(r, t)| match t {
                    HitTarget::Note {
                        event_id,
                        part_idx: p,
                        ..
                    } if *event_id == first_ev && *p == part_idx => Some(*r),
                    _ => None,
                })
                .collect();
            assert!(
                hits.len() >= 2,
                "expected both staff and aligned Jianpu hit regions for part {part_idx} event {first_ev:?}, got {}",
                hits.len()
            );
            let staff_cx = hits[0].x + hits[0].w * 0.5;
            let jianpu_cx = hits[1].x + hits[1].w * 0.5;
            assert!(
                (staff_cx - jianpu_cx).abs() <= 1.2,
                "Dual view part {part_idx} Jianpu X ({jianpu_cx:.2}) drifted from staff notehead X ({staff_cx:.2})"
            );
            assert!(
                hits[1].y > hits[0].y,
                "Dual view part {part_idx} Jianpu row ({:.2}) must sit below staff notehead ({:.2})",
                hits[1].y,
                hits[0].y
            );
        }

        // 3. Strict 2D zero-collision visual regression audit across all scores, widths, and A4 pages.
        let scores = [
            ("blank", ScoreDocument::sample_blank_lead_sheet()),
            ("autumn", ScoreDocument::sample_autumn_leaves_etude()),
            ("ode", ScoreDocument::sample_ode_to_joy()),
            ("minuet", ScoreDocument::sample_minuet_two_part()),
            ("torture", build_visual_torture_score()),
            ("poly_piano", piano),
        ];
        for (name, doc) in &scores {
            for mode in [NotationViewMode::Jianpu, NotationViewMode::Dual] {
                for width_sp in [48.0f32, 74.0, 100.0] {
                    let engraved =
                        engrave_score_with_view(doc, MusicFontTheme::Bravura, width_sp, mode);
                    let violations = audit_engraved_score(doc, &engraved);
                    assert!(
                        violations.is_empty(),
                        "{mode:?} visual regression failed for {name} @ {width_sp}sp:\n{violations:#?}"
                    );
                    let ttf_violations = audit_engraved_score_with_measurer(
                        doc,
                        &engraved,
                        measure_embedded_text_bbox_sp,
                    );
                    assert!(
                        ttf_violations.is_empty(),
                        "{mode:?} embedded-TTF glyph bbox audit failed for {name} @ {width_sp}sp:\n{ttf_violations:#?}"
                    );
                    let aesthetic_violations = audit_typographic_aesthetics(doc, &engraved);
                    assert!(
                        aesthetic_violations.is_empty(),
                        "{mode:?} typographic aesthetics lint failed for {name} @ {width_sp}sp:\n{aesthetic_violations:#?}"
                    );
                }
                let pages = paginate_score_with_view(
                    doc,
                    MusicFontTheme::Bravura,
                    PageLayoutConfig::default(),
                    mode,
                );
                let page_violations = audit_paginated_score(doc, &pages);
                assert!(
                    page_violations.is_empty(),
                    "{mode:?} paginated A4 regression failed for {name}:\n{page_violations:#?}"
                );
                let page_ttf_violations =
                    audit_paginated_score_with_measurer(doc, &pages, measure_embedded_text_bbox_sp);
                assert!(
                    page_ttf_violations.is_empty(),
                    "{mode:?} paginated A4 embedded-TTF audit failed for {name}:\n{page_ttf_violations:#?}"
                );
            }
        }
    }

    #[test]
    fn jianpu_semantic_oracle_all_keys_beaming_compound_meters_and_transposing_parts() {
        use tacet_ir::{
            Clef, DiatonicStep, EventKind, KeySignature, NoteData, Pitch, ScoreMetadata,
            TimeSignature, TimedEvent,
        };

        let count_underlines = |eng: &EngravedScore| -> Vec<RectSp> {
            eng.systems
                .iter()
                .flat_map(|s| &s.primitives)
                .filter_map(|p| match p {
                    DrawPrimitive::Rect {
                        rect_sp,
                        role: ColorRole::Ink,
                        ..
                    } if (rect_sp.h - 0.085).abs() < 0.002 && rect_sp.w > 0.1 => Some(*rect_sp),
                    _ => None,
                })
                .collect()
        };
        let count_dashes = |eng: &EngravedScore| -> usize {
            eng.systems
                .iter()
                .flat_map(|s| &s.primitives)
                .filter(|p| {
                    matches!(
                        p,
                        DrawPrimitive::Rect {
                            rect_sp,
                            role: ColorRole::Ink,
                            ..
                        } if (rect_sp.h - 0.10).abs() < 0.012 && (0.23..=0.65).contains(&rect_sp.w)
                    )
                })
                .count()
        };
        let count_zeros = |eng: &EngravedScore| -> usize {
            eng.systems
                .iter()
                .flat_map(|s| &s.primitives)
                .filter(|p| matches!(p, DrawPrimitive::TextLabel { text, .. } if text == "0"))
                .count()
        };
        let count_dots = |eng: &EngravedScore| -> usize {
            eng.systems
                .iter()
                .flat_map(|s| &s.primitives)
                .filter(|p| matches!(p, DrawPrimitive::FilledPath { commands, .. } if commands.len() == 6))
                .count()
        };

        // 1. All 15 Key Signatures (-7..=+7): exact `1 = X` preamble, degree numerals, & octave dot counts.
        let expected_keys = [
            (-7, "1 = bC"),
            (-6, "1 = bG"),
            (-5, "1 = bD"),
            (-4, "1 = bA"),
            (-3, "1 = bE"),
            (-2, "1 = bB"),
            (-1, "1 = F"),
            (0, "1 = C"),
            (1, "1 = G"),
            (2, "1 = D"),
            (3, "1 = A"),
            (4, "1 = E"),
            (5, "1 = B"),
            (6, "1 = #F"),
            (7, "1 = #C"),
        ];
        for (fifths, expected_hdr) in expected_keys {
            let key = KeySignature::new(fifths);
            let mut doc = ScoreDocument::new(ScoreMetadata {
                title: format!("Key {fifths}"),
                composer: String::new(),
                initial_key: key,
                initial_time: TimeSignature::new(4, 4),
                initial_tempo_bpm: 100,
            });
            doc.add_part("p1", "Lead", Clef::Treble);
            doc.alloc_measure(0);
            // Beat 1: degree 1 (+2 oct -> 2 upper dots), Beat 2: #4 (0 oct), Beat 3: b7 (-2 oct -> 2 lower dots), Beat 4: degree 5.
            doc.push_event(
                0,
                0,
                0,
                TimedEvent::note(key.pitch_from_movable_do(1, 2, 0), 4, 0),
            );
            doc.push_event(
                0,
                0,
                0,
                TimedEvent::note(key.pitch_from_movable_do(4, 0, 1), 4, 0),
            );
            doc.push_event(
                0,
                0,
                0,
                TimedEvent::note(key.pitch_from_movable_do(7, -2, -1), 4, 0),
            );
            doc.push_event(
                0,
                0,
                0,
                TimedEvent::note(key.pitch_from_movable_do(5, 0, 0), 4, 0),
            );
            let eng = engrave_score_with_view(
                &doc,
                MusicFontTheme::Bravura,
                84.0,
                NotationViewMode::Jianpu,
            );
            assert!(
                audit_engraved_score(&doc, &eng).is_empty(),
                "collision in key {fifths}"
            );
            let labels: Vec<&str> = eng.systems[0]
                .primitives
                .iter()
                .filter_map(|p| match p {
                    DrawPrimitive::TextLabel { text, .. } => Some(text.as_str()),
                    _ => None,
                })
                .collect();
            assert!(
                labels.contains(&expected_hdr),
                "expected '{expected_hdr}' for fifths={fifths}, got {labels:?}"
            );
            for expected_tok in ["1", "#4", "b7", "5"] {
                assert!(
                    labels.contains(&expected_tok),
                    "expected numeral '{expected_tok}' in key {fifths}, got {labels:?}"
                );
            }
            // Exactly 4 octave dots total (2 above '1' + 2 below 'b7').
            assert_eq!(
                count_dots(&eng),
                4,
                "expected 4 circular octave dots in key {fifths}"
            );
        }

        // 2. Beaming underline boundaries across 4/4, syncopation, dotted-8th+16th, 3/8, and 6/8.
        let make_single = |num: u8, den: u8, events: Vec<TimedEvent>| -> ScoreDocument {
            let mut d = ScoreDocument::new(ScoreMetadata {
                title: format!("Meter {num}/{den}"),
                composer: String::new(),
                initial_key: KeySignature::new(0),
                initial_time: TimeSignature::new(num, den),
                initial_tempo_bpm: 100,
            });
            d.add_part("p1", "Lead", Clef::Treble);
            d.alloc_measure(0);
            for ev in events {
                d.push_event(0, 0, 0, ev);
            }
            d
        };

        // 2a. 4/4 with 8 eighth notes -> 4 beat-grouped underlines (NOT 1 bar-wide line).
        let d_44_8ths = make_single(
            4,
            4,
            (0..8)
                .map(|_| TimedEvent::note(Pitch::new(DiatonicStep::C, 0, 4), 8, 0))
                .collect(),
        );
        let e_44_8ths = engrave_score_with_view(
            &d_44_8ths,
            MusicFontTheme::Bravura,
            88.0,
            NotationViewMode::Jianpu,
        );
        assert_eq!(
            count_underlines(&e_44_8ths).len(),
            4,
            "4/4 8 eighths must emit 4 beat-grouped underlines"
        );
        assert!(audit_engraved_score(&d_44_8ths, &e_44_8ths).is_empty());

        // 2b. 4/4 syncopation (8 + 4 + 8 + 2) -> 2 separate single-note underlines.
        let d_sync = make_single(
            4,
            4,
            vec![
                TimedEvent::note(Pitch::new(DiatonicStep::C, 0, 4), 8, 0),
                TimedEvent::note(Pitch::new(DiatonicStep::D, 0, 4), 4, 0),
                TimedEvent::note(Pitch::new(DiatonicStep::E, 0, 4), 8, 0),
                TimedEvent::note(Pitch::new(DiatonicStep::G, 0, 4), 2, 0),
            ],
        );
        let e_sync = engrave_score_with_view(
            &d_sync,
            MusicFontTheme::Bravura,
            88.0,
            NotationViewMode::Jianpu,
        );
        assert_eq!(
            count_underlines(&e_sync).len(),
            2,
            "syncopation 8+4+8 must emit 2 separate underlines"
        );

        // 2c. 4/4 dotted-8th + 16th -> 2 underlines (level-1 wider than level-2).
        let d_dot16 = make_single(
            4,
            4,
            vec![
                TimedEvent::note(Pitch::new(DiatonicStep::C, 0, 4), 8, 1),
                TimedEvent::note(Pitch::new(DiatonicStep::D, 0, 4), 16, 0),
                TimedEvent::note(Pitch::new(DiatonicStep::E, 0, 4), 2, 1),
            ],
        );
        let e_dot16 = engrave_score_with_view(
            &d_dot16,
            MusicFontTheme::Bravura,
            88.0,
            NotationViewMode::Jianpu,
        );
        let ul_dot16 = count_underlines(&e_dot16);
        assert_eq!(
            ul_dot16.len(),
            2,
            "8.+16 must emit 1st-level + 2nd-level underlines"
        );
        assert!(
            ul_dot16[0].w > ul_dot16[1].w * 1.4,
            "1st-level beam ({:.2}) must span wider than 2nd-level stub ({:.2})",
            ul_dot16[0].w,
            ul_dot16[1].w
        );

        // 2d. 3/8 with 3 eighth notes -> 1 continuous underline; 6/8 with 6 eighth notes -> 2 groups of 3!
        let d_38 = make_single(
            3,
            8,
            (0..3)
                .map(|_| TimedEvent::note(Pitch::new(DiatonicStep::G, 0, 4), 8, 0))
                .collect(),
        );
        let e_38 = engrave_score_with_view(
            &d_38,
            MusicFontTheme::Bravura,
            84.0,
            NotationViewMode::Jianpu,
        );
        assert_eq!(
            count_underlines(&e_38).len(),
            1,
            "3/8 3 eighths must beam into 1 continuous underline"
        );
        let d_68 = make_single(
            6,
            8,
            (0..6)
                .map(|_| TimedEvent::note(Pitch::new(DiatonicStep::G, 0, 4), 8, 0))
                .collect(),
        );
        let e_68 = engrave_score_with_view(
            &d_68,
            MusicFontTheme::Bravura,
            84.0,
            NotationViewMode::Jianpu,
        );
        assert_eq!(
            count_underlines(&e_68).len(),
            2,
            "6/8 6 eighths must beam into 2 compound 3-eighth underlines"
        );

        // 3. Compound & alla-breve sustain dashes and multi-beat rest expansion (3/2, 3/8, 6/8, 12/8).
        let mut d_32_note = make_single(3, 2, vec![]);
        d_32_note.push_event(
            0,
            0,
            0,
            TimedEvent {
                duration: num_rational::Ratio::new(3, 2),
                dots: 1,
                kind: EventKind::Note(NoteData::new(Pitch::new(DiatonicStep::G, 0, 4))),
                ..TimedEvent::rest(1, 0)
            },
        );
        let e_32_note = engrave_score_with_view(
            &d_32_note,
            MusicFontTheme::Bravura,
            88.0,
            NotationViewMode::Jianpu,
        );
        assert_eq!(
            count_dashes(&e_32_note),
            5,
            "3/2 full-bar note must emit 5 sustain dashes (6 quarter beats)"
        );

        let mut d_32_rest = make_single(3, 2, vec![]);
        d_32_rest.push_event(
            0,
            0,
            0,
            TimedEvent {
                duration: num_rational::Ratio::new(3, 2),
                dots: 1,
                kind: EventKind::Rest,
                ..TimedEvent::rest(1, 0)
            },
        );
        let e_32_rest = engrave_score_with_view(
            &d_32_rest,
            MusicFontTheme::Bravura,
            88.0,
            NotationViewMode::Jianpu,
        );
        assert_eq!(
            count_zeros(&e_32_rest),
            6,
            "3/2 full-bar rest must expand to 6 quarter '0's"
        );

        // 3/8 full-bar rest (`0.`), 6/8 full-bar rest (`0. 0.`), 12/8 full-bar rest (`0. 0. 0. 0.`).
        for (num, expected_groups) in [(3u8, 1usize), (6u8, 2usize), (12u8, 4usize)] {
            let mut dr = make_single(num, 8, vec![]);
            dr.push_event(
                0,
                0,
                0,
                TimedEvent {
                    duration: num_rational::Ratio::new(num as u32, 8),
                    dots: 1,
                    kind: EventKind::Rest,
                    ..TimedEvent::rest(4, 1)
                },
            );
            let er = engrave_score_with_view(
                &dr,
                MusicFontTheme::Bravura,
                92.0,
                NotationViewMode::Jianpu,
            );
            assert!(
                audit_engraved_score(&dr, &er).is_empty(),
                "compound {num}/8 rest collision"
            );
            assert_eq!(
                count_zeros(&er),
                expected_groups,
                "{num}/8 full-bar rest must render {expected_groups} dotted-quarter '0.' groups"
            );
            assert_eq!(
                count_dots(&er),
                expected_groups,
                "{num}/8 full-bar rest must render {expected_groups} augmentation dots"
            );
        }

        // 4. Partial chord tie in Jianpu & Dual emits tie FilledPath with 0 collisions.
        let mut partial_tie_doc = make_single(4, 4, vec![]);
        let mut c1 = TimedEvent::rest(2, 0);
        c1.kind = EventKind::Chord(vec![
            NoteData::with_tie(Pitch::new(DiatonicStep::C, 0, 4), true),
            NoteData::new(Pitch::new(DiatonicStep::E, 0, 4)),
            NoteData::new(Pitch::new(DiatonicStep::G, 0, 4)),
        ]);
        let mut c2 = TimedEvent::rest(2, 0);
        c2.kind = EventKind::Chord(vec![
            NoteData::new(Pitch::new(DiatonicStep::C, 0, 4)),
            NoteData::new(Pitch::new(DiatonicStep::F, 0, 4)),
            NoteData::new(Pitch::new(DiatonicStep::A, 0, 4)),
        ]);
        partial_tie_doc.push_event(0, 0, 0, c1);
        partial_tie_doc.push_event(0, 0, 0, c2);
        for mode in [NotationViewMode::Jianpu, NotationViewMode::Dual] {
            let ep = engrave_score_with_view(&partial_tie_doc, MusicFontTheme::Bravura, 84.0, mode);
            assert!(audit_engraved_score(&partial_tie_doc, &ep).is_empty());
            let has_tie_arc = ep.systems[0].primitives.iter().any(|p| {
                matches!(
                    p,
                    DrawPrimitive::FilledPath {
                        event_id: Some(_),
                        ..
                    }
                )
            });
            assert!(
                has_tie_arc,
                "expected partial chord tie FilledPath in {mode:?}"
            );
        }

        // 5. Multi-part transposing ensemble (Piano C + Bb Clarinet written D) in Written vs Concert Pitch.
        let mut ens = ScoreDocument::new(ScoreMetadata {
            title: "Transposing Jianpu Test".to_owned(),
            composer: String::new(),
            initial_key: KeySignature::new(0), // C major concert
            initial_time: TimeSignature::new(4, 4),
            initial_tempo_bpm: 100,
        });
        ens.add_part("piano", "Piano", Clef::Treble);
        ens.add_part("cl", "Bb Clarinet", Clef::Treble);
        ens.parts[1].transposition_semitones = -2;
        ens.alloc_measure(0);
        ens.alloc_measure(1);
        ens.parts[1].measures[0].attributes_change = Some(tacet_ir::MeasureAttributes {
            key: Some(KeySignature::new(2)), // Written D major for Bb Clarinet
            ..Default::default()
        });
        for _ in 0..4 {
            ens.push_event(
                0,
                0,
                0,
                TimedEvent::note(Pitch::new(DiatonicStep::C, 0, 4), 4, 0),
            );
            ens.push_event(
                1,
                0,
                0,
                TimedEvent::note(Pitch::new(DiatonicStep::D, 0, 4), 4, 0),
            );
        }
        let j_written = engrave_score_with_view(
            &ens,
            MusicFontTheme::Bravura,
            88.0,
            NotationViewMode::Jianpu,
        );
        assert!(audit_engraved_score(&ens, &j_written).is_empty());
        let written_labels: Vec<&str> = j_written.systems[0]
            .primitives
            .iter()
            .filter_map(|p| match p {
                DrawPrimitive::TextLabel { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(
            written_labels.contains(&"1 = C") && written_labels.contains(&"1 = D"),
            "Written Pitch Jianpu must show both '1 = C' (Piano) and '1 = D' (Bb Clarinet), got {written_labels:?}"
        );

        let concert = ens.to_concert_pitch_view();
        for mode in [NotationViewMode::Jianpu, NotationViewMode::Dual] {
            let e_concert = engrave_score_with_view(&concert, MusicFontTheme::Bravura, 88.0, mode);
            assert!(
                audit_engraved_score(&concert, &e_concert).is_empty(),
                "Concert Pitch {mode:?} collision"
            );
        }
        let j_concert = engrave_score_with_view(
            &concert,
            MusicFontTheme::Bravura,
            88.0,
            NotationViewMode::Jianpu,
        );
        let concert_labels: Vec<&str> = j_concert.systems[0]
            .primitives
            .iter()
            .filter_map(|p| match p {
                DrawPrimitive::TextLabel { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(
            concert_labels.contains(&"1 = C") && !concert_labels.contains(&"1 = D"),
            "Concert Pitch Jianpu must unify both parts under '1 = C', got {concert_labels:?}"
        );
    }

    #[test]
    fn vector_pdf_outlines_tuffy_and_musical_unicode_symbols_across_views() {
        let mut doc = build_visual_torture_score();
        doc.meta.title = "月光练习曲 · ♯F / ♭B · ♩ = 108".to_owned();

        for mode in [
            NotationViewMode::Staff,
            NotationViewMode::Jianpu,
            NotationViewMode::Dual,
        ] {
            let pdf = render_to_pdf_with_view(
                &doc,
                MusicFontTheme::Bravura,
                PageLayoutConfig::default(),
                mode,
            );
            assert!(pdf.starts_with(b"%PDF-1.4\n"), "{mode:?} PDF header");
            assert!(pdf.windows(5).any(|w| w == b"%%EOF"), "{mode:?} PDF EOF");
            // Vector-outlined Tuffy + SMuFL streams are rich Flate-compressed path streams.
            assert!(
                pdf.len() > 8_000,
                "{mode:?} vector-outlined PDF unexpectedly small ({} bytes)",
                pdf.len()
            );
        }
    }

    #[test]
    fn high_dpi_png_renders_300_dpi_a4_and_multipage_sheets_across_views() {
        let ode = ScoreDocument::sample_ode_to_joy();
        let png_bytes = render_to_png_sheet_with_view(
            &ode,
            MusicFontTheme::Bravura,
            PageLayoutConfig::default(),
            NotationViewMode::Jianpu,
        );
        assert!(png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        let decoder = png::Decoder::new(std::io::Cursor::new(&png_bytes));
        let reader = decoder.read_info().expect("decode 300 DPI PNG header");
        let info = reader.info();
        assert_eq!(info.width, 2480, "A4 @ 300 DPI width must be 2480 px");
        assert_eq!(info.height, 3508, "A4 @ 300 DPI height must be 3508 px");

        // Multi-page sheet test (32-measure score produces >= 2 A4 pages stacked cleanly).
        let mut long_doc = ScoreDocument::sample_ode_to_joy();
        while long_doc.measure_count() < 32 {
            let m = long_doc.alloc_measure(0);
            let m_idx = long_doc.locate_measure(m).unwrap().1;
            for step in [
                tacet_ir::DiatonicStep::C,
                tacet_ir::DiatonicStep::D,
                tacet_ir::DiatonicStep::E,
                tacet_ir::DiatonicStep::G,
            ] {
                long_doc.push_event(
                    0,
                    m_idx,
                    0,
                    tacet_ir::TimedEvent::note(tacet_ir::Pitch::new(step, 0, 4), 4, 0),
                );
            }
        }
        let pages_png = render_pages_to_png_with_options(
            &long_doc,
            MusicFontTheme::Bravura,
            PageLayoutConfig::default(),
            EngraveOptions {
                view_mode: NotationViewMode::Dual,
                collapse_multimeasure_rests: false,
            },
            150.0,
        );
        assert!(pages_png.len() >= 2, "expected >= 2 pages for 32-bar Dual");
        for p in &pages_png {
            assert!(p.starts_with(b"\x89PNG\r\n\x1a\n"));
        }
        let sheet_png = render_document_to_png_sheet_with_options(
            &long_doc,
            MusicFontTheme::Bravura,
            PageLayoutConfig::default(),
            EngraveOptions {
                view_mode: NotationViewMode::Dual,
                collapse_multimeasure_rests: false,
            },
            150.0,
        );
        let sheet_dec = png::Decoder::new(std::io::Cursor::new(&sheet_png));
        let sheet_reader = sheet_dec.read_info().expect("decode multi-page PNG");
        assert!(
            sheet_reader.info().height > 2000,
            "multi-page stacked PNG must exceed single-page height"
        );
    }
}
