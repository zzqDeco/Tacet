//! 120-Work Authoritative Ground Truth Corpus Engraving & Visual-Collision Regression Suite.
//!
//! Dynamically scans all `>= 100` verbatim Ground Truth works in `tests/ground_truth/` and runs
//! in parallel across CPU threads via `std::thread::scope`:
//! - Five-line Staff engraving (`Bravura` & `Petaluma`, widths `68.0 sp` & `96.0 sp`);
//! - Multi-page A4 pagination, vector PDF export, and standalone SVG export;
//! - Jianpu & synchronized Dual View on every single-staff work;
//! - Strict zero-violation geometric audit (`audit_engraved_score` & `audit_paginated_score`);
//! - Exact pickup / measure beat-cursor alignment (`cursor_for_global_quarter_beat`).

use std::path::PathBuf;
use std::sync::Mutex;

use tacet_engraving::{
    audit_engraved_score_with_measurer, audit_paginated_score_with_measurer,
    audit_typographic_aesthetics, engrave_score, engrave_score_with_view,
    measure_embedded_text_bbox_sp, paginate_score, paginate_score_with_view, render_to_pdf,
    render_to_svg, MusicFontTheme, NotationViewMode, PageLayoutConfig,
};
use tacet_format::{import_abc, import_guitar_pro, import_musicxml, import_mxl};
use tacet_ir::{duration_to_quarters, Clef, ScoreDocument};

fn corpus_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/ground_truth")
}

fn list_ground_truth_files() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(corpus_dir())
        .expect("read tests/ground_truth")
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.ends_with(".mxl")
                || name.ends_with(".musicxml")
                || name.ends_with(".xml")
                || name.ends_with(".abc")
                || name.ends_with(".gp")
                || name.ends_with(".gp3")
                || name.ends_with(".gp4")
                || name.ends_with(".gp5")
            {
                Some(name)
            } else {
                None
            }
        })
        .collect();
    names.sort();
    assert!(
        names.len() >= 150,
        "expected >= 150 Ground Truth works, found {}",
        names.len()
    );
    names
}

fn load_ground_truth(name: &str) -> ScoreDocument {
    let path = corpus_dir().join(name);
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("read {name}: {e}"));
    if name.ends_with(".gp")
        || name.ends_with(".gp3")
        || name.ends_with(".gp4")
        || name.ends_with(".gp5")
    {
        import_guitar_pro(&bytes).unwrap_or_else(|e| panic!("import_guitar_pro {name}: {e}"))
    } else if name.ends_with(".mxl") {
        import_mxl(&bytes).unwrap_or_else(|e| panic!("import_mxl {name}: {e}"))
    } else if name.ends_with(".abc") {
        let s = String::from_utf8(bytes).expect("utf8 abc");
        import_abc(&s).unwrap_or_else(|e| panic!("import_abc {name}: {e}"))
    } else {
        let s = String::from_utf8(bytes).expect("utf8 musicxml");
        import_musicxml(&s).unwrap_or_else(|e| panic!("import_musicxml {name}: {e}"))
    }
}

#[test]
fn ground_truth_120_works_pass_zero_collision_engraving_and_pagination_audit() {
    let files = list_ground_truth_files();
    let total_works = files.len();
    let all_failures: Mutex<Vec<String>> = Mutex::new(Vec::new());

    let workers = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .min(10);
    let chunk_size = files.len().div_ceil(workers);

    std::thread::scope(|s| {
        for chunk in files.chunks(chunk_size) {
            let all_failures = &all_failures;
            s.spawn(move || {
                for name in chunk {
                    let doc = load_ground_truth(name);
                    let mut local_errs = Vec::new();
                    if doc.measure_count() == 0 || doc.parts.is_empty() {
                        local_errs.push(format!("{name}: empty score"));
                    }

                    // 1. Staff view across both SMuFL themes and responsive widths.
                    for theme in [MusicFontTheme::Bravura, MusicFontTheme::Petaluma] {
                        for width in [68.0f32, 96.0f32] {
                            let engraved = engrave_score(&doc, theme, width);
                            if engraved.systems.is_empty() {
                                local_errs.push(format!("{name} ({theme:?}, w={width}): 0 systems"));
                                continue;
                            }
                            let violations = audit_engraved_score_with_measurer(
                                &doc,
                                &engraved,
                                measure_embedded_text_bbox_sp,
                            );
                            if !violations.is_empty() {
                                local_errs.push(format!(
                                    "{name} ({theme:?}, w={width}): {} violation(s):\n{}",
                                    violations.len(),
                                    violations
                                        .iter()
                                        .take(4)
                                        .map(|v| format!(
                                            "  sys {} [{}]: {}",
                                            v.system_idx, v.kind, v.detail
                                        ))
                                        .collect::<Vec<_>>()
                                        .join("\n")
                                ));
                            }
                            let a_violations = audit_typographic_aesthetics(&doc, &engraved);
                            if !a_violations.is_empty() {
                                local_errs.push(format!(
                                    "{name} ({theme:?}, w={width} aesthetics): {} violation(s):\n{}",
                                    a_violations.len(),
                                    a_violations
                                        .iter()
                                        .take(4)
                                        .map(|v| format!(
                                            "  sys {} [{}]: {}",
                                            v.system_idx, v.kind, v.detail
                                        ))
                                        .collect::<Vec<_>>()
                                        .join("\n")
                                ));
                            }
                        }
                    }

                    // 2. Paginated A4 audit + vector PDF & SVG generation.
                    let pages =
                        paginate_score(&doc, MusicFontTheme::Bravura, PageLayoutConfig::default());
                    let page_violations = audit_paginated_score_with_measurer(
                        &doc,
                        &pages,
                        measure_embedded_text_bbox_sp,
                    );
                    if !page_violations.is_empty() {
                        local_errs.push(format!(
                            "{name} A4 pagination: {} violation(s):\n{}",
                            page_violations.len(),
                            page_violations
                                .iter()
                                .take(4)
                                .map(|v| format!("  sys {} [{}]: {}", v.system_idx, v.kind, v.detail))
                                .collect::<Vec<_>>()
                                .join("\n")
                        ));
                    }

                    let pdf =
                        render_to_pdf(&doc, MusicFontTheme::Bravura, PageLayoutConfig::default());
                    if !pdf.starts_with(b"%PDF-1.4\n") {
                        local_errs.push(format!("{name}: invalid PDF header"));
                    }
                    let engraved_std = engrave_score(&doc, MusicFontTheme::Bravura, 96.0);
                    let svg = render_to_svg(&engraved_std, 11.0);
                    if !(svg.contains("<svg") && svg.contains("</svg>")) {
                        local_errs.push(format!("{name}: invalid SVG"));
                    }

                    // 3. Exact pickup & measure start-beat cursor mapping invariant.
                    let mut acc_q = 0.0f64;
                    for m_idx in 0..doc.measure_count() {
                        match engraved_std.cursor_for_global_quarter_beat(acc_q + 0.001) {
                            Some((sys_idx, _))
                                if engraved_std.systems[sys_idx].measure_range.contains(&m_idx) => {}
                            other => {
                                local_errs.push(format!(
                                    "{name}: cursor mismatch at m_idx={m_idx} beat={acc_q:.3}: {other:?}"
                                ));
                                break;
                            }
                        }
                        acc_q += duration_to_quarters(doc.effective_measure_duration(m_idx));
                    }

                    // 4. Jianpu, Dual View & (on TAB works) synchronized StaffTab View audit
                    //    across BOTH continuous and paginated A4 layouts!
                    let has_tab_part = doc.parts.iter().any(|p| p.initial_clef == Clef::Tab);
                    let mut view_modes = vec![NotationViewMode::Jianpu, NotationViewMode::Dual];
                    if has_tab_part {
                        view_modes.push(NotationViewMode::StaffTab);
                    }
                    for mode in view_modes {
                        let eng_v =
                            engrave_score_with_view(&doc, MusicFontTheme::Bravura, 96.0, mode);
                        let v_violations = audit_engraved_score_with_measurer(
                            &doc,
                            &eng_v,
                            measure_embedded_text_bbox_sp,
                        );
                        if !v_violations.is_empty() {
                            local_errs.push(format!(
                                "{name} ({mode:?}): {} violation(s):\n{}",
                                v_violations.len(),
                                v_violations
                                    .iter()
                                    .take(4)
                                    .map(|v| format!(
                                        "  sys {} [{}]: {}",
                                        v.system_idx, v.kind, v.detail
                                    ))
                                    .collect::<Vec<_>>()
                                    .join("\n")
                            ));
                        }
                        let v_pages = paginate_score_with_view(
                            &doc,
                            MusicFontTheme::Bravura,
                            PageLayoutConfig::default(),
                            mode,
                        );
                        let vp_violations = audit_paginated_score_with_measurer(
                            &doc,
                            &v_pages,
                            measure_embedded_text_bbox_sp,
                        );
                        if !vp_violations.is_empty() {
                            local_errs.push(format!(
                                "{name} ({mode:?} A4): {} violation(s):\n{}",
                                vp_violations.len(),
                                vp_violations
                                    .iter()
                                    .take(4)
                                    .map(|v| format!(
                                        "  sys {} [{}]: {}",
                                        v.system_idx, v.kind, v.detail
                                    ))
                                    .collect::<Vec<_>>()
                                    .join("\n")
                            ));
                        }
                    }

                    if !local_errs.is_empty() {
                        all_failures.lock().unwrap().extend(local_errs);
                    }
                }
            });
        }
    });

    let errs = all_failures.into_inner().unwrap();
    assert!(
        errs.is_empty(),
        "Ground Truth engraving audit failures ({} entries across {total_works} works):\n{}",
        errs.len(),
        errs.iter()
            .take(30)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n\n")
    );
    eprintln!("Ground Truth engraving audit OK: {total_works} works, 0 violations across Bravura/Petaluma/A4 PDF/SVG/Jianpu/Dual");
}
