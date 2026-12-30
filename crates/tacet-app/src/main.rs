//! Tacet desktop studio entrypoint (GPUI 0.3 + CLI utilities).

#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod autosave;
mod cli;
mod icon_gen;
mod inline_input;
#[cfg(target_os = "macos")]
mod macos_guard;
mod prefs;
mod score_canvas;
mod session;
mod studio;
mod tab;
mod theme;
mod ui_icons;
mod ui_test;
mod workspace_fs;

use std::backtrace::Backtrace;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use gpui::{
    point, prelude::*, px, size, App, Bounds, TitlebarOptions, WindowBounds, WindowOptions,
};
use gpui_platform::application;
use tacet_ir::ScoreDocument;

use crate::cli::{handle_cli_args, load_score_from_path, CliAction};
use crate::inline_input::bind_inline_input_keys;
use crate::session::WorkspaceSession;
use crate::studio::{bind_studio_keys, QuitApp, StudioLaunchOptions, TacetStudio};

fn default_panic_log_dir() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var_os("HOME").map(PathBuf::from)?;
        Some(home.join("Library").join("Logs").join("Tacet"))
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
            return Some(local.join("Tacet").join("Logs"));
        }
        let appdata = std::env::var_os("APPDATA").map(PathBuf::from)?;
        Some(appdata.join("Tacet").join("Logs"))
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        if let Some(state) = std::env::var_os("XDG_STATE_HOME").map(PathBuf::from) {
            return Some(state.join("tacet").join("logs"));
        }
        let home = std::env::var_os("HOME").map(PathBuf::from)?;
        Some(home.join(".local").join("state").join("tacet").join("logs"))
    }
}

fn install_panic_log_hook() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(log_dir) = default_panic_log_dir() {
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

fn decode_file_url_path(url: &str) -> Option<PathBuf> {
    let raw = url.strip_prefix("file://")?;
    let stripped = raw.strip_prefix("localhost").unwrap_or(raw);
    let mut bytes = Vec::with_capacity(stripped.len());
    let src = stripped.as_bytes();
    let mut i = 0;
    while i < src.len() {
        if src[i] == b'%' && i + 2 < src.len() {
            if let Ok(hex) = std::str::from_utf8(&src[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    bytes.push(val);
                    i += 3;
                    continue;
                }
            }
        }
        bytes.push(src[i]);
        i += 1;
    }
    let path = PathBuf::from(String::from_utf8_lossy(&bytes).into_owned());
    path.exists().then_some(path)
}

#[cfg(all(target_os = "windows", not(debug_assertions)))]
fn attach_parent_console_if_cli() {
    if std::env::args_os().len() <= 1 {
        return;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn AttachConsole(dw_process_id: u32) -> i32;
    }
    // `ATTACH_PARENT_PROCESS` (`(DWORD)-1`) attaches stdout/stderr to an interactive
    // parent terminal when invoked with CLI flags while keeping GUI launches console-free.
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
    // SAFETY: `AttachConsole(ATTACH_PARENT_PROCESS)` is a standard Win32 kernel32 call with
    // no pointer arguments; a zero return value (no parent console) is safely ignored.
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

fn main() -> anyhow::Result<()> {
    #[cfg(all(target_os = "windows", not(debug_assertions)))]
    attach_parent_console_if_cli();
    install_panic_log_hook();

    let (open_path, cli_locale, ui_self_test) = match handle_cli_args()? {
        CliAction::ExitOk => return Ok(()),
        CliAction::LaunchGui { path, locale } => (path, locale, false),
        CliAction::LaunchUiSelfTest { locale } => (None, locale, true),
    };

    if ui_self_test {
        // Hard watchdog prevents CI or local self-tests from hanging indefinitely.
        std::thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_secs(60));
            eprintln!("tacet ui-self-test FAILED: timed out after 60s");
            std::process::exit(1);
        });
    }

    let initial_doc = match &open_path {
        Some(path) => load_score_from_path(path)?,
        None => ScoreDocument::sample_autumn_leaves_etude(),
    };

    let (open_url_tx, open_url_rx) = async_channel::unbounded::<PathBuf>();
    let app = application();
    app.on_open_urls(move |urls| {
        for url in urls {
            if let Some(p) = decode_file_url_path(&url) {
                let _ = open_url_tx.try_send(p);
            }
        }
    });

    app.run(move |cx: &mut App| {
        let _ = cx.text_system().add_fonts(vec![std::borrow::Cow::Borrowed(
            tacet_engraving::EMBEDDED_TEXT_TTF,
        )]);
        bind_inline_input_keys(cx);
        bind_studio_keys(cx);
        cx.on_action(|_: &QuitApp, cx| cx.quit());

        let window_bounds = if ui_self_test {
            WindowBounds::Windowed(Bounds::centered(None, size(px(1360.0), px(860.0)), cx))
        } else {
            WorkspaceSession::load()
                .and_then(|s| s.window_bounds)
                .and_then(|wb| wb.to_gpui())
                .unwrap_or_else(|| {
                    WindowBounds::Windowed(Bounds::centered(None, size(px(1360.0), px(860.0)), cx))
                })
        };
        let initial_doc_for_win = initial_doc.clone();
        let open_path_for_win = open_path.clone();

        cx.open_window(
            WindowOptions {
                window_bounds: Some(window_bounds),
                titlebar: Some(TitlebarOptions {
                    title: Some("Tacet — WYSIWYM Score Studio".into()),
                    appears_transparent: cfg!(target_os = "macos"),
                    traffic_light_position: cfg!(target_os = "macos")
                        .then(|| point(px(14.0), px(12.0))),
                }),
                app_owns_titlebar_drag: cfg!(target_os = "macos"),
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
                    enable_disk_watcher: !ui_self_test,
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
                if !ui_self_test {
                    let studio_for_close = studio.clone();
                    window.on_window_should_close(cx, move |window, cx| {
                        studio_for_close.update(cx, |s, _| {
                            s.flush_workspace_session(Some(window));
                        });
                        true
                    });
                    let studio_for_quit = studio.downgrade();
                    cx.on_app_quit(move |cx| {
                        let _ = studio_for_quit.update(cx, |s, _| {
                            s.flush_workspace_session(None);
                        });
                        async {}
                    })
                    .detach();
                }
                let studio_for_urls = studio.clone();
                let url_rx = open_url_rx.clone();
                window
                    .spawn(cx, async move |cx| {
                        while let Ok(path) = url_rx.recv().await {
                            let _ = cx.update(|window, cx| {
                                studio_for_urls.update(cx, |s, cx| {
                                    let _ = s.open_path_in_tab(path, window, cx);
                                });
                                cx.activate(true);
                            });
                        }
                    })
                    .detach();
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
