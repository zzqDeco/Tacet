use tacet_ir::{EventId, ScoreDocument};

use crate::types::{ColorRole, DrawPrimitive, EngravedSystem, PointSp, RectSp};

use super::is_collapsible_rest_measure;
use super::sizing::{estimate_text_width_sp, staff_height_for_clef};

/// Replaces consecutive pure-rest measure runs inside a system with H-bar multi-measure rests
/// across single-part and multi-part scores, removing intermediate internal barlines cleanly.
pub(super) fn collapse_mm_rests_in_system(doc: &ScoreDocument, sys: &mut EngravedSystem) {
    let range = sys.measure_range.clone();
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut m = range.start;
    while m < range.end {
        if is_collapsible_rest_measure(doc, m) {
            let start = m;
            while m < range.end && is_collapsible_rest_measure(doc, m) {
                m += 1;
            }
            if m - start >= 2 {
                runs.push((start, m));
            }
        } else {
            m += 1;
        }
    }
    if runs.is_empty() {
        return;
    }
    for (start_m, end_m) in runs {
        let Some(f_start_0) = sys.measure_frame(0, start_m) else {
            continue;
        };
        let Some(f_end_0) = sys.measure_frame(0, end_m - 1) else {
            continue;
        };
        let run_count = end_m - start_m;
        let x0 = f_start_0.bounds_sp.x;
        let x1 = f_end_0.bounds_sp.x + f_end_0.bounds_sp.w;
        let inner_left = x0 + 0.45;
        let inner_right = x1 - 0.45;

        let run_event_ids: std::collections::HashSet<EventId> = doc
            .parts
            .iter()
            .flat_map(|part| {
                (start_m..end_m).flat_map(move |mi| {
                    part.measures[mi]
                        .voices
                        .iter()
                        .flat_map(|v| v.events.iter().copied())
                })
            })
            .collect();

        // Remove individual rest glyphs, internal vertical barlines, and intermediate measure numbers
        // across this collapsed multi-measure span so H-bars stand cleanly on every staff.
        sys.primitives.retain(|p| match p {
            DrawPrimitive::SmuflGlyph {
                event_id: Some(eid),
                ..
            } => !run_event_ids.contains(eid),
            DrawPrimitive::Rect {
                rect_sp,
                role: ColorRole::Ink,
                ..
            } if rect_sp.w <= 0.35
                && rect_sp.h >= 3.5
                && rect_sp.x > inner_left
                && rect_sp.x + rect_sp.w < inner_right =>
            {
                false
            }
            DrawPrimitive::TextLabel {
                pos_sp,
                role: ColorRole::MeasureNumber,
                ..
            } if pos_sp.x > inner_left && pos_sp.x < inner_right => false,
            _ => true,
        });

        let bar_x0 = (x0 + 1.1).min(x1 - 1.5);
        let bar_x1 = (x1 - 1.1).max(bar_x0 + 1.5);
        let count_str = run_count.to_string();
        let cw = estimate_text_width_sp(&count_str, 1.55);

        for p_idx in 0..doc.parts.len() {
            let Some(f_start) = sys.measure_frame(p_idx, start_m) else {
                continue;
            };
            let staff_top = f_start.staff_top_y_sp;
            let mid_y = staff_top + staff_height_for_clef(f_start.clef) * 0.5;
            sys.primitives.push(DrawPrimitive::Rect {
                rect_sp: RectSp::new(bar_x0, mid_y - 0.35, bar_x1 - bar_x0, 0.7),
                role: ColorRole::Ink,
                pixel_snap_y: false,
            });
            sys.primitives.push(DrawPrimitive::Rect {
                rect_sp: RectSp::new(bar_x0, mid_y - 1.0, 0.16, 2.0),
                role: ColorRole::Ink,
                pixel_snap_y: false,
            });
            sys.primitives.push(DrawPrimitive::Rect {
                rect_sp: RectSp::new(bar_x1 - 0.16, mid_y - 1.0, 0.16, 2.0),
                role: ColorRole::Ink,
                pixel_snap_y: false,
            });
            sys.primitives.push(DrawPrimitive::TextLabel {
                pos_sp: PointSp::new((bar_x0 + bar_x1 - cw) * 0.5, staff_top - 0.55),
                text: count_str.clone(),
                size_sp: 1.55,
                bold: true,
                italic: false,
                role: ColorRole::Ink,
            });
        }
    }
}
