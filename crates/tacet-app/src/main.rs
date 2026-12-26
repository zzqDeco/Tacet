//! Tacet desktop studio entrypoint (GPUI 0.3 + CLI utilities).

mod cli;
mod i18n;
mod inline_input;
#[cfg(target_os = "macos")]
mod macos_guard;
mod manual;
mod prefs;
mod score_canvas;
mod studio;
mod tab;
mod theme;
mod ui_test;

use std::backtrace::Backtrace;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use gpui::{prelude::*, px, size, App, Bounds, TitlebarOptions, WindowBounds, WindowOptions};
use gpui_platform::application;
use tacet_ir::ScoreDocument;

use crate::cli::{handle_cli_args, load_score_from_path, CliAction};
use crate::inline_input::bind_inline_input_keys;
use crate::studio::{bind_studio_keys, QuitApp, StudioLaunchOptions, TacetStudio};

fn install_panic_log_hook() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            let log_dir = home.join("Library").join("Logs").join("Tacet");
            if fs::create_dir_all(&log_dir).is_ok() {
                let log_path = log_dir.join("panic.log");
                if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(log_path) {
                    let ts = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    let bt = Backtrace::force_capture();
                    let _ = writeln!(
                        file,
                        "=== Tacet {} panic (unix={ts}) ===\n{info}\nBacktrace:\n{bt}\n",
                        env!("CARGO_PKG_VERSION")
                    );
                }
            }
        }
        prev(info);
    }));
}

fn main() -> anyhow::Result<()> {
    install_panic_log_hook();

    let (open_path, cli_locale, ui_self_test) = match handle_cli_args()? {
        CliAction::ExitOk => return Ok(()),
        CliAction::LaunchGui { path, locale } => (path, locale, false),
        CliAction::LaunchUiSelfTest { locale } => (None, locale, true),
    };

    if ui_self_test {
        // Hard watchdog prevents CI or local self-tests from hanging indefinitely.
        std::thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_secs(30));
            eprintln!("tacet ui-self-test FAILED: timed out after 30s");
            std::process::exit(1);
        });
    }

    let initial_doc = match &open_path {
        Some(path) => load_score_from_path(path)?,
        None => ScoreDocument::sample_autumn_leaves_etude(),
    };

    application().run(move |cx: &mut App| {
        bind_inline_input_keys(cx);
        bind_studio_keys(cx);
        cx.on_action(|_: &QuitApp, cx| cx.quit());

        let bounds = Bounds::centered(None, size(px(1360.0), px(860.0)), cx);
        let initial_doc_for_win = initial_doc.clone();
        let open_path_for_win = open_path.clone();

        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Tacet — WYSIWYM Score Studio".into()),
                    ..Default::default()
                }),
                focus: !ui_self_test,
                ..Default::default()
            },
            move |window, cx| {
                #[cfg(target_os = "macos")]
                macos_guard::install_gpui_text_input_guards();

                let launch = StudioLaunchOptions {
                    headless_audio: ui_self_test && std::env::var_os("CI").is_some(),
                    persist_prefs: !ui_self_test,
                    locale_override: cli_locale,
                };
                let studio = cx.new(|cx| {
                    TacetStudio::new_with_options(
                        initial_doc_for_win,
                        open_path_for_win,
                        launch,
                        window,
                        cx,
                    )
                });
                if ui_self_test {
                    ui_test::spawn_ui_self_test(studio.clone(), window, cx);
                }
                studio
            },
        )
        .detach_and_log_err(cx);

        cx.on_window_closed(|cx, _| cx.quit()).detach();
        if !ui_self_test {
            cx.activate(true);
        }
    });

    Ok(())
}
