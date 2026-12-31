//! Solutions B & C1: `resvg` + `tiny-skia` multi-layer pixel alpha-mask collision auditor,
//! rendered note hitbox non-empty ink-density verification, and cross-platform deterministic
//! Golden PNG visual snapshot regression (SSIM + pixel diff) powered by bundled `Tuffy.ttf`.

use std::fmt::Write as _;
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use num_rational::Ratio;
use smufl::Glyph;
use tacet_engraving::{
    audit_engraved_score, audit_engraved_score_with_measurer, audit_typographic_aesthetics,
    build_visual_torture_score, engrave_score_with_options, engrave_score_with_view,
    measure_embedded_text_bbox_sp, outline_embedded_text_glyphs, outline_smufl_glyph,
    render_to_svg, ColorRole, DrawPrimitive, EngraveOptions, EngravedScore, EngravedSystem,
    HitTarget, MusicFontTheme, NotationViewMode, PathCmdSp, PointSp, EMBEDDED_TEXT_TTF,
};
use tacet_ir::{
    ArticulationSet, Clef, DiatonicStep, DynamicMark, EventKind, GraceNote, KeySignature,
    LyricToken, MeasureAttributes, MeasureRepeat, NoteData, OrnamentSet, Pitch, ScoreDocument,
    ScoreMetadata, SlurRole, SpannerKind, TimeSignature, TimedEvent, Voice,
};

fn deterministic_usvg_options() -> usvg::Options<'static> {
    let mut opt = usvg::Options::default();
    opt.fontdb_mut().load_font_data(EMBEDDED_TEXT_TTF.to_vec());
    opt.fontdb_mut().set_serif_family("Tuffy");
    opt.fontdb_mut().set_sans_serif_family("Tuffy");
    opt.font_family = "Tuffy".to_owned();
    opt
}

fn rasterize_svg_to_pixmap(
    svg_str: &str,
    opt: &usvg::Options<'_>,
    transparent_bg: bool,
) -> tiny_skia::Pixmap {
    let tree = usvg::Tree::from_str(svg_str, opt).expect("usvg parse generated SVG");
    let size = tree.size().to_int_size();
    let mut pixmap = tiny_skia::Pixmap::new(size.width().max(1), size.height().max(1))
        .expect("allocate tiny_skia Pixmap");
    if !transparent_bg {
        pixmap.fill(tiny_skia::Color::from_rgba8(0xFA, 0xF8, 0xF5, 0xFF));
    }
    resvg::render(&tree, tiny_skia::Transform::default(), &mut pixmap.as_mut());
    pixmap
}

fn escape_xml(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn format_path_d(commands: &[PathCmdSp], px_per_sp: f32) -> String {
    let mut d = String::new();
    for cmd in commands {
        match *cmd {
            PathCmdSp::MoveTo(p) => {
                let _ = write!(d, "M {:.2} {:.2} ", p.x * px_per_sp, p.y * px_per_sp);
            }
            PathCmdSp::LineTo(p) => {
                let _ = write!(d, "L {:.2} {:.2} ", p.x * px_per_sp, p.y * px_per_sp);
            }
            PathCmdSp::CubicTo { ctrl1, ctrl2, to } => {
                let _ = write!(
                    d,
                    "C {:.2} {:.2}, {:.2} {:.2}, {:.2} {:.2} ",
                    ctrl1.x * px_per_sp,
                    ctrl1.y * px_per_sp,
                    ctrl2.x * px_per_sp,
                    ctrl2.y * px_per_sp,
                    to.x * px_per_sp,
                    to.y * px_per_sp
                );
            }
            PathCmdSp::Close => d.push_str("Z "),
        }
    }
    d.trim().to_owned()
}

/// Renders a selected subset of `DrawPrimitive`s from one `EngravedSystem` onto a transparent
/// SVG canvas in solid `#000000` so `resvg` produces an exact anti-aliased alpha ink mask.
fn render_primitives_layer_svg(
    font_theme: MusicFontTheme,
    sys: &EngravedSystem,
    prims: &[&DrawPrimitive],
    px_per_sp: f32,
    use_system_cjk: bool,
) -> String {
    let w = (sys.width_sp * px_per_sp).ceil().max(1.0);
    let h = (sys.height_sp * px_per_sp).ceil().max(1.0);
    let font_fam = if use_system_cjk {
        "Tuffy, 'Songti SC', 'Hiragino Sans GB', 'PingFang SC', 'Noto Sans CJK SC', serif"
    } else {
        "Tuffy, serif"
    };
    let mut svg = String::with_capacity(16 * 1024);
    let _ = writeln!(
        svg,
        r#"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="{w:.0}" height="{h:.0}" viewBox="0 0 {w:.0} {h:.0}">"#
    );
    for prim in prims {
        match prim {
            DrawPrimitive::Rect { rect_sp, .. } => {
                let _ = writeln!(
                    svg,
                    r##"  <rect x="{:.2}" y="{:.2}" width="{:.2}" height="{:.2}" fill="#000000"/>"##,
                    rect_sp.x * px_per_sp,
                    rect_sp.y * px_per_sp,
                    rect_sp.w * px_per_sp,
                    (rect_sp.h * px_per_sp).max(0.8),
                );
            }
            DrawPrimitive::FilledPath { commands, .. } => {
                let d = format_path_d(commands, px_per_sp);
                let _ = writeln!(
                    svg,
                    r##"  <path d="{d}" fill="#000000" fill-rule="nonzero"/>"##
                );
            }
            DrawPrimitive::SmuflGlyph {
                pos_sp,
                codepoint,
                scale,
                ..
            } => {
                if let Some(commands) = outline_smufl_glyph(font_theme, *codepoint, *pos_sp, *scale)
                {
                    let d = format_path_d(&commands, px_per_sp);
                    let _ = writeln!(
                        svg,
                        r##"  <path d="{d}" fill="#000000" fill-rule="nonzero"/>"##
                    );
                }
            }
            DrawPrimitive::TextLabel {
                pos_sp,
                text,
                size_sp,
                bold,
                italic,
                ..
            } => {
                let weight = if *bold { "700" } else { "400" };
                let style = if *italic { "italic" } else { "normal" };
                let _ = writeln!(
                    svg,
                    r##"  <text x="{:.2}" y="{:.2}" font-family="{font_fam}" font-size="{:.2}" font-weight="{weight}" font-style="{style}" fill="#000000">{}</text>"##,
                    pos_sp.x * px_per_sp,
                    pos_sp.y * px_per_sp,
                    size_sp * px_per_sp,
                    escape_xml(text),
                );
            }
        }
    }
    svg.push_str("</svg>\n");
    svg
}

fn save_pixmap_png(pixmap: &tiny_skia::Pixmap, path: &Path) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let file = File::create(path).unwrap_or_else(|e| panic!("create {}: {e}", path.display()));
    let w = BufWriter::new(file);
    let mut encoder = png::Encoder::new(w, pixmap.width(), pixmap.height());
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("write PNG header");
    // Un-premultiply tiny_skia premultiplied RGBA8 for standard PNG encoding.
    let mut raw = vec![0u8; (pixmap.width() * pixmap.height() * 4) as usize];
    for (i, p) in pixmap.pixels().iter().enumerate() {
        let a = p.alpha();
        let (r, g, b) = if a == 0 {
            (0, 0, 0)
        } else if a == 255 {
            (p.red(), p.green(), p.blue())
        } else {
            let af = f32::from(a) / 255.0;
            (
                (f32::from(p.red()) / af).round().clamp(0.0, 255.0) as u8,
                (f32::from(p.green()) / af).round().clamp(0.0, 255.0) as u8,
                (f32::from(p.blue()) / af).round().clamp(0.0, 255.0) as u8,
            )
        };
        raw[i * 4] = r;
        raw[i * 4 + 1] = g;
        raw[i * 4 + 2] = b;
        raw[i * 4 + 3] = a;
    }
    writer.write_image_data(&raw).expect("write PNG pixel data");
}

fn load_png_rgba(path: &Path) -> (u32, u32, Vec<u8>) {
    let file = File::open(path).unwrap_or_else(|e| panic!("open golden {}: {e}", path.display()));
    let decoder = png::Decoder::new(std::io::BufReader::new(file));
    let mut reader = decoder.read_info().expect("read PNG header");
    let mut buf = vec![0u8; reader.output_buffer_size().expect("PNG buffer size")];
    let info = reader.next_frame(&mut buf).expect("decode PNG frame");
    buf.truncate(info.buffer_size());
    assert_eq!(info.color_type, png::ColorType::Rgba);
    (info.width, info.height, buf)
}

/// Audits one pure Jianpu `EngravedSystem` via 5 mutually-disjoint transparent pixel alpha masks
/// rasterized by `resvg` at `px_per_sp = 20.0`. Any pixel where two distinct layers both have
/// `alpha > 36` indicates a real rendered pixel touch/collision.
fn audit_jianpu_system_pixel_layers(
    name: &str,
    score: &EngravedScore,
    sys: &EngravedSystem,
    opt: &usvg::Options<'_>,
    use_system_cjk: bool,
) {
    let px_per_sp = 20.0f32;
    let mut text_items: Vec<(i32, i32, &DrawPrimitive)> = Vec::new();
    let mut dots_and_lines: Vec<&DrawPrimitive> = Vec::new();
    let mut curves_and_symbols: Vec<&DrawPrimitive> = Vec::new();
    let mut vertical_barlines: Vec<&DrawPrimitive> = Vec::new();

    for prim in &sys.primitives {
        match prim {
            DrawPrimitive::TextLabel { pos_sp, .. } => {
                text_items.push((
                    (pos_sp.y * 2.0).round() as i32,
                    (pos_sp.x * 10.0).round() as i32,
                    prim,
                ));
            }
            DrawPrimitive::Rect { rect_sp, .. } => {
                if rect_sp.h >= 1.80 && rect_sp.w <= 0.45 {
                    vertical_barlines.push(prim);
                } else {
                    dots_and_lines.push(prim);
                }
            }
            DrawPrimitive::FilledPath { commands, .. } => {
                if commands.len() == 6 {
                    dots_and_lines.push(prim);
                } else {
                    curves_and_symbols.push(prim);
                }
            }
            DrawPrimitive::SmuflGlyph { .. } => {
                curves_and_symbols.push(prim);
            }
        }
    }

    text_items.sort_by_key(|(yb, xb, _)| (*yb, *xb));
    let mut even_text = Vec::new();
    let mut odd_text = Vec::new();
    for (idx, (_, _, p)) in text_items.into_iter().enumerate() {
        if idx % 2 == 0 {
            even_text.push(p);
        } else {
            odd_text.push(p);
        }
    }

    let layers: [(&str, Vec<&DrawPrimitive>); 5] = [
        ("EvenText", even_text),
        ("OddText", odd_text),
        ("DotsAndLines", dots_and_lines),
        ("CurvesAndSymbols", curves_and_symbols),
        ("VerticalBarlines", vertical_barlines),
    ];

    let pixmaps: Vec<(&str, tiny_skia::Pixmap)> = layers
        .iter()
        .map(|(lname, prims)| {
            let svg = render_primitives_layer_svg(
                score.font_theme,
                sys,
                prims,
                px_per_sp,
                use_system_cjk,
            );
            (*lname, rasterize_svg_to_pixmap(&svg, opt, true))
        })
        .collect();

    let w = pixmaps[0].1.width();
    let h = pixmaps[0].1.height();
    for a in 0..pixmaps.len() {
        for b in (a + 1)..pixmaps.len() {
            let pa = pixmaps[a].1.pixels();
            let pb = pixmaps[b].1.pixels();
            let mut overlap_count = 0usize;
            let mut first_hit: Option<(u32, u32)> = None;
            for (idx, (ca, cb)) in pa.iter().zip(pb.iter()).enumerate() {
                if ca.alpha() > 36 && cb.alpha() > 36 {
                    overlap_count += 1;
                    if first_hit.is_none() {
                        first_hit = Some(((idx as u32) % w, (idx as u32) / w));
                    }
                }
            }
            if overlap_count > 0 {
                let (hx, hy) = first_hit.unwrap();
                let mut diag = tiny_skia::Pixmap::new(w, h).unwrap();
                diag.fill(tiny_skia::Color::WHITE);
                let out = diag.pixels_mut();
                for idx in 0..out.len() {
                    let aa = pa[idx].alpha();
                    let ab = pb[idx].alpha();
                    if aa > 36 && ab > 36 {
                        out[idx] = tiny_skia::ColorU8::from_rgba(255, 0, 0, 255).premultiply();
                    } else if aa > 16 {
                        out[idx] = tiny_skia::ColorU8::from_rgba(20, 60, 200, 255).premultiply();
                    } else if ab > 16 {
                        out[idx] = tiny_skia::ColorU8::from_rgba(20, 150, 60, 255).premultiply();
                    }
                }
                let diag_path = std::env::temp_dir().join(format!(
                    "tacet-pixel-collision-{name}-sys{}-{}-vs-{}.png",
                    sys.system_idx, pixmaps[a].0, pixmaps[b].0
                ));
                save_pixmap_png(&diag, &diag_path);
                panic!(
                    "Pixel alpha-mask collision in {name} sys {}: {} vs {} overlapped on {overlap_count} px (first at px=({hx},{hy}) -> sp=({:.2},{:.2})). Saved diagnostic PNG to {}",
                    sys.system_idx,
                    pixmaps[a].0,
                    pixmaps[b].0,
                    hx as f32 / px_per_sp,
                    hy as f32 / px_per_sp,
                    diag_path.display()
                );
            }
        }
    }
}

fn assert_disjoint_pixmap_pair(
    name: &str,
    system_idx: usize,
    px_per_sp: f32,
    layer_a: &str,
    pm_a: &tiny_skia::Pixmap,
    layer_b: &str,
    pm_b: &tiny_skia::Pixmap,
) {
    let w = pm_a.width();
    let h = pm_a.height();
    let pa = pm_a.pixels();
    let pb = pm_b.pixels();
    let mut overlap_count = 0usize;
    let mut first_hit: Option<(u32, u32)> = None;
    for (idx, (ca, cb)) in pa.iter().zip(pb.iter()).enumerate() {
        if ca.alpha() > 36 && cb.alpha() > 36 {
            overlap_count += 1;
            if first_hit.is_none() {
                first_hit = Some(((idx as u32) % w, (idx as u32) / w));
            }
        }
    }
    if overlap_count > 0 {
        let (hx, hy) = first_hit.unwrap();
        let mut diag = tiny_skia::Pixmap::new(w, h).unwrap();
        diag.fill(tiny_skia::Color::WHITE);
        let out = diag.pixels_mut();
        for idx in 0..out.len() {
            let aa = pa[idx].alpha();
            let ab = pb[idx].alpha();
            if aa > 36 && ab > 36 {
                out[idx] = tiny_skia::ColorU8::from_rgba(255, 0, 0, 255).premultiply();
            } else if aa > 16 {
                out[idx] = tiny_skia::ColorU8::from_rgba(20, 60, 200, 255).premultiply();
            } else if ab > 16 {
                out[idx] = tiny_skia::ColorU8::from_rgba(20, 150, 60, 255).premultiply();
            }
        }
        let diag_path = std::env::temp_dir().join(format!(
            "tacet-pixel-collision-{name}-sys{system_idx}-{layer_a}-vs-{layer_b}.png"
        ));
        save_pixmap_png(&diag, &diag_path);
        panic!(
            "Pixel alpha-mask collision in {name} sys {system_idx}: {layer_a} vs {layer_b} overlapped on {overlap_count} px (first at px=({hx},{hy}) -> sp=({:.2},{:.2})). Saved diagnostic PNG to {}",
            hx as f32 / px_per_sp,
            hy as f32 / px_per_sp,
            diag_path.display()
        );
    }
}

/// Audits one five-line `Staff` `EngravedSystem` via disjoint rendered alpha masks at `px_per_sp = 20.0`:
/// - `EvenText` vs `OddText` (no text label collisions);
/// - `EvenText` / `OddText` vs `StaffNotationInk` (no label touching staff lines, notes, beams, slurs, or lines);
/// - `Noteheads` vs `Accidentals` (accidentals never collide with noteheads);
/// - `ArticulationsAndFermatas` vs `NoteheadsAndCurves` (articulations/fermatas never touch noteheads/beams/slurs).
fn audit_staff_system_pixel_layers(
    name: &str,
    score: &EngravedScore,
    sys: &EngravedSystem,
    opt: &usvg::Options<'_>,
    use_system_cjk: bool,
) {
    let px_per_sp = 20.0f32;
    let mut text_items: Vec<(i32, i32, &DrawPrimitive)> = Vec::new();
    let mut staff_notation_ink: Vec<&DrawPrimitive> = Vec::new();
    let mut noteheads: Vec<&DrawPrimitive> = Vec::new();
    let mut accidentals: Vec<&DrawPrimitive> = Vec::new();
    let mut articulations: Vec<&DrawPrimitive> = Vec::new();
    let mut noteheads_and_curves: Vec<&DrawPrimitive> = Vec::new();

    for prim in &sys.primitives {
        match prim {
            DrawPrimitive::TextLabel { pos_sp, .. } => {
                text_items.push((
                    (pos_sp.y * 2.0).round() as i32,
                    (pos_sp.x * 10.0).round() as i32,
                    prim,
                ));
            }
            DrawPrimitive::Rect { rect_sp, role, .. } => {
                // Exclude grand-staff inter-part vertical barlines (`h > 6.5`) from text-vs-ink checks,
                // matching the geometric auditor's cross-staff allowance for centered RH dynamics/lyrics.
                if !(*role == ColorRole::Ink && rect_sp.w < 0.35 && rect_sp.h > 6.5) {
                    staff_notation_ink.push(prim);
                }
            }
            DrawPrimitive::FilledPath { .. } => {
                staff_notation_ink.push(prim);
                noteheads_and_curves.push(prim);
            }
            DrawPrimitive::SmuflGlyph { glyph, .. } => {
                staff_notation_ink.push(prim);
                match glyph {
                    Glyph::NoteheadBlack
                    | Glyph::NoteheadHalf
                    | Glyph::NoteheadWhole
                    | Glyph::NoteheadXBlack
                    | Glyph::NoteheadXHalf
                    | Glyph::NoteheadXWhole
                    | Glyph::NoteheadCircleX
                    | Glyph::NoteheadCircleXHalf
                    | Glyph::NoteheadCircleXWhole
                    | Glyph::NoteheadDiamondBlack
                    | Glyph::NoteheadDiamondHalf
                    | Glyph::NoteheadDiamondWhole => {
                        noteheads.push(prim);
                        noteheads_and_curves.push(prim);
                    }
                    Glyph::AccidentalSharp
                    | Glyph::AccidentalFlat
                    | Glyph::AccidentalNatural
                    | Glyph::AccidentalDoubleSharp
                    | Glyph::AccidentalDoubleFlat => {
                        accidentals.push(prim);
                    }
                    Glyph::FermataAbove
                    | Glyph::ArticStaccatoAbove
                    | Glyph::ArticStaccatoBelow
                    | Glyph::ArticAccentAbove
                    | Glyph::ArticAccentBelow
                    | Glyph::ArticTenutoAbove
                    | Glyph::ArticTenutoBelow => {
                        articulations.push(prim);
                    }
                    _ => {}
                }
            }
        }
    }

    text_items.sort_by_key(|(yb, xb, _)| (*yb, *xb));
    let mut even_text = Vec::new();
    let mut odd_text = Vec::new();
    for (idx, (_, _, p)) in text_items.into_iter().enumerate() {
        if idx % 2 == 0 {
            even_text.push(p);
        } else {
            odd_text.push(p);
        }
    }

    let raster = |prims: &[&DrawPrimitive]| {
        let svg =
            render_primitives_layer_svg(score.font_theme, sys, prims, px_per_sp, use_system_cjk);
        rasterize_svg_to_pixmap(&svg, opt, true)
    };

    let pm_even = raster(&even_text);
    let pm_odd = raster(&odd_text);
    let pm_ink = raster(&staff_notation_ink);
    let pm_nh = raster(&noteheads);
    let pm_acc = raster(&accidentals);
    let pm_art = raster(&articulations);
    let pm_nhc = raster(&noteheads_and_curves);

    assert_disjoint_pixmap_pair(
        name,
        sys.system_idx,
        px_per_sp,
        "EvenText",
        &pm_even,
        "OddText",
        &pm_odd,
    );
    assert_disjoint_pixmap_pair(
        name,
        sys.system_idx,
        px_per_sp,
        "EvenText",
        &pm_even,
        "StaffNotationInk",
        &pm_ink,
    );
    assert_disjoint_pixmap_pair(
        name,
        sys.system_idx,
        px_per_sp,
        "OddText",
        &pm_odd,
        "StaffNotationInk",
        &pm_ink,
    );
    assert_disjoint_pixmap_pair(
        name,
        sys.system_idx,
        px_per_sp,
        "Noteheads",
        &pm_nh,
        "Accidentals",
        &pm_acc,
    );
    assert_disjoint_pixmap_pair(
        name,
        sys.system_idx,
        px_per_sp,
        "ArticulationsAndFermatas",
        &pm_art,
        "NoteheadsAndCurves",
        &pm_nhc,
    );
}

/// Verifies every `HitTarget::Note` in the rendered full SVG bitmap contains crisp, non-blank,
/// non-blobbed ink (`1.5% .. 78%` non-background pixels).
fn audit_rendered_note_ink_density(name: &str, score: &EngravedScore, opt: &usvg::Options<'_>) {
    let px_per_sp = 20.0f32;
    let svg = render_to_svg(score, px_per_sp);
    let pixmap = rasterize_svg_to_pixmap(&svg, opt, false);
    let pw = pixmap.width() as i32;
    let ph = pixmap.height() as i32;
    let pixels = pixmap.pixels();

    let header_h = 72.0f32;
    let system_gap = 20.0f32;
    let mut y_offset = header_h;

    for sys in &score.systems {
        for (rect, target) in &sys.hit_regions {
            if let HitTarget::Note {
                part_idx,
                measure_idx,
                event_idx,
                ..
            } = *target
            {
                let x0 = ((20.0 + rect.x * px_per_sp).floor() as i32).clamp(0, pw - 1);
                let y0 = ((y_offset + rect.y * px_per_sp).floor() as i32).clamp(0, ph - 1);
                let x1 = ((20.0 + (rect.x + rect.w) * px_per_sp).ceil() as i32).clamp(x0 + 1, pw);
                let y1 =
                    ((y_offset + (rect.y + rect.h) * px_per_sp).ceil() as i32).clamp(y0 + 1, ph);

                let total = ((x1 - x0) * (y1 - y0)) as usize;
                let mut inked = 0usize;
                for py in y0..y1 {
                    let row = (py * pw) as usize;
                    for px in x0..x1 {
                        let c = pixels[row + px as usize];
                        let delta = (i32::from(c.red()) - 0xFA).abs()
                            + (i32::from(c.green()) - 0xF8).abs()
                            + (i32::from(c.blue()) - 0xF5).abs();
                        if delta > 24 {
                            inked += 1;
                        }
                    }
                }
                let ratio = (inked as f32) / (total.max(1) as f32);
                assert!(
                    (0.015..=0.78).contains(&ratio),
                    "{name} sys {} part {part_idx} M{} ev {event_idx}: abnormal note ink density {:.4} ({inked}/{total} px) in hitbox {:?}",
                    sys.system_idx,
                    measure_idx + 1,
                    ratio,
                    rect
                );
            }
        }
        y_offset += sys.height_sp * px_per_sp + system_gap;
    }
}

fn build_polyphonic_piano_fixture() -> ScoreDocument {
    let mut piano = ScoreDocument::new(ScoreMetadata {
        title: "Polyphonic Piano Jianpu Benchmark".to_owned(),
        composer: "Tacet Visual QA".to_owned(),
        initial_key: KeySignature::new(2), // 1 = D
        initial_time: TimeSignature::new(4, 4),
        initial_tempo_bpm: 96,
    });
    piano.add_part("rh", "Right Hand", Clef::Treble);
    piano.add_part("lh", "Left Hand", Clef::Bass);
    let rh_m0 = piano.alloc_measure(0);
    let rh_m1 = piano.alloc_measure(0);
    let _rh_m2 = piano.alloc_measure(0);
    let lh_m0 = piano.alloc_measure(1);
    let _lh_m1 = piano.alloc_measure(1);
    let lh_m2 = piano.alloc_measure(1);

    // M1 RH V0: grace note + dotted-8th + 16th + 4-note arpeggio chord + tied half.
    let mut g_ev = TimedEvent::note(Pitch::new(DiatonicStep::F, 1, 5), 8, 1);
    g_ev.grace_notes = vec![GraceNote::acciaccatura(Pitch::new(DiatonicStep::E, 0, 5))];
    g_ev.dynamic = Some(DynamicMark::MF);
    g_ev.slur = SlurRole::Start;
    piano.push_event(0, 0, 0, g_ev);

    let mut e16 = TimedEvent::note(Pitch::new(DiatonicStep::G, 0, 5), 16, 0);
    e16.slur = SlurRole::End;
    piano.push_event(0, 0, 0, e16);

    let mut ch4 = TimedEvent::rest(4, 0);
    ch4.kind = EventKind::Chord(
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
    ch4.ornaments = OrnamentSet::ARPEGGIO;
    ch4.articulations = ArticulationSet::ACCENT;
    piano.push_event(0, 0, 0, ch4);

    let mut tied_half = TimedEvent::note(Pitch::new(DiatonicStep::A, 0, 5), 2, 0);
    tied_half.tie_to_next = true;
    piano.push_event(0, 0, 0, tied_half);
    piano.parts[0].measures[0].lyrics = vec![
        LyricToken::new(0, "Al", true, 1),
        LyricToken::new(2, "le", true, 1),
        LyricToken::new(3, "lu", false, 1),
    ];

    // M1 RH V1: half note + half rest.
    piano.parts[0].measures[0].voices.push(Voice::default());
    piano.push_event(
        0,
        0,
        1,
        TimedEvent::note(Pitch::new(DiatonicStep::D, 0, 4), 2, 0),
    );
    piano.push_event(0, 0, 1, TimedEvent::rest(2, 0));

    // M1 LH: 3-octave deep bass chord.
    let mut bass = TimedEvent::rest(1, 0);
    bass.kind = EventKind::Chord(
        [
            Pitch::new(DiatonicStep::G, 0, 1),
            Pitch::new(DiatonicStep::D, 0, 2),
            Pitch::new(DiatonicStep::G, 0, 2),
        ]
        .into_iter()
        .map(NoteData::new)
        .collect(),
    );
    bass.articulations = ArticulationSet::TENUTO;
    piano.push_event(1, 0, 0, bass);

    // M2 RH: tied arrival + trill/fermata + half rest; LH: whole rest.
    let mut arr = TimedEvent::note(Pitch::new(DiatonicStep::A, 0, 5), 4, 0);
    arr.articulations = ArticulationSet::STACCATO;
    piano.push_event(0, 1, 0, arr);
    let mut fm = TimedEvent::note(Pitch::new(DiatonicStep::B, 0, 4), 4, 0);
    fm.articulations = ArticulationSet::FERMATA;
    fm.ornaments = OrnamentSet::TRILL;
    piano.push_event(0, 1, 0, fm);
    piano.push_event(0, 1, 0, TimedEvent::rest(2, 0));
    piano.push_event(1, 1, 0, TimedEvent::rest(1, 0));

    // M3 RH: whole note; LH: 4 quarters.
    piano.push_event(
        0,
        2,
        0,
        TimedEvent::note(Pitch::new(DiatonicStep::D, 0, 5), 1, 0),
    );
    for (s, a) in [
        (DiatonicStep::D, 0),
        (DiatonicStep::A, 0),
        (DiatonicStep::F, 1),
        (DiatonicStep::D, 0),
    ] {
        piano.push_event(1, 2, 0, TimedEvent::note(Pitch::new(s, a, 3), 4, 0));
    }

    piano.add_spanner(
        SpannerKind::HairpinCrescendo,
        0,
        rh_m0,
        Ratio::new(0, 1),
        rh_m1,
        Ratio::new(1, 2),
        false,
    );
    piano.add_spanner(
        SpannerKind::Pedal,
        1,
        lh_m0,
        Ratio::new(0, 1),
        lh_m2,
        Ratio::new(1, 1),
        false,
    );
    piano
}

fn build_compound_6_8_fixture() -> ScoreDocument {
    let mut doc = ScoreDocument::new(ScoreMetadata {
        title: "Compound 6/8 Barcarolle".to_owned(),
        composer: "Tacet Visual QA".to_owned(),
        initial_key: KeySignature::new(-1), // 1 = F
        initial_time: TimeSignature::new(6, 8),
        initial_tempo_bpm: 108,
    });
    doc.add_part("mel", "Melody", Clef::Treble);
    for _ in 0..3 {
        doc.alloc_measure(0);
    }
    // M1: repeat start + 6 beamed eighths (two 3-eighth groups) + chord.
    doc.parts[0].measures[0].repeat = MeasureRepeat {
        start: true,
        end: false,
        volta: None,
    };
    doc.parts[0].measures[0].chords = vec![tacet_ir::AnchoredChordSymbol {
        beat_offset: Ratio::new(0, 1),
        text: "Fmaj7".to_owned(),
    }];
    for (s, a, o) in [
        (DiatonicStep::F, 0, 4),
        (DiatonicStep::G, 0, 4),
        (DiatonicStep::A, 0, 4),
        (DiatonicStep::B, -1, 4),
        (DiatonicStep::C, 0, 5),
        (DiatonicStep::D, 0, 5),
    ] {
        doc.push_event(0, 0, 0, TimedEvent::note(Pitch::new(s, a, o), 8, 0));
    }
    // M2: Volta 1 + repeat end + dotted quarter + dotted-8th + 16th + 8th.
    doc.parts[0].measures[1].repeat = MeasureRepeat {
        start: false,
        end: true,
        volta: Some(1),
    };
    doc.push_event(
        0,
        1,
        0,
        TimedEvent::note(Pitch::new(DiatonicStep::C, 0, 5), 4, 1),
    );
    doc.push_event(
        0,
        1,
        0,
        TimedEvent::note(Pitch::new(DiatonicStep::B, -1, 4), 8, 1),
    );
    doc.push_event(
        0,
        1,
        0,
        TimedEvent::note(Pitch::new(DiatonicStep::A, 0, 4), 16, 0),
    );
    doc.push_event(
        0,
        1,
        0,
        TimedEvent::note(Pitch::new(DiatonicStep::G, 0, 4), 8, 0),
    );
    // M3: Volta 2 + compound full-bar 6/8 rest (`0. 0.`).
    doc.parts[0].measures[2].repeat = MeasureRepeat {
        start: false,
        end: false,
        volta: Some(2),
    };
    doc.push_event(
        0,
        2,
        0,
        TimedEvent {
            duration: Ratio::new(6, 8),
            dots: 1,
            kind: EventKind::Rest,
            ..TimedEvent::rest(2, 1)
        },
    );
    doc
}

fn build_transposing_ensemble_fixture() -> ScoreDocument {
    let mut doc = ScoreDocument::new(ScoreMetadata {
        title: "Clarinet and Violin Duo".to_owned(),
        composer: "Tacet Visual QA".to_owned(),
        initial_key: KeySignature::new(0), // 1 = C
        initial_time: TimeSignature::new(4, 4),
        initial_tempo_bpm: 100,
    });
    doc.add_part("vln", "Violin", Clef::Treble);
    doc.add_part("cl", "Bb Clarinet", Clef::Treble);
    doc.parts[1].transposition_semitones = -2;
    for _ in 0..2 {
        doc.alloc_measure(0);
        doc.alloc_measure(1);
    }
    doc.parts[1].measures[0].attributes_change = Some(MeasureAttributes {
        key: Some(KeySignature::new(2)), // Written 1 = D
        ..Default::default()
    });
    doc.parts[0].measures[1].attributes_change = Some(MeasureAttributes {
        key: Some(KeySignature::new(1)), // Mid-system mod to 1 = G
        time: Some(TimeSignature::new(3, 4)),
        ..Default::default()
    });
    doc.parts[1].measures[1].attributes_change = Some(MeasureAttributes {
        key: Some(KeySignature::new(3)), // Written 1 = A
        time: Some(TimeSignature::new(3, 4)),
        ..Default::default()
    });
    for (s, o) in [
        (DiatonicStep::C, 4),
        (DiatonicStep::E, 4),
        (DiatonicStep::G, 4),
        (DiatonicStep::C, 5),
    ] {
        doc.push_event(0, 0, 0, TimedEvent::note(Pitch::new(s, 0, o), 4, 0));
    }
    for (s, a, o) in [
        (DiatonicStep::D, 0, 4),
        (DiatonicStep::F, 1, 4),
        (DiatonicStep::A, 0, 4),
        (DiatonicStep::D, 0, 5),
    ] {
        doc.push_event(1, 0, 0, TimedEvent::note(Pitch::new(s, a, o), 4, 0));
    }
    for s in [DiatonicStep::G, DiatonicStep::B, DiatonicStep::D] {
        doc.push_event(0, 1, 0, TimedEvent::note(Pitch::new(s, 0, 4), 4, 0));
    }
    for (s, a) in [
        (DiatonicStep::A, 0),
        (DiatonicStep::C, 1),
        (DiatonicStep::E, 0),
    ] {
        doc.push_event(1, 1, 0, TimedEvent::note(Pitch::new(s, a, 4), 4, 0));
    }
    doc
}

fn build_transposing_multirest_fixture() -> ScoreDocument {
    let mut doc = ScoreDocument::new(ScoreMetadata {
        title: "Clarinet and Violin Multi-Rest Duo".to_owned(),
        composer: "Tacet Visual QA".to_owned(),
        initial_key: KeySignature::new(0), // Concert C
        initial_time: TimeSignature::new(4, 4),
        initial_tempo_bpm: 100,
    });
    doc.add_part("vln", "Violin", Clef::Treble);
    doc.add_part("cl", "Bb Clarinet", Clef::Treble);
    doc.parts[1].transposition_semitones = -2;
    for _ in 0..5 {
        doc.alloc_measure(0);
        doc.alloc_measure(1);
    }
    doc.parts[1].measures[0].attributes_change = Some(MeasureAttributes {
        key: Some(KeySignature::new(2)), // Written D major
        ..Default::default()
    });
    // M1: both parts play.
    for (s, o) in [
        (DiatonicStep::C, 5),
        (DiatonicStep::E, 5),
        (DiatonicStep::G, 5),
        (DiatonicStep::C, 6),
    ] {
        doc.push_event(0, 0, 0, TimedEvent::note(Pitch::new(s, 0, o), 4, 0));
    }
    for (s, a, o) in [
        (DiatonicStep::D, 0, 4),
        (DiatonicStep::F, 1, 4),
        (DiatonicStep::A, 0, 4),
        (DiatonicStep::D, 0, 5),
    ] {
        doc.push_event(1, 0, 0, TimedEvent::note(Pitch::new(s, a, o), 4, 0));
    }
    // M2..M4 (3 consecutive bars): both parts rest simultaneously -> collapses to H-bar "3" on BOTH parts!
    for m_idx in 1..=3 {
        doc.push_event(0, m_idx, 0, TimedEvent::rest(1, 0));
        doc.push_event(1, m_idx, 0, TimedEvent::rest(1, 0));
    }
    // M5: closing cadence.
    doc.push_event(
        0,
        4,
        0,
        TimedEvent::note(Pitch::new(DiatonicStep::G, 0, 5), 1, 0),
    );
    doc.push_event(
        1,
        4,
        0,
        TimedEvent::note(Pitch::new(DiatonicStep::A, 0, 4), 1, 0),
    );
    doc
}

/// Computes global luminance Structural Similarity Index (SSIM) over two identically-sized RGBA8 buffers.
fn compute_rgba_ssim(a: &[u8], b: &[u8], width: u32, height: u32) -> (f64, f64, usize) {
    let n = (width * height) as usize;
    let luma = |buf: &[u8], i: usize| -> f64 {
        0.299 * f64::from(buf[i * 4])
            + 0.587 * f64::from(buf[i * 4 + 1])
            + 0.114 * f64::from(buf[i * 4 + 2])
    };
    let mut sum_a = 0.0;
    let mut sum_b = 0.0;
    let mut diff_px = 0usize;
    for i in 0..n {
        sum_a += luma(a, i);
        sum_b += luma(b, i);
        let max_ch = (i32::from(a[i * 4]) - i32::from(b[i * 4]))
            .abs()
            .max((i32::from(a[i * 4 + 1]) - i32::from(b[i * 4 + 1])).abs())
            .max((i32::from(a[i * 4 + 2]) - i32::from(b[i * 4 + 2])).abs());
        if max_ch > 4 {
            diff_px += 1;
        }
    }
    let mu_a = sum_a / (n as f64);
    let mu_b = sum_b / (n as f64);
    let mut var_a = 0.0;
    let mut var_b = 0.0;
    let mut cov = 0.0;
    for i in 0..n {
        let da = luma(a, i) - mu_a;
        let db = luma(b, i) - mu_b;
        var_a += da * da;
        var_b += db * db;
        cov += da * db;
    }
    var_a /= n as f64;
    var_b /= n as f64;
    cov /= n as f64;
    let c1 = (0.01 * 255.0_f64).powi(2);
    let c2 = (0.03 * 255.0_f64).powi(2);
    let ssim = ((2.0 * mu_a * mu_b + c1) * (2.0 * cov + c2))
        / ((mu_a * mu_a + mu_b * mu_b + c1) * (var_a + var_b + c2));
    (ssim, (diff_px as f64) / (n.max(1) as f64), diff_px)
}

#[test]
fn jianpu_multilayer_pixel_alpha_mask_collision_and_note_ink_density_audit() {
    // Also verify bundled Tuffy.ttf vector outline extraction for core Jianpu symbols.
    for token in ["0", "1", "5", "#4", "b7", "1 = D"] {
        let cmds = outline_embedded_text_glyphs(token, PointSp::new(1.0, 2.0), 1.38)
            .unwrap_or_else(|| panic!("expected Tuffy.ttf vector outline for '{token}'"));
        assert!(
            cmds.iter().any(|c| matches!(c, PathCmdSp::Close)),
            "outline for '{token}' must close contour"
        );
    }

    let opt = deterministic_usvg_options();
    let poly_piano = build_polyphonic_piano_fixture();
    let compound_6_8 = build_compound_6_8_fixture();
    let transposing = build_transposing_ensemble_fixture();

    let scores = [
        ("blank", ScoreDocument::sample_blank_lead_sheet()),
        ("autumn", ScoreDocument::sample_autumn_leaves_etude()),
        ("ode", ScoreDocument::sample_ode_to_joy()),
        ("minuet", ScoreDocument::sample_minuet_two_part()),
        ("poly_piano", poly_piano),
        ("compound_6_8", compound_6_8),
        ("transposing", transposing),
    ];

    for (name, doc) in &scores {
        // 1. Pure Jianpu: 2D audit + Tuffy TTF bbox audit + aesthetics lint + 5-layer pixel alpha-mask + note ink density.
        let eng_j =
            engrave_score_with_view(doc, MusicFontTheme::Bravura, 88.0, NotationViewMode::Jianpu);
        assert!(
            audit_engraved_score(doc, &eng_j).is_empty(),
            "{name} Jianpu 2D audit failed"
        );
        assert!(
            audit_engraved_score_with_measurer(doc, &eng_j, measure_embedded_text_bbox_sp)
                .is_empty(),
            "{name} Jianpu Tuffy-TTF bbox audit failed"
        );
        assert!(
            audit_typographic_aesthetics(doc, &eng_j).is_empty(),
            "{name} Jianpu typographic aesthetics lint failed"
        );
        for sys in &eng_j.systems {
            audit_jianpu_system_pixel_layers(name, &eng_j, sys, &opt, false);
        }
        audit_rendered_note_ink_density(&format!("{name}-jianpu"), &eng_j, &opt);

        // 2. Synchronized Dual View: note ink density across both staff noteheads and aligned Jianpu strips.
        let eng_d =
            engrave_score_with_view(doc, MusicFontTheme::Bravura, 88.0, NotationViewMode::Dual);
        assert!(
            audit_engraved_score_with_measurer(doc, &eng_d, measure_embedded_text_bbox_sp)
                .is_empty(),
            "{name} Dual Tuffy-TTF bbox audit failed"
        );
        audit_rendered_note_ink_density(&format!("{name}-dual"), &eng_d, &opt);
    }

    // 3. Host CJK system-font pixel alpha-mask pass on `build_visual_torture_score()` (`月光练习曲` + Chinese lyrics).
    let mut cjk_opt = deterministic_usvg_options();
    cjk_opt.fontdb_mut().load_system_fonts();
    let torture = build_visual_torture_score();
    let eng_torture_j = engrave_score_with_view(
        &torture,
        MusicFontTheme::Bravura,
        92.0,
        NotationViewMode::Jianpu,
    );
    for sys in &eng_torture_j.systems {
        audit_jianpu_system_pixel_layers("torture-cjk", &eng_torture_j, sys, &cjk_opt, true);
    }
}

#[test]
fn staff_multilayer_pixel_alpha_mask_collision_and_multirest_audit() {
    let opt = deterministic_usvg_options();
    let poly_piano = build_polyphonic_piano_fixture();
    let compound_6_8 = build_compound_6_8_fixture();
    let transposing = build_transposing_ensemble_fixture();
    let multirest = build_transposing_multirest_fixture();

    let scores = [
        ("blank", ScoreDocument::sample_blank_lead_sheet()),
        ("autumn", ScoreDocument::sample_autumn_leaves_etude()),
        ("ode", ScoreDocument::sample_ode_to_joy()),
        ("minuet", ScoreDocument::sample_minuet_two_part()),
        ("poly_piano", poly_piano),
        ("compound_6_8", compound_6_8),
        ("transposing", transposing),
    ];

    for (name, doc) in &scores {
        let eng_s =
            engrave_score_with_view(doc, MusicFontTheme::Bravura, 88.0, NotationViewMode::Staff);
        assert!(
            audit_engraved_score_with_measurer(doc, &eng_s, measure_embedded_text_bbox_sp)
                .is_empty(),
            "{name} Staff Tuffy-TTF bbox audit failed"
        );
        assert!(
            audit_typographic_aesthetics(doc, &eng_s).is_empty(),
            "{name} Staff typographic aesthetics lint failed"
        );
        for sys in &eng_s.systems {
            audit_staff_system_pixel_layers(&format!("{name}-staff"), &eng_s, sys, &opt, false);
        }
        audit_rendered_note_ink_density(&format!("{name}-staff"), &eng_s, &opt);
    }

    // Multi-part multi-measure rest collapse verification (both parts get H-bar "3" & zero internal barlines).
    let eng_mr = engrave_score_with_options(
        &multirest,
        MusicFontTheme::Bravura,
        88.0,
        EngraveOptions {
            view_mode: NotationViewMode::Staff,
            collapse_multimeasure_rests: true,
        },
    );
    let count_3_labels = eng_mr.systems[0]
        .primitives
        .iter()
        .filter(|p| matches!(p, DrawPrimitive::TextLabel { text, bold: true, .. } if text == "3"))
        .count();
    assert_eq!(
        count_3_labels, 2,
        "expected H-bar multi-rest count '3' on both Violin and Bb Clarinet parts"
    );
    assert!(
        audit_engraved_score_with_measurer(&multirest, &eng_mr, measure_embedded_text_bbox_sp)
            .is_empty(),
        "multi-part multirest Staff Tuffy-TTF bbox audit failed"
    );
    assert!(
        audit_typographic_aesthetics(&multirest, &eng_mr).is_empty(),
        "multi-part multirest Staff aesthetics lint failed"
    );
    for sys in &eng_mr.systems {
        audit_staff_system_pixel_layers("multirest-staff", &eng_mr, sys, &opt, false);
    }

    // Host CJK system-font Staff pixel alpha-mask pass on `build_visual_torture_score()`.
    let mut cjk_opt = deterministic_usvg_options();
    cjk_opt.fontdb_mut().load_system_fonts();
    let torture = build_visual_torture_score();
    let eng_torture_s = engrave_score_with_view(
        &torture,
        MusicFontTheme::Bravura,
        92.0,
        NotationViewMode::Staff,
    );
    assert!(
        audit_engraved_score_with_measurer(&torture, &eng_torture_s, measure_embedded_text_bbox_sp)
            .is_empty(),
        "torture Staff Tuffy-TTF bbox audit failed"
    );
    for sys in &eng_torture_s.systems {
        audit_staff_system_pixel_layers("torture-staff-cjk", &eng_torture_s, sys, &cjk_opt, true);
    }
}

#[test]
fn jianpu_and_dual_golden_png_ssim_and_pixel_regression() {
    let opt = deterministic_usvg_options();
    let update = std::env::var("TACET_UPDATE_GOLDEN").as_deref() == Ok("1");
    let golden_jianpu_dir =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden_jianpu");
    let golden_staff_dir =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden_staff");

    let poly_piano = build_polyphonic_piano_fixture();
    let compound_6_8 = build_compound_6_8_fixture();
    let transposing = build_transposing_ensemble_fixture();
    let multirest = build_transposing_multirest_fixture();
    let guitar_tab = ScoreDocument::sample_acoustic_guitar_tab();
    let guitar_staff_tab = make_guitar_staff_tab_fixture();
    let drum_groove = ScoreDocument::sample_drum_kit_groove();

    let cases: [(&Path, &str, &ScoreDocument, EngraveOptions, f32); 10] = [
        (
            golden_jianpu_dir.as_path(),
            "jianpu_polyphonic_piano",
            &poly_piano,
            EngraveOptions {
                view_mode: NotationViewMode::Jianpu,
                collapse_multimeasure_rests: false,
            },
            84.0,
        ),
        (
            golden_jianpu_dir.as_path(),
            "jianpu_compound_6_8",
            &compound_6_8,
            EngraveOptions {
                view_mode: NotationViewMode::Jianpu,
                collapse_multimeasure_rests: false,
            },
            78.0,
        ),
        (
            golden_jianpu_dir.as_path(),
            "jianpu_transposing_ensemble",
            &transposing,
            EngraveOptions {
                view_mode: NotationViewMode::Jianpu,
                collapse_multimeasure_rests: false,
            },
            78.0,
        ),
        (
            golden_jianpu_dir.as_path(),
            "dual_synchronized_piano",
            &poly_piano,
            EngraveOptions {
                view_mode: NotationViewMode::Dual,
                collapse_multimeasure_rests: false,
            },
            84.0,
        ),
        (
            golden_staff_dir.as_path(),
            "staff_polyphonic_piano",
            &poly_piano,
            EngraveOptions {
                view_mode: NotationViewMode::Staff,
                collapse_multimeasure_rests: false,
            },
            84.0,
        ),
        (
            golden_staff_dir.as_path(),
            "staff_compound_6_8",
            &compound_6_8,
            EngraveOptions {
                view_mode: NotationViewMode::Staff,
                collapse_multimeasure_rests: false,
            },
            78.0,
        ),
        (
            golden_staff_dir.as_path(),
            "staff_transposing_multirest",
            &multirest,
            EngraveOptions {
                view_mode: NotationViewMode::Staff,
                collapse_multimeasure_rests: true,
            },
            84.0,
        ),
        (
            golden_staff_dir.as_path(),
            "guitar_tab_romance_bravura",
            &guitar_tab,
            EngraveOptions {
                view_mode: NotationViewMode::Staff,
                collapse_multimeasure_rests: false,
            },
            88.0,
        ),
        (
            golden_staff_dir.as_path(),
            "staff_tab_dual_romance_bravura",
            &guitar_staff_tab,
            EngraveOptions {
                view_mode: NotationViewMode::StaffTab,
                collapse_multimeasure_rests: false,
            },
            88.0,
        ),
        (
            golden_staff_dir.as_path(),
            "drum_kit_groove_bravura",
            &drum_groove,
            EngraveOptions {
                view_mode: NotationViewMode::Staff,
                collapse_multimeasure_rests: false,
            },
            88.0,
        ),
    ];

    for (golden_dir, name, doc, opts, width_sp) in cases {
        let engraved = engrave_score_with_options(doc, MusicFontTheme::Bravura, width_sp, opts);
        let svg = render_to_svg(&engraved, 13.0);
        let actual_pixmap = rasterize_svg_to_pixmap(&svg, &opt, false);
        let golden_path = golden_dir.join(format!("{name}.png"));

        if update {
            save_pixmap_png(&actual_pixmap, &golden_path);
            continue;
        }

        assert!(
            golden_path.exists(),
            "Missing Golden PNG {}. Generate with: TACET_UPDATE_GOLDEN=1 cargo test -p tacet-engraving --test pixel_and_golden_regression",
            golden_path.display()
        );
        let (gw, gh, golden_rgba) = load_png_rgba(&golden_path);
        assert_eq!(
            (actual_pixmap.width(), actual_pixmap.height()),
            (gw, gh),
            "Golden PNG dimension mismatch for {name}: actual={}x{}, golden={gw}x{gh}",
            actual_pixmap.width(),
            actual_pixmap.height()
        );

        let mut actual_rgba = vec![0u8; (gw * gh * 4) as usize];
        for (i, p) in actual_pixmap.pixels().iter().enumerate() {
            actual_rgba[i * 4] = p.red();
            actual_rgba[i * 4 + 1] = p.green();
            actual_rgba[i * 4 + 2] = p.blue();
            actual_rgba[i * 4 + 3] = p.alpha();
        }

        let (ssim, diff_ratio, diff_px) = compute_rgba_ssim(&actual_rgba, &golden_rgba, gw, gh);
        if ssim < 0.9990 || diff_ratio > 0.0005 {
            let actual_out = std::env::temp_dir().join(format!("tacet-golden-{name}.actual.png"));
            let diff_out = std::env::temp_dir().join(format!("tacet-golden-{name}.diff.png"));
            save_pixmap_png(&actual_pixmap, &actual_out);
            let mut diff_pm = tiny_skia::Pixmap::new(gw, gh).unwrap();
            for (i, px_out) in diff_pm.pixels_mut().iter_mut().enumerate() {
                let d = (i32::from(actual_rgba[i * 4]) - i32::from(golden_rgba[i * 4]))
                    .abs()
                    .max(
                        (i32::from(actual_rgba[i * 4 + 1]) - i32::from(golden_rgba[i * 4 + 1]))
                            .abs(),
                    )
                    .max(
                        (i32::from(actual_rgba[i * 4 + 2]) - i32::from(golden_rgba[i * 4 + 2]))
                            .abs(),
                    );
                if d > 4 {
                    *px_out = tiny_skia::ColorU8::from_rgba(255, 0, 0, 255).premultiply();
                } else {
                    *px_out = tiny_skia::ColorU8::from_rgba(
                        actual_rgba[i * 4],
                        actual_rgba[i * 4 + 1],
                        actual_rgba[i * 4 + 2],
                        255,
                    )
                    .premultiply();
                }
            }
            save_pixmap_png(&diff_pm, &diff_out);
            panic!(
                "Golden PNG regression failed for {name}: SSIM={ssim:.6} (min 0.9990), diff_ratio={:.5}% ({diff_px} px, max 0.05%). Saved actual={} diff={}",
                diff_ratio * 100.0,
                actual_out.display(),
                diff_out.display()
            );
        }
    }
}

fn make_guitar_staff_tab_fixture() -> ScoreDocument {
    let mut doc = ScoreDocument::sample_acoustic_guitar_tab();
    doc.meta.title = "Spanish Romance Study (Staff + TAB)".to_owned();
    doc.parts[0].initial_clef = Clef::Treble;
    // Standard classical guitar treble notation is written 1 octave higher than sounding pitch (-12 semitones).
    doc.parts[0].transposition_semitones = -12;
    for ev in doc.events.values_mut() {
        match &mut ev.kind {
            EventKind::Rest => {}
            EventKind::Note(n) => n.pitch = n.pitch.transpose_octaves(1),
            EventKind::Chord(notes) => {
                for n in notes {
                    n.pitch = n.pitch.transpose_octaves(1);
                }
            }
        }
    }
    doc
}

fn build_rock_quartet_fixture() -> ScoreDocument {
    let mut doc = ScoreDocument::new(ScoreMetadata {
        title: "Rock Quartet Band Score".to_owned(),
        composer: "Tacet Band QA".to_owned(),
        initial_key: KeySignature::new(1), // G major / E minor
        initial_time: TimeSignature::new(4, 4),
        initial_tempo_bpm: 112,
    });
    let vocal = doc.add_part("vocal", "Lead Vocal", Clef::Treble);
    let gtr = doc.add_part("gtr", "Guitar TAB", Clef::Tab);
    let bass = doc.add_part("bass", "Electric Bass", Clef::Bass);
    let drums = doc.add_part("drums", "Drum Kit", Clef::Percussion);
    doc.parts[gtr].gm_program = Some(25);
    doc.parts[bass].gm_program = Some(33);
    doc.parts[drums].midi_channel = Some(9);

    for m in 0..4 {
        for p in [vocal, gtr, bass, drums] {
            doc.alloc_measure(p);
        }
        // Vocal
        for step in [
            DiatonicStep::E,
            DiatonicStep::G,
            DiatonicStep::B,
            DiatonicStep::A,
        ] {
            doc.push_event(vocal, m, 0, TimedEvent::note(Pitch::new(step, 0, 4), 4, 0));
        }
        // Guitar TAB with explicit frets
        let tab_chord = TimedEvent {
            duration: Ratio::new(1, 2),
            dots: 0,
            kind: EventKind::Chord(vec![
                NoteData::with_fret(Pitch::new(DiatonicStep::E, 0, 2), 6, 0, false),
                NoteData::with_fret(Pitch::new(DiatonicStep::B, 0, 2), 5, 2, false),
                NoteData::with_fret(Pitch::new(DiatonicStep::E, 0, 3), 4, 2, false),
                NoteData::with_fret(Pitch::new(DiatonicStep::G, 0, 3), 3, 0, false),
            ]),
            articulations: ArticulationSet::empty(),
            ornaments: OrnamentSet::empty(),
            grace_notes: Vec::new(),
            dynamic: (m == 0).then_some(DynamicMark::MF),
            tie_to_next: false,
            slur: SlurRole::None,
        };
        doc.push_event(gtr, m, 0, tab_chord);
        doc.push_event(
            gtr,
            m,
            0,
            TimedEvent::note(Pitch::new(DiatonicStep::E, 0, 4), 4, 0),
        );
        doc.push_event(
            gtr,
            m,
            0,
            TimedEvent::note(Pitch::new(DiatonicStep::G, 0, 4), 4, 0),
        );
        // Bass
        doc.push_event(
            bass,
            m,
            0,
            TimedEvent::note(Pitch::new(DiatonicStep::E, 0, 2), 2, 0),
        );
        doc.push_event(
            bass,
            m,
            0,
            TimedEvent::note(Pitch::new(DiatonicStep::G, 0, 2), 2, 0),
        );
        // Drums (bd+hh / sn+hh / bd+cr / oh)
        let bd = Pitch::new(DiatonicStep::C, 0, 2);
        let sn = Pitch::new(DiatonicStep::D, 0, 2);
        let hh = Pitch::new(DiatonicStep::F, 1, 2);
        let oh = Pitch::new(DiatonicStep::B, -1, 2);
        let cr = Pitch::new(DiatonicStep::C, 1, 3);
        let mk = |ps: &[Pitch]| TimedEvent {
            duration: Ratio::new(1, 4),
            dots: 0,
            kind: EventKind::Chord(ps.iter().copied().map(NoteData::new).collect()),
            articulations: ArticulationSet::empty(),
            ornaments: OrnamentSet::empty(),
            grace_notes: Vec::new(),
            dynamic: None,
            tie_to_next: false,
            slur: SlurRole::None,
        };
        doc.push_event(drums, m, 0, mk(&[bd, if m == 0 { cr } else { hh }]));
        doc.push_event(drums, m, 0, mk(&[sn, hh]));
        doc.push_event(drums, m, 0, mk(&[bd, hh]));
        doc.push_event(drums, m, 0, mk(&[sn, oh]));
    }
    doc
}

#[test]
fn guitar_tab_staff_tab_and_percussion_pixel_aesthetics_zero_collision() {
    let opt = deterministic_usvg_options();

    let guitar_tab = ScoreDocument::sample_acoustic_guitar_tab();
    let guitar_staff_tab = make_guitar_staff_tab_fixture();
    let drum_groove = ScoreDocument::sample_drum_kit_groove();
    let rock_quartet = build_rock_quartet_fixture();

    let cases: [(&str, &ScoreDocument, NotationViewMode); 4] = [
        ("guitar-tab", &guitar_tab, NotationViewMode::Staff),
        (
            "guitar-staff-tab",
            &guitar_staff_tab,
            NotationViewMode::StaffTab,
        ),
        ("drum-groove", &drum_groove, NotationViewMode::Staff),
        ("rock-quartet", &rock_quartet, NotationViewMode::Staff),
    ];

    for theme in [MusicFontTheme::Bravura, MusicFontTheme::Petaluma] {
        for (name, doc, mode) in cases {
            let eng = engrave_score_with_view(doc, theme, 88.0, mode);
            let bbox_viols =
                audit_engraved_score_with_measurer(doc, &eng, measure_embedded_text_bbox_sp);
            assert!(
                bbox_viols.is_empty(),
                "{name} ({theme:?} {mode:?}) Tuffy bbox audit failed: {bbox_viols:#?}"
            );
            let aes_viols = audit_typographic_aesthetics(doc, &eng);
            assert!(
                aes_viols.is_empty(),
                "{name} ({theme:?} {mode:?}) typographic aesthetics lint failed: {aes_viols:#?}"
            );
            for sys in &eng.systems {
                audit_staff_system_pixel_layers(
                    &format!("{name}-{theme:?}"),
                    &eng,
                    sys,
                    &opt,
                    false,
                );
            }
            audit_rendered_note_ink_density(&format!("{name}-{theme:?}"), &eng, &opt);
        }
    }
}
