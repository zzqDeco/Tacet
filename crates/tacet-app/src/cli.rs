use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use tacet_audio::{AudioEngine, BuiltinPianoSynth};
use tacet_authoring_api::{
    DialectContext, InlineSessionState, KeystrokeInput, ModalInputController, ScoreSelection,
    TextDialect,
};
use tacet_dialects::{JianpuDialect, LilyRelativeDialect, VimStepController};
use tacet_engraving::{engrave_score, render_to_svg, MusicFontTheme, PointSp};
use tacet_format::{export_abc, from_tacet_str, import_abc, to_tacet_string};
use tacet_i18n::Locale;
use tacet_ir::{
    Clef, DiatonicStep, DocumentHistory, KeySignature, Pitch, ScoreDocument, TimeSignature,
};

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
             USAGE:\n  tacet [SCORE_FILE] [--lang zh-CN|en-US|ja-JP|ko-KR|fr-FR|de-DE]\n  tacet --export-svg <INPUT.tacet|INPUT.abc> <OUTPUT.svg>\n  tacet --smoke-test\n  tacet --ui-self-test [--lang zh-CN|en-US|ja-JP|ko-KR|fr-FR|de-DE]\n  tacet --version",
            env!("CARGO_PKG_VERSION")
        );
        return Ok(CliAction::ExitOk);
    }

    let mut cli_locale: Option<Locale> = None;
    let mut i = 0;
    let mut positional: Option<PathBuf> = None;
    while i < args.len() {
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
        let engraved = engrave_score(&doc, MusicFontTheme::Bravura, 92.0);
        let svg = render_to_svg(&engraved, 11.5);
        fs::write(output, svg).with_context(|| format!("failed to write SVG to {output}"))?;
        println!("Exported SVG -> {output}");
        return Ok(CliAction::ExitOk);
    }

    Ok(CliAction::LaunchGui {
        path: positional,
        locale: cli_locale,
    })
}

/// Loads either a `.tacet` canonical score or an `.abc` file from disk.
pub fn load_score_from_path(path: &Path) -> Result<ScoreDocument> {
    let raw =
        fs::read_to_string(path).with_context(|| format!("failed to read {}", path.display()))?;
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext == "abc" {
        Ok(import_abc(&raw)?)
    } else {
        Ok(from_tacet_str(&raw)?)
    }
}

/// Exercises every subsystem end-to-end headlessly to verify v0.1.0 release integrity.
fn run_headless_smoke_test() -> Result<()> {
    // 1. Sample scores + canonical .tacet & ABC round-trips
    let samples = [
        ScoreDocument::sample_ode_to_joy(),
        ScoreDocument::sample_autumn_leaves_etude(),
        ScoreDocument::sample_minuet_two_part(),
    ];
    for sample in &samples {
        let tacet_text = to_tacet_string(sample)?;
        let decoded = from_tacet_str(&tacet_text)?;
        if decoded.measure_count() != sample.measure_count() {
            bail!("measure count mismatch on .tacet round-trip");
        }
        let abc_text = export_abc(sample);
        let imported_abc = import_abc(&abc_text)?;
        if imported_abc.measure_count() != sample.measure_count() {
            bail!("measure count mismatch on ABC round-trip");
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

    // 3. Pluggable Authoring Dialects: Lily-Relative downstream compensation + Jianpu + VimStep + Undo/Redo
    let lily = LilyRelativeDialect;
    let jianpu = JianpuDialect;
    let ctx = DialectContext {
        active_clef: Clef::Treble,
        active_key: KeySignature::new(0),
        active_time: TimeSignature::new(4, 4),
        prev_ending_pitch: Some(Pitch::new(DiatonicStep::G, 0, 4)),
        downstream_compensation: true,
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

    // 4. Audio Engine (graceful headless fallback) + Built-in Piano DSP synthesis
    let mut piano = BuiltinPianoSynth::new(44_100);
    piano.note_on(60, 100, 0.2);
    let mut l = vec![0.0f32; 512];
    let mut r = vec![0.0f32; 512];
    piano.render(&mut l, &mut r);
    let peak = l.iter().fold(0.0f32, |a, &b| a.max(b.abs()));
    if peak <= 0.01 {
        bail!("piano DSP produced silent audio");
    }
    let engine = AudioEngine::new_headless();
    engine.preview_note(60);

    println!(
        "tacet {} smoke-test OK: 3 sample scores, .tacet & ABC round-trips, Bravura+Petaluma SMuFL engraving+SVG, lily-relative downstream guard, jianpu movable-do, vim-step, Undo/Redo, piano DSP ({} peak={peak:.3})",
        env!("CARGO_PKG_VERSION"),
        engine.backend_label
    );
    Ok(())
}
