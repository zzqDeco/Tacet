//! Publication-grade Jianpu (numbered notation) musical symbol rendering:
//! circular Bézier octave & augmentation dots, collision-free dynamic chord stacking,
//! beat-grouped duration underlines, beat-aligned sustain dashes & multi-beat rests,
//! tapered ties & slurs, grace notes, tuplets, articulations, and ornaments.

use std::collections::HashMap;

use num_rational::Ratio;
use smufl::Glyph;
use tacet_ir::{
    decompose_duration, decompose_tuplet, duration_to_quarters, ArticulationSet, DynamicMark,
    EventId, KeySignature, MusicalDuration, OrnamentSet, Pitch, ScoreDocument, SlurRole,
};

use crate::layout::{build_tapered_arc, estimate_text_width_sp, resolve_measure_beat_x};
use crate::types::{ColorRole, DrawPrimitive, HitTarget, PathCmdSp, PointSp, RectSp};

/// Standard Jianpu key label (`1 = D`, `1 = bB`, `1 = #F`, etc.).
pub(super) fn jianpu_key_display(key: KeySignature) -> String {
    let raw = key.display_name();
    if let Some(letter) = raw.strip_suffix('b') {
        format!("b{letter}")
    } else if let Some(letter) = raw.strip_suffix('#') {
        format!("#{letter}")
    } else {
        raw.to_owned()
    }
}

/// Builds a smooth circular vector dot (`FilledPath`) using 4 cubic Bézier arcs (`κ ≈ 0.5522848`).
pub(super) fn build_filled_circle(cx: f32, cy: f32, r: f32, role: ColorRole) -> DrawPrimitive {
    let k = r * 0.552_284_8;
    DrawPrimitive::FilledPath {
        commands: vec![
            PathCmdSp::MoveTo(PointSp::new(cx, cy - r)),
            PathCmdSp::CubicTo {
                ctrl1: PointSp::new(cx + k, cy - r),
                ctrl2: PointSp::new(cx + r, cy - k),
                to: PointSp::new(cx + r, cy),
            },
            PathCmdSp::CubicTo {
                ctrl1: PointSp::new(cx + r, cy + k),
                ctrl2: PointSp::new(cx + k, cy + r),
                to: PointSp::new(cx, cy + r),
            },
            PathCmdSp::CubicTo {
                ctrl1: PointSp::new(cx - k, cy + r),
                ctrl2: PointSp::new(cx - r, cy + k),
                to: PointSp::new(cx - r, cy),
            },
            PathCmdSp::CubicTo {
                ctrl1: PointSp::new(cx - r, cy - k),
                ctrl2: PointSp::new(cx - k, cy - r),
                to: PointSp::new(cx, cy - r),
            },
            PathCmdSp::Close,
        ],
        role,
        event_id: None,
    }
}

/// Builds an inverted solid triangle (`▼`), the standard Jianpu staccato articulation mark.
fn build_staccato_triangle(cx: f32, bot_y: f32, scale: f32) -> DrawPrimitive {
    let hw = 0.14 * scale;
    let h = 0.28 * scale;
    DrawPrimitive::FilledPath {
        commands: vec![
            PathCmdSp::MoveTo(PointSp::new(cx - hw, bot_y - h)),
            PathCmdSp::LineTo(PointSp::new(cx + hw, bot_y - h)),
            PathCmdSp::LineTo(PointSp::new(cx, bot_y)),
            PathCmdSp::Close,
        ],
        role: ColorRole::Ink,
        event_id: None,
    }
}

/// Builds a crisp accent chevron (`>`).
fn build_accent_chevron(cx: f32, mid_y: f32, scale: f32) -> DrawPrimitive {
    let hw = 0.42 * scale;
    let hh = 0.19 * scale;
    let t = 0.09 * scale;
    DrawPrimitive::FilledPath {
        commands: vec![
            PathCmdSp::MoveTo(PointSp::new(cx - hw, mid_y - hh)),
            PathCmdSp::LineTo(PointSp::new(cx + hw, mid_y)),
            PathCmdSp::LineTo(PointSp::new(cx - hw, mid_y + hh)),
            PathCmdSp::LineTo(PointSp::new(cx - hw, mid_y + hh - t)),
            PathCmdSp::LineTo(PointSp::new(cx + hw - t * 2.0, mid_y)),
            PathCmdSp::LineTo(PointSp::new(cx - hw, mid_y - hh + t)),
            PathCmdSp::Close,
        ],
        role: ColorRole::Ink,
        event_id: None,
    }
}

/// Builds a vertical wavy arpeggio ribbon on the left of a stacked chord.
fn build_vertical_arpeggio(x: f32, top_y: f32, bot_y: f32, scale: f32) -> DrawPrimitive {
    let span = (bot_y - top_y).max(0.8);
    let segs = ((span / (0.55 * scale).max(0.35)).round() as usize).clamp(2, 10);
    let step = span / (segs as f32);
    let amp = 0.09 * scale;
    let thick = 0.08 * scale;
    let mut cmds = Vec::with_capacity(segs * 2 + 4);
    cmds.push(PathCmdSp::MoveTo(PointSp::new(x, top_y)));
    for s in 1..=segs {
        let dir = if s % 2 == 1 { 1.0 } else { -1.0 };
        cmds.push(PathCmdSp::LineTo(PointSp::new(
            x + dir * amp,
            top_y + (s as f32) * step,
        )));
    }
    for s in (0..=segs).rev() {
        let dir = if s == 0 {
            0.0
        } else if s % 2 == 1 {
            1.0
        } else {
            -1.0
        };
        cmds.push(PathCmdSp::LineTo(PointSp::new(
            x + dir * amp + thick,
            top_y + (s as f32) * step,
        )));
    }
    cmds.push(PathCmdSp::Close);
    DrawPrimitive::FilledPath {
        commands: cmds,
        role: ColorRole::Ink,
        event_id: None,
    }
}

pub(super) fn format_degree_label(key: KeySignature, pitch: Pitch) -> (String, String, i8) {
    let (deg, oct_off, alter) = key.movable_do_from_pitch(pitch);
    let acc = match alter {
        -2 => "bb",
        -1 => "b",
        1 => "#",
        2 => "##",
        _ => "",
    };
    let deg_str = deg.to_string();
    let label = format!("{acc}{deg_str}");
    (label, deg_str, oct_off)
}

#[derive(Clone)]
pub(super) struct PlacedRowSlot {
    pub(super) ev_id: EventId,
    pub(super) center_x: f32,
    pub(super) label_left_x: f32,
    pub(super) label_right_x: f32,
    pub(super) top_y: f32,
    pub(super) is_rest: bool,
    pub(super) has_tie: bool,
    pub(super) slur: SlurRole,
}

#[derive(Clone)]
pub(super) struct PendingJianpuDynamic {
    pub(super) x_sp: f32,
    pub(super) mark: DynamicMark,
    pub(super) measure_idx: usize,
    pub(super) event_id: EventId,
}

#[derive(Clone)]
pub(super) struct PendingJianpuLyric {
    pub(super) x_sp: f32,
    pub(super) text: String,
    pub(super) verse: u8,
    pub(super) measure_idx: usize,
}

#[derive(Clone)]
pub(super) struct RowCurveState {
    pub(super) open_tie: Option<(f32, f32, EventId)>,
    pub(super) open_slur: Option<(f32, f32, EventId)>,
    pub(super) placed_in_row: Vec<PlacedRowSlot>,
}

impl RowCurveState {
    pub(super) fn new() -> Self {
        Self {
            open_tie: None,
            open_slur: None,
            placed_in_row: Vec::new(),
        }
    }
}

/// Configuration for rendering one measure cell of one `(part_idx, voice_idx)` Jianpu row.
#[derive(Clone, Copy)]
pub(super) struct JianpuCellConfig {
    pub(super) p_idx: usize,
    pub(super) v_idx: usize,
    pub(super) m_idx: usize,
    pub(super) cell_left: f32,
    pub(super) cell_right: f32,
    pub(super) base_scale: f32,
    pub(super) draw_lyrics: bool,
    pub(super) draw_dynamics: bool,
    pub(super) draw_articulations: bool,
    pub(super) draw_fermata: bool,
    pub(super) draw_tuplets: bool,
    pub(super) is_first_measure_in_system: bool,
}

#[derive(Clone)]
struct SlotSpec {
    e_idx: usize,
    ev_id: EventId,
    offset: MusicalDuration,
    dur: MusicalDuration,
    dur_q: f64,
    denom: u32,
    dots: u8,
    tuplet_actual: Option<u8>,
    lines: u8,
    beat_bucket: i64,
    pitches: Vec<Pitch>,
    grace_pitches: Vec<Pitch>,
    has_arpeggio: bool,
    articulations: ArticulationSet,
    ornaments: OrnamentSet,
    dynamic: Option<DynamicMark>,
    has_tie: bool,
    slur: SlurRole,
    desired_x: f32,
}

fn jianpu_beam_bucket(offset: MusicalDuration, time: tacet_ir::TimeSignature) -> i64 {
    if time.den == 8 && time.num.is_multiple_of(3) {
        (offset / Ratio::new(3, 8)).to_integer() as i64
    } else if time.den == 8 && time.num == 5 {
        let e = (offset * Ratio::new(8, 1)).to_integer();
        if e < 3 {
            0
        } else {
            1
        }
    } else if time.den == 8 && time.num == 7 {
        let e = (offset * Ratio::new(8, 1)).to_integer();
        if e < 3 {
            0
        } else if e < 5 {
            1
        } else {
            2
        }
    } else if time.den <= 4 {
        (offset / Ratio::new(1, 4)).to_integer() as i64
    } else {
        (offset / Ratio::new(1, time.den.max(1) as u32)).to_integer() as i64
    }
}

struct MeasuredSlot {
    spec: SlotSpec,
    center_x: f32,
    left_ext: f32,
    right_ext: f32,
    beam_left: f32,
    beam_right: f32,
    digit_w_ref: f32,
}

fn jianpu_text_width_sp(text: &str, size_sp: f32) -> f32 {
    estimate_text_width_sp(text, size_sp)
        .max(crate::fonts::measure_embedded_text_advance_sp(
            text, size_sp,
        ))
        .max(0.35)
}

fn measure_slot_extents(spec: &SlotSpec, key: KeySignature, scale: f32) -> (f32, f32, f32, f32) {
    let num_size = 1.38 * scale;
    let mut max_left = 0.28 * scale;
    let mut max_right = 0.28 * scale;
    let mut digit_w_ref = jianpu_text_width_sp("5", num_size);

    if spec.pitches.is_empty() {
        let zw = jianpu_text_width_sp("0", num_size);
        digit_w_ref = zw;
        max_left = max_left.max(zw * 0.5);
        max_right = max_right.max(zw * 0.5);
    } else {
        for &p in &spec.pitches {
            let (lbl, deg_s, _) = format_degree_label(key, p);
            let lw = jianpu_text_width_sp(&lbl, num_size);
            let dw = jianpu_text_width_sp(&deg_s, num_size);
            let d_ch = deg_s.chars().next().unwrap_or('5');
            let opt_r = crate::fonts::digit_optical_center_ratio(d_ch);
            digit_w_ref = digit_w_ref.max(dw);
            let acc_w = (lw - dw).max(0.0);
            max_left = max_left.max(acc_w + dw * opt_r);
            max_right = max_right.max(dw * (1.0 - opt_r));
        }
    }

    if spec.has_arpeggio && spec.pitches.len() >= 2 {
        max_left += 0.44 * scale;
    }

    let grace_slot_w = if spec.grace_pitches.is_empty() {
        0.0
    } else {
        let g_size = 0.88 * scale;
        let mut gw = 0.0f32;
        for &gp in &spec.grace_pitches {
            let (glbl, _, _) = format_degree_label(key, gp);
            gw += jianpu_text_width_sp(&glbl, g_size) + 0.14 * scale;
        }
        gw + 0.16 * scale
    };
    max_left += grace_slot_w;

    if spec.dots > 0 && spec.denom >= 4 {
        let r = 0.095 * scale;
        max_right += 0.16 + ((spec.dots as f32) - 1.0) * 0.26 * scale + 2.0 * r;
    }

    (max_left, max_right, grace_slot_w, digit_w_ref)
}

/// Solves non-overlapping horizontal `center_x` positions for every slot in a measure cell,
/// staying anchored to `tp_x` whenever room allows and adaptively shrinking scale if crowded.
fn solve_measure_slots(
    specs: Vec<SlotSpec>,
    key: KeySignature,
    cell_left: f32,
    cell_right: f32,
    base_scale: f32,
) -> (f32, Vec<MeasuredSlot>) {
    let avail_w = (cell_right - cell_left).max(1.0);
    let mut scale = base_scale;

    let build_measured = |sc: f32| -> Vec<MeasuredSlot> {
        specs
            .iter()
            .cloned()
            .map(|spec| {
                let (left_ext, right_ext, _grace_slot_w, digit_w_ref) =
                    measure_slot_extents(&spec, key, sc);
                let center_x = spec.desired_x;
                MeasuredSlot {
                    spec,
                    center_x,
                    left_ext,
                    right_ext,
                    beam_left: center_x - digit_w_ref * 0.5 - 0.06 * sc,
                    beam_right: center_x + digit_w_ref * 0.5 + 0.06 * sc,
                    digit_w_ref,
                }
            })
            .collect()
    };

    // Determine if total intrinsic slot width exceeds cell width; shrink smoothly to fit.
    let gap_at = |sc: f32| 0.14 * sc + 0.05;
    let initial = build_measured(scale);
    let needed: f32 = initial
        .iter()
        .enumerate()
        .map(|(i, s)| s.left_ext + s.right_ext + if i > 0 { gap_at(scale) } else { 0.0 })
        .sum();
    if needed > avail_w && needed > 0.01 {
        scale = (scale * (avail_w / needed)).clamp(0.32, base_scale);
    }

    let mut measured = build_measured(scale);
    if measured.is_empty() {
        return (scale, measured);
    }

    // Pass 1: Push left-to-right from `cell_left` honoring `desired_x`.
    let gap = gap_at(scale);
    measured[0].center_x = measured[0].center_x.max(cell_left + measured[0].left_ext);
    for i in 1..measured.len() {
        let min_x =
            measured[i - 1].center_x + measured[i - 1].right_ext + gap + measured[i].left_ext;
        measured[i].center_x = measured[i].center_x.max(min_x);
    }

    // Pass 2: Pull right-to-left if rightmost slot overflows `cell_right`.
    let last_idx = measured.len() - 1;
    if measured[last_idx].center_x + measured[last_idx].right_ext > cell_right {
        measured[last_idx].center_x = cell_right - measured[last_idx].right_ext;
        for i in (0..last_idx).rev() {
            let max_x =
                measured[i + 1].center_x - measured[i + 1].left_ext - gap - measured[i].right_ext;
            measured[i].center_x = measured[i].center_x.min(max_x);
        }
    }

    // Pass 3: If pushing + pulling still overflows `cell_left`, do an exact proportional pack.
    if measured[0].center_x - measured[0].left_ext < cell_left - 0.02 {
        let req: f32 = measured
            .iter()
            .enumerate()
            .map(|(i, s)| s.left_ext + s.right_ext + if i > 0 { 0.08 } else { 0.0 })
            .sum();
        if req > avail_w && req > 0.01 {
            scale = (scale * (avail_w / req) * 0.96).clamp(0.28, scale);
            measured = build_measured(scale);
        }
        let mut cx = cell_left;
        let tight_gap = ((avail_w
            - measured
                .iter()
                .map(|s| s.left_ext + s.right_ext)
                .sum::<f32>())
            / (measured.len().saturating_sub(1).max(1) as f32))
            .clamp(0.06, gap_at(scale));
        for s in &mut measured {
            s.center_x = cx + s.left_ext;
            cx = s.center_x + s.right_ext + tight_gap;
        }
    }

    for s in &mut measured {
        s.beam_left = (s.center_x - s.digit_w_ref * 0.5 - 0.06 * scale).max(cell_left);
        s.beam_right = (s.center_x + s.digit_w_ref * 0.5 + 0.06 * scale).min(cell_right);
    }

    (scale, measured)
}

/// Renders one measure cell of one `(part_idx, voice_idx)` Jianpu row in row-local Y (`baseline = 0.0`).
#[allow(clippy::too_many_arguments)]
pub(super) fn render_jianpu_voice_cell(
    doc: &ScoreDocument,
    cfg: JianpuCellConfig,
    tp_x: &HashMap<MusicalDuration, f32>,
    m_dur: MusicalDuration,
    primitives: &mut Vec<DrawPrimitive>,
    hit_regions: &mut Vec<(RectSp, HitTarget)>,
    pending_dynamics: &mut Vec<PendingJianpuDynamic>,
    pending_lyrics: &mut Vec<PendingJianpuLyric>,
    curves: &mut RowCurveState,
) {
    let Some(measure) = doc
        .parts
        .get(cfg.p_idx)
        .and_then(|p| p.measures.get(cfg.m_idx))
    else {
        return;
    };
    let Some(voice) = measure.voices.get(cfg.v_idx) else {
        return;
    };
    // Secondary voice cells that are pure full-bar rests are left cleanly blank so solo measures stay airy.
    if cfg.v_idx > 0
        && voice.events.iter().all(|&eid| {
            doc.events
                .get(eid)
                .is_none_or(|e| e.kind.pitches().is_empty())
        })
    {
        return;
    }

    let key = doc.effective_key(cfg.p_idx, cfg.m_idx);
    let clef = doc.effective_clef(cfg.p_idx, cfg.m_idx);
    let time = doc.effective_time(cfg.p_idx, cfg.m_idx);

    let mut specs = Vec::with_capacity(voice.events.len());
    let mut offset = Ratio::new(0, 1);
    for (e_idx, &ev_id) in voice.events.iter().enumerate() {
        let Some(ev) = doc.events.get(ev_id) else {
            continue;
        };
        let dur_q = duration_to_quarters(ev.duration);
        let tuplet_info = decompose_tuplet(ev.duration);
        let (denom, dots) = decompose_duration(ev.duration)
            .or_else(|| tuplet_info.map(|(d, _, _)| (d, 0)))
            .unwrap_or((4, ev.dots));
        let lines = match denom {
            8 => 1,
            16 => 2,
            32 => 3,
            64 | 128 => 4,
            _ => 0,
        };
        let beat_bucket = jianpu_beam_bucket(offset, time);
        let mut pitches = ev.kind.pitches();
        pitches.sort_by_key(|p| p.to_midi());
        let grace_pitches: Vec<Pitch> = ev.grace_notes.iter().map(|g| g.pitch).collect();
        let desired_x = resolve_measure_beat_x(tp_x, offset, m_dur, cfg.cell_left, cfg.cell_right);

        specs.push(SlotSpec {
            e_idx,
            ev_id,
            offset,
            dur: ev.duration,
            dur_q,
            denom,
            dots,
            tuplet_actual: tuplet_info.map(|(_, a, _)| a),
            lines,
            beat_bucket,
            pitches,
            grace_pitches,
            has_arpeggio: ev.ornaments.contains(OrnamentSet::ARPEGGIO),
            articulations: ev.articulations,
            ornaments: ev.ornaments,
            dynamic: ev.dynamic,
            has_tie: ev.has_any_tie(),
            slur: ev.slur,
            desired_x,
        });
        offset += ev.duration;
    }

    if specs.is_empty() {
        return;
    }

    let (scale, measured) =
        solve_measure_slots(specs, key, cfg.cell_left, cfg.cell_right, cfg.base_scale);
    let num_size = 1.38 * scale;
    let dot_r = 0.095 * scale;
    let ul_base_y = 0.25 * num_size + 0.11;
    let ul_step = 0.22 * scale;

    // Check if incoming cross-system tie from previous measure should attach to first pitched note.
    let incoming_system_tie = cfg.is_first_measure_in_system
        && cfg.m_idx > 0
        && doc
            .parts
            .get(cfg.p_idx)
            .and_then(|p| p.measures.get(cfg.m_idx - 1))
            .and_then(|m| m.voices.get(cfg.v_idx))
            .and_then(|v| {
                v.events
                    .iter()
                    .rev()
                    .find_map(|&eid| doc.events.get(eid).filter(|e| !e.kind.pitches().is_empty()))
            })
            .is_some_and(|prev_ev| prev_ev.has_any_tie());

    // Pre-draw beat-grouped duration underlines (`_`, `=`, `===`) across contiguous sub-beat runs.
    {
        let mut i = 0usize;
        while i < measured.len() {
            if measured[i].spec.lines == 0 {
                i += 1;
                continue;
            }
            let bucket = measured[i].spec.beat_bucket;
            let g_start = i;
            let mut g_end = i;
            while g_end + 1 < measured.len()
                && measured[g_end + 1].spec.lines > 0
                && measured[g_end + 1].spec.beat_bucket == bucket
            {
                g_end += 1;
            }
            let max_lines = measured[g_start..=g_end]
                .iter()
                .map(|m| m.spec.lines)
                .max()
                .unwrap_or(0);
            for lv in 1..=max_lines {
                let ul_y = ul_base_y + ((lv - 1) as f32) * ul_step;
                let mut k = g_start;
                while k <= g_end {
                    if measured[k].spec.lines < lv {
                        k += 1;
                        continue;
                    }
                    let s = k;
                    let mut e = k;
                    while e < g_end && measured[e + 1].spec.lines >= lv {
                        e += 1;
                    }
                    let x0 = measured[s].beam_left;
                    let x1 = measured[e].beam_right;
                    if x1 > x0 + 0.05 {
                        primitives.push(DrawPrimitive::Rect {
                            rect_sp: RectSp::new(x0, ul_y, x1 - x0, 0.085),
                            role: ColorRole::Ink,
                            pixel_snap_y: true,
                        });
                    }
                    k = e + 1;
                }
            }
            i = g_end + 1;
        }
    }

    let mut measure_placed: Vec<PlacedRowSlot> = Vec::with_capacity(measured.len());
    let mut incoming_tie_consumed = false;

    for (idx, mslot) in measured.iter().enumerate() {
        let spec = &mslot.spec;
        let cx = mslot.center_x;
        let next_left_bound = measured
            .get(idx + 1)
            .map_or(cfg.cell_right, |nxt| nxt.center_x - nxt.left_ext - 0.14);

        // 1. Render grace notes (small numerals + double underline + circular octave dots + mini-slur).
        let mut grace_top_y = f32::MAX;
        let mut grace_start_x = cx;
        if !spec.grace_pitches.is_empty() {
            let g_size = 0.88 * scale;
            let g_dot_r = 0.072 * scale;
            let g_base_y = -0.22 * scale;
            let mut gx = cx - mslot.left_ext;
            if spec.has_arpeggio && spec.pitches.len() >= 2 {
                // Keep arpeggio immediately next to the main chord, grace notes to the left of arpeggio.
                gx = cx - mslot.left_ext;
            }
            grace_start_x = gx;
            let g_ul_start = gx;
            let mut g_ul_end = gx;
            for &gp in &spec.grace_pitches {
                let (glbl, gdeg, goct) = format_degree_label(key, gp);
                let glw = jianpu_text_width_sp(&glbl, g_size);
                let gdw = jianpu_text_width_sp(&gdeg, g_size);
                let gacc = (glw - gdw).max(0.0);
                let g_ch = gdeg.chars().next().unwrap_or('5');
                let g_opt = crate::fonts::digit_optical_center_ratio(g_ch);
                let gdcx = gx + gacc + gdw * g_opt;
                primitives.push(DrawPrimitive::TextLabel {
                    pos_sp: PointSp::new(gx, g_base_y),
                    text: glbl,
                    size_sp: g_size,
                    bold: false,
                    italic: false,
                    role: ColorRole::Ink,
                });
                let mut gtop = g_base_y - 0.85 * g_size;
                if goct > 0 {
                    for o in 0..(goct as usize).min(4) {
                        let dy = g_base_y - 0.85 * g_size - 0.17 - (o as f32) * 0.24 * scale;
                        primitives.push(build_filled_circle(gdcx, dy, g_dot_r, ColorRole::Ink));
                        gtop = gtop.min(dy - g_dot_r);
                    }
                } else if goct < 0 {
                    let g_ul_bot = g_base_y + 0.25 * g_size + 0.32 * scale;
                    for o in 0..((-goct) as usize).min(4) {
                        let dy = g_ul_bot + 0.16 + (o as f32) * 0.24 * scale;
                        primitives.push(build_filled_circle(gdcx, dy, g_dot_r, ColorRole::Ink));
                    }
                }
                grace_top_y = grace_top_y.min(gtop);
                g_ul_end = gx + glw;
                gx += glw + 0.14 * scale;
            }
            if g_ul_end > g_ul_start + 0.1 {
                for glv in 0..2 {
                    primitives.push(DrawPrimitive::Rect {
                        rect_sp: RectSp::new(
                            g_ul_start,
                            g_base_y + 0.25 * g_size + 0.08 + (glv as f32) * 0.15 * scale,
                            g_ul_end - g_ul_start,
                            0.065,
                        ),
                        role: ColorRole::Ink,
                        pixel_snap_y: true,
                    });
                }
            }
        }

        // 2. Render main numeral(s), circular octave dots, augmentation dot(s), dashes / multi-beat rests.
        let mut label_left_x = cx - mslot.digit_w_ref * 0.5;
        let mut label_right_x = cx + mslot.digit_w_ref * 0.5;
        let mut event_top_y = -0.85 * num_size;
        let mut chord_lowest_y = 0.25 * num_size;

        let ul_bottom_y = if spec.lines > 0 {
            ul_base_y + ((spec.lines - 1) as f32) * ul_step + 0.085
        } else {
            0.25 * num_size
        };

        let mut suppress_generic_aug_dot = false;
        if spec.pitches.is_empty() {
            // Rest (`0`, compound `0. 0.` in 6/8..12/8, or beat-expanded `0 0` / `0 0 0 0`).
            let zero_w = jianpu_text_width_sp("0", num_size);
            let zx0 = cx - zero_w * 0.5;
            label_left_x = zx0;
            label_right_x = zx0 + zero_w;
            primitives.push(DrawPrimitive::TextLabel {
                pos_sp: PointSp::new(zx0, 0.0),
                text: "0".to_owned(),
                size_sp: num_size,
                bold: false,
                italic: false,
                role: ColorRole::Ink,
            });
            let is_compound_eight = time.den == 8 && time.num >= 6 && time.num.is_multiple_of(3);
            let compound_beats = spec.dur / Ratio::new(3, 8);
            if is_compound_eight && compound_beats.is_integer() && compound_beats.to_integer() >= 2
            {
                suppress_generic_aug_dot = true;
                let dot_y = -0.30 * num_size;
                let d0_x = label_right_x + 0.18;
                let mut prev_right = label_right_x;
                if d0_x + dot_r <= next_left_bound - 0.08 && d0_x + dot_r <= cfg.cell_right {
                    primitives.push(build_filled_circle(d0_x, dot_y, dot_r, ColorRole::Ink));
                    label_right_x = label_right_x.max(d0_x + dot_r);
                    prev_right = d0_x + dot_r;
                }
                let n_groups = (compound_beats.to_integer() as usize).clamp(2, 6);
                for b in 1..n_groups {
                    let b_off = spec.offset + Ratio::new((3 * b) as u32, 8);
                    let target_bx =
                        resolve_measure_beat_x(tp_x, b_off, m_dur, cfg.cell_left, cfg.cell_right);
                    let bx = (target_bx - zero_w * 0.5).max(prev_right + 0.22);
                    let b_dot_x = bx + zero_w + 0.18;
                    if b_dot_x + dot_r <= next_left_bound - 0.12
                        && b_dot_x + dot_r <= cfg.cell_right
                    {
                        primitives.push(DrawPrimitive::TextLabel {
                            pos_sp: PointSp::new(bx, 0.0),
                            text: "0".to_owned(),
                            size_sp: num_size,
                            bold: false,
                            italic: false,
                            role: ColorRole::Ink,
                        });
                        primitives.push(build_filled_circle(b_dot_x, dot_y, dot_r, ColorRole::Ink));
                        prev_right = b_dot_x + dot_r;
                    }
                }
            } else if spec.dur_q >= 1.99 {
                suppress_generic_aug_dot = true;
                let n_zeros = ((spec.dur_q + 0.01).floor() as usize).clamp(2, 8);
                let mut prev_right = label_right_x;
                for b in 1..n_zeros {
                    let b_off = spec.offset + Ratio::new(b as u32, 4);
                    let target_bx =
                        resolve_measure_beat_x(tp_x, b_off, m_dur, cfg.cell_left, cfg.cell_right);
                    let bx = (target_bx - zero_w * 0.5).max(prev_right + 0.18);
                    if bx + zero_w <= next_left_bound - 0.16 && bx + zero_w <= cfg.cell_right {
                        primitives.push(DrawPrimitive::TextLabel {
                            pos_sp: PointSp::new(bx, 0.0),
                            text: "0".to_owned(),
                            size_sp: num_size,
                            bold: false,
                            italic: false,
                            role: ColorRole::Ink,
                        });
                        prev_right = bx + zero_w;
                    }
                }
            }
        } else {
            // Pitched single note or vertically stacked chord with dynamic octave-dot spacing.
            let mut note_infos: Vec<(String, String, i8, f32, f32)> =
                Vec::with_capacity(spec.pitches.len());
            for &p in &spec.pitches {
                let (lbl, deg_s, oct) = format_degree_label(key, p);
                let lw = jianpu_text_width_sp(&lbl, num_size);
                let dw = jianpu_text_width_sp(&deg_s, num_size);
                note_infos.push((lbl, deg_s, oct, lw, dw));
            }

            let mut cur_vy = 0.0f32;
            let mut prev_extent_above = 0.0f32;
            for (k, (lbl, deg_s, oct, lw, dw)) in note_infos.iter().enumerate() {
                let up_dots = if *oct > 0 { (*oct as usize).min(4) } else { 0 };
                let dn_dots = if *oct < 0 {
                    ((-oct) as usize).min(4)
                } else {
                    0
                };
                let extent_above = 0.85 * num_size
                    + if up_dots > 0 {
                        0.15 + (up_dots as f32) * 0.30 * scale + dot_r
                    } else {
                        0.0
                    };
                let extent_below = 0.25 * num_size
                    + if k > 0 && dn_dots > 0 {
                        0.15 + (dn_dots as f32) * 0.30 * scale + dot_r
                    } else {
                        0.0
                    };

                if k > 0 {
                    cur_vy -= prev_extent_above + extent_below + 0.22;
                }
                prev_extent_above = extent_above;

                let acc_w = (*lw - *dw).max(0.0);
                let d_ch = deg_s.chars().next().unwrap_or('5');
                let opt_r = crate::fonts::digit_optical_center_ratio(d_ch);
                let lx = cx - *dw * opt_r - acc_w;
                label_left_x = label_left_x.min(lx);
                label_right_x = label_right_x.max(lx + *lw);
                chord_lowest_y = chord_lowest_y.max(cur_vy + 0.25 * num_size);

                primitives.push(DrawPrimitive::TextLabel {
                    pos_sp: PointSp::new(lx, cur_vy),
                    text: lbl.clone(),
                    size_sp: num_size,
                    bold: false,
                    italic: false,
                    role: ColorRole::Ink,
                });

                let mut note_top = cur_vy - 0.85 * num_size;
                if up_dots > 0 {
                    for o in 0..up_dots {
                        let dy = cur_vy - 0.85 * num_size - 0.22 - (o as f32) * 0.30 * scale;
                        primitives.push(build_filled_circle(cx, dy, dot_r, ColorRole::Ink));
                        note_top = note_top.min(dy - dot_r);
                    }
                }
                if dn_dots > 0 {
                    let start_y = if k == 0 {
                        ul_bottom_y + 0.22
                    } else {
                        cur_vy + 0.25 * num_size + 0.22
                    };
                    for o in 0..dn_dots {
                        let dy = start_y + (o as f32) * 0.30 * scale;
                        primitives.push(build_filled_circle(cx, dy, dot_r, ColorRole::Ink));
                    }
                }
                event_top_y = event_top_y.min(note_top);
            }

            // Vertical arpeggio ribbon on left of multi-note chord.
            if spec.has_arpeggio && spec.pitches.len() >= 2 {
                let arp_x = label_left_x - 0.34 * scale;
                if arp_x >= cfg.cell_left - 0.05 {
                    primitives.push(build_vertical_arpeggio(
                        arp_x,
                        event_top_y + 0.1,
                        chord_lowest_y,
                        scale,
                    ));
                }
            }
        }

        // Augmentation dot(s) (`·`) for `denom >= 4` (`4.`, `8.`, `16.`, etc.).
        if !suppress_generic_aug_dot && spec.dots > 0 && spec.denom >= 4 {
            let dot_y = -0.30 * num_size;
            for d in 0..(spec.dots as usize).min(2) {
                let dx = label_right_x + 0.20 + (d as f32) * 0.26 * scale;
                if dx + dot_r <= next_left_bound - 0.08 && dx + dot_r <= cfg.cell_right {
                    primitives.push(build_filled_circle(dx, dot_y, dot_r, ColorRole::Ink));
                    label_right_x = label_right_x.max(dx + dot_r);
                }
            }
        }

        // Beat-aligned sustain dashes (`-`) for half / dotted-half / whole / alla-breve pitched notes.
        if !spec.pitches.is_empty() && spec.dur_q >= 1.99 {
            let n_dashes = ((spec.dur_q + 0.01).floor() as usize)
                .saturating_sub(1)
                .min(7);
            let dash_y = -0.34 * num_size;
            let dash_w = 0.56 * scale;
            let span_left = label_right_x + 0.26;
            let span_right = (next_left_bound - 0.20).min(cfg.cell_right - 0.12);
            if span_right > span_left + 0.24 {
                let mut prev_dash_r = span_left - 0.10;
                for d in 1..=n_dashes {
                    let b_off = spec.offset + Ratio::new(d as u32, 4);
                    let interp_x =
                        resolve_measure_beat_x(tp_x, b_off, m_dur, cfg.cell_left, cfg.cell_right);
                    let even_x = span_left
                        + (span_right - span_left) * ((d as f32) / ((n_dashes + 1) as f32));
                    let target_x = if interp_x >= prev_dash_r + dash_w * 0.5 + 0.12
                        && interp_x + dash_w * 0.5 <= span_right
                    {
                        interp_x
                    } else {
                        even_x
                    };
                    let dx0 = (target_x - dash_w * 0.5).max(prev_dash_r + 0.10);
                    let dw = dash_w.min(span_right - dx0);
                    if dw >= 0.24 {
                        primitives.push(DrawPrimitive::Rect {
                            rect_sp: RectSp::new(dx0, dash_y, dw, 0.10),
                            role: ColorRole::Ink,
                            pixel_snap_y: true,
                        });
                        prev_dash_r = dx0 + dw;
                    }
                }
            }
        }

        // Grace-to-main mini-slur above grace notes into main note.
        if !spec.grace_pitches.is_empty() && grace_top_y < f32::MAX {
            let arc_y = grace_top_y.min(event_top_y) - 0.18;
            primitives.push(build_tapered_arc(
                PointSp::new(grace_start_x + 0.12, arc_y),
                PointSp::new(cx, arc_y),
                -0.30 * scale,
                None,
            ));
            event_top_y = event_top_y.min(arc_y - 0.36 * scale);
        }

        // 3. Articulations & Ornaments (strictly above `event_top_y`, skipped in Dual strip where staff draws them).
        let mut cur_top = event_top_y;
        if cfg.draw_articulations && !spec.pitches.is_empty() {
            if spec.articulations.contains(ArticulationSet::STACCATO) {
                let bot = cur_top - 0.16;
                primitives.push(build_staccato_triangle(cx, bot, scale));
                cur_top = bot - 0.32 * scale;
            }
            if spec.articulations.contains(ArticulationSet::TENUTO) {
                let ty = cur_top - 0.20;
                primitives.push(DrawPrimitive::Rect {
                    rect_sp: RectSp::new(cx - 0.36 * scale, ty, 0.72 * scale, 0.11),
                    role: ColorRole::Ink,
                    pixel_snap_y: true,
                });
                cur_top = ty - 0.16;
            }
            if spec.articulations.contains(ArticulationSet::ACCENT) {
                let ay = cur_top - 0.26;
                primitives.push(build_accent_chevron(cx, ay, scale));
                cur_top = ay - 0.24 * scale;
            }
            if spec.ornaments.contains(OrnamentSet::TRILL) {
                let tr_size = 0.96 * scale;
                let tr_w = estimate_text_width_sp("tr", tr_size);
                let tr_y = cur_top - 0.30 - 0.25 * tr_size;
                primitives.push(DrawPrimitive::TextLabel {
                    pos_sp: PointSp::new(cx - tr_w * 0.5, tr_y),
                    text: "tr".to_owned(),
                    size_sp: tr_size,
                    bold: true,
                    italic: true,
                    role: ColorRole::Ink,
                });
                cur_top = tr_y - 0.85 * tr_size - 0.12;
            }
        }
        if cfg.draw_fermata && spec.articulations.contains(ArticulationSet::FERMATA) {
            let fy = cur_top - 0.34;
            primitives.push(DrawPrimitive::SmuflGlyph {
                pos_sp: PointSp::new(cx - 0.65 * scale, fy),
                glyph: Glyph::FermataAbove,
                codepoint: Glyph::FermataAbove.codepoint(),
                scale: 0.76 * scale,
                role: ColorRole::Ink,
                event_id: None,
            });
            cur_top = fy - 1.1 * scale;
        }

        // Record clickable note/rest hit target.
        let hit_h = (chord_lowest_y - event_top_y).max(1.6 * scale);
        hit_regions.push((
            RectSp::new(
                label_left_x - 0.15,
                event_top_y - 0.1,
                (label_right_x - label_left_x).max(0.8 * scale) + 0.3,
                hit_h + 0.2,
            ),
            HitTarget::Note {
                part_idx: cfg.p_idx,
                measure_id: measure.id,
                measure_idx: cfg.m_idx,
                voice_idx: cfg.v_idx,
                event_idx: spec.e_idx,
                event_id: spec.ev_id,
                staff_top_y_sp: -1.2,
                clef,
            },
        ));

        // Queue below-row Dynamics and Lyrics for collision-free lane layout.
        if cfg.draw_dynamics {
            if let Some(mark) = spec.dynamic {
                pending_dynamics.push(PendingJianpuDynamic {
                    x_sp: label_left_x,
                    mark,
                    measure_idx: cfg.m_idx,
                    event_id: spec.ev_id,
                });
            }
        }
        if cfg.draw_lyrics {
            for lyr in measure
                .lyrics
                .iter()
                .filter(|l| l.event_index == spec.e_idx)
            {
                let text = if lyr.hyphenated {
                    format!("{}-", lyr.text)
                } else {
                    lyr.text.clone()
                };
                pending_lyrics.push(PendingJianpuLyric {
                    x_sp: label_left_x,
                    text,
                    verse: lyr.verse,
                    measure_idx: cfg.m_idx,
                });
            }
        }

        let placed = PlacedRowSlot {
            ev_id: spec.ev_id,
            center_x: cx,
            label_left_x,
            label_right_x,
            top_y: cur_top,
            is_rest: spec.pitches.is_empty(),
            has_tie: spec.has_tie,
            slur: spec.slur,
        };

        // Incoming cross-system tie stub to first pitched note in system.
        if incoming_system_tie && !incoming_tie_consumed && !placed.is_rest {
            incoming_tie_consumed = true;
            let arc_y = placed.top_y - 0.22;
            let x0 = (cfg.cell_left - 0.22).min(cx - 0.55);
            if cx - x0 >= 0.35 {
                primitives.push(build_tapered_arc(
                    PointSp::new(x0, arc_y),
                    PointSp::new(cx, arc_y),
                    -0.36 * scale,
                    Some(placed.ev_id),
                ));
            }
        }

        measure_placed.push(placed);
    }

    // 4. Tuplet brackets (`3`, `5`, ...) above consecutive tuplet runs.
    if cfg.draw_tuplets {
        let mut ti = 0usize;
        while ti < measured.len() {
            let Some(actual) = measured[ti].spec.tuplet_actual else {
                ti += 1;
                continue;
            };
            let g_start = ti;
            let mut g_end = ti;
            while g_end + 1 < measured.len()
                && measured[g_end + 1].spec.tuplet_actual == Some(actual)
                && (g_end - g_start + 1) < (actual as usize)
            {
                g_end += 1;
            }
            if g_end > g_start {
                let min_top = measure_placed[g_start..=g_end]
                    .iter()
                    .map(|p| p.top_y)
                    .fold(f32::MAX, f32::min);
                let x0 = measure_placed[g_start].label_left_x;
                let x1 = measure_placed[g_end].label_right_x;
                let mid = (x0 + x1) * 0.5;
                let num_s = actual.to_string();
                let t_size = 0.90 * scale;
                let nw = estimate_text_width_sp(&num_s, t_size).max(0.35);
                let by = min_top - 0.65;
                primitives.push(DrawPrimitive::TextLabel {
                    pos_sp: PointSp::new(mid - nw * 0.5, by + 0.32 * t_size),
                    text: num_s,
                    size_sp: t_size,
                    bold: true,
                    italic: true,
                    role: ColorRole::Ink,
                });
                let left_end = mid - nw * 0.5 - 0.16;
                if left_end > x0 + 0.12 {
                    primitives.push(DrawPrimitive::Rect {
                        rect_sp: RectSp::new(x0, by, left_end - x0, 0.08),
                        role: ColorRole::Ink,
                        pixel_snap_y: true,
                    });
                    primitives.push(DrawPrimitive::Rect {
                        rect_sp: RectSp::new(x0, by, 0.08, 0.30),
                        role: ColorRole::Ink,
                        pixel_snap_y: false,
                    });
                }
                let right_start = mid + nw * 0.5 + 0.16;
                if x1 > right_start + 0.12 {
                    primitives.push(DrawPrimitive::Rect {
                        rect_sp: RectSp::new(right_start, by, x1 - right_start, 0.08),
                        role: ColorRole::Ink,
                        pixel_snap_y: true,
                    });
                    primitives.push(DrawPrimitive::Rect {
                        rect_sp: RectSp::new(x1 - 0.08, by, 0.08, 0.30),
                        role: ColorRole::Ink,
                        pixel_snap_y: false,
                    });
                }
                for p in &mut measure_placed[g_start..=g_end] {
                    p.top_y = p.top_y.min(by - 0.60 * t_size - 0.15);
                }
            }
            ti = g_end + 1;
        }
    }

    // 5. Ties (`~`) and Slurs (`(` `)`) arched strictly above all spanned elements.
    for p in measure_placed {
        curves.placed_in_row.push(p.clone());
        if !p.is_rest {
            if let Some((start_x, start_top, start_eid)) = curves.open_tie.take() {
                let span_top = curves
                    .placed_in_row
                    .iter()
                    .filter(|s| s.center_x >= start_x - 0.15 && s.center_x <= p.center_x + 0.15)
                    .map(|s| s.top_y)
                    .fold(start_top.min(p.top_y), f32::min);
                let arc_y = span_top - 0.22;
                if p.center_x - start_x >= 0.35 {
                    primitives.push(build_tapered_arc(
                        PointSp::new(start_x + 0.06, arc_y),
                        PointSp::new(p.center_x - 0.06, arc_y),
                        -0.44 * scale.max(0.7),
                        Some(start_eid),
                    ));
                }
            }
            if p.has_tie {
                curves.open_tie = Some((p.center_x, p.top_y, p.ev_id));
            }
        }

        match p.slur {
            SlurRole::Start => {
                curves.open_slur = Some((p.center_x, p.top_y, p.ev_id));
            }
            SlurRole::End => {
                if let Some((start_x, start_top, start_eid)) = curves.open_slur.take() {
                    let span_top = curves
                        .placed_in_row
                        .iter()
                        .filter(|s| s.center_x >= start_x - 0.15 && s.center_x <= p.center_x + 0.15)
                        .map(|s| s.top_y)
                        .fold(start_top.min(p.top_y), f32::min);
                    let arc_y = span_top - 0.36;
                    if p.center_x - start_x >= 0.4 {
                        let arch =
                            (-0.52 - ((p.center_x - start_x) * 0.025).min(0.45)) * scale.max(0.75);
                        primitives.push(build_tapered_arc(
                            PointSp::new(start_x, arc_y),
                            PointSp::new(p.center_x, arc_y),
                            arch,
                            Some(start_eid),
                        ));
                    }
                }
            }
            SlurRole::StartAndEnd => {
                if let Some((start_x, start_top, start_eid)) = curves.open_slur.take() {
                    let span_top = curves
                        .placed_in_row
                        .iter()
                        .filter(|s| s.center_x >= start_x - 0.15 && s.center_x <= p.center_x + 0.15)
                        .map(|s| s.top_y)
                        .fold(start_top.min(p.top_y), f32::min);
                    let arc_y = span_top - 0.36;
                    if p.center_x - start_x >= 0.4 {
                        primitives.push(build_tapered_arc(
                            PointSp::new(start_x, arc_y),
                            PointSp::new(p.center_x, arc_y),
                            -0.55 * scale.max(0.75),
                            Some(start_eid),
                        ));
                    }
                }
                curves.open_slur = Some((p.center_x, p.top_y, p.ev_id));
            }
            SlurRole::None => {}
        }
    }
}

/// Closes any open cross-system outgoing tie at the right barline of the last measure in a system.
pub(super) fn finish_row_outgoing_tie(
    curves: &mut RowCurveState,
    system_right_x: f32,
    primitives: &mut Vec<DrawPrimitive>,
) {
    if let Some((start_x, start_top, start_eid)) = curves.open_tie.take() {
        let end_x = (start_x + 1.25).min(system_right_x - 0.18);
        if end_x - start_x >= 0.35 {
            let arc_y = start_top - 0.22;
            primitives.push(build_tapered_arc(
                PointSp::new(start_x + 0.06, arc_y),
                PointSp::new(end_x, arc_y),
                -0.36,
                Some(start_eid),
            ));
        }
    }
}
