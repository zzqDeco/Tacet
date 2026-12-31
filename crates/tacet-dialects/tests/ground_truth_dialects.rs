//! 120-Work Authoritative Ground Truth Non-Destructive Dialect Lens Regression Suite.
//!
//! Dynamically scans all `>= 100` Ground Truth works in `tests/ground_truth/` in parallel via
//! `std::thread::scope`, sampling pitched standard-rhythm measures from every work and asserting:
//! 1. Voice 0 pitches & durations roundtrip identically through `LilyRelativeDialect` (and
//!    `JianpuDialect` on monophonic single-line measures);
//! 2. Unprojected metadata (secondary voices, dynamics, lyrics, chords, grace notes) stays intact;
//! 3. Downstream measures never cascade an octave shift on mid-stream edits.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use tacet_authoring_api::{build_measure_patch_transaction, DialectContext, TextDialect};
use tacet_dialects::{JianpuDialect, LilyRelativeDialect};
use tacet_format::{import_abc, import_guitar_pro, import_musicxml, import_mxl};
use tacet_ir::{
    decompose_duration, decompose_tuplet, Clef, DocumentHistory, EventKind, MusicalDuration,
    ScoreDocument,
};

fn corpus_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/ground_truth")
}

fn list_ground_truth_files() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(corpus_dir())
        .expect("read tests/ground_truth")
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.ends_with(".mxl")
                || name.ends_with(".musicxml")
                || name.ends_with(".xml")
                || name.ends_with(".abc")
                || name.ends_with(".gp")
                || name.ends_with(".gp3")
                || name.ends_with(".gp4")
                || name.ends_with(".gp5")
            {
                Some(name)
            } else {
                None
            }
        })
        .collect();
    names.sort();
    assert!(
        names.len() >= 150,
        "expected >= 150 Ground Truth works, found {}",
        names.len()
    );
    names
}

fn load_ground_truth(name: &str) -> ScoreDocument {
    let path = corpus_dir().join(name);
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("read {name}: {e}"));
    if name.ends_with(".gp")
        || name.ends_with(".gp3")
        || name.ends_with(".gp4")
        || name.ends_with(".gp5")
    {
        import_guitar_pro(&bytes).unwrap_or_else(|e| panic!("import_guitar_pro {name}: {e}"))
    } else if name.ends_with(".mxl") {
        import_mxl(&bytes).unwrap_or_else(|e| panic!("import_mxl {name}: {e}"))
    } else if name.ends_with(".abc") {
        let s = String::from_utf8(bytes).expect("utf8 abc");
        import_abc(&s).unwrap_or_else(|e| panic!("import_abc {name}: {e}"))
    } else {
        let s = String::from_utf8(bytes).expect("utf8 musicxml");
        import_musicxml(&s).unwrap_or_else(|e| panic!("import_musicxml {name}: {e}"))
    }
}

fn voice_signature(
    doc: &ScoreDocument,
    p_idx: usize,
    m_idx: usize,
    v_idx: usize,
) -> Vec<(MusicalDuration, Vec<u8>)> {
    let Some(voice) = doc
        .parts
        .get(p_idx)
        .and_then(|p| p.measures.get(m_idx))
        .and_then(|m| m.voices.get(v_idx))
    else {
        return Vec::new();
    };
    voice
        .events
        .iter()
        .filter_map(|&eid| doc.events.get(eid))
        .map(|ev| {
            let mut midis: Vec<u8> = ev.kind.pitches().into_iter().map(|p| p.to_midi()).collect();
            midis.sort_unstable();
            (ev.duration, midis)
        })
        .collect()
}

fn is_standard_dialect_measure(
    doc: &ScoreDocument,
    p_idx: usize,
    m_idx: usize,
    require_monophonic: bool,
) -> bool {
    let Some(part) = doc.parts.get(p_idx) else {
        return false;
    };
    if part.initial_clef == Clef::Percussion {
        return false;
    }
    let Some(m) = part.measures.get(m_idx) else {
        return false;
    };
    let Some(v0) = m.voices.first() else {
        return false;
    };
    if v0.events.is_empty() {
        return false;
    }
    let mut has_pitch = false;
    let mut i = 0usize;
    while i < v0.events.len() {
        let Some(ev) = doc.events.get(v0.events[i]) else {
            return false;
        };
        if !ev.kind.pitches().is_empty() {
            has_pitch = true;
        }
        if require_monophonic && matches!(ev.kind, EventKind::Chord(_)) {
            return false;
        }
        if decompose_duration(ev.duration).is_some() {
            i += 1;
        } else if let Some((td, act, norm)) = decompose_tuplet(ev.duration) {
            // Standard tuplet group requires at least 2 contiguous equal-tuplet events.
            let mut run = 1usize;
            while i + run < v0.events.len() && run < act as usize {
                if doc
                    .events
                    .get(v0.events[i + run])
                    .and_then(|e2| decompose_tuplet(e2.duration))
                    == Some((td, act, norm))
                {
                    run += 1;
                } else {
                    break;
                }
            }
            if run < 2 {
                return false;
            }
            i += run;
        } else {
            return false;
        }
    }
    has_pitch
}

fn merge_adjacent_rests(seq: &[(MusicalDuration, Vec<u8>)]) -> Vec<(MusicalDuration, Vec<u8>)> {
    let mut out: Vec<(MusicalDuration, Vec<u8>)> = Vec::with_capacity(seq.len());
    for (dur, pitches) in seq {
        if pitches.is_empty() {
            if let Some((last_dur, last_p)) = out.last_mut() {
                if last_p.is_empty() {
                    *last_dur += *dur;
                    continue;
                }
            }
        }
        out.push((*dur, pitches.clone()));
    }
    out
}

fn check_dialect_roundtrip<D: TextDialect>(
    dialect: &D,
    orig_doc: &ScoreDocument,
    piece_name: &str,
    part_idx: usize,
    measure_idx: usize,
) -> Result<(), String> {
    let mut doc = orig_doc.clone();
    let orig_v0 = voice_signature(&doc, part_idx, measure_idx, 0);
    let orig_secondary_voices: Vec<Vec<(MusicalDuration, Vec<u8>)>> =
        (1..doc.parts[part_idx].measures[measure_idx].voices.len())
            .map(|v| voice_signature(&doc, part_idx, measure_idx, v))
            .collect();
    let orig_lyrics = doc.parts[part_idx].measures[measure_idx].lyrics.clone();
    let orig_chords = doc.parts[part_idx].measures[measure_idx].chords.clone();
    let orig_dynamics: Vec<_> = doc.parts[part_idx].measures[measure_idx].voices[0]
        .events
        .iter()
        .map(|&id| doc.events[id].dynamic)
        .collect();
    let orig_graces: Vec<_> = doc.parts[part_idx].measures[measure_idx].voices[0]
        .events
        .iter()
        .map(|&id| doc.events[id].grace_notes.clone())
        .collect();
    let next_m_orig = if measure_idx + 1 < doc.measure_count() {
        Some(voice_signature(&doc, part_idx, measure_idx + 1, 0))
    } else {
        None
    };

    let ctx = DialectContext::from_document(&doc, part_idx, measure_idx, 0, true);
    let projected =
        dialect.project_measure(&ctx, &doc.parts[part_idx].measures[measure_idx], &doc, 0);
    let parsed = dialect.parse_measure(&ctx, &projected.text);
    let tx = build_measure_patch_transaction(
        dialect.capabilities(),
        &doc.parts[part_idx].measures[measure_idx],
        0,
        &parsed,
    );

    let mut history = DocumentHistory::default();
    history
        .apply(&mut doc, tx)
        .map_err(|e| format!("{piece_name} apply failed: {e}"))?;

    let after_v0 = voice_signature(&doc, part_idx, measure_idx, 0);
    let is_jianpu = dialect.capabilities().id == "jianpu-movable-do";
    let v0_matches = if is_jianpu {
        // Jianpu idiomatically writes a half/whole rest as consecutive quarter `0 0` rests;
        // verify exact pitched note equivalence and identical merged rest spans.
        merge_adjacent_rests(&after_v0) == merge_adjacent_rests(&orig_v0)
    } else {
        after_v0 == orig_v0
    };
    if !v0_matches {
        return Err(format!(
            "{} ({piece_name} p={part_idx} m={measure_idx}): Voice 0 mismatch! text={:?}\n  after={after_v0:?}\n  orig ={orig_v0:?}",
            dialect.capabilities().id,
            projected.text
        ));
    }
    for (idx, expected) in orig_secondary_voices.iter().enumerate() {
        if voice_signature(&doc, part_idx, measure_idx, idx + 1) != *expected {
            return Err(format!(
                "{piece_name}: secondary voice {} corrupted",
                idx + 1
            ));
        }
    }
    if doc.parts[part_idx].measures[measure_idx].lyrics != orig_lyrics {
        return Err(format!("{piece_name}: lyrics corrupted"));
    }
    if doc.parts[part_idx].measures[measure_idx].chords != orig_chords {
        return Err(format!("{piece_name}: chords corrupted"));
    }
    if !is_jianpu {
        let after_dynamics: Vec<_> = doc.parts[part_idx].measures[measure_idx].voices[0]
            .events
            .iter()
            .map(|&id| doc.events[id].dynamic)
            .collect();
        if after_dynamics != orig_dynamics {
            return Err(format!("{piece_name}: dynamics corrupted"));
        }
        let after_graces: Vec<_> = doc.parts[part_idx].measures[measure_idx].voices[0]
            .events
            .iter()
            .map(|&id| doc.events[id].grace_notes.clone())
            .collect();
        if after_graces != orig_graces {
            return Err(format!("{piece_name}: grace notes lost"));
        }
    }
    if let Some(expected_next) = next_m_orig {
        if voice_signature(&doc, part_idx, measure_idx + 1, 0) != expected_next {
            return Err(format!(
                "{piece_name}: downstream measure shifted after editing m={measure_idx}"
            ));
        }
    }
    Ok(())
}

#[test]
fn ground_truth_120_works_dialect_non_destructive_lens_and_octave_isolation() {
    let files = list_ground_truth_files();
    let total_works = files.len();
    let checked_bars = AtomicUsize::new(0);
    let failures: Mutex<Vec<String>> = Mutex::new(Vec::new());

    let workers = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .min(10);
    let chunk_size = files.len().div_ceil(workers);

    std::thread::scope(|s| {
        for chunk in files.chunks(chunk_size) {
            let checked_bars = &checked_bars;
            let failures = &failures;
            s.spawn(move || {
                let lily = LilyRelativeDialect;
                let jianpu = JianpuDialect;
                for name in chunk {
                    let doc = load_ground_truth(name);
                    let mut rich_pick: Option<(usize, usize)> = None;
                    let mut plain_picks: Vec<(usize, usize)> = Vec::new();
                    // Prefer 1 multi-voice or annotated measure + 1 ordinary pitched measure.
                    'outer: for p_idx in 0..doc.parts.len() {
                        for m_idx in 0..doc.measure_count() {
                            if !is_standard_dialect_measure(&doc, p_idx, m_idx, false) {
                                continue;
                            }
                            let m = &doc.parts[p_idx].measures[m_idx];
                            let rich = m.voices.len() >= 2
                                || !m.lyrics.is_empty()
                                || !m.chords.is_empty()
                                || m.voices[0].events.iter().any(|&id| {
                                    !doc.events[id].grace_notes.is_empty()
                                        || doc.events[id].dynamic.is_some()
                                });
                            if rich && rich_pick.is_none() {
                                rich_pick = Some((p_idx, m_idx));
                            } else if plain_picks.len() < 2 {
                                plain_picks.push((p_idx, m_idx));
                            }
                            if rich_pick.is_some() && !plain_picks.is_empty() {
                                break 'outer;
                            }
                        }
                    }
                    let mut picked = Vec::new();
                    if let Some(pos) = rich_pick {
                        picked.push(pos);
                    }
                    for pos in plain_picks {
                        if picked.len() >= 2 {
                            break;
                        }
                        picked.push(pos);
                    }

                    for (p_idx, m_idx) in picked {
                        if let Err(err) = check_dialect_roundtrip(&lily, &doc, name, p_idx, m_idx) {
                            failures.lock().unwrap().push(err);
                        } else {
                            checked_bars.fetch_add(1, Ordering::Relaxed);
                        }
                        if is_standard_dialect_measure(&doc, p_idx, m_idx, true) {
                            if let Err(err) =
                                check_dialect_roundtrip(&jianpu, &doc, name, p_idx, m_idx)
                            {
                                failures.lock().unwrap().push(err);
                            } else {
                                checked_bars.fetch_add(1, Ordering::Relaxed);
                            }
                        }
                    }
                }
            });
        }
    });

    let errs = failures.into_inner().unwrap();
    assert!(
        errs.is_empty(),
        "Ground Truth dialect lens failures ({} across {total_works} works):\n{}",
        errs.len(),
        errs.iter()
            .take(20)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n\n")
    );
    let bars = checked_bars.load(Ordering::Relaxed);
    eprintln!("Ground Truth dialect lens OK: {bars} measure roundtrips verified across {total_works} works");
    assert!(
        bars >= 180,
        "expected >= 180 verified dialect bar roundtrips, got {bars}"
    );

    // Explicit mid-stream anchored octave edit on Mozart K. 545 bar 0 must NOT shift bar 1 octaves.
    let lily = LilyRelativeDialect;
    let mut k545 = load_ground_truth("02_mozart_k545_expo.mxl");
    let bar1_before = voice_signature(&k545, 0, 1, 0);
    let ctx0 = DialectContext::from_document(&k545, 0, 0, 0, true);
    let proj0 = lily.project_measure(&ctx0, &k545.parts[0].measures[0], &k545, 0);
    let edited = format!("{}'", proj0.text.trim_end());
    let parsed_edit = lily.parse_measure(&ctx0, &edited);
    let tx_edit = build_measure_patch_transaction(
        lily.capabilities(),
        &k545.parts[0].measures[0],
        0,
        &parsed_edit,
    );
    let mut hist = DocumentHistory::default();
    hist.apply(&mut k545, tx_edit).unwrap();
    assert_eq!(
        voice_signature(&k545, 0, 1, 0),
        bar1_before,
        "editing bar 0 ending pitch must never cascade octave shift into bar 1"
    );
}
