//! Standard MIDI File (`.mid`) Format 0/1 exporter and quantized importer.

use std::collections::BTreeMap;

use num_rational::Ratio;
use tacet_ir::{
    duration_to_quarters, split_duration_into_standard_atoms, Clef, EventKind, KeySignature,
    NoteData, Pitch, ScoreDocument, ScoreMetadata, SpannerKind, TimeSignature, TimedEvent,
};

use crate::FormatError;

const MIDI_TPQN: u16 = 480;
/// Maximum note events accepted per imported MIDI track (guards against crafted OOM files).
const MAX_MIDI_TRACK_NOTES: usize = 131_072;
/// Maximum total measures materialized by quantized MIDI import (guards against absurd tick spans).
const MAX_IMPORTED_MEASURES: usize = 8_192;

fn write_vlq(out: &mut Vec<u8>, mut value: u32) {
    let mut buf = [0u8; 5];
    let mut len = 0usize;
    buf[len] = (value & 0x7F) as u8;
    len += 1;
    value >>= 7;
    while value > 0 {
        buf[len] = ((value & 0x7F) as u8) | 0x80;
        len += 1;
        value >>= 7;
    }
    for i in (0..len).rev() {
        out.push(buf[i]);
    }
}

fn read_vlq(bytes: &[u8], pos: &mut usize) -> Result<u32, FormatError> {
    let mut value = 0u32;
    for _ in 0..4 {
        let b = *bytes
            .get(*pos)
            .ok_or_else(|| FormatError::Parse("truncated MIDI VLQ".to_owned()))?;
        *pos += 1;
        value = (value << 7) | ((b & 0x7F) as u32);
        if (b & 0x80) == 0 {
            return Ok(value);
        }
    }
    Err(FormatError::Parse(
        "malformed MIDI VLQ exceeds 4 bytes".to_owned(),
    ))
}

fn write_chunk(out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(tag);
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(data);
}

/// Exports a `ScoreDocument` as a Format 1 Standard MIDI File (`.mid`).
pub fn export_midi(doc: &ScoreDocument) -> Vec<u8> {
    let mut out = Vec::with_capacity(4096);
    let ntrks = (1 + doc.parts.len()) as u16;
    let mut header = Vec::with_capacity(6);
    header.extend_from_slice(&1u16.to_be_bytes()); // format 1
    header.extend_from_slice(&ntrks.to_be_bytes());
    header.extend_from_slice(&MIDI_TPQN.to_be_bytes());
    write_chunk(&mut out, b"MThd", &header);

    // Track 0: tempo (initial + mid-score + smooth rit./accel. ramps), time signature, key signature, title.
    let mut t0_events: Vec<(u32, u8, Vec<u8>)> = Vec::new();
    {
        let title_bytes = doc.meta.title.as_bytes();
        let mut title_meta = vec![0xFF, 0x03];
        write_vlq(&mut title_meta, title_bytes.len() as u32);
        title_meta.extend_from_slice(title_bytes);
        t0_events.push((0, 0, title_meta));
    }

    let push_tempo_meta = |events: &mut Vec<(u32, u8, Vec<u8>)>, tick: u32, bpm: f64| {
        let us_per_quarter = (60_000_000.0 / bpm.clamp(30.0, 360.0)).round().max(1.0) as u32;
        events.push((
            tick,
            2,
            vec![
                0xFF,
                0x51,
                0x03,
                ((us_per_quarter >> 16) & 0xFF) as u8,
                ((us_per_quarter >> 8) & 0xFF) as u8,
                (us_per_quarter & 0xFF) as u8,
            ],
        ));
    };

    push_tempo_meta(&mut t0_events, 0, doc.meta.initial_tempo_bpm.max(30) as f64);

    let den_pow = (doc.meta.initial_time.den.max(1) as f64).log2().round() as u8;
    t0_events.push((
        0,
        1,
        vec![0xFF, 0x58, 0x04, doc.meta.initial_time.num, den_pow, 24, 8],
    ));
    t0_events.push((
        0,
        1,
        vec![0xFF, 0x59, 0x02, doc.meta.initial_key.fifths as u8, 0],
    ));

    // Precompute measure start ticks across the score for Track 0 tempo & rit./accel. ramps.
    let m_count = doc.measure_count();
    let mut global_m_ticks: Vec<u32> = Vec::with_capacity(m_count + 1);
    let mut g_tick = 0u32;
    let mut prev_bpm = doc.meta.initial_tempo_bpm.max(30);
    for m_idx in 0..m_count {
        global_m_ticks.push(g_tick);
        let eff_bpm = doc.effective_tempo(0, m_idx).max(30);
        if m_idx > 0 && eff_bpm != prev_bpm {
            push_tempo_meta(&mut t0_events, g_tick, eff_bpm as f64);
            prev_bpm = eff_bpm;
        }
        let ts = doc.effective_time(0, m_idx);
        let dur_t = (duration_to_quarters(ts.measure_duration()) * MIDI_TPQN as f64).round() as u32;
        g_tick += dur_t;
    }
    global_m_ticks.push(g_tick);

    for sp in &doc.spanners {
        if !matches!(sp.kind, SpannerKind::Ritardando | SpannerKind::Accelerando) {
            continue;
        }
        let (Some((_, sm)), Some((_, em))) = (
            doc.locate_measure(sp.start_measure),
            doc.locate_measure(sp.end_measure),
        ) else {
            continue;
        };
        let s_tick = global_m_ticks.get(sm).copied().unwrap_or(0)
            + (duration_to_quarters(sp.start_beat) * MIDI_TPQN as f64).round() as u32;
        let e_tick = global_m_ticks.get(em).copied().unwrap_or(s_tick)
            + (duration_to_quarters(sp.end_beat) * MIDI_TPQN as f64).round() as u32;
        if e_tick <= s_tick {
            continue;
        }
        let start_bpm = doc.effective_tempo(0, sm).max(30) as f64;
        let next_explicit = doc
            .parts
            .first()
            .and_then(|p| p.measures.get(em + 1))
            .and_then(|m| m.attributes_change)
            .and_then(|a| a.tempo_bpm)
            .map(|b| b as f64);
        let target_bpm = match sp.kind {
            SpannerKind::Ritardando => match next_explicit {
                Some(nb) if nb < start_bpm => nb.max(30.0),
                _ => (start_bpm * 0.72).max(30.0),
            },
            SpannerKind::Accelerando => match next_explicit {
                Some(nb) if nb > start_bpm => nb.min(360.0),
                _ => (start_bpm * 1.25).min(360.0),
            },
            _ => start_bpm,
        };
        let span_ticks = (e_tick - s_tick).max(1);
        let steps = ((span_ticks as f64 / MIDI_TPQN as f64).ceil() as u32).max(2);
        for step in 1..=steps {
            let t = (step as f64) / (steps as f64);
            let cur_tick = s_tick + ((span_ticks as f64) * t).round() as u32;
            let cur_bpm = start_bpm + (target_bpm - start_bpm) * t;
            push_tempo_meta(&mut t0_events, cur_tick, cur_bpm);
        }
    }

    t0_events.sort_by_key(|(tick, order, _)| (*tick, *order));
    let mut t0 = Vec::new();
    let mut prev_t0_tick = 0u32;
    for (tick, _, bytes) in t0_events {
        let delta = tick.saturating_sub(prev_t0_tick);
        prev_t0_tick = tick;
        write_vlq(&mut t0, delta);
        t0.extend_from_slice(&bytes);
    }
    write_vlq(&mut t0, 0);
    t0.extend_from_slice(&[0xFF, 0x2F, 0x00]);
    write_chunk(&mut out, b"MTrk", &t0);

    // Track 1..N: one track per part.
    for (p_idx, part) in doc.parts.iter().enumerate() {
        let ch = part.effective_midi_channel(p_idx);
        let gm_program = part.effective_gm_program();
        let is_percussion = ch == 9 || part.initial_clef == Clef::Percussion;
        let mut scheduled: Vec<(u32, u8, Vec<u8>)> = Vec::new();
        if !is_percussion {
            scheduled.push((0, 0, vec![0xC0 | ch, gm_program]));
        }
        if part.volume != 100 {
            scheduled.push((0, 1, vec![0xB0 | ch, 7, part.volume.min(127)]));
        }
        if part.pan != 64 {
            scheduled.push((0, 1, vec![0xB0 | ch, 10, part.pan.min(127)]));
        }

        let mut active_vel: u8 = 88;
        let mut measure_start_tick: u32 = 0;
        let mut measure_start_ticks: Vec<u32> = Vec::with_capacity(part.measures.len());
        let mut tied_note_offs: std::collections::HashMap<(usize, u8), usize> =
            std::collections::HashMap::new();

        for (m_idx, measure) in part.measures.iter().enumerate() {
            measure_start_ticks.push(measure_start_tick);
            let ts = doc.effective_time(p_idx, m_idx);
            let m_ticks =
                (duration_to_quarters(ts.measure_duration()) * MIDI_TPQN as f64).round() as u32;

            for (v_idx, voice) in measure.voices.iter().enumerate() {
                let mut offset = Ratio::new(0, 1);
                for (e_idx, &ev_id) in voice.events.iter().enumerate() {
                    let Some(ev) = doc.events.get(ev_id) else {
                        continue;
                    };
                    let mut ev_vel = active_vel;
                    if let Some(d) = ev.dynamic {
                        ev_vel = d.default_velocity();
                        if let Some(sustained) = d.sustained_velocity() {
                            active_vel = sustained;
                        }
                    }
                    let start_t = measure_start_tick
                        + (duration_to_quarters(offset) * MIDI_TPQN as f64).round() as u32;
                    let dur_t =
                        (duration_to_quarters(ev.duration) * MIDI_TPQN as f64).round() as u32;
                    let end_t = start_t + dur_t.max(20);

                    if v_idx == 0 {
                        if let Some(lyr) = measure.lyrics.iter().find(|l| l.event_index == e_idx) {
                            let lb = lyr.text.as_bytes();
                            let mut meta = vec![0xFF, 0x05];
                            write_vlq(&mut meta, lb.len() as u32);
                            meta.extend_from_slice(lb);
                            scheduled.push((start_t, 1, meta));
                        }
                    }

                    for pitch in ev.kind.pitches() {
                        let trans = if is_percussion {
                            0
                        } else {
                            part.transposition_semitones as i32
                        };
                        let midi = (pitch.to_midi() as i32 + trans).clamp(0, 127) as u8;
                        if let Some(off_idx) = tied_note_offs.remove(&(v_idx, midi)) {
                            scheduled[off_idx].0 = end_t;
                        } else {
                            scheduled.push((start_t, 5, vec![0x90 | ch, midi, ev_vel]));
                            let off_idx = scheduled.len();
                            scheduled.push((end_t, 2, vec![0x80 | ch, midi, 0]));
                            if ev.tie_to_next {
                                tied_note_offs.insert((v_idx, midi), off_idx);
                            }
                            continue;
                        }
                        if ev.tie_to_next {
                            let prev_end_idx = scheduled
                                .iter()
                                .rposition(|(_, kind, bytes)| {
                                    *kind == 2 && bytes.get(1) == Some(&midi)
                                })
                                .unwrap_or(0);
                            tied_note_offs.insert((v_idx, midi), prev_end_idx);
                        }
                    }

                    offset += ev.duration;
                }
            }
            measure_start_tick += m_ticks;
        }

        // Emit CC64 sustain pedal on/off events for Pedal spanners on this part (including
        // coupled Piano Grand Staff partners), ordering CC64=0 (lift) strictly before CC64=127.
        let mut seen_cc64: std::collections::HashSet<(u32, u8)> = std::collections::HashSet::new();
        for sp in &doc.spanners {
            if sp.kind != SpannerKind::Pedal || !doc.parts_share_piano_pedal(sp.part_idx, p_idx) {
                continue;
            }
            let (Some((_, sm)), Some((_, em))) = (
                doc.locate_measure(sp.start_measure),
                doc.locate_measure(sp.end_measure),
            ) else {
                continue;
            };
            let s_tick = measure_start_ticks.get(sm).copied().unwrap_or(0)
                + (duration_to_quarters(sp.start_beat) * MIDI_TPQN as f64).round() as u32;
            let e_tick = (measure_start_ticks.get(em).copied().unwrap_or(0)
                + (duration_to_quarters(sp.end_beat) * MIDI_TPQN as f64).round() as u32)
                .max(s_tick + 1);
            if seen_cc64.insert((s_tick, 127)) {
                scheduled.push((s_tick, 4, vec![0xB0 | ch, 64, 127]));
            }
            if seen_cc64.insert((e_tick, 0)) {
                scheduled.push((e_tick, 3, vec![0xB0 | ch, 64, 0]));
            }
        }

        scheduled.sort_by_key(|(tick, order, _)| (*tick, *order));

        let mut trk = Vec::new();
        let pbytes = part.name.as_bytes();
        write_vlq(&mut trk, 0);
        trk.extend_from_slice(&[0xFF, 0x03]);
        write_vlq(&mut trk, pbytes.len() as u32);
        trk.extend_from_slice(pbytes);

        let mut prev_tick = 0u32;
        for (tick, _, bytes) in scheduled {
            let delta = tick.saturating_sub(prev_tick);
            prev_tick = tick;
            write_vlq(&mut trk, delta);
            trk.extend_from_slice(&bytes);
        }
        write_vlq(&mut trk, 0);
        trk.extend_from_slice(&[0xFF, 0x2F, 0x00]);
        write_chunk(&mut out, b"MTrk", &trk);
    }

    out
}

#[derive(Debug, Clone)]
struct ParsedMidiNote {
    start_tick: u64,
    end_tick: u64,
    midi: u8,
}

#[derive(Debug, Default)]
struct ParsedMidiTrack {
    name: String,
    midi_channel: Option<u8>,
    gm_program: Option<u8>,
    notes: Vec<ParsedMidiNote>,
}

/// Imports a Standard MIDI File (Format 0 or 1) into a quantized `ScoreDocument`.
pub fn import_midi(bytes: &[u8]) -> Result<ScoreDocument, FormatError> {
    if bytes.len() < 14 || &bytes[0..4] != b"MThd" {
        return Err(FormatError::Parse("invalid MIDI header".to_owned()));
    }
    let header_len = u32::from_be_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
    let division = u16::from_be_bytes([bytes[12], bytes[13]]);
    if division == 0 || (division & 0x8000) != 0 {
        return Err(FormatError::Parse(
            "SMPTE MIDI timecode division is not supported".to_owned(),
        ));
    }
    let tpqn = division as u64;
    let mut pos = 8 + header_len;

    let mut tempo_bpm: u16 = 112;
    let mut initial_time = TimeSignature::new(4, 4);
    let mut initial_key = KeySignature::new(0);
    let mut title = "Imported MIDI".to_owned();
    let mut tracks: Vec<ParsedMidiTrack> = Vec::new();
    let mut track_idx = 0usize;

    while pos + 8 <= bytes.len() {
        let tag = &bytes[pos..pos + 4];
        let chunk_len = u32::from_be_bytes([
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ]) as usize;
        pos += 8;
        let end = pos
            .checked_add(chunk_len)
            .filter(|&e| e <= bytes.len())
            .ok_or_else(|| FormatError::Parse("truncated MIDI track chunk".to_owned()))?;

        if tag == b"MTrk" {
            let mut cur = pos;
            let mut abs_tick = 0u64;
            let mut running_status = 0u8;
            let mut open_notes: std::collections::HashMap<u8, u64> =
                std::collections::HashMap::new();
            let mut trk = ParsedMidiTrack::default();

            while cur < end {
                let delta = read_vlq(bytes, &mut cur)? as u64;
                abs_tick = abs_tick
                    .checked_add(delta)
                    .ok_or_else(|| FormatError::Parse("MIDI tick overflow".to_owned()))?;
                if cur >= end {
                    break;
                }
                let status = if bytes[cur] & 0x80 != 0 {
                    let s = bytes[cur];
                    cur += 1;
                    if s < 0xF0 {
                        running_status = s;
                    }
                    s
                } else {
                    running_status
                };

                if status == 0xFF {
                    if cur >= end {
                        break;
                    }
                    let meta_type = bytes[cur];
                    cur += 1;
                    let mlen = read_vlq(bytes, &mut cur)? as usize;
                    let mend = (cur + mlen).min(end);
                    let mdata = &bytes[cur..mend];
                    match meta_type {
                        0x03 => {
                            let name = String::from_utf8_lossy(mdata).trim().to_owned();
                            if !name.is_empty() {
                                if track_idx == 0 {
                                    title = name.clone();
                                }
                                trk.name = name;
                            }
                        }
                        0x51 if mdata.len() == 3 => {
                            let us = ((mdata[0] as u32) << 16)
                                | ((mdata[1] as u32) << 8)
                                | (mdata[2] as u32);
                            if let Some(bpm) = 60_000_000u32.checked_div(us) {
                                tempo_bpm = bpm.clamp(30, 280) as u16;
                            }
                        }
                        0x58 if mdata.len() >= 2 => {
                            let num = mdata[0].max(1);
                            let den = 1u8.checked_shl(mdata[1] as u32).unwrap_or(4);
                            if matches!(den, 1 | 2 | 4 | 8 | 16) {
                                initial_time = TimeSignature::new(num, den);
                            }
                        }
                        0x59 if mdata.len() >= 2 => {
                            initial_key = KeySignature::new(mdata[0] as i8);
                        }
                        0x2F => {
                            break;
                        }
                        _ => {}
                    }
                    cur = mend;
                } else if status == 0xF0 || status == 0xF7 {
                    let slen = read_vlq(bytes, &mut cur)? as usize;
                    cur = (cur + slen).min(end);
                } else {
                    let cmd = status & 0xF0;
                    let data_len = match cmd {
                        0xC0 | 0xD0 => 1,
                        _ => 2,
                    };
                    if cur + data_len > end {
                        break;
                    }
                    let d1 = bytes[cur];
                    let d2 = if data_len == 2 { bytes[cur + 1] } else { 0 };
                    cur += data_len;

                    if cmd == 0xC0 {
                        trk.midi_channel.get_or_insert(status & 0x0F);
                        trk.gm_program.get_or_insert(d1.min(127));
                    } else if cmd == 0x90 && d2 > 0 {
                        trk.midi_channel.get_or_insert(status & 0x0F);
                        open_notes.insert(d1, abs_tick);
                    } else if cmd == 0x80 || (cmd == 0x90 && d2 == 0) {
                        if let Some(start) = open_notes.remove(&d1) {
                            if trk.notes.len() >= MAX_MIDI_TRACK_NOTES {
                                return Err(FormatError::Parse(format!(
                                    "MIDI track exceeds maximum note count ({MAX_MIDI_TRACK_NOTES})"
                                )));
                            }
                            trk.notes.push(ParsedMidiNote {
                                start_tick: start,
                                end_tick: abs_tick.max(start + 1),
                                midi: d1,
                            });
                        }
                    }
                }
            }

            if !trk.notes.is_empty() {
                tracks.push(trk);
            }
            track_idx += 1;
        }
        pos = end;
    }

    let mut doc = ScoreDocument::new(ScoreMetadata {
        title,
        composer: String::new(),
        initial_key,
        initial_time,
        initial_tempo_bpm: tempo_bpm,
    });

    if tracks.is_empty() {
        let p = doc.add_part("p1", "Piano", Clef::Treble);
        doc.alloc_measure(p);
        doc.push_event(p, 0, 0, TimedEvent::rest(1, 0));
        return Ok(doc);
    }

    // Choose quantization grid denominator (16th binary = 16, or triplet 8th = 12) by lowest onset error.
    let bin_step = (tpqn as f64) / 4.0; // 1/16 note
    let tri_step = (tpqn as f64) / 3.0; // 1/12 note
    let all_onsets: Vec<f64> = tracks
        .iter()
        .flat_map(|t| t.notes.iter().map(|n| n.start_tick as f64))
        .collect();
    let err_bin: f64 = all_onsets
        .iter()
        .map(|&t| (t - (t / bin_step).round() * bin_step).abs())
        .sum();
    let err_tri: f64 = all_onsets
        .iter()
        .map(|&t| (t - (t / tri_step).round() * tri_step).abs())
        .sum();
    let grid_denom_whole: u32 = if err_tri + 1.0 < err_bin { 12 } else { 16 };
    let grid_ticks = (tpqn as f64 * 4.0) / (grid_denom_whole as f64);

    let m_dur = initial_time.measure_duration();
    let m_grid_units = ((m_dur * Ratio::from_integer(grid_denom_whole)).to_integer()).max(1) as u64;

    // Determine global measure count from latest quantized note end.
    let mut max_grid_end = m_grid_units;
    for t in &tracks {
        for n in &t.notes {
            let e = ((n.end_tick as f64) / grid_ticks).round().max(1.0) as u64;
            if e > max_grid_end {
                max_grid_end = e;
            }
        }
    }
    let total_measures = max_grid_end.div_ceil(m_grid_units) as usize;
    if total_measures > MAX_IMPORTED_MEASURES {
        return Err(FormatError::Parse(format!(
            "MIDI span ({total_measures} measures) exceeds maximum limit ({MAX_IMPORTED_MEASURES})"
        )));
    }

    for (i, trk) in tracks.into_iter().enumerate() {
        let mut sorted_pitches: Vec<u8> = trk.notes.iter().map(|n| n.midi).collect();
        sorted_pitches.sort_unstable();
        let median = sorted_pitches[sorted_pitches.len() / 2];
        let clef = if trk.midi_channel == Some(9) {
            Clef::Percussion
        } else if median < 57 {
            Clef::Bass
        } else {
            Clef::Treble
        };
        let p_name = if trk.name.is_empty() {
            format!("Track {}", i + 1)
        } else {
            trk.name
        };
        let p_idx = doc.add_part(format!("p{}", i + 1), p_name, clef);
        doc.parts[p_idx].midi_channel = trk.midi_channel;
        doc.parts[p_idx].gm_program = trk.gm_program;
        for _ in 0..total_measures {
            doc.alloc_measure(p_idx);
        }

        // Bucket quantized notes into per-measure slices (setting tie_to_next across barlines).
        type NoteBucket = (u64, Vec<u8>, bool);
        let mut per_measure: Vec<BTreeMap<u64, NoteBucket>> = vec![BTreeMap::new(); total_measures];

        for n in trk.notes {
            let q_start = ((n.start_tick as f64) / grid_ticks).round().max(0.0) as u64;
            let q_end = ((n.end_tick as f64) / grid_ticks)
                .round()
                .max((q_start + 1) as f64) as u64;

            let mut cur_s = q_start;
            while cur_s < q_end {
                let m_i = (cur_s / m_grid_units) as usize;
                if m_i >= total_measures {
                    break;
                }
                let m_end = ((m_i as u64) + 1) * m_grid_units;
                let seg_e = q_end.min(m_end);
                let local_s = cur_s - (m_i as u64) * m_grid_units;
                let local_d = (seg_e - cur_s).max(1);
                let tied = seg_e < q_end;

                let entry = per_measure[m_i]
                    .entry(local_s)
                    .or_insert_with(|| (local_d, Vec::new(), tied));
                entry.1.push(n.midi);
                entry.2 |= tied;
                cur_s = seg_e;
            }
        }

        for (m_i, buckets) in per_measure.into_iter().enumerate() {
            let mut cursor = 0u64;
            for (local_s, (local_d, midis, tied)) in buckets {
                if local_s < cursor {
                    continue;
                }
                if local_s > cursor {
                    let gap_dur = Ratio::new((local_s - cursor) as u32, grid_denom_whole);
                    for (atom, dots) in split_duration_into_standard_atoms(gap_dur) {
                        doc.push_event(
                            p_idx,
                            m_i,
                            0,
                            TimedEvent {
                                duration: atom,
                                dots,
                                kind: EventKind::Rest,
                                articulations: tacet_ir::ArticulationSet::empty(),
                                ornaments: tacet_ir::OrnamentSet::empty(),
                                grace_notes: Vec::new(),
                                dynamic: None,
                                tie_to_next: false,
                                slur: tacet_ir::SlurRole::None,
                            },
                        );
                    }
                }
                let avail = m_grid_units.saturating_sub(local_s).max(1);
                let note_dur = Ratio::new(local_d.min(avail) as u32, grid_denom_whole);
                let atoms = split_duration_into_standard_atoms(note_dur);
                let pitches: Vec<NoteData> = midis
                    .into_iter()
                    .map(|m| NoteData::new(Pitch::from_midi_with_key(m, initial_key)))
                    .collect();
                for (a_idx, (atom, dots)) in atoms.iter().enumerate() {
                    let kind = if pitches.len() == 1 {
                        EventKind::Note(pitches[0])
                    } else {
                        EventKind::Chord(pitches.clone())
                    };
                    let is_last_atom = a_idx + 1 == atoms.len();
                    doc.push_event(
                        p_idx,
                        m_i,
                        0,
                        TimedEvent {
                            duration: *atom,
                            dots: *dots,
                            kind,
                            articulations: tacet_ir::ArticulationSet::empty(),
                            ornaments: tacet_ir::OrnamentSet::empty(),
                            grace_notes: Vec::new(),
                            dynamic: None,
                            tie_to_next: if is_last_atom { tied } else { true },
                            slur: tacet_ir::SlurRole::None,
                        },
                    );
                }
                cursor = local_s + local_d.min(avail);
            }
            if cursor < m_grid_units {
                let tail_dur = Ratio::new((m_grid_units - cursor) as u32, grid_denom_whole);
                for (atom, dots) in split_duration_into_standard_atoms(tail_dur) {
                    doc.push_event(
                        p_idx,
                        m_i,
                        0,
                        TimedEvent {
                            duration: atom,
                            dots,
                            kind: EventKind::Rest,
                            articulations: tacet_ir::ArticulationSet::empty(),
                            ornaments: tacet_ir::OrnamentSet::empty(),
                            grace_notes: Vec::new(),
                            dynamic: None,
                            tie_to_next: false,
                            slur: tacet_ir::SlurRole::None,
                        },
                    );
                }
            }
        }
    }

    Ok(doc)
}
