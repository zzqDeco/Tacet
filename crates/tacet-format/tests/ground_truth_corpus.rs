//! 120-Work Authoritative Ground Truth Corpus Verification Suite for `tacet-format`.
//!
//! Dynamically scans `tests/ground_truth/` (`>= 100` verbatim public-domain / CC0 / W3C scores)
//! and verifies in parallel via `std::thread::scope`:
//! 1. Independent `roxmltree` Ground Truth pitch-onset-duration multiset equality across every
//!    measure of every MusicXML / `.mxl` work (~40,000+ notes);
//! 2. Exact structural counts (split Grand Staff parts, grace notes, chords, lyrics);
//! 3. Lossless canonical `.tacet` roundtrip (`to_tacet_string` -> `from_tacet_str`);
//! 4. Lossless `MusicXML` roundtrip (`export_musicxml` -> `import_musicxml`);
//! 5. Canonical `ABC` corpus import, `.tacet` roundtrip, and `ABC` roundtrip.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use num_rational::Ratio;
use roxmltree::{Document, Node, ParsingOptions};
use tacet_format::mxl_zip::extract_mxl_musicxml;
use tacet_format::{
    export_abc, export_musicxml, from_tacet_str, import_abc, import_guitar_pro, import_musicxml,
    import_mxl, to_tacet_string,
};
use tacet_ir::{
    drum_pitch_from_unpitched_display, duration_to_quarters, Clef, DiatonicStep, Pitch,
    ScoreDocument,
};

/// Canonical pitch-onset-duration tuple in quarter-note 1e-4 ticks:
/// `(measure_idx, onset_ticks_1e4, dur_ticks_1e4, midi_pitch)`.
type NoteKey = (usize, i64, i64, u8);

#[derive(Debug, Default)]
struct RawXmlGroundTruth {
    notes: BTreeMap<NoteKey, usize>,
    total_notes: usize,
    total_grace_notes: usize,
    total_harmonies: usize,
    total_lyrics: usize,
    expected_staves: usize,
    measure_count: usize,
}

fn corpus_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/ground_truth")
}

fn corpus_path(name: &str) -> PathBuf {
    corpus_dir().join(name)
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
        "expected >= 150 Ground Truth works in tests/ground_truth, found {}",
        names.len()
    );
    names
}

fn child_text<'a>(node: Node<'a, 'a>, tag: &str) -> Option<&'a str> {
    node.children()
        .find(|n| n.has_tag_name(tag))
        .and_then(|n| n.text())
}

fn q_ticks(quarters: f64) -> i64 {
    (quarters * 10_000.0).round() as i64
}

/// Independent Ground Truth extractor reading raw `<score-partwise>` MusicXML directly via
/// `roxmltree`, sharing zero parser code with `tacet_format::import_musicxml`.
fn extract_raw_musicxml_ground_truth(xml: &str) -> RawXmlGroundTruth {
    let trimmed = xml.strip_prefix('\u{feff}').unwrap_or(xml);
    let parsed = Document::parse_with_options(
        trimmed,
        ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        },
    )
    .expect("raw ground-truth XML must parse");
    let root = parsed.root_element();
    assert!(root.has_tag_name("score-partwise"));

    let mut gt = RawXmlGroundTruth::default();
    for part in root.children().filter(|n| n.has_tag_name("part")) {
        let mut max_staves = 1usize;
        for d in part.descendants() {
            if d.has_tag_name("staves") {
                if let Some(n) = d.text().and_then(|s| s.trim().parse::<usize>().ok()) {
                    max_staves = max_staves.max(n);
                }
            } else if d.has_tag_name("staff")
                && d.parent()
                    .is_some_and(|p| p.has_tag_name("note") || p.has_tag_name("direction"))
            {
                if let Some(n) = d.text().and_then(|s| s.trim().parse::<usize>().ok()) {
                    max_staves = max_staves.max(n);
                }
            }
        }
        gt.expected_staves += max_staves.clamp(1, 4);

        let mut divisions: i64 = 4;
        let measures: Vec<_> = part
            .children()
            .filter(|n| n.has_tag_name("measure"))
            .collect();
        gt.measure_count = gt.measure_count.max(measures.len());

        for (m_idx, m_node) in measures.into_iter().enumerate() {
            let mut cursor_divs: i64 = 0;
            let mut last_onset_divs: i64 = 0;
            let mut last_dur_divs: i64 = 0;

            for child in m_node.children().filter(|n| n.is_element()) {
                match child.tag_name().name() {
                    "attributes" => {
                        if let Some(d) = child_text(child, "divisions")
                            .and_then(|s| s.trim().parse::<i64>().ok())
                            .filter(|&d| d > 0)
                        {
                            divisions = d;
                        }
                    }
                    "backup" => {
                        let d = child_text(child, "duration")
                            .and_then(|s| s.trim().parse::<i64>().ok())
                            .unwrap_or(0);
                        cursor_divs = (cursor_divs - d).max(0);
                    }
                    "forward" => {
                        let d = child_text(child, "duration")
                            .and_then(|s| s.trim().parse::<i64>().ok())
                            .unwrap_or(0);
                        cursor_divs += d;
                    }
                    "harmony" => {
                        gt.total_harmonies += 1;
                    }
                    "note" => {
                        let is_grace = child.children().any(|n| n.has_tag_name("grace"));
                        let is_rest = child.children().any(|n| n.has_tag_name("rest"));
                        let is_chord = child.children().any(|n| n.has_tag_name("chord"));
                        let notehead_hint = child_text(child, "notehead");
                        let pitch_opt = if is_rest {
                            None
                        } else {
                            child
                                .children()
                                .find(|n| n.has_tag_name("pitch"))
                                .and_then(|p| {
                                    let step_ch = child_text(p, "step")?.chars().next()?;
                                    let step = DiatonicStep::from_char(step_ch)?;
                                    let alter = child_text(p, "alter")
                                        .and_then(|s| s.trim().parse::<f32>().ok())
                                        .map(|f| (f.round() as i8).clamp(-2, 2))
                                        .unwrap_or(0);
                                    let oct = child_text(p, "octave")
                                        .and_then(|s| s.trim().parse::<i8>().ok())
                                        .map(|o| o.clamp(-1, 9))
                                        .unwrap_or(4);
                                    Some(Pitch::new(step, alter, oct).to_midi())
                                })
                                .or_else(|| {
                                    child
                                        .children()
                                        .find(|n| n.has_tag_name("unpitched"))
                                        .and_then(|u| {
                                            let step_ch =
                                                child_text(u, "display-step")?.chars().next()?;
                                            let step = DiatonicStep::from_char(step_ch)?;
                                            let oct = child_text(u, "display-octave")
                                                .and_then(|s| s.trim().parse::<i8>().ok())
                                                .map(|o| o.clamp(-1, 9))
                                                .unwrap_or(4);
                                            Some(
                                                drum_pitch_from_unpitched_display(
                                                    step,
                                                    oct,
                                                    notehead_hint,
                                                )
                                                .to_midi(),
                                            )
                                        })
                                })
                        };

                        if is_grace {
                            if pitch_opt.is_some() {
                                gt.total_grace_notes += 1;
                            }
                            continue;
                        }

                        if !is_chord {
                            for lyr_node in child.children().filter(|n| n.has_tag_name("lyric")) {
                                let mut combined = String::new();
                                for c in lyr_node.children() {
                                    if c.has_tag_name("text") || c.has_tag_name("elision") {
                                        if let Some(t) = c.text() {
                                            combined.push_str(t);
                                        }
                                    }
                                }
                                if !combined.trim().is_empty() {
                                    gt.total_lyrics += 1;
                                }
                            }
                        }

                        let (onset_divs, dur_divs) = if is_chord {
                            (last_onset_divs, last_dur_divs)
                        } else {
                            let d = child_text(child, "duration")
                                .and_then(|s| s.trim().parse::<i64>().ok())
                                .filter(|&x| x > 0)
                                .unwrap_or(divisions);
                            let onset = cursor_divs;
                            cursor_divs += d;
                            last_onset_divs = onset;
                            last_dur_divs = d;
                            (onset, d)
                        };

                        if let Some(midi) = pitch_opt {
                            let onset_q = onset_divs as f64 / divisions as f64;
                            let dur_q = dur_divs as f64 / divisions as f64;
                            let key = (m_idx, q_ticks(onset_q), q_ticks(dur_q), midi);
                            *gt.notes.entry(key).or_insert(0) += 1;
                            gt.total_notes += 1;
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    gt
}

/// Extracts `(measure_idx, onset_q_1e4, dur_q_1e4, midi_pitch)` multiset from a `ScoreDocument`.
fn extract_doc_note_multiset(doc: &ScoreDocument) -> (BTreeMap<NoteKey, usize>, usize) {
    let mut map = BTreeMap::new();
    let mut total = 0usize;
    for part in &doc.parts {
        for (m_idx, measure) in part.measures.iter().enumerate() {
            for voice in &measure.voices {
                let mut offset = Ratio::new(0, 1);
                for &eid in &voice.events {
                    let Some(ev) = doc.events.get(eid) else {
                        continue;
                    };
                    let onset_t = q_ticks(duration_to_quarters(offset));
                    let dur_t = q_ticks(duration_to_quarters(ev.duration));
                    for p in ev.kind.pitches() {
                        *map.entry((m_idx, onset_t, dur_t, p.to_midi())).or_insert(0) += 1;
                        total += 1;
                    }
                    offset += ev.duration;
                }
            }
        }
    }
    (map, total)
}

fn check_multiset_eq(
    label: &str,
    expected: &BTreeMap<NoteKey, usize>,
    actual: &BTreeMap<NoteKey, usize>,
) -> Result<(), String> {
    if expected == actual {
        return Ok(());
    }
    let mut diffs = Vec::new();
    for (k, &ec) in expected {
        let ac = actual.get(k).copied().unwrap_or(0);
        if ec != ac {
            diffs.push(format!(
                "  MISSING/MISMATCH {k:?}: expected={ec}, actual={ac}"
            ));
        }
        if diffs.len() >= 8 {
            break;
        }
    }
    for (k, &ac) in actual {
        if !expected.contains_key(k) {
            diffs.push(format!("  EXTRA {k:?}: actual={ac}"));
        }
        if diffs.len() >= 14 {
            break;
        }
    }
    Err(format!(
        "{label}: note multiset mismatch (expected distinct={}, actual distinct={}):\n{}",
        expected.len(),
        actual.len(),
        diffs.join("\n")
    ))
}

#[test]
fn full_120_work_ground_truth_corpus_exact_notes_and_roundtrips() {
    let files = list_ground_truth_files();
    let total_works = files.len();
    let total_notes = AtomicUsize::new(0);
    let failures: Mutex<Vec<String>> = Mutex::new(Vec::new());

    let workers = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .min(10);
    let chunk_size = files.len().div_ceil(workers);

    std::thread::scope(|s| {
        for chunk in files.chunks(chunk_size) {
            let total_notes = &total_notes;
            let failures = &failures;
            s.spawn(move || {
                for fname in chunk {
                    let res: Result<usize, String> = (|| {
                        let path = corpus_path(fname);
                        let raw_bytes =
                            std::fs::read(&path).map_err(|e| format!("{fname}: read: {e}"))?;

                        if fname.ends_with(".gp")
                            || fname.ends_with(".gp3")
                            || fname.ends_with(".gp4")
                            || fname.ends_with(".gp5")
                        {
                            let doc = import_guitar_pro(&raw_bytes)
                                .map_err(|e| format!("{fname}: import_guitar_pro: {e}"))?;
                            if doc.measure_count() == 0 || doc.parts.is_empty() {
                                return Err(format!("{fname}: empty Guitar Pro score"));
                            }
                            let (orig_notes, orig_total) = extract_doc_note_multiset(&doc);
                            if orig_total == 0 {
                                return Err(format!("{fname}: 0 notes in Guitar Pro score"));
                            }
                            let tacet_txt = to_tacet_string(&doc)
                                .map_err(|e| format!("{fname}: to_tacet: {e}"))?;
                            let rt_tacet = from_tacet_str(&tacet_txt)
                                .map_err(|e| format!("{fname}: from_tacet: {e}"))?;
                            let (tacet_notes, _) = extract_doc_note_multiset(&rt_tacet);
                            check_multiset_eq(
                                &format!("{fname} GP .tacet roundtrip"),
                                &orig_notes,
                                &tacet_notes,
                            )?;
                            let exported_xml = export_musicxml(&doc);
                            let rt_xml = import_musicxml(&exported_xml)
                                .map_err(|e| format!("{fname}: GP rt_xml: {e}"))?;
                            let (xml_notes, _) = extract_doc_note_multiset(&rt_xml);
                            check_multiset_eq(
                                &format!("{fname} GP MusicXML roundtrip"),
                                &orig_notes,
                                &xml_notes,
                            )?;
                            return Ok(orig_total);
                        }

                        if fname.ends_with(".abc") {
                            let src = String::from_utf8(raw_bytes)
                                .map_err(|e| format!("{fname}: utf8: {e}"))?;
                            let doc = import_abc(&src)
                                .map_err(|e| format!("{fname}: import_abc: {e}"))?;
                            if doc.measure_count() == 0 {
                                return Err(format!("{fname}: 0 measures"));
                            }
                            let (orig_notes, orig_total) = extract_doc_note_multiset(&doc);
                            if orig_total == 0 {
                                return Err(format!("{fname}: 0 pitched notes"));
                            }
                            let tacet_txt = to_tacet_string(&doc)
                                .map_err(|e| format!("{fname}: to_tacet: {e}"))?;
                            let rt_tacet = from_tacet_str(&tacet_txt)
                                .map_err(|e| format!("{fname}: from_tacet: {e}"))?;
                            let (tacet_notes, _) = extract_doc_note_multiset(&rt_tacet);
                            check_multiset_eq(
                                &format!("{fname} .tacet roundtrip"),
                                &orig_notes,
                                &tacet_notes,
                            )?;
                            let rt_abc = import_abc(&export_abc(&doc))
                                .map_err(|e| format!("{fname}: rt_abc: {e}"))?;
                            let (abc_notes, _) = extract_doc_note_multiset(&rt_abc);
                            check_multiset_eq(
                                &format!("{fname} ABC roundtrip"),
                                &orig_notes,
                                &abc_notes,
                            )?;
                            return Ok(orig_total);
                        }

                        let is_mxl = fname.ends_with(".mxl");
                        let xml_str = if is_mxl {
                            extract_mxl_musicxml(&raw_bytes)
                                .map_err(|e| format!("{fname}: unzip: {e}"))?
                        } else {
                            String::from_utf8(raw_bytes.clone())
                                .map_err(|e| format!("{fname}: utf8: {e}"))?
                        };
                        let gt = extract_raw_musicxml_ground_truth(&xml_str);
                        let doc = if is_mxl {
                            import_mxl(&raw_bytes)
                                .map_err(|e| format!("{fname}: import_mxl: {e}"))?
                        } else {
                            import_musicxml(&xml_str)
                                .map_err(|e| format!("{fname}: import_musicxml: {e}"))?
                        };

                        if doc.parts.len() != gt.expected_staves {
                            return Err(format!(
                                "{fname}: expected {} split staves, got {}",
                                gt.expected_staves,
                                doc.parts.len()
                            ));
                        }
                        if doc.measure_count() != gt.measure_count {
                            return Err(format!(
                                "{fname}: measure count {} != gt {}",
                                doc.measure_count(),
                                gt.measure_count
                            ));
                        }

                        let (doc_notes, doc_total) = extract_doc_note_multiset(&doc);
                        if doc_total != gt.total_notes {
                            return Err(format!(
                                "{fname}: total notes {} != gt {}",
                                doc_total, gt.total_notes
                            ));
                        }
                        check_multiset_eq(&format!("{fname} import"), &gt.notes, &doc_notes)?;

                        let doc_graces: usize =
                            doc.events.values().map(|e| e.grace_notes.len()).sum();
                        if doc_graces != gt.total_grace_notes {
                            return Err(format!(
                                "{fname}: grace notes {} != gt {}",
                                doc_graces, gt.total_grace_notes
                            ));
                        }
                        let doc_harmonies: usize = doc
                            .parts
                            .iter()
                            .flat_map(|p| &p.measures)
                            .map(|m| m.chords.len())
                            .sum();
                        if doc_harmonies != gt.total_harmonies {
                            return Err(format!(
                                "{fname}: harmonies {} != gt {}",
                                doc_harmonies, gt.total_harmonies
                            ));
                        }
                        let doc_lyrics: usize = doc
                            .parts
                            .iter()
                            .flat_map(|p| &p.measures)
                            .map(|m| m.lyrics.len())
                            .sum();
                        if doc_lyrics != gt.total_lyrics {
                            return Err(format!(
                                "{fname}: lyrics {} != gt {}",
                                doc_lyrics, gt.total_lyrics
                            ));
                        }

                        let tacet_txt =
                            to_tacet_string(&doc).map_err(|e| format!("{fname}: to_tacet: {e}"))?;
                        let rt_tacet = from_tacet_str(&tacet_txt)
                            .map_err(|e| format!("{fname}: from_tacet: {e}"))?;
                        let (rt_tacet_notes, _) = extract_doc_note_multiset(&rt_tacet);
                        check_multiset_eq(
                            &format!("{fname} .tacet roundtrip"),
                            &gt.notes,
                            &rt_tacet_notes,
                        )?;

                        let exported_xml = export_musicxml(&doc);
                        let rt_xml = import_musicxml(&exported_xml)
                            .map_err(|e| format!("{fname}: rt_xml: {e}"))?;
                        let (rt_xml_notes, _) = extract_doc_note_multiset(&rt_xml);
                        check_multiset_eq(
                            &format!("{fname} MusicXML roundtrip"),
                            &gt.notes,
                            &rt_xml_notes,
                        )?;

                        Ok(gt.total_notes)
                    })();

                    match res {
                        Ok(n) => {
                            total_notes.fetch_add(n, Ordering::Relaxed);
                        }
                        Err(err) => {
                            failures.lock().unwrap().push(err);
                        }
                    }
                }
            });
        }
    });

    let errs = failures.into_inner().unwrap();
    assert!(
        errs.is_empty(),
        "Ground Truth format corpus failed on {} / {total_works} works:\n{}",
        errs.len(),
        errs.iter()
            .take(20)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n\n")
    );
    let verified = total_notes.load(Ordering::Relaxed);
    eprintln!(
        "Ground Truth format corpus OK: {total_works} works, {verified} notes verified 100% exact + .tacet/MusicXML/ABC roundtrips"
    );
    assert!(
        verified >= 35_000,
        "expected >= 35,000 verified Ground Truth notes across >= 100 works, got {verified}"
    );
}

#[test]
fn musicxml_ground_truth_structural_semantics() {
    // 1. Mozart K. 545: `<staves>2</staves>` splits into coupled Piano Grand Staff where
    //    LH begins in Treble Clef (bars 1-4) and switches to Bass Clef on bar 5 via courtesy clef.
    let k545 = import_mxl(&std::fs::read(corpus_path("02_mozart_k545_expo.mxl")).unwrap()).unwrap();
    assert_eq!(k545.parts.len(), 2);
    assert_eq!(k545.parts[0].initial_clef, Clef::Treble);
    assert_eq!(k545.parts[1].initial_clef, Clef::Treble);
    assert_eq!(k545.piano_grand_staff_partner(0), Some(1));
    assert_eq!(k545.effective_clef(1, 3), Clef::Treble);
    assert_eq!(k545.effective_clef(1, 4), Clef::Treble);
    assert_eq!(k545.effective_clef(1, 5), Clef::Bass);

    // 2. Mozart String Quartet K. 155: 4 parts with Alto Clef on Viola (part 2) & Bass on Cello (part 3).
    let k155 = import_mxl(&std::fs::read(corpus_path("05_mozart_quartet_k155_mvt1.mxl")).unwrap())
        .unwrap();
    assert_eq!(k155.parts.len(), 4);
    assert_eq!(k155.parts[0].initial_clef, Clef::Treble);
    assert_eq!(k155.parts[1].initial_clef, Clef::Treble);
    assert_eq!(k155.parts[2].initial_clef, Clef::Alto);
    assert_eq!(k155.parts[3].initial_clef, Clef::Bass);

    // 3. Beethoven Op. 48 No. 1 ("Bitten"): 3 staves = Voice (part 0) + coupled Piano Grand Staff (parts 1 & 2).
    let bitten =
        import_mxl(&std::fs::read(corpus_path("07_beethoven_op48_n1_bitten.mxl")).unwrap())
            .unwrap();
    assert_eq!(bitten.parts.len(), 3);
    assert_eq!(bitten.piano_grand_staff_partner(0), None);
    assert_eq!(bitten.piano_grand_staff_partner(1), Some(2));
    assert_eq!(bitten.piano_grand_staff_partner(2), Some(1));

    // 4. W3C 03f-Rhythm-Forward: bar 0 is full 4/4 (NOT a pickup!) with Beat-2 quarter C4 and Beat-4 16th C4.
    let w3c_fwd = import_musicxml(
        &std::fs::read_to_string(corpus_path("09_w3c_03f_rhythm_forward.musicxml")).unwrap(),
    )
    .unwrap();
    assert!(!w3c_fwd.parts[0].measures[0].is_pickup);
    assert_eq!(w3c_fwd.effective_measure_duration(0), Ratio::new(1, 1));

    // 5. W3C 33d-Spanners-OctaveShifts: octave-shift spanners imported with sounding-pitch semantics.
    let w3c_oct = import_musicxml(
        &std::fs::read_to_string(corpus_path("10_w3c_33d_spanners_octave_shifts.musicxml"))
            .unwrap(),
    )
    .unwrap();
    assert!(
        w3c_oct.spanners.len() >= 4,
        "expected 4 octave-shift spanners in W3C 33d, got {}",
        w3c_oct.spanners.len()
    );

    // 6. Nottingham ABC specifics (pickup, slash chords, spaced tie, Volta 1/2).
    let czech = import_abc(
        &std::fs::read_to_string(corpus_path("08b_nottingham_little_czech.abc")).unwrap(),
    )
    .unwrap();
    assert!(czech.parts[0].measures[0].is_pickup);
    assert!(czech.parts[0].measures[0].repeat.start);
    let m4_ev0 = czech.parts[0].measures[4].voices[0].events[0];
    assert!(czech.events[m4_ev0].tie_to_next);
    assert_eq!(czech.parts[0].measures[8].repeat.volta, Some(1));
    assert!(czech.parts[0].measures[8].repeat.end);
    assert_eq!(czech.parts[0].measures[9].repeat.volta, Some(2));
}
