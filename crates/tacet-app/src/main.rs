//! Tacet desktop studio entrypoint (GPUI 0.3 + CLI utilities).

mod cli;
mod inline_input;
mod score_canvas;
mod studio;
mod theme;

use std::borrow::Cow;

use gpui::{prelude::*, px, size, App, Bounds, TitlebarOptions, WindowBounds, WindowOptions};
use gpui_platform::application;
use tacet_ir::ScoreDocument;

use crate::cli::{handle_cli_args, load_score_from_path, CliAction};
use crate::inline_input::bind_inline_input_keys;
use crate::studio::{bind_studio_keys, TacetStudio};

const BRAVURA_OTF: &[u8] = include_bytes!("../../../assets/fonts/Bravura.otf");
const PETALUMA_OTF: &[u8] = include_bytes!("../../../assets/fonts/Petaluma.otf");

fn main() -> anyhow::Result<()> {
    let open_path = match handle_cli_args()? {
        CliAction::ExitOk => return Ok(()),
        CliAction::LaunchGui(path) => path,
    };

    let initial_doc = match &open_path {
        Some(path) => load_score_from_path(path)?,
        None => ScoreDocument::sample_autumn_leaves_etude(),
    };

    application().run(move |cx: &mut App| {
        cx.text_system()
            .add_fonts(vec![
                Cow::Borrowed(BRAVURA_OTF),
                Cow::Borrowed(PETALUMA_OTF),
            ])
            .expect("failed to register bundled SMuFL music fonts");

        bind_inline_input_keys(cx);
        bind_studio_keys(cx);

        let bounds = Bounds::centered(None, size(px(1280.0), px(840.0)), cx);
        let initial_doc_for_win = initial_doc.clone();
        let open_path_for_win = open_path.clone();

        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Tacet — Live WYSIWYM Score Studio".into()),
                    ..Default::default()
                }),
                focus: true,
                ..Default::default()
            },
            move |window, cx| {
                cx.new(|cx| TacetStudio::new(initial_doc_for_win, open_path_for_win, window, cx))
            },
        )
        .detach_and_log_err(cx);

        cx.on_window_closed(|cx, _| cx.quit()).detach();
        cx.activate(true);
    });

    Ok(())
}
