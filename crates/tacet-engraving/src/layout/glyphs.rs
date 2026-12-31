use smufl::Glyph;
use tacet_ir::{
    ArticulationSet, ChordFretboard, Clef, DrumHeadStyle, EventId, GuitarBrushDirection,
    KeySignature, TimeSignature,
};

use crate::fonts::{smufl_glyph_bbox, smufl_metadata, time_sig_digit_glyph, EngravingMetrics};
use crate::types::{ColorRole, DrawPrimitive, MusicFontTheme, PathCmdSp, PointSp, RectSp};

use super::sizing::{staff_pos_to_y, tab_staff_height_sp, STAFF_HEIGHT_SP, TAB_FRET_GLYPH_SCALE};

/// Builds a tapered cubic-Bézier ribbon for musical ties and slurs (thick at midpoint, pointed at tips).
pub(crate) fn build_tapered_arc(
    start: PointSp,
    end: PointSp,
    arch_height_sp: f32,
    event_id: Option<EventId>,
) -> DrawPrimitive {
    let dx = end.x - start.x;
    let dy = end.y - start.y;
    let mid_thick = if arch_height_sp >= 0.0 { 0.2 } else { -0.2 };

    let c1_outer = PointSp::new(
        start.x + dx * 0.25,
        start.y + dy * 0.25 + arch_height_sp + mid_thick,
    );
    let c2_outer = PointSp::new(
        start.x + dx * 0.75,
        start.y + dy * 0.75 + arch_height_sp + mid_thick,
    );
    let c1_inner = PointSp::new(start.x + dx * 0.75, start.y + dy * 0.75 + arch_height_sp);
    let c2_inner = PointSp::new(start.x + dx * 0.25, start.y + dy * 0.25 + arch_height_sp);

    DrawPrimitive::FilledPath {
        commands: vec![
            PathCmdSp::MoveTo(start),
            PathCmdSp::CubicTo {
                ctrl1: c1_outer,
                ctrl2: c2_outer,
                to: end,
            },
            PathCmdSp::CubicTo {
                ctrl1: c1_inner,
                ctrl2: c2_inner,
                to: start,
            },
            PathCmdSp::Close,
        ],
        role: ColorRole::Ink,
        event_id,
    }
}

pub(crate) fn build_grand_staff_brace(x: f32, top_y: f32, bot_y: f32) -> DrawPrimitive {
    let mid_y = (top_y + bot_y) * 0.5;
    let w = 0.75;
    DrawPrimitive::FilledPath {
        commands: vec![
            PathCmdSp::MoveTo(PointSp::new(x, top_y)),
            PathCmdSp::CubicTo {
                ctrl1: PointSp::new(x - w * 1.1, top_y + (mid_y - top_y) * 0.3),
                ctrl2: PointSp::new(x + w * 0.2, mid_y - (mid_y - top_y) * 0.15),
                to: PointSp::new(x - w, mid_y),
            },
            PathCmdSp::CubicTo {
                ctrl1: PointSp::new(x + w * 0.2, mid_y + (bot_y - mid_y) * 0.15),
                ctrl2: PointSp::new(x - w * 1.1, bot_y - (bot_y - mid_y) * 0.3),
                to: PointSp::new(x, bot_y),
            },
            PathCmdSp::CubicTo {
                ctrl1: PointSp::new(x - w * 0.75, bot_y - (bot_y - mid_y) * 0.3),
                ctrl2: PointSp::new(x + w * 0.35, mid_y + (bot_y - mid_y) * 0.15),
                to: PointSp::new(x - w * 0.68, mid_y),
            },
            PathCmdSp::CubicTo {
                ctrl1: PointSp::new(x + w * 0.35, mid_y - (mid_y - top_y) * 0.15),
                ctrl2: PointSp::new(x - w * 0.75, top_y + (mid_y - top_y) * 0.3),
                to: PointSp::new(x, top_y),
            },
            PathCmdSp::Close,
        ],
        role: ColorRole::Ink,
        event_id: None,
    }
}

/// Builds a crisp orchestral / chamber-ensemble square bracket `[` with tapered top and bottom hooks.
pub(crate) fn build_ensemble_bracket(x: f32, top_y: f32, bot_y: f32) -> DrawPrimitive {
    let spine_l = x - 0.42;
    let spine_r = x - 0.14;
    let top_ext = top_y - 0.28;
    let bot_ext = bot_y + 0.28;
    let hook_tip_x = x + 0.22;
    DrawPrimitive::FilledPath {
        commands: vec![
            PathCmdSp::MoveTo(PointSp::new(spine_l, top_ext)),
            PathCmdSp::LineTo(PointSp::new(hook_tip_x, top_ext - 0.22)),
            PathCmdSp::LineTo(PointSp::new(hook_tip_x, top_ext - 0.02)),
            PathCmdSp::LineTo(PointSp::new(spine_r, top_y + 0.08)),
            PathCmdSp::LineTo(PointSp::new(spine_r, bot_y - 0.08)),
            PathCmdSp::LineTo(PointSp::new(hook_tip_x, bot_ext + 0.02)),
            PathCmdSp::LineTo(PointSp::new(hook_tip_x, bot_ext + 0.22)),
            PathCmdSp::LineTo(PointSp::new(spine_l, bot_ext)),
            PathCmdSp::Close,
        ],
        role: ColorRole::Ink,
        event_id: None,
    }
}

pub(super) fn draw_clef_for_strings(
    primitives: &mut Vec<DrawPrimitive>,
    clef: Clef,
    tab_strings: usize,
    x: f32,
    staff_top_y: f32,
    scale: f32,
) {
    let (glyph, y, eff_scale) = match clef {
        Clef::Treble => (Glyph::GClef, staff_pos_to_y(staff_top_y, 2), scale),
        Clef::Bass => (Glyph::FClef, staff_pos_to_y(staff_top_y, 6), scale),
        Clef::Alto => (Glyph::CClef, staff_pos_to_y(staff_top_y, 4), scale),
        Clef::Percussion => (
            Glyph::UnpitchedPercussionClef1,
            staff_pos_to_y(staff_top_y, 4),
            scale,
        ),
        Clef::Tab => {
            let tab_h = tab_staff_height_sp(tab_strings);
            let center_y = staff_top_y + tab_h * 0.5;
            if tab_strings <= 4 {
                (Glyph::_4StringTabClef, center_y, scale * 1.02)
            } else {
                let ratio = (tab_h / 6.75).clamp(0.84, 1.24);
                (Glyph::_6StringTabClef, center_y, scale * 1.04 * ratio)
            }
        }
    };
    primitives.push(DrawPrimitive::SmuflGlyph {
        pos_sp: PointSp::new(x, y),
        glyph,
        codepoint: glyph.codepoint(),
        scale: eff_scale,
        role: ColorRole::Ink,
        event_id: None,
    });
}

pub(super) fn draw_guitar_octave_treble_clef(
    primitives: &mut Vec<DrawPrimitive>,
    x: f32,
    staff_top_y: f32,
    scale: f32,
) {
    primitives.push(DrawPrimitive::SmuflGlyph {
        pos_sp: PointSp::new(x, staff_pos_to_y(staff_top_y, 2)),
        glyph: Glyph::GClef8Vb,
        codepoint: Glyph::GClef8Vb.codepoint(),
        scale,
        role: ColorRole::Ink,
        event_id: None,
    });
}

pub(super) fn fingering_digit_glyph(digit: u8) -> Glyph {
    match digit {
        0 => Glyph::Fingering0,
        1 => Glyph::Fingering1,
        2 => Glyph::Fingering2,
        3 => Glyph::Fingering3,
        4 => Glyph::Fingering4,
        5 => Glyph::Fingering5,
        6 => Glyph::Fingering6,
        7 => Glyph::Fingering7,
        8 => Glyph::Fingering8,
        _ => Glyph::Fingering9,
    }
}

/// Emits a guitar TAB fret numeral (`0..=29`) as pure SMuFL lining-figure glyphs
/// (`Glyph::Fingering0..=Fingering9`), optically centered horizontally on `col_cx` and
/// vertically on string line `sy` with `0.000 sp` drift across GPUI, SVG, PNG, and PDF.
/// Returns the exact ink horizontal span `(ink_left, ink_right)` in `StaffSpaces`.
pub(super) fn emit_tab_fret_numeral(
    primitives: &mut Vec<DrawPrimitive>,
    font_theme: MusicFontTheme,
    fret: u8,
    col_cx: f32,
    sy: f32,
    event_id: EventId,
) -> (f32, f32) {
    let fret_str = fret.to_string();
    let mut digits: Vec<(Glyph, RectSp)> = Vec::with_capacity(fret_str.len());
    for ch in fret_str.chars() {
        let d = ch.to_digit(10).unwrap_or(0) as u8;
        let glyph = fingering_digit_glyph(d);
        let bb = smufl_glyph_bbox(
            font_theme,
            glyph.codepoint(),
            PointSp::new(0.0, 0.0),
            TAB_FRET_GLYPH_SCALE,
        )
        .unwrap_or(RectSp::new(0.0, -1.0, 0.65, 1.0));
        digits.push((glyph, bb));
    }
    let gap = 0.12f32;
    let total_w: f32 = digits.iter().map(|(_, bb)| bb.w).sum::<f32>()
        + gap * (digits.len().saturating_sub(1) as f32);
    let ink_l = col_cx - total_w * 0.5;
    let mut cur_x = ink_l;
    for (glyph, bb) in digits {
        let gx = cur_x - bb.x;
        let gy = sy - (bb.y + bb.h * 0.5);
        primitives.push(DrawPrimitive::SmuflGlyph {
            pos_sp: PointSp::new(gx, gy),
            glyph,
            codepoint: glyph.codepoint(),
            scale: TAB_FRET_GLYPH_SCALE,
            role: ColorRole::Ink,
            event_id: Some(event_id),
        });
        cur_x += bb.w + gap;
    }
    (ink_l, ink_l + total_w)
}

/// Emits an optically centered `✕` dead-note glyph (`Glyph::NoteheadXBlack`) on TAB string `sy`,
/// returning its exact horizontal ink span `(ink_l, ink_r)`.
pub(super) fn emit_tab_dead_note_glyph(
    primitives: &mut Vec<DrawPrimitive>,
    font_theme: MusicFontTheme,
    col_cx: f32,
    sy: f32,
    event_id: EventId,
) -> (f32, f32) {
    let glyph = Glyph::NoteheadXBlack;
    let scale = 0.88f32;
    let bb = smufl_glyph_bbox(font_theme, glyph.codepoint(), PointSp::new(0.0, 0.0), scale)
        .unwrap_or(RectSp::new(0.0, -0.45, 0.9, 0.9));
    let gx = col_cx - (bb.x + bb.w * 0.5);
    let gy = sy - (bb.y + bb.h * 0.5);
    primitives.push(DrawPrimitive::SmuflGlyph {
        pos_sp: PointSp::new(gx, gy),
        glyph,
        codepoint: glyph.codepoint(),
        scale,
        role: ColorRole::Ink,
        event_id: Some(event_id),
    });
    (gx + bb.x, gx + bb.x + bb.w)
}

/// Emits crisp vector `<` and `>` natural/artificial harmonic chevrons flanking `(digit_l, digit_r)`
/// with a strict `0.18 sp` clearance so they never overlap fret numeral pixels.
/// Returns the expanded outer horizontal ink span `(outer_l, outer_r)`.
pub(super) fn emit_tab_harmonic_chevrons(
    primitives: &mut Vec<DrawPrimitive>,
    digit_l: f32,
    digit_r: f32,
    sy: f32,
    event_id: EventId,
) -> (f32, f32) {
    let gap = 0.18f32;
    let w = 0.28f32;
    let half_h = 0.38f32;
    let thick = 0.095f32;

    // Left chevron `<`: apex at `(digit_l - gap - w, sy)`, tips at `(digit_l - gap, sy ± half_h)`
    let lx_tip = digit_l - gap;
    let lx_apex = lx_tip - w;
    primitives.push(DrawPrimitive::FilledPath {
        commands: vec![
            PathCmdSp::MoveTo(PointSp::new(lx_tip, sy - half_h)),
            PathCmdSp::LineTo(PointSp::new(lx_tip, sy - half_h + thick)),
            PathCmdSp::LineTo(PointSp::new(lx_apex + thick, sy)),
            PathCmdSp::LineTo(PointSp::new(lx_tip, sy + half_h - thick)),
            PathCmdSp::LineTo(PointSp::new(lx_tip, sy + half_h)),
            PathCmdSp::LineTo(PointSp::new(lx_apex, sy)),
            PathCmdSp::Close,
        ],
        role: ColorRole::Ink,
        event_id: Some(event_id),
    });

    // Right chevron `>`: apex at `(digit_r + gap + w, sy)`, tips at `(digit_r + gap, sy ± half_h)`
    let rx_tip = digit_r + gap;
    let rx_apex = rx_tip + w;
    primitives.push(DrawPrimitive::FilledPath {
        commands: vec![
            PathCmdSp::MoveTo(PointSp::new(rx_tip, sy - half_h)),
            PathCmdSp::LineTo(PointSp::new(rx_apex, sy)),
            PathCmdSp::LineTo(PointSp::new(rx_tip, sy + half_h)),
            PathCmdSp::LineTo(PointSp::new(rx_tip, sy + half_h - thick)),
            PathCmdSp::LineTo(PointSp::new(rx_apex - thick, sy)),
            PathCmdSp::LineTo(PointSp::new(rx_tip, sy - half_h + thick)),
            PathCmdSp::Close,
        ],
        role: ColorRole::Ink,
        event_id: Some(event_id),
    });

    (lx_apex, rx_apex)
}

/// Emits crisp symmetric curved vector parentheses `(` and `)` flanking `[inner_l, inner_r]`
/// centered vertically at `cy`, returning the expanded outer span `(outer_l, outer_r)`.
/// Used for both guitar TAB ghost frets `(7)` and 5-line/percussion ghost noteheads `(●)`.
pub(super) fn emit_ghost_parens(
    primitives: &mut Vec<DrawPrimitive>,
    inner_l: f32,
    inner_r: f32,
    cy: f32,
    half_h: f32,
    gap: f32,
    event_id: EventId,
) -> (f32, f32) {
    let w = 0.20f32;
    let thick = 0.085f32;
    let top_y = cy - half_h;
    let bot_y = cy + half_h;
    let ctrl_dy = half_h * 0.56;

    // Left parenthesis `(`: tips at `lx_tip`, belly bulging left to `lx_outer`.
    let lx_tip = inner_l - gap;
    let lx_outer = lx_tip - w;
    primitives.push(DrawPrimitive::FilledPath {
        commands: vec![
            PathCmdSp::MoveTo(PointSp::new(lx_tip, top_y)),
            PathCmdSp::CubicTo {
                ctrl1: PointSp::new(lx_outer - 0.02, cy - ctrl_dy),
                ctrl2: PointSp::new(lx_outer - 0.02, cy + ctrl_dy),
                to: PointSp::new(lx_tip, bot_y),
            },
            PathCmdSp::LineTo(PointSp::new(lx_tip + thick * 0.65, bot_y)),
            PathCmdSp::CubicTo {
                ctrl1: PointSp::new(lx_outer + thick, cy + ctrl_dy),
                ctrl2: PointSp::new(lx_outer + thick, cy - ctrl_dy),
                to: PointSp::new(lx_tip + thick * 0.65, top_y),
            },
            PathCmdSp::Close,
        ],
        role: ColorRole::Ink,
        event_id: Some(event_id),
    });

    // Right parenthesis `)`: mirror of left parenthesis around `inner_r + gap`.
    let rx_tip = inner_r + gap;
    let rx_outer = rx_tip + w;
    primitives.push(DrawPrimitive::FilledPath {
        commands: vec![
            PathCmdSp::MoveTo(PointSp::new(rx_tip, top_y)),
            PathCmdSp::CubicTo {
                ctrl1: PointSp::new(rx_outer + 0.02, cy - ctrl_dy),
                ctrl2: PointSp::new(rx_outer + 0.02, cy + ctrl_dy),
                to: PointSp::new(rx_tip, bot_y),
            },
            PathCmdSp::LineTo(PointSp::new(rx_tip - thick * 0.65, bot_y)),
            PathCmdSp::CubicTo {
                ctrl1: PointSp::new(rx_outer - thick, cy + ctrl_dy),
                ctrl2: PointSp::new(rx_outer - thick, cy - ctrl_dy),
                to: PointSp::new(rx_tip - thick * 0.65, top_y),
            },
            PathCmdSp::Close,
        ],
        role: ColorRole::Ink,
        event_id: Some(event_id),
    });

    (lx_outer, rx_outer)
}

/// Emits a sinusoidal vector vibrato wave ribbon (`~~~`) centered horizontally at `cx` and `cy`.
pub(super) fn emit_vibrato_wave(
    primitives: &mut Vec<DrawPrimitive>,
    cx: f32,
    cy: f32,
    width_sp: f32,
    event_id: EventId,
) {
    const SAMPLES: usize = 16;
    let x0 = cx - width_sp * 0.5;
    let amp = 0.125f32;
    let half_t = 0.058f32;
    let cycles = 3.0f32;

    let mut top_pts = Vec::with_capacity(SAMPLES + 1);
    let mut bot_pts = Vec::with_capacity(SAMPLES + 1);
    for i in 0..=SAMPLES {
        let t = (i as f32) / (SAMPLES as f32);
        let px = x0 + t * width_sp;
        let py = cy + (t * cycles * std::f32::consts::TAU).sin() * amp;
        top_pts.push(PointSp::new(px, py - half_t));
        bot_pts.push(PointSp::new(px, py + half_t));
    }

    let mut cmds = Vec::with_capacity((SAMPLES + 1) * 2 + 2);
    cmds.push(PathCmdSp::MoveTo(top_pts[0]));
    for &pt in &top_pts[1..] {
        cmds.push(PathCmdSp::LineTo(pt));
    }
    for &pt in bot_pts.iter().rev() {
        cmds.push(PathCmdSp::LineTo(pt));
    }
    cmds.push(PathCmdSp::Close);
    primitives.push(DrawPrimitive::FilledPath {
        commands: cmds,
        role: ColorRole::Ink,
        event_id: Some(event_id),
    });
}

/// Emits a vertical strum / brush arrow (`↓` Downstroke or `↑` Upstroke) immediately to the left
/// of a guitar TAB chord, registering clean cutouts on every crossed TAB string line.
#[allow(clippy::too_many_arguments)]
pub(super) fn emit_tab_brush_arrow(
    primitives: &mut Vec<DrawPrimitive>,
    arrow_x: f32,
    top_sy: f32,
    bot_sy: f32,
    direction: GuitarBrushDirection,
    event_id: EventId,
    cutouts: &mut [Vec<(f32, f32)>],
) {
    let half_w = 0.048f32;
    let head_h = 0.30f32;
    let head_hw = 0.19f32;
    let (y_top, y_bot) = if (bot_sy - top_sy) < 0.80 {
        let mid = (top_sy + bot_sy) * 0.5;
        (mid - 0.58, mid + 0.58)
    } else {
        (top_sy - 0.32, bot_sy + 0.32)
    };

    match direction {
        GuitarBrushDirection::Down => {
            let shaft_bot = (y_bot - head_h + 0.05).max(y_top + 0.20);
            primitives.push(DrawPrimitive::Rect {
                rect_sp: RectSp::new(arrow_x - half_w, y_top, half_w * 2.0, shaft_bot - y_top),
                role: ColorRole::Ink,
                pixel_snap_y: false,
            });
            primitives.push(DrawPrimitive::FilledPath {
                commands: vec![
                    PathCmdSp::MoveTo(PointSp::new(arrow_x, y_bot + 0.06)),
                    PathCmdSp::LineTo(PointSp::new(arrow_x - head_hw, y_bot - head_h)),
                    PathCmdSp::LineTo(PointSp::new(arrow_x + head_hw, y_bot - head_h)),
                    PathCmdSp::Close,
                ],
                role: ColorRole::Ink,
                event_id: Some(event_id),
            });
        }
        GuitarBrushDirection::Up => {
            let shaft_top = (y_top + head_h - 0.05).min(y_bot - 0.20);
            primitives.push(DrawPrimitive::Rect {
                rect_sp: RectSp::new(arrow_x - half_w, shaft_top, half_w * 2.0, y_bot - shaft_top),
                role: ColorRole::Ink,
                pixel_snap_y: false,
            });
            primitives.push(DrawPrimitive::FilledPath {
                commands: vec![
                    PathCmdSp::MoveTo(PointSp::new(arrow_x, y_top - 0.06)),
                    PathCmdSp::LineTo(PointSp::new(arrow_x - head_hw, y_top + head_h)),
                    PathCmdSp::LineTo(PointSp::new(arrow_x + head_hw, y_top + head_h)),
                    PathCmdSp::Close,
                ],
                role: ColorRole::Ink,
                event_id: Some(event_id),
            });
        }
    }

    for (s_idx, slot) in cutouts.iter_mut().enumerate() {
        let sy = (s_idx as f32) * super::sizing::TAB_LINE_STEP_SP;
        if sy >= y_top - 0.22 && sy <= y_bot + 0.22 {
            slot.push((arrow_x - 0.28, arrow_x + 0.28));
        }
    }
}

/// Emits a thick slanted vector stroke between two endpoints `(x0, y0) -> (x1, y1)`.
pub(super) fn build_slanted_ribbon(
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    thickness: f32,
    event_id: Option<EventId>,
) -> DrawPrimitive {
    let dx = x1 - x0;
    let dy = y1 - y0;
    let len = (dx * dx + dy * dy).sqrt().max(1e-4);
    let nx = -dy / len * (thickness * 0.5);
    let ny = dx / len * (thickness * 0.5);
    DrawPrimitive::FilledPath {
        commands: vec![
            PathCmdSp::MoveTo(PointSp::new(x0 + nx, y0 + ny)),
            PathCmdSp::LineTo(PointSp::new(x1 + nx, y1 + ny)),
            PathCmdSp::LineTo(PointSp::new(x1 - nx, y1 - ny)),
            PathCmdSp::LineTo(PointSp::new(x0 - nx, y0 - ny)),
            PathCmdSp::Close,
        ],
        role: ColorRole::Ink,
        event_id,
    }
}

/// Formats bend interval in quarter-tones into standard Hal Leonard / Guitar Pro label text.
pub(super) fn format_bend_label(quarter_tones: u8) -> &'static str {
    match quarter_tones {
        1 => "1/4",
        2 => "1/2",
        3 => "3/4",
        4 => "full",
        5 => "1¼",
        6 => "1½",
        7 => "1¾",
        _ => "2",
    }
}

/// Formats Capo fret (`1..=12`) into Roman numerals (`I` .. `XII`).
pub(super) fn format_capo_roman(capo: u8) -> String {
    match capo {
        1 => "I".to_owned(),
        2 => "II".to_owned(),
        3 => "III".to_owned(),
        4 => "IV".to_owned(),
        5 => "V".to_owned(),
        6 => "VI".to_owned(),
        7 => "VII".to_owned(),
        8 => "VIII".to_owned(),
        9 => "IX".to_owned(),
        10 => "X".to_owned(),
        11 => "XI".to_owned(),
        12 => "XII".to_owned(),
        n => n.to_string(),
    }
}

/// Emits a curved upward TAB pitch-bend arrow (and optional release curve) arching cleanly
/// above String 1, returning the bend label's top Y and registering cutouts on every crossed string.
#[allow(clippy::too_many_arguments)]
pub(super) fn emit_tab_bend_arrow(
    primitives: &mut Vec<DrawPrimitive>,
    outer_r: f32,
    string_1_to_n: u8,
    sy: f32,
    quarter_tones: u8,
    release: bool,
    event_id: EventId,
    cutouts: &mut [Vec<(f32, f32)>],
) {
    let x0 = outer_r + 0.22;
    let y0 = sy - 0.14;
    let tip_x = outer_r + 0.74;
    let tip_y = -0.88;
    let half_w = 0.052f32;

    // Curved upward shaft via cubic Bezier ribbon (`x0,y0` curving horizontally then vertically to `tip_x,tip_y`).
    let c1 = PointSp::new(x0 + (tip_x - x0) * 0.78, y0);
    let c2 = PointSp::new(tip_x, y0 - (y0 - tip_y) * 0.35);
    let shaft_end_y = tip_y + 0.22;
    primitives.push(DrawPrimitive::FilledPath {
        commands: vec![
            PathCmdSp::MoveTo(PointSp::new(x0, y0 - half_w)),
            PathCmdSp::CubicTo {
                ctrl1: PointSp::new(c1.x - half_w, c1.y - half_w),
                ctrl2: PointSp::new(c2.x - half_w, c2.y),
                to: PointSp::new(tip_x - half_w, shaft_end_y),
            },
            PathCmdSp::LineTo(PointSp::new(tip_x + half_w, shaft_end_y)),
            PathCmdSp::CubicTo {
                ctrl1: PointSp::new(c2.x + half_w, c2.y),
                ctrl2: PointSp::new(c1.x + half_w, c1.y + half_w),
                to: PointSp::new(x0, y0 + half_w),
            },
            PathCmdSp::Close,
        ],
        role: ColorRole::Ink,
        event_id: Some(event_id),
    });

    // Crisp upward arrowhead triangle.
    primitives.push(DrawPrimitive::FilledPath {
        commands: vec![
            PathCmdSp::MoveTo(PointSp::new(tip_x, tip_y - 0.06)),
            PathCmdSp::LineTo(PointSp::new(tip_x + 0.21, tip_y + 0.28)),
            PathCmdSp::LineTo(PointSp::new(tip_x - 0.21, tip_y + 0.28)),
            PathCmdSp::Close,
        ],
        role: ColorRole::Ink,
        event_id: Some(event_id),
    });

    // Bend interval label (`1/2`, `full`, `1½`, ...) centered above the arrowhead.
    let lbl = format_bend_label(quarter_tones);
    let lbl_w = super::sizing::estimate_text_width_sp(lbl, 0.78);
    primitives.push(DrawPrimitive::TextLabel {
        pos_sp: PointSp::new(tip_x - lbl_w * 0.5, tip_y - 0.30),
        text: lbl.to_owned(),
        size_sp: 0.78,
        bold: true,
        italic: false,
        role: ColorRole::Ink,
    });

    // Register string cutouts on every TAB string crossed by the upward bend shaft.
    let s_max = (string_1_to_n as usize).min(cutouts.len());
    for slot in cutouts.iter_mut().take(s_max) {
        slot.push((outer_r + 0.10, tip_x + 0.18));
    }

    // Optional symmetric downward release curve (`bend + release`).
    if release {
        let rx0 = tip_x + 0.14;
        let ry0 = tip_y + 0.08;
        let rx1 = tip_x + 0.58;
        let ry1 = (sy - 0.18).min(0.45);
        let rc1 = PointSp::new(rx1, ry0 + (ry1 - ry0) * 0.25);
        let rc2 = PointSp::new(rx1, ry1 - (ry1 - ry0) * 0.25);
        primitives.push(DrawPrimitive::FilledPath {
            commands: vec![
                PathCmdSp::MoveTo(PointSp::new(rx0, ry0 - half_w)),
                PathCmdSp::CubicTo {
                    ctrl1: PointSp::new(rc1.x + half_w, rc1.y),
                    ctrl2: PointSp::new(rc2.x + half_w, rc2.y),
                    to: PointSp::new(rx1 + half_w, ry1 - 0.20),
                },
                PathCmdSp::LineTo(PointSp::new(rx1 - half_w, ry1 - 0.20)),
                PathCmdSp::CubicTo {
                    ctrl1: PointSp::new(rc2.x - half_w, rc2.y),
                    ctrl2: PointSp::new(rc1.x - half_w, rc1.y),
                    to: PointSp::new(rx0, ry0 + half_w),
                },
                PathCmdSp::Close,
            ],
            role: ColorRole::Ink,
            event_id: Some(event_id),
        });
        primitives.push(DrawPrimitive::FilledPath {
            commands: vec![
                PathCmdSp::MoveTo(PointSp::new(rx1, ry1 + 0.04)),
                PathCmdSp::LineTo(PointSp::new(rx1 - 0.19, ry1 - 0.26)),
                PathCmdSp::LineTo(PointSp::new(rx1 + 0.19, ry1 - 0.26)),
                PathCmdSp::Close,
            ],
            role: ColorRole::Ink,
            event_id: Some(event_id),
        });
        if let Some(slot0) = cutouts.first_mut() {
            slot0.push((rx0 - 0.08, rx1 + 0.24));
        }
    }
}

/// Emits a crisp 16-segment filled vector circle centered at `(cx, cy)` with radius `r`.
fn build_filled_dot(cx: f32, cy: f32, r: f32, role: ColorRole) -> DrawPrimitive {
    const N: usize = 12;
    let mut cmds = Vec::with_capacity(N + 2);
    for i in 0..N {
        let a = (i as f32) * std::f32::consts::TAU / (N as f32);
        let pt = PointSp::new(cx + r * a.cos(), cy + r * a.sin());
        if i == 0 {
            cmds.push(PathCmdSp::MoveTo(pt));
        } else {
            cmds.push(PathCmdSp::LineTo(pt));
        }
    }
    cmds.push(PathCmdSp::Close);
    DrawPrimitive::FilledPath {
        commands: cmds,
        role,
        event_id: None,
    }
}

/// Emits a hollow vector ring (`○`) using NonZero winding (outer CW + inner CCW).
fn build_hollow_ring(cx: f32, cy: f32, r_out: f32, r_in: f32, role: ColorRole) -> DrawPrimitive {
    const N: usize = 12;
    let mut cmds = Vec::with_capacity(N * 2 + 4);
    for i in 0..N {
        let a = (i as f32) * std::f32::consts::TAU / (N as f32);
        let pt = PointSp::new(cx + r_out * a.cos(), cy + r_out * a.sin());
        if i == 0 {
            cmds.push(PathCmdSp::MoveTo(pt));
        } else {
            cmds.push(PathCmdSp::LineTo(pt));
        }
    }
    cmds.push(PathCmdSp::Close);
    for i in (0..N).rev() {
        let a = (i as f32) * std::f32::consts::TAU / (N as f32);
        let pt = PointSp::new(cx + r_in * a.cos(), cy + r_in * a.sin());
        if i == N - 1 {
            cmds.push(PathCmdSp::MoveTo(pt));
        } else {
            cmds.push(PathCmdSp::LineTo(pt));
        }
    }
    cmds.push(PathCmdSp::Close);
    DrawPrimitive::FilledPath {
        commands: cmds,
        role,
        event_id: None,
    }
}

/// Renders a publication-grade vector Guitar Chord Fretboard Diagram directly above a chord symbol.
/// Returns the topmost Y coordinate (`top_y`) used by the diagram + muted/open markers.
pub(super) fn draw_chord_fretboard_diagram(
    primitives: &mut Vec<DrawPrimitive>,
    fb: &ChordFretboard,
    left_x: f32,
    bottom_y: f32,
) -> f32 {
    let n_str = fb.string_frets.len().clamp(4, 6);
    let str_step = 0.36f32;
    let fret_step = 0.42f32;
    let line_t = 0.055f32;
    let grid_w = (n_str - 1) as f32 * str_step;
    let grid_h = 4.0 * fret_step;
    let gx = left_x + 0.10;
    let grid_top = bottom_y - grid_h;

    // Top nut bar (thick when `first_fret <= 1`, thin regular fret bar otherwise + `"Nfr"` label).
    let nut_h = if fb.first_fret <= 1 { 0.15 } else { line_t };
    primitives.push(DrawPrimitive::Rect {
        rect_sp: RectSp::new(gx, grid_top, grid_w + line_t, nut_h),
        role: ColorRole::Ink,
        pixel_snap_y: true,
    });
    if fb.first_fret > 1 {
        primitives.push(DrawPrimitive::TextLabel {
            pos_sp: PointSp::new(gx + grid_w + 0.20, grid_top + 0.56),
            text: format!("{}fr", fb.first_fret),
            size_sp: 0.68,
            bold: false,
            italic: false,
            role: ColorRole::MeasureNumber,
        });
    }

    // 4 horizontal fret lines below nut.
    for f in 1..=4 {
        let fy = grid_top + (f as f32) * fret_step;
        primitives.push(DrawPrimitive::Rect {
            rect_sp: RectSp::new(gx, fy, grid_w + line_t, line_t),
            role: ColorRole::StaffLine,
            pixel_snap_y: true,
        });
    }

    // Vertical string lines + muted (`×`), open (`○`), or fretted (`●`) markers.
    let marker_y = grid_top - 0.25;
    for (i, &fret_val) in fb.string_frets.iter().take(n_str).enumerate() {
        let sx = gx + (i as f32) * str_step;
        let scx = sx + line_t * 0.5;
        primitives.push(DrawPrimitive::Rect {
            rect_sp: RectSp::new(sx, grid_top, line_t, grid_h + line_t),
            role: ColorRole::StaffLine,
            pixel_snap_y: false,
        });
        if fret_val < 0 {
            let r = 0.095f32;
            primitives.push(build_slanted_ribbon(
                scx - r,
                marker_y - r,
                scx + r,
                marker_y + r,
                0.055,
                None,
            ));
            primitives.push(build_slanted_ribbon(
                scx - r,
                marker_y + r,
                scx + r,
                marker_y - r,
                0.055,
                None,
            ));
        } else if fret_val == 0 {
            primitives.push(build_hollow_ring(
                scx,
                marker_y,
                0.11,
                0.058,
                ColorRole::Ink,
            ));
        } else {
            let f_row = (fret_val as f32).clamp(1.0, 4.0);
            let dot_y = grid_top + (f_row - 0.5) * fret_step + 0.03;
            primitives.push(build_filled_dot(scx, dot_y, 0.125, ColorRole::Ink));
        }
    }

    marker_y - 0.22
}

pub(super) fn draw_key_signature(
    primitives: &mut Vec<DrawPrimitive>,
    key: KeySignature,
    clef: Clef,
    start_x: f32,
    staff_top_y: f32,
) -> f32 {
    if key.fifths == 0 || clef.suppresses_key_and_accidentals() {
        return start_x;
    }
    let (glyph, positions): (Glyph, [i32; 7]) = if key.fifths > 0 {
        match clef {
            Clef::Treble => (Glyph::AccidentalSharp, [8, 5, 9, 6, 3, 7, 4]),
            Clef::Bass => (Glyph::AccidentalSharp, [6, 3, 7, 4, 1, 5, 2]),
            Clef::Alto => (Glyph::AccidentalSharp, [7, 4, 8, 5, 2, 6, 3]),
            Clef::Percussion | Clef::Tab => return start_x,
        }
    } else {
        match clef {
            Clef::Treble => (Glyph::AccidentalFlat, [4, 7, 3, 6, 2, 5, 1]),
            Clef::Bass => (Glyph::AccidentalFlat, [2, 5, 1, 4, 0, 3, -1]),
            Clef::Alto => (Glyph::AccidentalFlat, [3, 6, 2, 5, 1, 4, 0]),
            Clef::Percussion | Clef::Tab => return start_x,
        }
    };
    let count = key.fifths.unsigned_abs() as usize;
    let mut x = start_x;
    for &pos in positions.iter().take(count) {
        primitives.push(DrawPrimitive::SmuflGlyph {
            pos_sp: PointSp::new(x, staff_pos_to_y(staff_top_y, pos)),
            glyph,
            codepoint: glyph.codepoint(),
            scale: 1.0,
            role: ColorRole::Ink,
            event_id: None,
        });
        x += 0.95;
    }
    x + 0.5
}

pub(super) fn draw_time_signature_for_clef(
    primitives: &mut Vec<DrawPrimitive>,
    ts: TimeSignature,
    clef: Clef,
    tab_strings: usize,
    x: f32,
    staff_top_y: f32,
) {
    let (scale, col_step, y_num, y_den) = if clef.is_tab() {
        if tab_strings == 6 {
            (1.28, 1.45, staff_top_y + 2.05, staff_top_y + 4.70)
        } else {
            let tab_h = tab_staff_height_sp(tab_strings);
            let s = (tab_h / 5.27).clamp(0.94, 1.38);
            (
                s,
                s * 1.14,
                staff_top_y + tab_h * 0.28,
                staff_top_y + tab_h * 0.72,
            )
        }
    } else {
        (1.0, 1.15, staff_top_y + 1.0, staff_top_y + 3.0)
    };
    let num_s = ts.num.to_string();
    let den_s = ts.den.to_string();
    let max_cols = num_s.len().max(den_s.len());
    let draw_number = |primitives: &mut Vec<DrawPrimitive>, s: &str, y: f32| {
        let row_offset = (max_cols - s.len()) as f32 * col_step * 0.5;
        for (idx, ch) in s.chars().enumerate() {
            let d = ch.to_digit(10).unwrap_or(4) as u8;
            let glyph = time_sig_digit_glyph(d);
            primitives.push(DrawPrimitive::SmuflGlyph {
                pos_sp: PointSp::new(x + row_offset + (idx as f32) * col_step, y),
                glyph,
                codepoint: glyph.codepoint(),
                scale,
                role: ColorRole::Ink,
                event_id: None,
            });
        }
    };
    draw_number(primitives, &num_s, y_num);
    draw_number(primitives, &den_s, y_den);
}

pub(super) fn drum_notehead_glyph(style: DrumHeadStyle, base_denom: u32) -> Glyph {
    match (style, base_denom) {
        (DrumHeadStyle::Normal, 1) => Glyph::NoteheadWhole,
        (DrumHeadStyle::Normal, 2) => Glyph::NoteheadHalf,
        (DrumHeadStyle::Normal, _) => Glyph::NoteheadBlack,
        (DrumHeadStyle::Cross, 1) => Glyph::NoteheadXWhole,
        (DrumHeadStyle::Cross, 2) => Glyph::NoteheadXHalf,
        (DrumHeadStyle::Cross, _) => Glyph::NoteheadXBlack,
        (DrumHeadStyle::CircleCross, 1) => Glyph::NoteheadCircleXWhole,
        (DrumHeadStyle::CircleCross, 2) => Glyph::NoteheadCircleXHalf,
        (DrumHeadStyle::CircleCross, _) => Glyph::NoteheadCircleX,
        (DrumHeadStyle::Diamond, 1) => Glyph::NoteheadDiamondWhole,
        (DrumHeadStyle::Diamond, 2) => Glyph::NoteheadDiamondHalf,
        (DrumHeadStyle::Diamond, _) => Glyph::NoteheadDiamondBlack,
    }
}

pub(super) fn drum_notehead_width(
    metrics: &EngravingMetrics,
    theme: MusicFontTheme,
    glyph: Glyph,
    base_denom: u32,
) -> f32 {
    let meta = smufl_metadata(theme);
    meta.advance_widths
        .get(glyph)
        .map(|w| w.0 as f32)
        .or_else(|| {
            meta.bounding_boxes
                .get(glyph)
                .map(|bb| (bb.ne.x().0 - bb.sw.x().0) as f32)
        })
        .unwrap_or(match base_denom {
            1 => metrics.notehead_whole_width,
            2 => metrics.notehead_half_width,
            _ => metrics.notehead_black_width,
        })
}

pub(super) fn drum_stem_anchor_y(
    style: DrumHeadStyle,
    metrics: &EngravingMetrics,
    stem_up: bool,
) -> f32 {
    match (style, stem_up) {
        (DrumHeadStyle::Normal, true) => metrics.stem_up_se.1,
        (DrumHeadStyle::Normal, false) => metrics.stem_down_nw.1,
        (DrumHeadStyle::Cross, true) => 0.42,
        (DrumHeadStyle::Cross, false) => -0.42,
        (DrumHeadStyle::CircleCross | DrumHeadStyle::Diamond, _) => 0.0,
    }
}

pub(super) fn draw_ledger_lines(
    primitives: &mut Vec<DrawPrimitive>,
    metrics: &EngravingMetrics,
    note_x: f32,
    span_w: f32,
    staff_top_y: f32,
    min_pos: i32,
    max_pos: i32,
) {
    let ext = metrics.leger_line_extension;
    if min_pos <= -2 {
        let mut p = -2;
        while p >= min_pos {
            let y = staff_pos_to_y(staff_top_y, p) - metrics.leger_line_thickness * 0.5;
            primitives.push(DrawPrimitive::Rect {
                rect_sp: RectSp::new(
                    note_x - ext,
                    y,
                    span_w + 2.0 * ext,
                    metrics.leger_line_thickness,
                ),
                role: ColorRole::StaffLine,
                pixel_snap_y: true,
            });
            p -= 2;
        }
    }
    if max_pos >= 10 {
        let mut p = 10;
        while p <= max_pos {
            let y = staff_pos_to_y(staff_top_y, p) - metrics.leger_line_thickness * 0.5;
            primitives.push(DrawPrimitive::Rect {
                rect_sp: RectSp::new(
                    note_x - ext,
                    y,
                    span_w + 2.0 * ext,
                    metrics.leger_line_thickness,
                ),
                role: ColorRole::StaffLine,
                pixel_snap_y: true,
            });
            p += 2;
        }
    }
}

/// Nudges an articulation Y away from any staff line (`0.0, 1.0, 2.0, 3.0, 4.0`) into the nearest
/// space center or outside the staff so dots and tenuto dashes never vanish on a staff line.
pub(super) fn clear_staff_line_y(mut y: f32, place_below: bool) -> f32 {
    if (-0.25..=STAFF_HEIGHT_SP + 0.25).contains(&y) {
        let nearest_line = y.round();
        if (0.0..=STAFF_HEIGHT_SP).contains(&nearest_line) && (y - nearest_line).abs() < 0.28 {
            y = if place_below {
                nearest_line + 0.5
            } else {
                nearest_line - 0.5
            };
        }
    }
    y
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_articulations(
    primitives: &mut Vec<DrawPrimitive>,
    arts: ArticulationSet,
    center_x: f32,
    top_y: f32,
    bot_y: f32,
    stem_up: bool,
    multi_voice: bool,
    voice_idx: usize,
) {
    if arts.is_empty() {
        return;
    }
    let place_below = if multi_voice { voice_idx > 0 } else { stem_up };
    let dir = if place_below { 1.0 } else { -1.0 };
    let mut y = if place_below {
        (bot_y + 0.92).max(STAFF_HEIGHT_SP + 0.55)
    } else {
        (top_y - 0.92).min(-0.55)
    };
    y = clear_staff_line_y(y, place_below);

    if arts.contains(ArticulationSet::STACCATO) {
        primitives.push(DrawPrimitive::SmuflGlyph {
            pos_sp: PointSp::new(center_x - 0.16, y),
            glyph: Glyph::AugmentationDot,
            codepoint: Glyph::AugmentationDot.codepoint(),
            scale: 0.9,
            role: ColorRole::Ink,
            event_id: None,
        });
        y = clear_staff_line_y(y + dir * 0.58, place_below);
    }
    if arts.contains(ArticulationSet::TENUTO) {
        primitives.push(DrawPrimitive::Rect {
            rect_sp: RectSp::new(center_x - 0.55, y - 0.08, 1.1, 0.16),
            role: ColorRole::Ink,
            pixel_snap_y: true,
        });
        y = clear_staff_line_y(y + dir * 0.62, place_below);
    }
    if arts.contains(ArticulationSet::ACCENT) {
        primitives.push(DrawPrimitive::FilledPath {
            commands: vec![
                PathCmdSp::MoveTo(PointSp::new(center_x - 0.55, y - 0.25)),
                PathCmdSp::LineTo(PointSp::new(center_x + 0.55, y)),
                PathCmdSp::LineTo(PointSp::new(center_x - 0.55, y + 0.25)),
                PathCmdSp::LineTo(PointSp::new(center_x - 0.55, y + 0.1)),
                PathCmdSp::LineTo(PointSp::new(center_x + 0.22, y)),
                PathCmdSp::LineTo(PointSp::new(center_x - 0.55, y - 0.1)),
                PathCmdSp::Close,
            ],
            role: ColorRole::Ink,
            event_id: None,
        });
    }
}

pub(super) fn rest_glyph_and_y(base_denom: u32, staff_top_y: f32) -> (Glyph, f32) {
    match base_denom {
        1 => (Glyph::RestWhole, staff_top_y + 1.0),
        2 => (Glyph::RestHalf, staff_top_y + 2.0),
        4 => (Glyph::RestQuarter, staff_top_y + 2.0),
        8 => (Glyph::Rest8th, staff_top_y + 2.0),
        16 => (Glyph::Rest16th, staff_top_y + 2.0),
        _ => (Glyph::Rest32nd, staff_top_y + 2.0),
    }
}

pub(super) fn accidental_glyph(alter: i8) -> Glyph {
    match alter {
        -2 => Glyph::AccidentalDoubleFlat,
        -1 => Glyph::AccidentalFlat,
        0 => Glyph::AccidentalNatural,
        1 => Glyph::AccidentalSharp,
        _ => Glyph::AccidentalDoubleSharp,
    }
}
