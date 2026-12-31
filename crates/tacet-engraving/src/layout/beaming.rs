use smufl::Glyph;
use tacet_ir::EventId;

use crate::fonts::EngravingMetrics;
use crate::types::{ColorRole, DrawPrimitive, PathCmdSp, PointSp, RectSp};

use super::sizing::STAFF_HEIGHT_SP;

pub(super) struct PlacedNoteInfo {
    pub(super) event_id: EventId,
    pub(super) x: f32,
    pub(super) head_w: f32,
    pub(super) top_y: f32,
    pub(super) bot_y: f32,
    pub(super) avg_pos: f32,
    pub(super) base_denom: u32,
    pub(super) beat_bucket: u32,
    pub(super) stem_up: bool,
    pub(super) force_stem_dir: Option<bool>,
    pub(super) custom_stem_len: Option<f32>,
    pub(super) flag_scale: f32,
    pub(super) center_stem_x: bool,
    pub(super) stem_up_se_y: f32,
    pub(super) stem_down_nw_y: f32,
    pub(super) staff_bottom_y: f32,
    pub(super) tuplet: Option<(u8, u8)>,
    pub(super) has_fermata: bool,
    pub(super) tremolo_strokes: u8,
    pub(super) has_glissando: bool,
    pub(super) stem_tip_y: f32,
    pub(super) is_beamed: bool,
}

fn tuplet_numeral_glyph(actual: u8) -> Glyph {
    match actual {
        2 => Glyph::Tuplet2,
        3 => Glyph::Tuplet3,
        4 => Glyph::Tuplet4,
        5 => Glyph::Tuplet5,
        6 => Glyph::Tuplet6,
        7 => Glyph::Tuplet7,
        8 => Glyph::Tuplet8,
        9 => Glyph::Tuplet9,
        _ => Glyph::Tuplet3,
    }
}

pub(super) fn draw_tuplet_markings(primitives: &mut Vec<DrawPrimitive>, notes: &[PlacedNoteInfo]) {
    let mut i = 0usize;
    while i < notes.len() {
        let Some((actual, normal)) = notes[i].tuplet else {
            i += 1;
            continue;
        };
        let target_len = actual as usize;
        let mut j = i + 1;
        while j < notes.len() && j - i < target_len && notes[j].tuplet == Some((actual, normal)) {
            j += 1;
        }
        let group = &notes[i..j];
        if group.len() >= 2 {
            let (Some(first), Some(last)) = (group.first(), group.last()) else {
                i = j;
                continue;
            };
            let stem_up = group.iter().filter(|n| n.stem_up).count() * 2 >= group.len();
            let all_beamed = group.iter().all(|n| n.is_beamed);
            let x0 = first.x;
            let x1 = last.x + last.head_w;
            let mid_x = (x0 + x1) * 0.5;
            let glyph = tuplet_numeral_glyph(actual);

            if all_beamed {
                // Classic engraving: continuously beamed tuplet needs only a clean numeral hugging the beam!
                let beam_mid_y = (first.stem_tip_y + last.stem_tip_y) * 0.5;
                let numeral_y = if stem_up {
                    beam_mid_y - 0.55
                } else {
                    beam_mid_y + 1.15
                };
                primitives.push(DrawPrimitive::SmuflGlyph {
                    pos_sp: PointSp::new(mid_x - 0.35, numeral_y),
                    glyph,
                    codepoint: glyph.codepoint(),
                    scale: 0.92,
                    role: ColorRole::Ink,
                    event_id: None,
                });
            } else {
                // Unbeamed or mixed tuplet: draw neat bracket + ticks closely hugging stem tips / noteheads.
                let y_bracket = if stem_up {
                    let min_ink = group
                        .iter()
                        .map(|n| {
                            if n.base_denom > 1 {
                                n.stem_tip_y.min(n.top_y - 0.5)
                            } else {
                                n.top_y - 0.5
                            }
                        })
                        .fold(f32::MAX, f32::min);
                    (min_ink - 0.85).min(-0.85)
                } else {
                    let staff_bot = group
                        .iter()
                        .map(|n| n.staff_bottom_y)
                        .fold(STAFF_HEIGHT_SP, f32::max);
                    let max_ink = group
                        .iter()
                        .map(|n| {
                            if n.base_denom > 1 {
                                n.stem_tip_y.max(n.bot_y + 0.5)
                            } else {
                                n.bot_y + 0.5
                            }
                        })
                        .fold(f32::MIN, f32::max);
                    (max_ink + 0.85).max(staff_bot + 0.95)
                };
                let tick_h = if stem_up { 0.45 } else { -0.45 };

                primitives.push(DrawPrimitive::Rect {
                    rect_sp: RectSp::new(x0, y_bracket.min(y_bracket + tick_h), 0.12, tick_h.abs()),
                    role: ColorRole::Ink,
                    pixel_snap_y: false,
                });
                primitives.push(DrawPrimitive::Rect {
                    rect_sp: RectSp::new(x0, y_bracket, (mid_x - 0.7 - x0).max(0.2), 0.12),
                    role: ColorRole::Ink,
                    pixel_snap_y: true,
                });
                primitives.push(DrawPrimitive::Rect {
                    rect_sp: RectSp::new(
                        mid_x + 0.7,
                        y_bracket,
                        (x1 - (mid_x + 0.7)).max(0.2),
                        0.12,
                    ),
                    role: ColorRole::Ink,
                    pixel_snap_y: true,
                });
                primitives.push(DrawPrimitive::Rect {
                    rect_sp: RectSp::new(
                        x1 - 0.12,
                        y_bracket.min(y_bracket + tick_h),
                        0.12,
                        tick_h.abs(),
                    ),
                    role: ColorRole::Ink,
                    pixel_snap_y: false,
                });
                primitives.push(DrawPrimitive::SmuflGlyph {
                    pos_sp: PointSp::new(mid_x - 0.35, y_bracket + 0.42),
                    glyph,
                    codepoint: glyph.codepoint(),
                    scale: 0.92,
                    role: ColorRole::Ink,
                    event_id: None,
                });
            }
        }
        i = j;
    }
}

pub(super) fn draw_stems_and_beams(
    primitives: &mut Vec<DrawPrimitive>,
    metrics: &EngravingMetrics,
    notes: &mut [PlacedNoteInfo],
    multi_voice: bool,
    voice_idx: usize,
) {
    let mut i = 0usize;
    while i < notes.len() {
        if notes[i].base_denom == 1 {
            i += 1;
            continue;
        }

        if notes[i].base_denom >= 8 {
            let group_beat = notes[i].beat_bucket;
            let mut j = i + 1;
            while j < notes.len() && notes[j].base_denom >= 8 && notes[j].beat_bucket == group_beat
            {
                j += 1;
            }
            if j - i >= 2 {
                draw_beamed_group(
                    primitives,
                    metrics,
                    &mut notes[i..j],
                    multi_voice,
                    voice_idx,
                );
                i = j;
                continue;
            }
        }

        let n = &mut notes[i];
        let stem_up = n.force_stem_dir.unwrap_or(n.stem_up);
        n.stem_up = stem_up;
        let stem_len = n.custom_stem_len.unwrap_or(3.5);
        let (stem_x, stem_start_y, stem_end_y) = if stem_up {
            let sx = if n.center_stem_x {
                n.x + n.head_w * 0.5 - metrics.stem_thickness * 0.5
            } else if n.force_stem_dir == Some(true) && n.head_w > metrics.stem_up_se.0 + 0.05 {
                n.x + n.head_w - metrics.stem_thickness
            } else {
                n.x + metrics.stem_up_se.0.min(n.head_w) - metrics.stem_thickness
            };
            let sy_bot = n.bot_y - n.stem_up_se_y;
            let sy_top = n.top_y - stem_len;
            n.stem_tip_y = sy_top;
            (sx, sy_top, sy_bot)
        } else {
            let sx = if n.center_stem_x {
                n.x + n.head_w * 0.5 - metrics.stem_thickness * 0.5
            } else {
                n.x + metrics.stem_down_nw.0
            };
            let sy_top = n.top_y - n.stem_down_nw_y;
            let sy_bot = n.bot_y + stem_len;
            n.stem_tip_y = sy_bot;
            (sx, sy_top, sy_bot)
        };

        primitives.push(DrawPrimitive::Rect {
            rect_sp: RectSp::new(
                stem_x,
                stem_start_y,
                metrics.stem_thickness,
                (stem_end_y - stem_start_y).max(0.5),
            ),
            role: ColorRole::Ink,
            pixel_snap_y: false,
        });

        if n.base_denom >= 8 {
            let flag_glyph = match (n.base_denom, stem_up) {
                (8, true) => Glyph::Flag8thUp,
                (8, false) => Glyph::Flag8thDown,
                (_, true) => Glyph::Flag16thUp,
                (_, false) => Glyph::Flag16thDown,
            };
            let flag_y = if stem_up { stem_start_y } else { stem_end_y };
            primitives.push(DrawPrimitive::SmuflGlyph {
                pos_sp: PointSp::new(stem_x, flag_y),
                glyph: flag_glyph,
                codepoint: flag_glyph.codepoint(),
                scale: n.flag_scale,
                role: ColorRole::Ink,
                event_id: Some(n.event_id),
            });
        }
        i += 1;
    }
}

fn solve_beam_geometry(
    metrics: &EngravingMetrics,
    group: &[PlacedNoteInfo],
    stem_up: bool,
) -> Option<(Vec<f32>, f32, f32, f32)> {
    let stem_xs: Vec<f32> = group
        .iter()
        .map(|n| {
            if n.center_stem_x {
                n.x + n.head_w * 0.5 - metrics.stem_thickness * 0.5
            } else if stem_up {
                n.x + metrics.stem_up_se.0.min(n.head_w) - metrics.stem_thickness
            } else {
                n.x + metrics.stem_down_nw.0
            }
        })
        .collect();

    let (Some(&first_x), Some(&last_x), Some(first_note), Some(last_note)) =
        (stem_xs.first(), stem_xs.last(), group.first(), group.last())
    else {
        return None;
    };
    let span_x = (last_x - first_x).max(0.1);
    let first_len = first_note.custom_stem_len.unwrap_or(3.5);
    let last_len = last_note.custom_stem_len.unwrap_or(3.5);

    let first_ref_y = if stem_up {
        first_note.top_y - first_len
    } else {
        first_note.bot_y + first_len
    };
    let last_ref_y = if stem_up {
        last_note.top_y - last_len
    } else {
        last_note.bot_y + last_len
    };

    let raw_slope = (last_ref_y - first_ref_y) / span_x;
    let slope = raw_slope.clamp(-0.40, 0.40);
    let mid_y = (first_ref_y + last_ref_y) * 0.5;
    let mut y0 = mid_y - slope * span_x * 0.5;

    for (idx, n) in group.iter().enumerate() {
        let beam_y_at_x = y0 + slope * (stem_xs[idx] - first_x);
        let min_clear = n.custom_stem_len.map(|l| l * 0.88).unwrap_or(2.6);
        if stem_up {
            let max_y = n.top_y - min_clear;
            if beam_y_at_x > max_y {
                y0 -= beam_y_at_x - max_y;
            }
        } else {
            let min_y = n.bot_y + min_clear;
            if beam_y_at_x < min_y {
                y0 += min_y - beam_y_at_x;
            }
        }
    }

    let mut total_stem_len = 0.0f32;
    for (idx, n) in group.iter().enumerate() {
        let beam_y = y0 + slope * (stem_xs[idx] - first_x);
        let len = if stem_up {
            (n.bot_y - n.stem_up_se_y - beam_y).max(0.5)
        } else {
            (beam_y - (n.top_y - n.stem_down_nw_y)).max(0.5)
        };
        total_stem_len += len;
    }

    Some((stem_xs, y0, slope, total_stem_len))
}

fn draw_beamed_group(
    primitives: &mut Vec<DrawPrimitive>,
    metrics: &EngravingMetrics,
    group: &mut [PlacedNoteInfo],
    multi_voice: bool,
    voice_idx: usize,
) {
    let mean_pos: f32 = group.iter().map(|n| n.avg_pos).sum::<f32>() / (group.len() as f32);
    let default_up = mean_pos < 4.0;
    let has_wide_chord = group.iter().any(|n| n.bot_y - n.top_y >= 3.5);
    let stem_up = if let Some(forced) = group.first().and_then(|n| n.force_stem_dir) {
        forced
    } else if multi_voice {
        voice_idx == 0
    } else if has_wide_chord {
        match (
            solve_beam_geometry(metrics, group, true),
            solve_beam_geometry(metrics, group, false),
        ) {
            (Some((_, _, _, up_len)), Some((_, _, _, dn_len))) => {
                if (up_len - dn_len).abs() < 0.15 {
                    default_up
                } else {
                    up_len < dn_len
                }
            }
            _ => default_up,
        }
    } else {
        default_up
    };

    let Some((stem_xs, y0, slope, _)) = solve_beam_geometry(metrics, group, stem_up) else {
        return;
    };
    let (Some(&first_x), Some(&last_x)) = (stem_xs.first(), stem_xs.last()) else {
        return;
    };
    let full_span_x = (last_x + metrics.stem_thickness) - first_x;
    let y1 = y0 + slope * full_span_x;

    for (idx, n) in group.iter_mut().enumerate() {
        let sx = stem_xs[idx];
        let beam_y = y0 + slope * (sx - first_x);
        n.stem_up = stem_up;
        n.stem_tip_y = beam_y;
        n.is_beamed = true;
        let (sy_top, sy_bot) = if stem_up {
            (beam_y, n.bot_y - n.stem_up_se_y)
        } else {
            (n.top_y - n.stem_down_nw_y, beam_y)
        };
        primitives.push(DrawPrimitive::Rect {
            rect_sp: RectSp::new(
                sx,
                sy_top,
                metrics.stem_thickness,
                (sy_bot - sy_top).max(0.5),
            ),
            role: ColorRole::Ink,
            pixel_snap_y: false,
        });
    }

    let thick = metrics.beam_thickness;
    let dir = if stem_up { 1.0 } else { -1.0 };
    primitives.push(build_beam_quad(
        first_x,
        y0,
        last_x + metrics.stem_thickness,
        y1,
        thick * dir,
    ));

    let offset_2 = (thick + metrics.beam_spacing) * dir;
    let mut k = 0usize;
    while k < group.len() {
        if group[k].base_denom >= 16 {
            let mut m = k + 1;
            while m < group.len() && group[m].base_denom >= 16 {
                m += 1;
            }
            let x_a = stem_xs[k];
            let (x_b, y_a, y_b) = if m - k >= 2 {
                let xb = stem_xs[m - 1] + metrics.stem_thickness;
                (
                    xb,
                    y0 + slope * (x_a - first_x) + offset_2,
                    y0 + slope * (xb - first_x) + offset_2,
                )
            } else {
                let hook_len = 0.9;
                let (xa, xb) = if k + 1 < group.len() {
                    (x_a, x_a + hook_len)
                } else {
                    (x_a - hook_len, x_a + metrics.stem_thickness)
                };
                let ya = y0 + slope * (xa - first_x) + offset_2;
                let yb = y0 + slope * (xb - first_x) + offset_2;
                primitives.push(build_beam_quad(xa, ya, xb, yb, thick * dir));
                k = m;
                continue;
            };
            primitives.push(build_beam_quad(x_a, y_a, x_b, y_b, thick * dir));
            k = m;
        } else {
            k += 1;
        }
    }
}

fn build_beam_quad(x0: f32, y0: f32, x1: f32, y1: f32, dy: f32) -> DrawPrimitive {
    DrawPrimitive::FilledPath {
        commands: vec![
            PathCmdSp::MoveTo(PointSp::new(x0, y0)),
            PathCmdSp::LineTo(PointSp::new(x1, y1)),
            PathCmdSp::LineTo(PointSp::new(x1, y1 + dy)),
            PathCmdSp::LineTo(PointSp::new(x0, y0 + dy)),
            PathCmdSp::Close,
        ],
        role: ColorRole::Ink,
        event_id: None,
    }
}
