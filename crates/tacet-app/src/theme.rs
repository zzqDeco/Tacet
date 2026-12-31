use gpui::Hsla;
use tacet_engraving::{ColorRole, MusicFontTheme};
use tacet_i18n::{bundle, Locale};

pub use tacet_ui::{prefers_serif_latin, ThemeVariant as StudioTheme, UiTheme};

/// Domain-specific extensions on `tacet_ui::ThemeVariant` that depend on `tacet-i18n` or
/// `tacet-engraving` (kept in `tacet-app` so `tacet-ui` remains strictly GPUI-only).
pub trait StudioThemeAppExt {
    fn localized_name(self, locale: Locale) -> &'static str;
    fn music_font_theme(self) -> MusicFontTheme;
}

impl StudioThemeAppExt for StudioTheme {
    fn localized_name(self, locale: Locale) -> &'static str {
        let m = &bundle(locale).modes;
        match self {
            Self::ClassicEngraving => m.theme_classic.as_str(),
            Self::RealBookJazz => m.theme_realbook.as_str(),
            Self::MidnightStudio => m.theme_midnight.as_str(),
        }
    }

    fn music_font_theme(self) -> MusicFontTheme {
        match self {
            Self::ClassicEngraving | Self::MidnightStudio => MusicFontTheme::Bravura,
            Self::RealBookJazz => MusicFontTheme::Petaluma,
        }
    }
}

/// Maps a headless `tacet-engraving::ColorRole` onto the active `tacet-ui` `ScoreInkTokens`.
pub fn color_for_engraving_role(ink: &tacet_ui::ScoreInkTokens, role: ColorRole) -> Hsla {
    match role {
        ColorRole::StaffLine => ink.staff_line,
        ColorRole::Ink => ink.ink,
        ColorRole::ChordSymbol => ink.chord,
        ColorRole::Lyric => ink.lyric,
        ColorRole::Dynamic => ink.dynamic,
        ColorRole::MeasureNumber => ink.measure_num,
        ColorRole::Subtle => ink.subtle_guide,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    fn workspace_root() -> &'static Path {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .expect("tacet-app sits at <workspace>/crates/tacet-app")
    }

    #[test]
    fn crate_dependency_boundaries_preserve_decoupling() {
        let root = workspace_root();

        // 1. `tacet-ui` must depend exclusively on `gpui` (zero domain, engine, or i18n deps).
        let ui_toml = fs::read_to_string(root.join("crates/tacet-ui/Cargo.toml"))
            .expect("read crates/tacet-ui/Cargo.toml");
        let ui_deps_section = ui_toml
            .split("[dependencies]")
            .nth(1)
            .unwrap_or("")
            .split("\n[")
            .next()
            .unwrap_or("");
        for forbidden in [
            "tacet-ir",
            "tacet-engraving",
            "tacet-dialects",
            "tacet-audio",
            "tacet-format",
            "tacet-i18n",
            "tacet-authoring-api",
            "tacet-synth-protocol",
        ] {
            assert!(
                !ui_deps_section.contains(forbidden),
                "crates/tacet-ui must never depend on domain crate `{forbidden}`"
            );
        }
        assert!(
            ui_deps_section.contains("gpui"),
            "crates/tacet-ui must declare its gpui dependency"
        );

        // 2. Domain/engine crates must never depend on `tacet-ui` or `gpui`.
        for headless_crate in [
            "tacet-ir",
            "tacet-engraving",
            "tacet-format",
            "tacet-audio",
            "tacet-dialects",
            "tacet-authoring-api",
            "tacet-i18n",
        ] {
            let manifest_path = root.join("crates").join(headless_crate).join("Cargo.toml");
            let manifest = fs::read_to_string(&manifest_path)
                .unwrap_or_else(|e| panic!("read {}: {e}", manifest_path.display()));
            assert!(
                !manifest.contains("tacet-ui"),
                "{headless_crate} must never depend on tacet-ui"
            );
            assert!(
                !manifest.contains("gpui"),
                "{headless_crate} must never depend on gpui"
            );
        }
    }

    #[test]
    fn studio_views_use_tacet_ui_tokens_without_raw_visual_magic_values() {
        let studio_dir = workspace_root().join("crates/tacet-app/src/studio");
        let forbidden_patterns = [
            ".opacity(",
            ".rounded_sm()",
            ".rounded_md()",
            ".rounded_lg()",
            ".rounded_xl()",
            ".rounded(px(",
            ".rounded_l(px(",
            ".text_size(px(",
            "\"Menlo\"",
            "\"Georgia\"",
            "gpui::hsla(",
            "gpui::rgb(",
            "gpui::rgba(",
        ];

        let mut violations = Vec::new();
        for entry in fs::read_dir(&studio_dir).expect("read studio directory") {
            let path = entry.expect("dir entry").path();
            if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                continue;
            }
            let src = fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
            let prod_code = src.split("#[cfg(test)]").next().unwrap_or(&src);
            for (line_idx, line) in prod_code.lines().enumerate() {
                let trimmed = line.trim();
                if trimmed.starts_with("//") {
                    continue;
                }
                for pat in forbidden_patterns {
                    if line.contains(pat) {
                        violations.push(format!(
                            "{}:{}: forbidden raw visual token `{pat}` -> {}",
                            path.file_name().unwrap_or_default().to_string_lossy(),
                            line_idx + 1,
                            trimmed
                        ));
                    }
                }
            }
        }

        assert!(
            violations.is_empty(),
            "Studio views must use tacet-ui tokens/components instead of raw visual literals:\n{}",
            violations.join("\n")
        );
    }
}
