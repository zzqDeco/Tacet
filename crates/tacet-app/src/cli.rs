use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use tacet_audio::{render_score_to_wav, AudioEngine, BuiltinPianoSynth, ExternalSynthSpec};
use tacet_authoring_api::{
    DialectContext, InlineSessionState, KeystrokeInput, ModalInputController, ScoreSelection,
    TextDialect,
};
use tacet_dialects::{JianpuDialect, LilyRelativeDialect, VimStepController, WasmDialectPlugin};
use tacet_engraving::{
    audit_engraved_score, build_visual_torture_score, engrave_score, engrave_score_with_view,
    paginate_score, render_to_pdf, render_to_pdf_with_view, render_to_png_sheet_with_view,
    render_to_svg, MusicFontTheme, NotationViewMode, PageLayoutConfig, PointSp,
};
use tacet_format::{
    export_abc, export_gp, export_gp5, export_midi, export_musicxml, export_mxl, from_tacet_str,
    import_abc, import_guitar_pro, import_midi, import_musicxml, import_mxl, to_tacet_string,
};
use tacet_i18n::Locale;
use tacet_ir::{
    Clef, DiatonicStep, DocumentHistory, KeySignature, Pitch, ScoreDocument, TimeSignature,
};

use crate::icon_gen::{generate_macos_iconset, generate_windows_ico};

/// CLI dispatch mode parsed prior to opening a GUI window.
pub enum CliAction {
    ExitOk,
    LaunchGui {
        path: Option<PathBuf>,
        locale: Option<Locale>,
    },
    LaunchUiSelfTest {
        locale: Option<Locale>,
    },
}

/// Parses CLI arguments and executes headless commands (`--version`, `--smoke-test`, `--ui-self-test`, `--export-svg`).
pub fn handle_cli_args() -> Result<CliAction> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("tacet {}", env!("CARGO_PKG_VERSION"));
        return Ok(CliAction::ExitOk);
    }
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!(
            "Tacet {} — Live WYSIWYM sheet music studio (Rust + GPUI)\n\n\
             USAGE:\n  tacet [SCORE_FILE] [--lang zh-CN|en-US|ja-JP|ko-KR|fr-FR|de-DE]\n  tacet --export-svg <INPUT> <OUTPUT.svg> [--view staff|jianpu|dual|staff-tab]\n  tacet --export-png <INPUT> <OUTPUT.png> [--view staff|jianpu|dual|staff-tab]\n  tacet --export-pdf <INPUT> <OUTPUT.pdf> [--view staff|jianpu|dual|staff-tab]\n  tacet --export-parts-pdf <INPUT> <OUT_DIR> [--view staff|jianpu|dual|staff-tab]\n  tacet --export-musicxml <INPUT> <OUTPUT.musicxml>\n  tacet --export-mxl <INPUT> <OUTPUT.mxl>\n  tacet --export-gp <INPUT> <OUTPUT.gp>\n  tacet --export-gp5 <INPUT> <OUTPUT.gp5>\n  tacet --export-midi <INPUT> <OUTPUT.mid>\n  tacet --export-wav <INPUT> <OUTPUT.wav> [--synth <ADAPTER_ID[:TARGET]>]\n  tacet --generate-iconset <OUT_DIR.iconset>\n  tacet --generate-ico <OUT.ico>\n  tacet --dump-visual-suite <OUT_DIR>\n  tacet --check-plugins\n  tacet --benchmark\n  tacet --batch-convert <IN_DIR> <OUT_DIR> --to pdf|svg|musicxml|mid|tacet|gp|gp5\n  tacet --smoke-test\n  tacet --ui-self-test [--lang zh-CN|en-US|ja-JP|ko-KR|fr-FR|de-DE]\n  tacet --version",
            env!("CARGO_PKG_VERSION")
        );
        return Ok(CliAction::ExitOk);
    }

    let mut cli_locale: Option<Locale> = None;
    let mut cli_view: NotationViewMode = NotationViewMode::Staff;
    let mut i = 0;
    let mut positional: Option<PathBuf> = None;
    while i < args.len() {
        if args[i] == "--view" {
            let val = args
                .get(i + 1)
                .context("--view requires one of: staff, jianpu, dual, staff-tab")?;
            cli_view = parse_cli_view_mode(val)?;
            i += 2;
            continue;
        }
        if let Some(val) = args[i].strip_prefix("--view=") {
            cli_view = parse_cli_view_mode(val)?;
            i += 1;
            continue;
        }
        if args[i] == "--lang" {
            let val = args.get(i + 1).context(
                "--lang requires a locale tag (zh-CN, en-US, ja-JP, ko-KR, fr-FR, or de-DE)",
            )?;
            cli_locale = Some(Locale::from_tag(val).with_context(|| {
                format!(
                    "unsupported locale '{val}' (use zh-CN, en-US, ja-JP, ko-KR, fr-FR, or de-DE)"
                )
            })?);
            i += 2;
            continue;
        }
        if let Some(val) = args[i].strip_prefix("--lang=") {
            cli_locale = Some(Locale::from_tag(val).with_context(|| {
                format!(
                    "unsupported locale '{val}' (use zh-CN, en-US, ja-JP, ko-KR, fr-FR, or de-DE)"
                )
            })?);
            i += 1;
            continue;
        }
        if !args[i].starts_with('-') && positional.is_none() {
            positional = Some(PathBuf::from(&args[i]));
        }
        i += 1;
    }

    if args.iter().any(|a| a == "--smoke-test") {
        run_headless_smoke_test()?;
        return Ok(CliAction::ExitOk);
    }
    if args.iter().any(|a| a == "--ui-self-test") {
        return Ok(CliAction::LaunchUiSelfTest { locale: cli_locale });
    }
    if let Some(pos) = args.iter().position(|a| a == "--export-svg") {
        let input = args
            .get(pos + 1)
            .context("--export-svg requires <INPUT> <OUTPUT.svg>")?;
        let output = args
            .get(pos + 2)
            .context("--export-svg requires <INPUT> <OUTPUT.svg>")?;
        let doc = load_score_from_path(Path::new(input))?;
        let engraved = engrave_score_with_view(&doc, MusicFontTheme::Bravura, 92.0, cli_view);
        let svg = render_to_svg(&engraved, 11.5);
        fs::write(output, svg).with_context(|| format!("failed to write SVG to {output}"))?;
        println!("Exported SVG ({}) -> {output}", cli_view.pref_key());
        return Ok(CliAction::ExitOk);
    }
    if let Some(pos) = args.iter().position(|a| a == "--export-png") {
        let input = args
            .get(pos + 1)
            .context("--export-png requires <INPUT> <OUTPUT.png>")?;
        let output = args
            .get(pos + 2)
            .context("--export-png requires <INPUT> <OUTPUT.png>")?;
        let doc = load_score_from_path(Path::new(input))?;
        let png = render_to_png_sheet_with_view(
            &doc,
            MusicFontTheme::Bravura,
            PageLayoutConfig::default(),
            cli_view,
        );
        fs::write(output, png).with_context(|| format!("failed to write PNG to {output}"))?;
        println!("Exported 300-DPI PNG ({}) -> {output}", cli_view.pref_key());
        return Ok(CliAction::ExitOk);
    }
    if let Some(pos) = args.iter().position(|a| a == "--export-pdf") {
        let input = args
            .get(pos + 1)
            .context("--export-pdf requires <INPUT> <OUTPUT.pdf>")?;
        let output = args
            .get(pos + 2)
            .context("--export-pdf requires <INPUT> <OUTPUT.pdf>")?;
        let doc = load_score_from_path(Path::new(input))?;
        let pdf = render_to_pdf_with_view(
            &doc,
            MusicFontTheme::Bravura,
            PageLayoutConfig::default(),
            cli_view,
        );
        fs::write(output, pdf).with_context(|| format!("failed to write PDF to {output}"))?;
        println!("Exported PDF ({}) -> {output}", cli_view.pref_key());
        return Ok(CliAction::ExitOk);
    }
    if let Some(pos) = args.iter().position(|a| a == "--export-parts-pdf") {
        let input = args
            .get(pos + 1)
            .context("--export-parts-pdf requires <INPUT> <OUT_DIR>")?;
        let out_dir = args
            .get(pos + 2)
            .context("--export-parts-pdf requires <INPUT> <OUT_DIR>")?;
        let doc = load_score_from_path(Path::new(input))?;
        let out_path = Path::new(out_dir);
        fs::create_dir_all(out_path)?;
        for p_idx in 0..doc.parts.len() {
            if let Some(part_doc) = doc.extract_part(p_idx) {
                let safe_name: String = doc.parts[p_idx]
                    .name
                    .chars()
                    .map(|c| if c.is_alphanumeric() { c } else { '-' })
                    .collect();
                let pdf = tacet_engraving::render_to_pdf_with_options(
                    &part_doc,
                    MusicFontTheme::Bravura,
                    PageLayoutConfig::default(),
                    tacet_engraving::EngraveOptions {
                        view_mode: cli_view,
                        collapse_multimeasure_rests: true,
                    },
                );
                let target = out_path.join(format!("part-{}-{}.pdf", p_idx + 1, safe_name));
                fs::write(&target, pdf)?;
                println!("Exported part PDF -> {}", target.display());
            }
        }
        return Ok(CliAction::ExitOk);
    }
    if let Some(pos) = args.iter().position(|a| a == "--export-musicxml") {
        let input = args
            .get(pos + 1)
            .context("--export-musicxml requires <INPUT> <OUTPUT.musicxml>")?;
        let output = args
            .get(pos + 2)
            .context("--export-musicxml requires <INPUT> <OUTPUT.musicxml>")?;
        let doc = load_score_from_path(Path::new(input))?;
        fs::write(output, export_musicxml(&doc))
            .with_context(|| format!("failed to write MusicXML to {output}"))?;
        println!("Exported MusicXML -> {output}");
        return Ok(CliAction::ExitOk);
    }
    if let Some(pos) = args.iter().position(|a| a == "--export-mxl") {
        let input = args
            .get(pos + 1)
            .context("--export-mxl requires <INPUT> <OUTPUT.mxl>")?;
        let output = args
            .get(pos + 2)
            .context("--export-mxl requires <INPUT> <OUTPUT.mxl>")?;
        let doc = load_score_from_path(Path::new(input))?;
        fs::write(output, export_mxl(&doc)?)
            .with_context(|| format!("failed to write MXL to {output}"))?;
        println!("Exported MXL -> {output}");
        return Ok(CliAction::ExitOk);
    }
    if let Some(pos) = args.iter().position(|a| a == "--export-gp") {
        let input = args
            .get(pos + 1)
            .context("--export-gp requires <INPUT> <OUTPUT.gp>")?;
        let output = args
            .get(pos + 2)
            .context("--export-gp requires <INPUT> <OUTPUT.gp>")?;
        let doc = load_score_from_path(Path::new(input))?;
        fs::write(output, export_gp(&doc)?)
            .with_context(|| format!("failed to write Guitar Pro (.gp) to {output}"))?;
        println!("Exported Guitar Pro (.gp) -> {output}");
        return Ok(CliAction::ExitOk);
    }
    if let Some(pos) = args.iter().position(|a| a == "--export-gp5") {
        let input = args
            .get(pos + 1)
            .context("--export-gp5 requires <INPUT> <OUTPUT.gp5>")?;
        let output = args
            .get(pos + 2)
            .context("--export-gp5 requires <INPUT> <OUTPUT.gp5>")?;
        let doc = load_score_from_path(Path::new(input))?;
        fs::write(output, export_gp5(&doc))
            .with_context(|| format!("failed to write Guitar Pro 5 (.gp5) to {output}"))?;
        println!("Exported Guitar Pro 5 (.gp5) -> {output}");
        return Ok(CliAction::ExitOk);
    }
    if let Some(pos) = args.iter().position(|a| a == "--export-midi") {
        let input = args
            .get(pos + 1)
            .context("--export-midi requires <INPUT> <OUTPUT.mid>")?;
        let output = args
            .get(pos + 2)
            .context("--export-midi requires <INPUT> <OUTPUT.mid>")?;
        let doc = load_score_from_path(Path::new(input))?;
        fs::write(output, export_midi(&doc))
            .with_context(|| format!("failed to write MIDI to {output}"))?;
        println!("Exported MIDI -> {output}");
        return Ok(CliAction::ExitOk);
    }
    if let Some(pos) = args.iter().position(|a| a == "--export-wav") {
        let input = args
            .get(pos + 1)
            .context("--export-wav requires <INPUT> <OUTPUT.wav>")?;
        let output = args
            .get(pos + 2)
            .context("--export-wav requires <INPUT> <OUTPUT.wav>")?;
        let synth_arg = args
            .iter()
            .position(|a| a == "--synth")
            .and_then(|i| args.get(i + 1).map(String::as_str))
            .or_else(|| args.iter().find_map(|a| a.strip_prefix("--synth=")));
        let external_spec = if let Some(spec_str) = synth_arg {
            let (adapter_id, target) = match spec_str.split_once(':') {
                Some((id, tgt)) => (id, Some(tgt.to_owned())),
                None => (spec_str, None),
            };
            let adapters = tacet_synth_protocol::discover_adapters();
            let found = adapters
                .into_iter()
                .find(|a| a.manifest.id == adapter_id)
                .with_context(|| {
                    format!(
                        "external TSP synth adapter '{adapter_id}' not found in {:?}",
                        tacet_synth_protocol::default_synth_adapter_dir()
                    )
                })?;
            Some(ExternalSynthSpec {
                executable: found.executable_path,
                adapter_id: found.manifest.id,
                target,
            })
        } else {
            None
        };
        let doc = load_score_from_path(Path::new(input))?;
        let wav = render_score_to_wav(&doc, external_spec.as_ref(), 44_100, false)?;
        fs::write(output, wav).with_context(|| format!("failed to write WAV to {output}"))?;
        if let Some(spec) = external_spec {
            println!(
                "Exported WAV (synth={} target={:?}) -> {output}",
                spec.adapter_id, spec.target
            );
        } else {
            println!("Exported WAV -> {output}");
        }
        return Ok(CliAction::ExitOk);
    }
    if let Some(pos) = args.iter().position(|a| a == "--generate-iconset") {
        let out_dir = args
            .get(pos + 1)
            .context("--generate-iconset requires <OUT_DIR.iconset>")?;
        generate_macos_iconset(Path::new(out_dir))?;
        println!("Generated iconset -> {out_dir}");
        return Ok(CliAction::ExitOk);
    }
    if let Some(pos) = args.iter().position(|a| a == "--generate-ico") {
        let out_path = args
            .get(pos + 1)
            .context("--generate-ico requires <OUT.ico>")?;
        generate_windows_ico(Path::new(out_path))?;
        println!("Generated Windows ICO -> {out_path}");
        return Ok(CliAction::ExitOk);
    }
    if let Some(pos) = args.iter().position(|a| a == "--dump-visual-suite") {
        let out_dir = args
            .get(pos + 1)
            .context("--dump-visual-suite requires <OUT_DIR>")?;
        dump_visual_regression_suite(Path::new(out_dir))?;
        return Ok(CliAction::ExitOk);
    }
    if args.iter().any(|a| a == "--check-plugins") {
        let mut reg = tacet_dialects::DialectRegistry::with_builtins_and_bundled_wasm();
        if let Some(dir) = tacet_dialects::default_plugin_dir() {
            let _ = tacet_dialects::seed_default_plugins_in_dir(&dir);
            let loaded = reg.reload_wasm_plugins_from_dir(&dir);
            println!(
                "tacet {} check-plugins: {loaded} external plugin(s) from {}",
                env!("CARGO_PKG_VERSION"),
                dir.display()
            );
        }
        for d in reg.text_dialects() {
            println!(
                "  ✓ {} ({})",
                d.capabilities().id,
                d.capabilities().display_name
            );
        }
        if !reg.load_errors().is_empty() {
            for (path, err) in reg.load_errors() {
                eprintln!("  ✗ {}: {err}", path.display());
            }
            bail!("{} WASM plugin(s) failed to load", reg.load_errors().len());
        }
        if let Some(synth_dir) = tacet_synth_protocol::default_synth_adapter_dir() {
            let adapters = tacet_synth_protocol::discover_adapters_in_dir(&synth_dir);
            println!(
                "tacet {} synth-adapters: {} external TSP v1 adapter(s) from {}",
                env!("CARGO_PKG_VERSION"),
                adapters.len(),
                synth_dir.display()
            );
            for a in adapters {
                println!(
                    "  ✓ {} ({}, exts={:?}, targets={})",
                    a.manifest.id,
                    a.manifest.display_name,
                    a.manifest.file_extensions,
                    a.targets.len()
                );
                for t in &a.targets {
                    println!("      - {} ({})", t.id, t.display_name);
                }
            }
        }
        return Ok(CliAction::ExitOk);
    }
    if args.iter().any(|a| a == "--benchmark") {
        run_engraving_benchmark();
        return Ok(CliAction::ExitOk);
    }
    if let Some(pos) = args.iter().position(|a| a == "--batch-convert") {
        let in_dir = args
            .get(pos + 1)
            .context("--batch-convert requires <IN_DIR> <OUT_DIR> --to <FORMAT>")?;
        let out_dir = args
            .get(pos + 2)
            .context("--batch-convert requires <IN_DIR> <OUT_DIR> --to <FORMAT>")?;
        let fmt = args
            .iter()
            .position(|a| a == "--to")
            .and_then(|i| args.get(i + 1))
            .map(String::as_str)
            .context("--batch-convert requires --to pdf|svg|musicxml|mid|tacet|gp|gp5")?;
        batch_convert_dir(Path::new(in_dir), Path::new(out_dir), fmt)?;
        return Ok(CliAction::ExitOk);
    }

    Ok(CliAction::LaunchGui {
        path: positional,
        locale: cli_locale,
    })
}

/// Runs a 128-measure, 4-part engraving benchmark comparing full vs incremental re-engraving.
fn run_engraving_benchmark() {
    use std::collections::HashSet;
    use std::time::Instant;
    use tacet_engraving::{engrave_score_incremental, IncrementalEngraveCache};
    use tacet_ir::{ScoreMetadata, TimedEvent};

    let mut doc = ScoreDocument::new(ScoreMetadata {
        title: "Benchmark 128x4".to_owned(),
        composer: String::new(),
        initial_key: KeySignature::new(0),
        initial_time: TimeSignature::new(4, 4),
        initial_tempo_bpm: 120,
    });
    for (p, clef) in [Clef::Treble, Clef::Treble, Clef::Alto, Clef::Bass]
        .into_iter()
        .enumerate()
    {
        doc.add_part(format!("p{p}"), format!("Part {p}"), clef);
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
                let oct = if clef == Clef::Bass { 3 } else { 4 };
                doc.push_event(p, m, 0, TimedEvent::note(Pitch::new(step, 0, oct), 4, 0));
            }
        }
    }
    let t0 = Instant::now();
    let full = engrave_score(&doc, MusicFontTheme::Bravura, 92.0);
    let full_ms = t0.elapsed().as_secs_f64() * 1000.0;

    let mut cache = IncrementalEngraveCache::default();
    let _ = engrave_score_incremental(
        &doc,
        MusicFontTheme::Bravura,
        92.0,
        false,
        &HashSet::new(),
        &mut cache,
    );
    let mut dirty = HashSet::new();
    dirty.insert(64usize);
    let t1 = Instant::now();
    let inc = engrave_score_incremental(
        &doc,
        MusicFontTheme::Bravura,
        92.0,
        false,
        &dirty,
        &mut cache,
    );
    let inc_ms = t1.elapsed().as_secs_f64() * 1000.0;

    println!(
        "tacet {} benchmark (128 bars × 4 parts, {} systems): full={full_ms:.2}ms incremental={inc_ms:.2}ms (speedup={:.2}x)",
        env!("CARGO_PKG_VERSION"),
        inc.systems.len(),
        if inc_ms > 0.001 { full_ms / inc_ms } else { 1.0 }
    );
    let _ = full;
}

/// Batch-converts all supported score files in `in_dir` into `out_dir` using format `fmt`.
fn batch_convert_dir(in_dir: &Path, out_dir: &Path, fmt: &str) -> Result<()> {
    fs::create_dir_all(out_dir)?;
    let mut converted = 0usize;
    for entry in fs::read_dir(in_dir).with_context(|| format!("read {}", in_dir.display()))? {
        let path = entry?.path();
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !matches!(
            ext.as_str(),
            "tacet"
                | "abc"
                | "musicxml"
                | "xml"
                | "mxl"
                | "mid"
                | "midi"
                | "gp"
                | "gp3"
                | "gp4"
                | "gp5"
        ) {
            continue;
        }
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("score");
        let doc = load_score_from_path(&path)?;
        let (target_ext, bytes) = match fmt {
            "pdf" => (
                "pdf",
                render_to_pdf(&doc, MusicFontTheme::Bravura, PageLayoutConfig::default()),
            ),
            "svg" => (
                "svg",
                render_to_svg(&engrave_score(&doc, MusicFontTheme::Bravura, 92.0), 11.5)
                    .into_bytes(),
            ),
            "musicxml" => ("musicxml", export_musicxml(&doc).into_bytes()),
            "mid" | "midi" => ("mid", export_midi(&doc)),
            "tacet" => ("tacet", to_tacet_string(&doc)?.into_bytes()),
            "gp" => ("gp", export_gp(&doc)?),
            "gp5" => ("gp5", export_gp5(&doc)),
            other => {
                bail!("unsupported --to format '{other}' (use pdf|svg|musicxml|mid|tacet|gp|gp5)")
            }
        };
        fs::write(out_dir.join(format!("{stem}.{target_ext}")), bytes)?;
        converted += 1;
    }
    println!(
        "tacet {} batch-convert OK: {converted} file(s) -> {} (.{fmt})",
        env!("CARGO_PKG_VERSION"),
        out_dir.display()
    );
    Ok(())
}

/// Runs the 2D visual collision auditor and writes SVG + PDF artifacts for visual inspection.
fn dump_visual_regression_suite(out_dir: &Path) -> Result<()> {
    fs::create_dir_all(out_dir)
        .with_context(|| format!("failed to create visual suite dir {}", out_dir.display()))?;
    let suite = [
        ("blank", ScoreDocument::sample_blank_lead_sheet()),
        ("autumn", ScoreDocument::sample_autumn_leaves_etude()),
        ("ode", ScoreDocument::sample_ode_to_joy()),
        ("minuet", ScoreDocument::sample_minuet_two_part()),
        ("guitar-tab", ScoreDocument::sample_acoustic_guitar_tab()),
        ("drum-groove", ScoreDocument::sample_drum_kit_groove()),
        ("torture", build_visual_torture_score()),
    ];
    for (name, doc) in &suite {
        let engraved = engrave_score(doc, MusicFontTheme::Bravura, 92.0);
        let violations = audit_engraved_score(doc, &engraved);
        if !violations.is_empty() {
            bail!("visual regression violations in {name}: {violations:#?}");
        }
        let ttf_violations = tacet_engraving::audit_engraved_score_with_measurer(
            doc,
            &engraved,
            tacet_engraving::measure_embedded_text_bbox_sp,
        );
        if !ttf_violations.is_empty() {
            bail!("embedded-TTF bbox violations in {name}: {ttf_violations:#?}");
        }
        let aesthetic_violations = tacet_engraving::audit_typographic_aesthetics(doc, &engraved);
        if !aesthetic_violations.is_empty() {
            bail!("typographic aesthetics violations in {name}: {aesthetic_violations:#?}");
        }
        let pages = paginate_score(doc, MusicFontTheme::Bravura, PageLayoutConfig::default());
        let page_violations = tacet_engraving::audit_paginated_score_with_measurer(
            doc,
            &pages,
            tacet_engraving::measure_embedded_text_bbox_sp,
        );
        if !page_violations.is_empty() {
            bail!("paginated A4 visual regression violations in {name}: {page_violations:#?}");
        }
        let svg = render_to_svg(&engraved, 11.5);
        fs::write(out_dir.join(format!("{name}.svg")), svg)?;
        let pdf = render_to_pdf(doc, MusicFontTheme::Bravura, PageLayoutConfig::default());
        fs::write(out_dir.join(format!("{name}.pdf")), pdf)?;
    }
    let ode = ScoreDocument::sample_ode_to_joy();
    let autumn = ScoreDocument::sample_autumn_leaves_etude();
    let torture = build_visual_torture_score();
    for (suffix, doc, mode) in [
        ("ode-jianpu", &ode, NotationViewMode::Jianpu),
        ("ode-dual", &ode, NotationViewMode::Dual),
        ("autumn-staff-tab", &autumn, NotationViewMode::StaffTab),
        ("torture-jianpu", &torture, NotationViewMode::Jianpu),
        ("torture-dual", &torture, NotationViewMode::Dual),
    ] {
        let eng = engrave_score_with_view(doc, MusicFontTheme::Bravura, 92.0, mode);
        if eng.systems.is_empty() {
            bail!("{suffix} produced 0 systems");
        }
        let violations = audit_engraved_score(doc, &eng);
        if !violations.is_empty() {
            bail!("visual regression violations in {suffix}: {violations:#?}");
        }
        let ttf_violations = tacet_engraving::audit_engraved_score_with_measurer(
            doc,
            &eng,
            tacet_engraving::measure_embedded_text_bbox_sp,
        );
        if !ttf_violations.is_empty() {
            bail!("embedded-TTF bbox violations in {suffix}: {ttf_violations:#?}");
        }
        let aesthetic_violations = tacet_engraving::audit_typographic_aesthetics(doc, &eng);
        if !aesthetic_violations.is_empty() {
            bail!("typographic aesthetics violations in {suffix}: {aesthetic_violations:#?}");
        }
        fs::write(
            out_dir.join(format!("{suffix}.svg")),
            render_to_svg(&eng, 11.5),
        )?;
        let pdf = render_to_pdf_with_view(
            doc,
            MusicFontTheme::Bravura,
            PageLayoutConfig::default(),
            mode,
        );
        fs::write(out_dir.join(format!("{suffix}.pdf")), pdf)?;
    }
    println!(
        "tacet {} visual-suite OK: 7 staff/TAB/drum + 5 jianpu/dual/staff-tab scores audited (0 collisions) -> {}",
        env!("CARGO_PKG_VERSION"),
        out_dir.display()
    );
    Ok(())
}

/// Loads a `.tacet`, `.abc`, `.musicxml`/`.xml`, `.mxl`, `.mid`/`.midi`, or `.gp`/`.gp3`/`.gp4`/`.gp5` score from disk.
pub fn load_score_from_path(path: &Path) -> Result<ScoreDocument> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "gp" | "gp3" | "gp4" | "gp5" => {
            let bytes =
                fs::read(path).with_context(|| format!("failed to read {}", path.display()))?;
            Ok(import_guitar_pro(&bytes)?)
        }
        "mxl" => {
            let bytes =
                fs::read(path).with_context(|| format!("failed to read {}", path.display()))?;
            Ok(import_mxl(&bytes)?)
        }
        "mid" | "midi" => {
            let bytes =
                fs::read(path).with_context(|| format!("failed to read {}", path.display()))?;
            Ok(import_midi(&bytes)?)
        }
        "musicxml" | "xml" => {
            let raw = fs::read_to_string(path)
                .with_context(|| format!("failed to read {}", path.display()))?;
            Ok(import_musicxml(&raw)?)
        }
        "abc" => {
            let raw = fs::read_to_string(path)
                .with_context(|| format!("failed to read {}", path.display()))?;
            Ok(import_abc(&raw)?)
        }
        _ => {
            let raw = fs::read_to_string(path)
                .with_context(|| format!("failed to read {}", path.display()))?;
            Ok(from_tacet_str(&raw)?)
        }
    }
}

/// Exercises every subsystem end-to-end headlessly to verify v0.1.0 release integrity.
fn run_headless_smoke_test() -> Result<()> {
    // 1. Sample scores + canonical .tacet & ABC round-trips
    let samples = [
        ScoreDocument::sample_ode_to_joy(),
        ScoreDocument::sample_autumn_leaves_etude(),
        ScoreDocument::sample_minuet_two_part(),
        ScoreDocument::sample_acoustic_guitar_tab(),
        ScoreDocument::sample_drum_kit_groove(),
    ];
    for sample in &samples {
        let tacet_text = to_tacet_string(sample)?;
        let decoded = from_tacet_str(&tacet_text)?;
        if decoded.measure_count() != sample.measure_count() {
            bail!("measure count mismatch on .tacet round-trip");
        }
        if !sample.parts[0].initial_clef.is_percussion() && !sample.parts[0].initial_clef.is_tab() {
            let abc_text = export_abc(sample);
            let imported_abc = import_abc(&abc_text)?;
            if imported_abc.measure_count() != sample.measure_count() {
                bail!("measure count mismatch on ABC round-trip");
            }
        }
        let xml = export_musicxml(sample);
        let decoded_xml = import_musicxml(&xml)?;
        if decoded_xml.measure_count() != sample.measure_count() {
            bail!("measure count mismatch on MusicXML round-trip");
        }
        let mid = export_midi(sample);
        let decoded_mid = import_midi(&mid)?;
        if decoded_mid.parts.is_empty() {
            bail!("empty parts on MIDI round-trip");
        }

        // 2. SMuFL Engraving (both Bravura & Petaluma) + SVG + hit-testing + beat cursor
        for theme in [MusicFontTheme::Bravura, MusicFontTheme::Petaluma] {
            let engraved = engrave_score(sample, theme, 92.0);
            if engraved.systems.is_empty() {
                bail!("engraved score produced 0 systems");
            }
            let svg = render_to_svg(&engraved, 11.0);
            if !svg.contains("<svg") || !svg.contains("</svg>") {
                bail!("SVG output invalid");
            }
            let ev0 = sample.parts[0].measures[0].voices[0].events[0];
            let bounds = engraved.systems[0]
                .event_bounds(ev0)
                .context("missing first note hitbox")?;
            let hit = engraved.systems[0]
                .hit_test(PointSp::new(
                    bounds.x + bounds.w * 0.5,
                    bounds.y + bounds.h * 0.5,
                ))
                .context("hit-test missed first note")?;
            let _ = hit;
            engraved
                .cursor_for_global_quarter_beat(1.0)
                .context("cursor interpolation failed")?;
        }
    }
    let staff_tab_eng = engrave_score_with_view(
        &samples[1],
        MusicFontTheme::Bravura,
        92.0,
        NotationViewMode::StaffTab,
    );
    if staff_tab_eng.systems.is_empty()
        || !audit_engraved_score(&samples[1], &staff_tab_eng).is_empty()
    {
        bail!("Staff+TAB dual view smoke audit failed");
    }

    // 3. Pluggable Authoring Dialects: Lily-Relative downstream compensation + Jianpu + VimStep + Undo/Redo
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
    let prev = lily.parse_measure(&ctx, "g4 c d e");
    let (compensated, _) = lily
        .on_midstream_edit(&ctx, "g4 c d e", "e4 c d e", 1, &prev)
        .context("lily-relative downstream compensation failed")?;
    if compensated != "e4 c' d e" {
        bail!("unexpected compensation string: {compensated}");
    }

    let mut doc = ScoreDocument::sample_ode_to_joy();
    let mut history = DocumentHistory::default();
    let mut j_sess =
        InlineSessionState::open(&jianpu, &doc, 0, 0, 0, true).context("open jianpu session")?;
    let (_, _, tx_opt, _) =
        j_sess.apply_user_edit(&jianpu, &doc, "[C] 3 4 5 6".to_owned(), 11, true);
    history.apply(&mut doc, tx_opt.context("jianpu patch tx")?)?;

    let mut vim = VimStepController::default();
    let mut sel = ScoreSelection::default();
    let vim_out = vim.handle_key(
        &KeystrokeInput {
            key: "k".to_owned(),
            shift: false,
            alt: false,
            cmd_or_ctrl: false,
        },
        &mut sel,
        &doc,
    );
    history.apply(&mut doc, vim_out.transaction.context("vim tx")?)?;
    history.undo(&mut doc).context("undo vim tx")?;
    history.redo(&mut doc).context("redo vim tx")?;

    // 4. Audio Engine (graceful headless fallback) + Built-in Piano & Ch-9 Drum DSP synthesis
    let mut piano = BuiltinPianoSynth::new(44_100);
    piano.note_on(60, 100, 0.2);
    let mut l = vec![0.0f32; 512];
    let mut r = vec![0.0f32; 512];
    piano.render(&mut l, &mut r);
    let peak = l.iter().fold(0.0f32, |a, &b| a.max(b.abs()));
    if peak <= 0.01 {
        bail!("piano DSP produced silent audio");
    }
    let mut drum_synth = BuiltinPianoSynth::new(44_100);
    drum_synth.note_on_ch(9, 36, 110, 0.25);
    drum_synth.note_on_ch(9, 42, 95, 0.15);
    let mut dl = vec![0.0f32; 512];
    let mut dr = vec![0.0f32; 512];
    drum_synth.render(&mut dl, &mut dr);
    let drum_peak = dl.iter().fold(0.0f32, |a, &b| a.max(b.abs()));
    if drum_peak <= 0.01 {
        bail!("channel-9 drum kit DSP produced silent audio");
    }
    let engine = AudioEngine::new_headless();
    engine.preview_note(60);

    // 5. v0.4.0 codecs & plugins: MusicXML/MXL, MIDI, PDF, WASM Fixed-Do, WAV.
    let ode = ScoreDocument::sample_ode_to_joy();
    let xml = export_musicxml(&ode);
    let _ = import_musicxml(&xml)?;
    let mxl = export_mxl(&ode)?;
    let _ = import_mxl(&mxl)?;
    let mid = export_midi(&ode);
    let _ = import_midi(&mid)?;
    let gp_bytes = export_gp(&ode)?;
    let gp_rt = import_guitar_pro(&gp_bytes)?;
    if gp_rt.measure_count() != ode.measure_count() {
        bail!(
            "Guitar Pro (.gp) round-trip measure mismatch ({} vs {})",
            gp_rt.measure_count(),
            ode.measure_count()
        );
    }
    let gp5_bytes = export_gp5(&ode);
    let gp5_rt = import_guitar_pro(&gp5_bytes)?;
    if gp5_rt.measure_count() != ode.measure_count() {
        bail!(
            "Guitar Pro 5 (.gp5) round-trip measure mismatch ({} vs {})",
            gp5_rt.measure_count(),
            ode.measure_count()
        );
    }
    let pdf = render_to_pdf(&ode, MusicFontTheme::Bravura, PageLayoutConfig::default());
    if !pdf.starts_with(b"%PDF-1.4\n") {
        bail!("PDF export header invalid");
    }
    let wasm = WasmDialectPlugin::bundled_fixed_do()
        .map_err(|e| anyhow::anyhow!("bundled fixed-do wasm error: {e}"))?;
    let w_res = wasm.parse_measure(
        &DialectContext {
            active_clef: Clef::Treble,
            active_key: KeySignature::new(1),
            active_time: TimeSignature::new(4, 4),
            prev_ending_pitch: None,
            downstream_compensation: false,
            is_pickup: false,
        },
        "1 2 3 4",
    );
    if w_res.events.len() != 4
        || w_res.events[0].kind.primary_pitch() != Some(Pitch::new(DiatonicStep::C, 0, 4))
    {
        bail!("WASM fixed-do plugin failed to map degree 1 -> C4 in G major");
    }
    let wav = render_score_to_wav(&ode, None, 22_050, true)?;
    if !wav.starts_with(b"RIFF") || wav.len() < 10_000 {
        bail!("WAV export invalid");
    }

    println!(
        "tacet {} smoke-test OK: 5 sample scores (incl. Guitar TAB + Drum Kit), Staff+TAB dual, .tacet/ABC/MusicXML/MXL/MIDI round-trips, Bravura+Petaluma SMuFL+SVG+PDF, lily-relative/jianpu/fixed-do-wasm/vim-step, Undo/Redo, WAV & piano/drum DSP ({} peak={peak:.3} drum={drum_peak:.3})",
        env!("CARGO_PKG_VERSION"),
        engine.backend_label
    );
    Ok(())
}

fn parse_cli_view_mode(raw: &str) -> Result<NotationViewMode> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "staff" => Ok(NotationViewMode::Staff),
        "jianpu" => Ok(NotationViewMode::Jianpu),
        "dual" => Ok(NotationViewMode::Dual),
        "staff-tab" | "tab-dual" => Ok(NotationViewMode::StaffTab),
        other => bail!("unsupported --view '{other}' (expected staff, jianpu, dual, or staff-tab)"),
    }
}

#[cfg(test)]
mod real_score_visual_tests {
    use super::parse_cli_view_mode;

    #[test]
    fn cli_view_flag_and_cjk_jianpu_dual_svg_pdf_export_work() {
        assert_eq!(
            parse_cli_view_mode("staff").unwrap(),
            tacet_engraving::NotationViewMode::Staff
        );
        assert_eq!(
            parse_cli_view_mode("jianpu").unwrap(),
            tacet_engraving::NotationViewMode::Jianpu
        );
        assert_eq!(
            parse_cli_view_mode("dual").unwrap(),
            tacet_engraving::NotationViewMode::Dual
        );
        assert_eq!(
            parse_cli_view_mode("staff-tab").unwrap(),
            tacet_engraving::NotationViewMode::StaffTab
        );
        assert_eq!(
            parse_cli_view_mode("tab-dual").unwrap(),
            tacet_engraving::NotationViewMode::StaffTab
        );
        assert!(parse_cli_view_mode("invalid").is_err());

        let doc = tacet_engraving::build_visual_torture_score();
        for mode in [
            tacet_engraving::NotationViewMode::Jianpu,
            tacet_engraving::NotationViewMode::Dual,
        ] {
            let engraved = tacet_engraving::engrave_score_with_view(
                &doc,
                tacet_engraving::MusicFontTheme::Bravura,
                92.0,
                mode,
            );
            assert!(
                tacet_engraving::audit_engraved_score(&doc, &engraved).is_empty(),
                "torture CJK score collision in {mode:?}"
            );
            let svg = tacet_engraving::render_to_svg(&engraved, 11.5);
            assert!(svg.contains("<svg") && svg.contains("</svg>"));
            assert!(svg.contains("月光练习曲"), "SVG must contain CJK title");
            assert!(svg.contains("1 = bB") || svg.contains("1=bB"));
            assert!(svg.contains("<path"));

            let pdf = tacet_engraving::render_to_pdf_with_view(
                &doc,
                tacet_engraving::MusicFontTheme::Bravura,
                tacet_engraving::PageLayoutConfig::default(),
                mode,
            );
            assert!(pdf.starts_with(b"%PDF-1.4\n"));
            assert!(pdf.windows(5).any(|w| w == b"%%EOF"));
            assert!(pdf.len() > 2_000);

            let png = tacet_engraving::render_to_png_sheet_with_view(
                &doc,
                tacet_engraving::MusicFontTheme::Bravura,
                tacet_engraving::PageLayoutConfig::default(),
                mode,
            );
            assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
            assert!(png.len() > 20_000);
        }
    }

    #[test]
    fn local_real_piano_scores_engrave_without_collisions_across_staff_jianpu_and_dual() {
        let scores_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scores");
        for file_name in ["theme-of-one-punch-man-ballad.tacet", "dearest-drop.tacet"] {
            let path = scores_dir.join(file_name);
            if !path.exists() {
                continue;
            }
            let raw = std::fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
            let doc = tacet_format::from_tacet_str(&raw)
                .unwrap_or_else(|e| panic!("failed to parse {}: {e}", path.display()));

            for mode in [
                tacet_engraving::NotationViewMode::Staff,
                tacet_engraving::NotationViewMode::Jianpu,
                tacet_engraving::NotationViewMode::Dual,
            ] {
                let engraved = tacet_engraving::engrave_score_with_view(
                    &doc,
                    tacet_engraving::MusicFontTheme::Bravura,
                    88.0,
                    mode,
                );
                let violations = tacet_engraving::audit_engraved_score(&doc, &engraved);
                assert!(
                    violations.is_empty(),
                    "{file_name} failed {mode:?} audit @ 88sp ({} violations):\n{:#?}",
                    violations.len(),
                    &violations[..violations.len().min(10)]
                );
                let ttf_violations = tacet_engraving::audit_engraved_score_with_measurer(
                    &doc,
                    &engraved,
                    tacet_engraving::measure_embedded_text_bbox_sp,
                );
                assert!(
                    ttf_violations.is_empty(),
                    "{file_name} failed {mode:?} embedded-TTF audit @ 88sp ({} violations):\n{:#?}",
                    ttf_violations.len(),
                    &ttf_violations[..ttf_violations.len().min(10)]
                );
                let aesthetic_violations =
                    tacet_engraving::audit_typographic_aesthetics(&doc, &engraved);
                assert!(
                    aesthetic_violations.is_empty(),
                    "{file_name} failed {mode:?} aesthetics lint @ 88sp ({} violations):\n{:#?}",
                    aesthetic_violations.len(),
                    &aesthetic_violations[..aesthetic_violations.len().min(10)]
                );

                let pages = tacet_engraving::paginate_score_with_view(
                    &doc,
                    tacet_engraving::MusicFontTheme::Bravura,
                    tacet_engraving::PageLayoutConfig::default(),
                    mode,
                );
                let page_violations = tacet_engraving::audit_paginated_score(&doc, &pages);
                assert!(
                    page_violations.is_empty(),
                    "{file_name} failed {mode:?} paginated A4 audit ({} violations):\n{:#?}",
                    page_violations.len(),
                    &page_violations[..page_violations.len().min(10)]
                );
            }
        }
    }
}
