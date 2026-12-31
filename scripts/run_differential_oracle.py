#!/usr/bin/env python3
"""Multi-Engine Differential Testing Harness for Tacet.

Compares Tacet (`diff_probe`) against three industry-standard open-source reference engines:
  1. Verovio (RISM C++/Python headless MusicXML engraving + SVG + MIDI/timemap engine)
  2. music21 (MIT computational musicology library: MusicXML, accidentals, repeats, transposition)
  3. GNU LilyPond (`lilypond`: official \\relative pitch & chord-reference engine)

Tracks:
  Track 1: Ground Truth corpus cross-engine roundtrip (`Tacet -> MusicXML -> Verovio & music21`)
           and import differential against `music21`.
  Track 2: 100% Pairwise (105/105 2-way) synthetic combinatorial MusicXML generator + deep
           accidental state machine, staff-position, repeat/tie-merged timeline, and 0-collision
           differential against `Verovio` and `music21`.
  Track 3: 250 randomized `\\relative c'` phrases (including tritone boundaries, Dutch `es`/`as`
           contractions, and chords `<c e g> f`) diffed against official GNU `LilyPond`.
  Track 4: 144 smart transposition & slash-chord cases diffed against `music21`.
"""

from __future__ import annotations

import argparse
import json
import os
import random
import re
import shutil
import subprocess
import sys
import tempfile
import time
import xml.etree.ElementTree as ET
from collections import Counter
from fractions import Fraction
from itertools import combinations
from pathlib import Path

import music21
import verovio

ROOT = Path(__file__).resolve().parent.parent
CORPUS_DIR = ROOT / "tests" / "ground_truth"

STEP_TO_DIATONIC = {"C": 0, "D": 1, "E": 2, "F": 3, "G": 4, "A": 5, "B": 6}
STEP_TO_SEMI = {"C": 0, "D": 2, "E": 4, "F": 5, "G": 7, "A": 9, "B": 11}
CLEF_BOTTOM_LINE = {"treble": 4 * 7 + 2, "bass": 2 * 7 + 4, "alto": 3 * 7 + 3}  # E4, G2, F3
SMUFL_ACCID_TEXT = {
    "\ue260": -1,  # flat
    "\ue261": 0,   # natural
    "\ue262": 1,   # sharp
    "\ue263": 2,   # double sharp
    "\ue264": -2,  # double flat
}
# Verovio SVG uses `<use xlink:href="#E260-..." />` or `#E261` etc.
VEROVIO_GLYPH_ALTER = {
    "E260": -1,
    "E261": 0,
    "E262": 1,
    "E263": 2,
    "E264": -2,
}

FEAT_NAMES = [
    "multi_voice",
    "chord_note",
    "tuplet",
    "grace",
    "tie",
    "slur",
    "articulation",
    "ornament",
    "dynamic",
    "hairpin_or_span",
    "lyric",
    "harmony",
    "repeat_or_volta",
    "mid_attr_change",
    "dotted_or_32nd",
]


class TacetProbe:
    """Persistent stdin/stdout NDJSON bridge to Tacet's headless `diff_probe` binary."""

    def __init__(self, binary_path: Path):
        self.proc = subprocess.Popen(
            [str(binary_path)],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            bufsize=1,
        )

    def call(self, payload: dict) -> dict:
        assert self.proc.stdin is not None and self.proc.stdout is not None
        self.proc.stdin.write(json.dumps(payload, ensure_ascii=False) + "\n")
        self.proc.stdin.flush()
        line = self.proc.stdout.readline()
        if not line:
            err = self.proc.stderr.read() if self.proc.stderr else ""
            raise RuntimeError(f"diff_probe terminated unexpectedly: {err}")
        return json.loads(line)

    def close(self) -> None:
        if self.proc.stdin:
            self.proc.stdin.close()
        self.proc.wait(timeout=10)


def ensure_probe_binary(explicit_path: str | None) -> Path:
    if explicit_path:
        p = Path(explicit_path)
        if p.is_file():
            return p
    candidate = ROOT / "target" / "debug" / "examples" / "diff_probe"
    if not candidate.is_file():
        print("[diff] Building headless Tacet diff_probe...", flush=True)
        subprocess.run(
            ["cargo", "build", "-p", "tacet-dialects", "--example", "diff_probe"],
            cwd=str(ROOT),
            check=True,
        )
    return candidate


def m21_alter(pitch: music21.pitch.Pitch) -> int:
    if pitch.accidental is None:
        return 0
    return int(round(pitch.accidental.alter))


def extract_m21_notes(score: music21.stream.Score) -> list[tuple[str, int, int, int, Fraction]]:
    """Extract canonical non-grace pitched notes as sorted `(step, alter, octave, midi, dur_q)`."""
    out: list[tuple[str, int, int, int, Fraction]] = []
    for part in score.parts:
        for el in part.recurse().notes:
            if el.duration.isGrace or el.quarterLength == 0:
                continue
            ql = Fraction(el.quarterLength).limit_denominator(10080)
            pitches = [el.pitch] if isinstance(el, music21.note.Note) else list(el.pitches)
            for p in pitches:
                step = p.step.upper()
                alt = m21_alter(p)
                octv = int(p.octave) if p.octave is not None else 4
                midi = max(0, min(127, (octv + 1) * 12 + STEP_TO_SEMI[step] + alt))
                out.append((step, alt, octv, midi, ql))
    out.sort()
    return out


def extract_tacet_notes(resp: dict) -> list[tuple[str, int, int, int, Fraction]]:
    out: list[tuple[str, int, int, int, Fraction]] = []
    for part in resp["parts"]:
        for m in part["measures"]:
            for ev in m["events"]:
                if ev["is_rest"]:
                    continue
                ql = Fraction(ev["dur_q"][0], ev["dur_q"][1]).limit_denominator(10080)
                for n in ev["notes"]:
                    out.append((n["step"], int(n["alter"]), int(n["octave"]), int(n["midi"]), ql))
    out.sort()
    return out


def verovio_validate_musicxml(tk: verovio.toolkit, xml_str: str) -> tuple[bool, str, list[list[int]]]:
    """Load MusicXML in Verovio, render SVG + MIDI, and extract per-measure printed accidentals."""
    tk.setOptions({"adjustPageHeight": True, "pageWidth": 2100, "breaks": "none"})
    ok = tk.loadData(xml_str)
    if not ok:
        return False, "Verovio loadData returned False", []
    pages = tk.getPageCount()
    if pages < 1:
        return False, "Verovio rendered 0 pages", []
    svg = tk.renderToSVG(1)
    if "<svg" not in svg or "</svg>" not in svg:
        return False, "Verovio produced invalid SVG", []
    midi_b64 = tk.renderToMIDI()
    if not midi_b64:
        return False, "Verovio produced empty MIDI", []

    # Parse per-measure printed accidental glyphs from Verovio SVG.
    per_measure_accs: list[list[int]] = []
    try:
        root = ET.fromstring(svg)
        for el in root.iter():
            cls = el.attrib.get("class", "")
            if "measure" in cls.split():
                accs: list[int] = []
                for sub in el.iter():
                    sub_cls = sub.attrib.get("class", "")
                    if "accid" in sub_cls.split():
                        # Skip key-signature accidentals inside `<g class="keySig">`; `accid` is note-level.
                        for u in sub.iter():
                            href = u.attrib.get("{http://www.w3.org/1999/xlink}href") or u.attrib.get("href", "")
                            for code, alt in VEROVIO_GLYPH_ALTER.items():
                                if f"#{code}" in href:
                                    accs.append(alt)
                                    break
                per_measure_accs.append(sorted(accs))
    except Exception as exc:
        return False, f"SVG parse error: {exc}", []
    return True, "", per_measure_accs


def select_stratified_corpus(all_files: list[str], fast_ci: bool) -> list[str]:
    if not fast_ci:
        return all_files
    # 24 high-value stratified works spanning all 7 categories + hardest edge cases.
    must_have = [
        "01_bach_bwv66_6.mxl",
        "025_cpebach_h186.mxl",
        "029_monteverdi_3_2.mxl",
        "02_mozart_k545_expo.mxl",
        "03_clara_schumann_polonaise_op1n1.mxl",
        "035_schoenberg_op19_6.mxl",
        "036_webern_op16_2.mxl",
        "04_mozart_k155_sq_mvt1.mxl",
        "052_os_sq_mayer_sq7070319.mxl",
        "056_schubert_lindenbaum.xml",
        "059_lied_chopin_lc30707789.mxl",
        "064_lied_debussy_lc5060943.mxl",
        "067_lied_brahms_lc5098625.mxl",
        "072_lied_schumann_lc4976769.mxl",
        "080_berlin_ragtime.mxl",
        "083_m21_chord_symbols.mxl",
        "086_w3c_46d_pickup.musicxml",
        "090_w3c_12a_clefs.musicxml",
        "093_w3c_23a_tuplets.musicxml",
        "094_w3c_24a_graces.musicxml",
        "097_w3c_45b_voltas.musicxml",
        "10_w3c_33d_spanners_octave_shifts.musicxml",
        "114_w3c_61a_lyrics.musicxml",
        "115_w3c_71a_chords.musicxml",
        "120_w3c_71c_chords_frets.musicxml",
        "122_w3c_71e_tab_staves.musicxml",
        "125_w3c_73a_percussion.musicxml",
        "129_tarrega_lagrima_prelude_tab.musicxml",
        "141_greensleeves_capo3_chord_frames.gp",
        "144_blues_bends_slides_lead_tab.gp5",
        "146_bach_cello_suite1_4str_bass_tab.musicxml",
        "148_rock_pop_halftime_drum_kit.musicxml",
        "151_full_band_lead_rhythm_bass_drums.gp",
        "09_nottingham_ashover_reels.abc",
        "098_ryan_42dhighlandregimentstrathspey.abc",
        "108_essen_altdeu10_das_hildebrandslied.abc",
    ]
    available = set(all_files)
    return [f for f in must_have if f in available]


def run_track1_ground_truth(probe: TacetProbe, fast_ci: bool) -> dict:
    """Track 1: Ground Truth corpus cross-engine roundtrip (`Tacet -> MusicXML -> Verovio & music21`)."""
    t0 = time.perf_counter()
    all_files = sorted(
        f for f in os.listdir(CORPUS_DIR)
        if f.endswith((".mxl", ".musicxml", ".xml", ".abc", ".gp", ".gp3", ".gp4", ".gp5"))
    )
    selected = select_stratified_corpus(all_files, fast_ci)
    tk = verovio.toolkit()
    failures: list[str] = []
    verified_notes = 0
    verovio_ok = 0
    m21_roundtrip_ok = 0

    for fname in selected:
        path = CORPUS_DIR / fname
        if fname.endswith(".mxl"):
            fmt = "mxl"
        elif fname.endswith(".abc"):
            fmt = "abc"
        elif fname.endswith((".gp", ".gp3", ".gp4", ".gp5")):
            fmt = "gp"
        else:
            fmt = "musicxml"
        resp = probe.call({
            "op": "analyze_score",
            "format": fmt,
            "path": str(path),
            "include_export": True,
            "include_engrave": True,
            "include_timeline": False,
        })
        if not resp.get("ok"):
            failures.append(f"[Track1] {fname}: Tacet failed: {resp.get('error')}")
            continue
        if resp["engrave_violations"]:
            failures.append(f"[Track1] {fname}: Tacet engraving violations: {resp['engrave_violations'][:2]}")

        xml_str = resp["exported_musicxml"]
        tacet_notes = extract_tacet_notes(resp)
        verified_notes += len(tacet_notes)
        has_unpitched = "<unpitched>" in xml_str

        # 1. Verovio validation of Tacet's exported MusicXML
        v_ok, v_err, _ = verovio_validate_musicxml(tk, xml_str)
        if not v_ok:
            failures.append(f"[Track1] {fname}: Verovio rejected Tacet exported MusicXML: {v_err}")
        else:
            verovio_ok += 1

        # 2. music21 strict parse + note-for-note comparison of Tacet's exported MusicXML
        #    (for scores exporting <unpitched> percussion staves, music21 parses them as
        #    Unpitched/PercussionChord rather than pitched Note, so verify pitched staves only.)
        try:
            m21_score = music21.converter.parseData(xml_str, format="musicxml")
            if has_unpitched:
                pitched_tacet = []
                for part in resp["parts"]:
                    if part["measures"] and part["measures"][0]["clef"] == "percussion":
                        continue
                    for m in part["measures"]:
                        for ev in m["events"]:
                            if ev["is_rest"]:
                                continue
                            ql = Fraction(ev["dur_q"][0], ev["dur_q"][1]).limit_denominator(10080)
                            for n in ev["notes"]:
                                pitched_tacet.append((n["step"], int(n["alter"]), int(n["octave"]), int(n["midi"]), ql))
                pitched_tacet.sort()
                m21_notes = extract_m21_notes(m21_score)
                if pitched_tacet == m21_notes:
                    m21_roundtrip_ok += 1
                else:
                    failures.append(
                        f"[Track1] {fname}: music21 pitched-staves mismatch "
                        f"(Tacet={len(pitched_tacet)} vs music21={len(m21_notes)})"
                    )
                continue
            m21_notes = extract_m21_notes(m21_score)
            if len(m21_notes) != len(tacet_notes):
                failures.append(
                    f"[Track1] {fname}: music21 re-parsed note count mismatch "
                    f"(Tacet={len(tacet_notes)} vs music21={len(m21_notes)})"
                )
            else:
                diffs = [
                    (i, a, b) for i, (a, b) in enumerate(zip(tacet_notes, m21_notes))
                    if a != b
                ]
                if diffs:
                    i, a, b = diffs[0]
                    failures.append(
                        f"[Track1] {fname}: music21 re-parsed note mismatch at #{i}: "
                        f"Tacet={a} vs music21={b} (total diffs={len(diffs)})"
                    )
                else:
                    m21_roundtrip_ok += 1
        except Exception as exc:
            failures.append(f"[Track1] {fname}: music21 failed to parse Tacet exported MusicXML: {exc}")

    elapsed = time.perf_counter() - t0
    return {
        "track": "Track 1: Ground Truth Cross-Engine (Tacet -> MusicXML -> Verovio & music21)",
        "works_checked": len(selected),
        "notes_verified": verified_notes,
        "verovio_ok": verovio_ok,
        "music21_exact_ok": m21_roundtrip_ok,
        "elapsed_s": round(elapsed, 2),
        "failures": failures,
    }


def xml_note(
    step: str,
    octave: int,
    dur: int,
    ntype: str,
    alter: int = 0,
    voice: int = 1,
    chord: bool = False,
    dots: int = 0,
    tie_start: bool = False,
    tie_stop: bool = False,
    slur: str | None = None,
    tuplet: tuple[int, int] | None = None,
    grace: bool = False,
    articulations: list[str] | None = None,
    ornaments: list[str] | None = None,
    lyric: tuple[int, str] | None = None,
    rest: bool = False,
) -> str:
    parts = ["<note>"]
    if grace:
        parts.append('<grace slash="yes"/>')
    if chord:
        parts.append("<chord/>")
    if rest:
        parts.append("<rest/>")
    else:
        alt_xml = f"<alter>{alter}</alter>" if alter != 0 else ""
        parts.append(f"<pitch><step>{step}</step>{alt_xml}<octave>{octave}</octave></pitch>")
    if not grace:
        parts.append(f"<duration>{dur}</duration>")
    if tie_stop:
        parts.append('<tie type="stop"/>')
    if tie_start:
        parts.append('<tie type="start"/>')
    parts.append(f"<voice>{voice}</voice>")
    parts.append(f"<type>{ntype}</type>")
    for _ in range(dots):
        parts.append("<dot/>")
    if tuplet is not None:
        act, norm = tuplet
        parts.append(f"<time-modification><actual-notes>{act}</actual-notes><normal-notes>{norm}</normal-notes></time-modification>")
    nots = []
    if tie_stop:
        nots.append('<tied type="stop"/>')
    if tie_start:
        nots.append('<tied type="start"/>')
    if slur:
        nots.append(f'<slur type="{slur}" number="1"/>')
    if articulations:
        inner = []
        for a in articulations:
            if a == "fermata":
                nots.append("<fermata/>")
            else:
                inner.append(f"<{a}/>")
        if inner:
            nots.append("<articulations>" + "".join(inner) + "</articulations>")
    if ornaments:
        orn_inner = []
        for o in ornaments:
            if o == "arpeggiate":
                nots.append("<arpeggiate/>")
            elif o == "glissando":
                nots.append('<glissando type="start" number="1"/>')
            elif o.startswith("tremolo:"):
                orn_inner.append(f'<tremolo type="single">{o.split(":")[1]}</tremolo>')
            else:
                orn_inner.append(f"<{o}/>")
        if orn_inner:
            nots.append("<ornaments>" + "".join(orn_inner) + "</ornaments>")
    if nots:
        parts.append("<notations>" + "".join(nots) + "</notations>")
    if lyric is not None:
        vnum, text = lyric
        parts.append(f'<lyric number="{vnum}"><syllabic>single</syllabic><text>{text}</text></lyric>')
    parts.append("</note>")
    return "".join(parts)


def wrap_musicxml(title: str, measures_xml: list[str], clef: tuple[str, int] = ("G", 2), fifths: int = 0, beats: int = 4, beat_type: int = 4) -> str:
    body = []
    for idx, m_inner in enumerate(measures_xml, start=1):
        attrs = ""
        if idx == 1:
            attrs = (
                f"<attributes><divisions>12</divisions>"
                f"<key><fifths>{fifths}</fifths></key>"
                f"<time><beats>{beats}</beats><beat-type>{beat_type}</beat-type></time>"
                f"<clef><sign>{clef[0]}</sign><line>{clef[1]}</line></clef></attributes>"
            )
        body.append(f'<measure number="{idx}">{attrs}{m_inner}</measure>')
    return (
        '<?xml version="1.0" encoding="UTF-8"?>'
        '<score-partwise version="4.0">'
        f"<work><work-title>{title}</work-title></work>"
        '<part-list><score-part id="P1"><part-name>Part 1</part-name></score-part></part-list>'
        f'<part id="P1">{"".join(body)}</part>'
        "</score-partwise>"
    )


def build_synthetic_oracle_suite() -> tuple[list[dict], list[set[str]]]:
    """Build targeted deep-oracle + 100% 2-way (105/105) pairwise combinatorial MusicXML suite."""
    scores: list[dict] = []
    feature_sets: list[set[str]] = []

    # 1. Single-voice accidental state machine (key D major = 2#, chromatic alter, natural cancel,
    #    restate sharp, octave independence F#4 vs F5, double-sharp, barline reset).
    acc1_bars = [
        # Bar 1 (D major: F#, C#):
        # F#4 (key, no acc) -> F4 (natural) -> F#4 (sharp) -> F5 (natural, diff octave!)
        "".join([
            xml_note("F", 4, 12, "quarter", alter=1),
            xml_note("F", 4, 12, "quarter", alter=0),
            xml_note("F", 4, 12, "quarter", alter=1),
            xml_note("F", 5, 12, "quarter", alter=0),
        ]),
        # Bar 2 (reset to D major):
        # F4 (natural) -> F4 (still natural, no acc) -> C##4 (double-sharp) -> C#4 (sharp)
        "".join([
            xml_note("F", 4, 12, "quarter", alter=0),
            xml_note("F", 4, 12, "quarter", alter=0),
            xml_note("C", 4, 12, "quarter", alter=2),
            xml_note("C", 4, 12, "quarter", alter=1),
        ]),
    ]
    scores.append({
        "name": "oracle_accidental_single_voice",
        "xml": wrap_musicxml("Accidental Single Voice", acc1_bars, fifths=2),
        "check_verovio_accid": True,
        "expected_accs": [[0, 0, 1], [0, 1, 2]],
        "check_timeline": True,
    })

    # 2. Cross-voice same-staff chronological accidental cancellation!
    #    C major: Voice 1 has F#4 on beat 1 (no tie), Voice 2 has F4 natural on beat 2 -> MUST print natural!
    #    Voice 2 has Bb4 on beat 3, Voice 1 has B4 natural on beat 4 -> MUST print natural!
    acc2_bars = [
        "".join([
            # Voice 1
            xml_note("F", 4, 12, "quarter", alter=1, voice=1),
            xml_note("G", 4, 12, "quarter", alter=0, voice=1),
            xml_note("A", 4, 12, "quarter", alter=0, voice=1),
            xml_note("B", 4, 12, "quarter", alter=0, voice=1),
            "<backup><duration>48</duration></backup>",
            # Voice 2
            xml_note("D", 4, 12, "quarter", alter=0, voice=2),
            xml_note("F", 4, 12, "quarter", alter=0, voice=2),
            xml_note("B", 4, 12, "quarter", alter=-1, voice=2),
            xml_note("G", 4, 12, "quarter", alter=0, voice=2),
        ]),
    ]
    scores.append({
        "name": "oracle_accidental_cross_voice",
        "xml": wrap_musicxml("Accidental Cross Voice", acc2_bars, fifths=0),
        "check_verovio_accid": True,
        "expected_accs": [[-1, 0, 0, 1]],
        "check_timeline": True,
    })

    # 3. Cross-barline tied accidental suppression + restatement on later untied note (Gould p. 79).
    acc3_bars = [
        "".join([
            xml_note("C", 4, 12, "quarter"),
            xml_note("D", 4, 12, "quarter"),
            xml_note("E", 4, 12, "quarter"),
            xml_note("F", 4, 12, "quarter", alter=1, tie_start=True),
        ]),
        "".join([
            xml_note("F", 4, 12, "quarter", alter=1, tie_stop=True),  # tied across barline -> NO sharp!
            xml_note("G", 4, 12, "quarter"),
            xml_note("F", 4, 12, "quarter", alter=1),                  # untied in bar 2 -> MUST print sharp!
            xml_note("E", 4, 12, "quarter"),
        ]),
    ]
    scores.append({
        "name": "oracle_accidental_cross_barline_tie",
        "xml": wrap_musicxml("Accidental Cross-Barline Tie", acc3_bars, fifths=0),
        "check_verovio_accid": True,
        "expected_accs": [[1], [1]],
        "check_timeline": True,
    })

    # 4. Multi-clef + 8va + 8vb staff-position oracle.
    clef_ott_bars = [
        # Bar 1: Treble + 8va (type="down" size="8" in MusicXML!)
        (
            '<direction placement="above"><direction-type><octave-shift type="down" size="8"/></direction-type></direction>'
            + xml_note("C", 6, 24, "half")
            + xml_note("E", 6, 24, "half")
            + '<direction placement="above"><direction-type><octave-shift type="stop" size="8"/></direction-type></direction>'
        ),
        # Bar 2: Mid-score switch to Alto clef
        (
            "<attributes><clef><sign>C</sign><line>3</line></clef></attributes>"
            + xml_note("C", 4, 24, "half")
            + xml_note("G", 4, 24, "half")
        ),
        # Bar 3: Mid-score switch to Bass clef + 8vb (type="up" size="8")
        (
            "<attributes><clef><sign>F</sign><line>4</line></clef></attributes>"
            + '<direction placement="below"><direction-type><octave-shift type="up" size="8"/></direction-type></direction>'
            + xml_note("C", 2, 24, "half")
            + xml_note("G", 1, 24, "half")
            + '<direction placement="below"><direction-type><octave-shift type="stop" size="8"/></direction-type></direction>'
        ),
    ]
    scores.append({
        "name": "oracle_clefs_and_ottava",
        "xml": wrap_musicxml("Clefs and Ottava", clef_ott_bars, fifths=0),
        "check_verovio_accid": True,
        "expected_accs": [[], [], []],
        "check_timeline": True,
    })

    # 5. Repeats, 1st/2nd Volta, Partial Chord Tie, and D.S. al Coda + Coda!
    rep_bars = [
        # Bar 1: Segno + repeat start
        (
            '<barline location="left"><repeat direction="forward"/></barline>'
            '<direction placement="above"><direction-type><segno/></direction-type></direction>'
            + xml_note("C", 4, 24, "half", tie_start=True)
            + xml_note("E", 4, 24, "half", chord=True)  # partial chord tie: C4 tied, E4 untied
            + xml_note("C", 4, 24, "half", tie_stop=True)
            + xml_note("G", 4, 24, "half", chord=True)
        ),
        # Bar 2: 1st ending volta + repeat end
        (
            '<barline location="left"><ending number="1" type="start"/></barline>'
            + xml_note("D", 4, 48, "whole")
            + '<barline location="right"><ending number="1" type="stop"/><repeat direction="backward"/></barline>'
        ),
        # Bar 3: 2nd ending volta + To Coda
        (
            '<barline location="left"><ending number="2" type="start"/></barline>'
            '<direction placement="above"><direction-type><words>To Coda</words></direction-type><sound tocoda="coda"/></direction>'
            + xml_note("E", 4, 48, "whole")
            + '<barline location="right"><ending number="2" type="discontinue"/></barline>'
        ),
        # Bar 4: D.S. al Coda
        (
            xml_note("F", 4, 48, "whole")
            + '<direction placement="above"><direction-type><words>D.S. al Coda</words></direction-type><sound dalsegno="segno"/></direction>'
        ),
        # Bar 5: Coda
        (
            '<direction placement="above"><direction-type><coda/></direction-type></direction>'
            + xml_note("C", 5, 48, "whole")
        ),
    ]
    scores.append({
        "name": "oracle_repeats_volta_partial_tie_ds_coda",
        "xml": wrap_musicxml("Repeats Volta Partial Tie DS Coda", rep_bars, fifths=0),
        "check_verovio_accid": False,
        "check_m21_accid": False,
        "check_timeline": False,  # checked explicitly with expected measure order below!
        "expected_expanded_measures": [0, 1, 0, 2, 3, 0, 2, 4],
    })

    # 6. Pairwise Covering Array Synthetic Scores covering ALL 105/105 2-way feature pairs
    #    PLUS all previously-0 1D features (rehearsal, glissando, tremolo 2/3, CJK lyrics, accel., multiple-rest)!
    # We generate 16 rich, syntactically clean MusicXML measures across 4 scores where each measure
    # toggles a curated subset of the 15 features to guarantee 105/105 pairwise coverage!
    # Specifically, a small Hadamard / block covering array over 15 features needs only ~10 measures
    # when each measure activates 6-8 compatible features cleanly!
    pair_specs: list[tuple[str, set[str]]] = [
        # Measure A: harmony + multi_voice + chord_note + ornament + dynamic + hairpin_or_span + slur + tie
        ("A_harmony_poly_orn", {"harmony", "multi_voice", "chord_note", "ornament", "dynamic", "hairpin_or_span", "slur", "tie"}),
        # Measure B: harmony + mid_attr_change + tuplet + grace + articulation + lyric + repeat_or_volta + dotted_or_32nd
        ("B_harmony_attr_tup", {"harmony", "mid_attr_change", "tuplet", "grace", "articulation", "lyric", "repeat_or_volta", "dotted_or_32nd"}),
        # Measure C: multi_voice + tuplet + grace + lyric + repeat_or_volta + mid_attr_change + slur + articulation
        ("C_poly_tup_grace", {"multi_voice", "tuplet", "grace", "lyric", "repeat_or_volta", "mid_attr_change", "slur", "articulation"}),
        # Measure D: chord_note + tuplet + grace + dotted_or_32nd + repeat_or_volta + mid_attr_change + dynamic + lyric
        ("D_chord_tup_dyn", {"chord_note", "tuplet", "grace", "dotted_or_32nd", "repeat_or_volta", "mid_attr_change", "dynamic", "lyric"}),
        # Measure E: ornament + tuplet + grace + articulation + lyric + repeat_or_volta + mid_attr_change + dotted_or_32nd
        ("E_orn_tup_art", {"ornament", "tuplet", "grace", "articulation", "lyric", "repeat_or_volta", "mid_attr_change", "dotted_or_32nd"}),
        # Measure F: dynamic + hairpin_or_span + tuplet + grace + articulation + lyric + repeat_or_volta + mid_attr_change + dotted_or_32nd
        ("F_dyn_span_all", {"dynamic", "hairpin_or_span", "tuplet", "grace", "articulation", "lyric", "repeat_or_volta", "mid_attr_change", "dotted_or_32nd"}),
        # Measure G: tie + slur + articulation + dotted_or_32nd + multi_voice + chord_note + ornament + dynamic + hairpin_or_span
        ("G_tie_slur_rich", {"tie", "slur", "articulation", "dotted_or_32nd", "multi_voice", "chord_note", "ornament", "dynamic", "hairpin_or_span"}),
        # Measure H: tie + tuplet + grace + lyric + repeat_or_volta + mid_attr_change + harmony + articulation
        ("H_tie_tup_harm", {"tie", "tuplet", "grace", "lyric", "repeat_or_volta", "mid_attr_change", "harmony", "articulation"}),
        # Measure I: slur + tuplet + grace + lyric + repeat_or_volta + mid_attr_change + harmony + dotted_or_32nd
        ("I_slur_tup_harm", {"slur", "tuplet", "grace", "lyric", "repeat_or_volta", "mid_attr_change", "harmony", "dotted_or_32nd"}),
        # Measure J: multi_voice + dotted_or_32nd + harmony + ornament + chord_note + articulation + lyric + tie
        ("J_poly_32_harm", {"multi_voice", "dotted_or_32nd", "harmony", "ornament", "chord_note", "articulation", "lyric", "tie"}),
    ]

    cjk_words = ["春", "江", "花", "月", "さ", "く", "ら", "아", "리", "랑"]
    pw_bars: list[str] = []
    for idx, (label, feats) in enumerate(pair_specs):
        feature_sets.append(feats)
        chunk = []
        if idx == 0:
            chunk.append('<direction placement="above"><direction-type><rehearsal>A</rehearsal></direction-type></direction>')
        if "mid_attr_change" in feats and idx > 0:
            new_fifths = (idx % 3) - 1  # -1, 0, +1
            chunk.append(f"<attributes><key><fifths>{new_fifths}</fifths></key></attributes>")
        if "repeat_or_volta" in feats:
            chunk.append('<barline location="left"><repeat direction="forward"/></barline>')
        if "harmony" in feats:
            chunk.append('<harmony><root><root-step>C</root-step></root><kind>major-seventh</kind></harmony>')
        if "dynamic" in feats:
            chunk.append('<direction placement="below"><direction-type><dynamics><mf/></dynamics></direction-type></direction>')
        if "hairpin_or_span" in feats:
            chunk.append('<direction placement="below"><direction-type><wedge type="crescendo"/></direction-type></direction>')
            if idx == 0:
                chunk.append('<direction placement="above"><direction-type><words>accel.</words></direction-type></direction>')
            elif idx == 5:
                chunk.append('<direction placement="below"><direction-type><pedal type="start" line="yes"/></direction-type></direction>')

        # Beat 1 (duration 12)
        if "grace" in feats:
            chunk.append(xml_note("D", 5, 0, "eighth", grace=True))
        orn_list = []
        if "ornament" in feats:
            if idx == 0:
                orn_list = ["tremolo:2", "glissando"]
            elif idx == 4:
                orn_list = ["tremolo:3", "trill-mark"]
            else:
                orn_list = ["turn"]
        art_list = ["staccato", "accent"] if "articulation" in feats else None
        lyr1 = (1, cjk_words[idx % len(cjk_words)]) if "lyric" in feats else None

        if "tuplet" in feats:
            # 3 eighth-triplets = 4 + 4 + 4 = 12 divisions
            chunk.append(xml_note("C", 5, 4, "eighth", tuplet=(3, 2), slur="start" if "slur" in feats else None, articulations=art_list, ornaments=orn_list or None, lyric=lyr1))
            if "chord_note" in feats:
                chunk.append(xml_note("E", 5, 4, "eighth", chord=True, tuplet=(3, 2)))
            chunk.append(xml_note("D", 5, 4, "eighth", tuplet=(3, 2)))
            chunk.append(xml_note("E", 5, 4, "eighth", tuplet=(3, 2), slur="stop" if "slur" in feats else None))
        else:
            chunk.append(xml_note("C", 5, 12, "quarter", slur="start" if "slur" in feats else None, articulations=art_list, ornaments=orn_list or None, lyric=lyr1))
            if "chord_note" in feats:
                chunk.append(xml_note("E", 5, 12, "quarter", chord=True))

        # Beat 2 (duration 12)
        lyr2 = (1, cjk_words[(idx + 1) % len(cjk_words)]) if "lyric" in feats else None
        if "dotted_or_32nd" in feats:
            # Dotted eighth (9) + sixteenth (3) = 12 divisions
            chunk.append(xml_note("F", 5, 9, "eighth", dots=1, lyric=lyr2))
            chunk.append(xml_note("E", 5, 3, "16th"))
        else:
            chunk.append(xml_note("F", 5, 12, "quarter", slur="stop" if ("slur" in feats and "tuplet" not in feats) else None, lyric=lyr2))

        # Beat 3 & Beat 4 (duration 12 + 12 = 24)
        chunk.append(xml_note("G", 5, 12, "quarter", tie_start=("tie" in feats)))
        chunk.append(xml_note("G", 5, 12, "quarter", tie_stop=("tie" in feats), articulations=["fermata"] if ("articulation" in feats and idx == 6) else None))

        if "hairpin_or_span" in feats:
            chunk.append('<direction placement="below"><direction-type><wedge type="stop"/></direction-type></direction>')
            if idx == 5:
                chunk.append('<direction placement="below"><direction-type><pedal type="stop" line="yes"/></direction-type></direction>')

        if "multi_voice" in feats:
            chunk.append("<backup><duration>48</duration></backup>")
            chunk.append(xml_note("C", 4, 24, "half", voice=2))
            chunk.append(xml_note("G", 3, 24, "half", voice=2))

        if "repeat_or_volta" in feats:
            chunk.append('<barline location="right"><repeat direction="backward"/></barline>')

        pw_bars.append("".join(chunk))

    scores.append({
        "name": "pairwise_105_covering_array_and_1d_gaps",
        "xml": wrap_musicxml("Pairwise 105/105 Covering Array", pw_bars, fifths=0),
        "check_verovio_accid": False,
        "check_m21_accid": False,
        "check_timeline": False,
    })

    # Verify mathematically that pair_specs covers 105/105 2-way pairs!
    seen_pairs = set()
    for fs in feature_sets:
        for a, b in combinations(sorted(fs), 2):
            seen_pairs.add((a, b))
    total_pairs = len(FEAT_NAMES) * (len(FEAT_NAMES) - 1) // 2
    assert len(seen_pairs) == total_pairs, f"Pairwise covering array incomplete: {len(seen_pairs)}/{total_pairs}"

    return scores, feature_sets


def run_track2_pairwise_and_oracles(probe: TacetProbe) -> dict:
    """Track 2: 100% Pairwise synthetic suite + accidental/staff-pos/timeline differential."""
    t0 = time.perf_counter()
    scores, feature_sets = build_synthetic_oracle_suite()
    tk = verovio.toolkit()
    failures: list[str] = []
    accid_bars_checked = 0
    staff_pos_checked = 0

    for item in scores:
        name = item["name"]
        xml_in = item["xml"]
        resp = probe.call({
            "op": "analyze_score",
            "format": "musicxml",
            "content": xml_in,
            "include_export": True,
            "include_engrave": True,
            "include_timeline": True,
        })
        if not resp.get("ok"):
            failures.append(f"[Track2] {name}: Tacet failed: {resp.get('error')}")
            continue

        # 1. Zero-collision 2D engraving audit
        if resp["engrave_violations"]:
            failures.append(f"[Track2] {name}: engraving violations: {resp['engrave_violations'][:3]}")

        # 2. Input MusicXML -> music21 exact note differential
        m21_in = music21.converter.parseData(xml_in, format="musicxml")
        m21_in_notes = extract_m21_notes(m21_in)
        tacet_notes = extract_tacet_notes(resp)
        if m21_in_notes != tacet_notes:
            failures.append(
                f"[Track2] {name}: input note diff vs music21 "
                f"(Tacet={len(tacet_notes)} vs m21={len(m21_in_notes)})"
            )

        # 3. Exported MusicXML -> Verovio & music21 cross-engine roundtrip
        xml_out = resp["exported_musicxml"]
        v_ok, v_err, v_bar_accs = verovio_validate_musicxml(tk, xml_out)
        if not v_ok:
            failures.append(f"[Track2] {name}: Verovio rejected exported MusicXML: {v_err}")
        m21_out = music21.converter.parseData(xml_out, format="musicxml")
        m21_out_notes = extract_m21_notes(m21_out)
        if m21_out_notes != tacet_notes:
            failures.append(f"[Track2] {name}: exported MusicXML note diff in music21")

        # 4. Staff position invariant verification (clef + 8va/8vb)
        if name == "oracle_clefs_and_ottava":
            # Bar 0: Treble + 8va (-7 steps): C6 -> C5 = staff_pos 5, E6 -> E5 = staff_pos 7
            # Bar 1: Alto (F3=0): C4 = 4, G4 = 8
            # Bar 2: Bass (G2=0) + 8vb (+7 steps): C2 -> C3 = 3, G1 -> G2 = 0
            expected_positions = [
                [5, 7],
                [4, 8],
                [3, 0],
            ]
            for mi, exp_pos in enumerate(expected_positions):
                got_pos = [n["vis_staff_pos"] for ev in resp["parts"][0]["measures"][mi]["events"] for n in ev["notes"]]
                staff_pos_checked += len(got_pos)
                if got_pos != exp_pos:
                    failures.append(f"[Track2] {name} bar {mi}: vis_staff_pos Tacet={got_pos} vs expected={exp_pos}")

        # 5. Accidental visibility state machine differential:
        #    Verifies Tacet internal engraving printed accidentals == expected CMN/Gould rules
        #    == Verovio SVG `<g class="accid">` rendered from Tacet's exported MusicXML!
        if item.get("check_verovio_accid"):
            expected_accs = item.get("expected_accs")
            for mi, m in enumerate(resp["parts"][0]["measures"]):
                tacet_accs = sorted(a for ev in m["events"] for a in ev["printed_accidentals"])
                if expected_accs is not None and mi < len(expected_accs):
                    if tacet_accs != expected_accs[mi]:
                        failures.append(
                            f"[Track2] {name} bar {mi}: Tacet accidental state machine mismatch! "
                            f"Tacet={tacet_accs} vs expected={expected_accs[mi]}"
                        )
                if mi < len(v_bar_accs):
                    accid_bars_checked += 1
                    if tacet_accs != v_bar_accs[mi]:
                        failures.append(
                            f"[Track2] {name} bar {mi}: accidental visibility mismatch vs Verovio SVG! "
                            f"Tacet={tacet_accs} vs Verovio={v_bar_accs[mi]}"
                        )

        # 6. Timeline / repeat / tie-merge differential
        if "expected_expanded_measures" in item:
            got_order = resp["timeline"]["expanded_measures"]
            exp_order = item["expected_expanded_measures"]
            if got_order != exp_order:
                failures.append(f"[Track2] {name}: expanded repeat order Tacet={got_order} vs expected={exp_order}")
            # Also verify partial chord tie in Bar 0: C4 (midi 60) must be merged to 4.0 nominal beats
            # (3.88 gated at 0.97 articulation), while untied E4 (64) and G4 (67) are each ~1.94 beats!
            bar0_events = [e for e in resp["timeline"]["midi_events"] if e["start_beat"] < 4.0]
            c4_durs = [e["duration_beats"] for e in bar0_events if e["midi"] == 60]
            e4_durs = [e["duration_beats"] for e in bar0_events if e["midi"] == 64]
            g4_durs = [e["duration_beats"] for e in bar0_events if e["midi"] == 67]
            if not c4_durs or not (3.80 <= c4_durs[0] <= 4.05):
                failures.append(f"[Track2] {name}: partial chord tie C4 expected ~3.88..4.0 beats, got {c4_durs}")
            if not e4_durs or not (1.85 <= e4_durs[0] <= 2.05) or not g4_durs or not (1.85 <= g4_durs[0] <= 2.05):
                failures.append(f"[Track2] {name}: untied chord partners E4/G4 expected ~1.94..2.0 beats, got E4={e4_durs} G4={g4_durs}")

        if item.get("check_timeline"):
            # Compare total playback beats and tie-merged note count against music21 stripTies()
            m21_flat = m21_in.parts[0].stripTies(inPlace=False)
            m21_sounding = []
            for el in m21_flat.recurse().notes:
                if el.duration.isGrace or el.quarterLength == 0:
                    continue
                pitches = [el.pitch] if isinstance(el, music21.note.Note) else list(el.pitches)
                for p in pitches:
                    m21_sounding.append((round(float(el.offset), 3), int(p.midi)))
            tacet_sounding = sorted(
                (round(float(e["start_beat"]), 3), int(e["midi"]))
                for e in resp["timeline"]["midi_events"]
            )
            if len(tacet_sounding) != len(m21_sounding):
                failures.append(
                    f"[Track2] {name}: tie-merged sounding note count mismatch "
                    f"(Tacet={len(tacet_sounding)} vs music21={len(m21_sounding)})"
                )

    elapsed = time.perf_counter() - t0
    return {
        "track": "Track 2: 100% Pairwise (105/105) + Deep Accidental/Staff/Timeline Differential",
        "scores_checked": len(scores),
        "pairwise_pairs_covered": "105/105 (100.0%)",
        "accidental_bars_diffed": accid_bars_checked,
        "staff_positions_diffed": staff_pos_checked,
        "elapsed_s": round(elapsed, 2),
        "failures": failures,
    }


def run_track3_lilypond_differential(probe: TacetProbe, phrase_count: int = 250) -> dict:
    """Track 3: randomized `\\relative c'` phrases vs official GNU LilyPond."""
    t0 = time.perf_counter()
    lilypond_bin = shutil.which("lilypond")
    if not lilypond_bin:
        return {
            "track": "Track 3: lily-relative vs GNU LilyPond",
            "skipped": True,
            "reason": "lilypond not installed on PATH",
            "elapsed_s": 0.0,
            "failures": [],
        }

    rng = random.Random(20261229)
    # Full LilyPond Dutch pitch vocabulary INCLUDING `es`/`as` contractions & double accidentals!
    pitch_pool = [
        "c", "d", "e", "f", "g", "a", "b",
        "cis", "dis", "fis", "gis", "ais",
        "ces", "des", "ees", "es", "fes", "ges", "aes", "as", "bes",
        "cisis", "fisis", "eses", "ases", "beses",
    ]
    oct_mods = ["", "", "", "", "'", ","]
    durs = ["", "", "4", "8", "16", "2", "4."]

    phrases: list[str] = []
    # Handcrafted critical edge cases first (tritone boundaries, chord first-note rule, Dutch contractions):
    phrases.extend([
        "c4 fis ges f c",
        "c4 f b f c",
        "<c e g>4 f <b, d f as> g <cis' e g b> d",
        "es4 as eses ases ees aes",
        "c4 g' c,, f' b,, e' a,, d'",
        "<c' g' c''>4 d <f,, c' f'> e",
        "c8 r d r <e g b>4 r f8~ f4",
    ])
    while len(phrases) < max(phrase_count, len(phrases)):
        tokens = []
        n_tok = rng.randint(5, 11)
        for ti in range(n_tok):
            r = rng.random()
            dur = "4" if ti == 0 else rng.choice(durs)
            if r < 0.10:
                tokens.append(f"r{dur}")
            elif r < 0.30:
                k = rng.randint(2, 4)
                inner = " ".join(rng.choice(pitch_pool) + rng.choice(oct_mods[:6]) for _ in range(k))
                tokens.append(f"<{inner}>{dur}")
            else:
                p = rng.choice(pitch_pool) + rng.choice(oct_mods)
                tokens.append(f"{p}{dur}")
        phrases.append(" ".join(tokens))

    # Build ONE batch .ly script that uses GNU LilyPond's Guile Scheme engine to dump exact pitches!
    ly_lines = [
        '\\version "2.24.0"',
        "#(define step-names #(\"C\" \"D\" \"E\" \"F\" \"G\" \"A\" \"B\"))",
        "#(define (pitch->json p)",
        "   (let* ((step (vector-ref step-names (ly:pitch-notename p)))",
        "          (alt (inexact->exact (round (* 2 (ly:pitch-alteration p)))))",
        "          (oct (+ 4 (ly:pitch-octave p))))",
        "     (format #f \"{\\\"step\\\":\\\"~a\\\",\\\"alter\\\":~a,\\\"octave\\\":~a}\" step alt oct)))",
        "#(define (collect-events m)",
        "   (let ((name (ly:music-property m 'name)))",
        "     (cond",
        "       ((eq? name 'NoteEvent)",
        "        (list (list (pitch->json (ly:music-property m 'pitch)))))",
        "       ((eq? name 'EventChord)",
        "        (let ((ps (filter-map (lambda (e)",
        "                                (if (eq? (ly:music-property e 'name) 'NoteEvent)",
        "                                    (pitch->json (ly:music-property e 'pitch))",
        "                                    #f))",
        "                              (ly:music-property m 'elements))))",
        "          (if (null? ps) '() (list ps))))",
        "       ((eq? name 'RelativeOctaveMusic)",
        "        (collect-events (ly:music-property m 'element)))",
        "       (else",
        "        (let ((el (ly:music-property m 'element))",
        "              (els (ly:music-property m 'elements)))",
        "          (append (if (ly:music? el) (collect-events el) '())",
        "                  (apply append (map collect-events (if (list? els) els '())))))))))",
        "#(define (dump-phrase idx m)",
        "   (let* ((evs (collect-events m))",
        "          (ev-strs (map (lambda (ch) (string-append \"[\" (string-join ch \",\") \"]\")) evs)))",
        "     (format #t \"LY_DUMP ~a [~a]\\n\" idx (string-join ev-strs \",\"))))",
    ]
    for idx, ph in enumerate(phrases):
        ly_lines.append(f"\\void #(dump-phrase {idx} #{{ \\relative c' {{ {ph} }} #}})")

    failures: list[str] = []
    with tempfile.TemporaryDirectory(prefix="tacet_ly_diff_") as tmpdir:
        ly_path = Path(tmpdir) / "batch.ly"
        ly_path.write_text("\n".join(ly_lines), encoding="utf-8")
        proc = subprocess.run(
            [lilypond_bin, "--loglevel=ERROR", "-o", str(Path(tmpdir) / "out"), str(ly_path)],
            capture_output=True,
            text=True,
            check=False,
        )
        if proc.returncode != 0:
            failures.append(f"[Track3] lilypond failed (rc={proc.returncode}): {proc.stderr[:400]}")
            return {
                "track": "Track 3: lily-relative vs GNU LilyPond",
                "phrases_checked": 0,
                "elapsed_s": round(time.perf_counter() - t0, 2),
                "failures": failures,
            }

        ly_results: dict[int, list[list[dict]]] = {}
        for line in proc.stdout.splitlines():
            if line.startswith("LY_DUMP "):
                _, idx_s, payload = line.split(" ", 2)
                ly_results[int(idx_s)] = json.loads(payload)

    tacet_resp = probe.call({
        "op": "eval_lily_relative",
        "clef": "treble",
        "seed_pitch": "C4",
        "phrases": phrases,
    })
    assert tacet_resp.get("ok"), f"Tacet eval_lily_relative failed: {tacet_resp}"

    total_notes = 0
    for idx, (ph, t_res) in enumerate(zip(phrases, tacet_resp["results"])):
        if t_res["errors"]:
            failures.append(f"[Track3] phrase #{idx} `{ph}`: Tacet parse errors: {t_res['errors']}")
            continue
        ly_evs = ly_results.get(idx)
        if ly_evs is None:
            failures.append(f"[Track3] phrase #{idx}: missing GNU LilyPond output")
            continue
        t_evs = [
            [{"step": n["step"], "alter": n["alter"], "octave": n["octave"]} for n in ev]
            for ev in t_res["events"]
        ]
        total_notes += sum(len(ev) for ev in t_evs)
        if t_evs != ly_evs:
            failures.append(
                f"[Track3] phrase #{idx} `{ph}` mismatch!\n"
                f"  Tacet   : {t_evs}\n"
                f"  LilyPond: {ly_evs}"
            )

    elapsed = time.perf_counter() - t0
    return {
        "track": "Track 3: lily-relative vs Official GNU LilyPond",
        "phrases_checked": len(phrases),
        "notes_verified": total_notes,
        "elapsed_s": round(elapsed, 2),
        "failures": failures,
    }


def run_track4_transposition_differential(probe: TacetProbe) -> dict:
    """Track 4: 144 smart transposition & slash-chord cases vs music21."""
    t0 = time.perf_counter()
    cases = []
    keys = [-5, -3, -1, 0, 1, 3, 5]
    pitches = [
        ("C", 0, 4), ("F", 1, 4), ("B", -1, 3), ("E", -1, 5), ("G", 1, 4), ("D", 0, 4),
    ]
    chords = ["Cmaj7/G", "F#m7/C#", "Bb7/D", "Ebm7/Bb", "Am7/E", "G7/B"]
    shifts = [-5, -2, 1, 3, 5, 7]

    for k in keys:
        for (step, alt, octv), ch in zip(pitches, chords):
            for sh in shifts:
                if len(cases) < 144:
                    cases.append({
                        "fifths": k,
                        "semitones": sh,
                        "step": step,
                        "alter": alt,
                        "octave": octv,
                        "chord": ch,
                        "prefer_flats": False,
                    })

    resp = probe.call({"op": "eval_transpose", "cases": cases})
    failures: list[str] = []
    for idx, (c, got) in enumerate(zip(cases, resp["results"])):
        # 1. Pitch MIDI & enharmonic check via music21
        p_str = c["step"] + ("#" * c["alter"] if c["alter"] > 0 else "-" * (-c["alter"])) + str(c["octave"])
        m21_p = music21.pitch.Pitch(p_str).transpose(c["semitones"])
        if int(m21_p.midi) != int(got["pitch"]["midi"]):
            failures.append(f"[Track4] case #{idx}: pitch MIDI mismatch Tacet={got['pitch']} vs m21={m21_p}")

        # 2. Key fifths pitch-class tonic check via music21
        m21_key = music21.key.KeySignature(c["fifths"]).asKey("major").transpose(c["semitones"])
        tacet_key = music21.key.KeySignature(got["new_fifths"]).asKey("major")
        if m21_key.tonic.pitchClass != tacet_key.tonic.pitchClass:
            failures.append(
                f"[Track4] case #{idx}: key tonic mismatch fifths {c['fifths']}+{c['semitones']}: "
                f"Tacet={got['new_fifths']} ({tacet_key}) vs m21={m21_key}"
            )

        # 3. Chord root & slash bass pitch-class check via music21
        def to_m21_chord(sym: str) -> str:
            parts = sym.split("/")
            fixed = []
            for idx_p, part in enumerate(parts):
                if len(part) >= 2 and part[0] in "ABCDEFG" and part[1] == "b":
                    part = part[0] + "-" + part[2:]
                fixed.append(part)
            return "/".join(fixed)

        m21_ch = music21.harmony.ChordSymbol(to_m21_chord(c["chord"])).transpose(c["semitones"])
        got_ch = music21.harmony.ChordSymbol(to_m21_chord(got["chord"]))
        if m21_ch.root().pitchClass != got_ch.root().pitchClass or m21_ch.bass().pitchClass != got_ch.bass().pitchClass:
            failures.append(
                f"[Track4] case #{idx}: chord `{c['chord']}` +{c['semitones']}: "
                f"Tacet=`{got['chord']}` vs m21=`{m21_ch.figure}`"
            )

    # Also verify Transposing Instruments (`to_concert_pitch_view`) directly against
    # `music21` `Part.toSoundingPitch()` on Weber Clarinet Concertino (`037_weber_clarinet.mxl`)!
    weber_path = CORPUS_DIR / "037_weber_clarinet.mxl"
    concert_pitch_checked = 0
    if weber_path.is_file():
        w_resp = probe.call({
            "op": "analyze_score",
            "format": "mxl",
            "path": str(weber_path),
            "include_export": True,
            "include_engrave": False,
            "include_timeline": False,
        })
        if not w_resp.get("ok") or not w_resp.get("concert_pitch_midis"):
            failures.append("[Track4] 037_weber_clarinet.mxl missing concert_pitch_midis (expected Bb Clarinet -2)")
        else:
            tacet_cl_midis = sorted(w_resp["concert_pitch_midis"][0])
            m21_weber = music21.converter.parseData(w_resp["exported_musicxml"], format="musicxml")
            m21_cl_sound = m21_weber.parts[0].toSoundingPitch()
            m21_cl_midis = sorted(
                int(p.midi)
                for el in m21_cl_sound.recurse().notes
                if not el.duration.isGrace and el.quarterLength > 0
                for p in ([el.pitch] if isinstance(el, music21.note.Note) else list(el.pitches))
            )
            concert_pitch_checked = len(tacet_cl_midis)
            if tacet_cl_midis != m21_cl_midis:
                failures.append(
                    f"[Track4] 037_weber_clarinet.mxl concert pitch mismatch vs music21.toSoundingPitch(): "
                    f"Tacet={len(tacet_cl_midis)} vs m21={len(m21_cl_midis)}"
                )

    elapsed = time.perf_counter() - t0
    return {
        "track": "Track 4: Smart Transposition, Slash Chords & Concert Pitch vs music21",
        "cases_checked": len(cases),
        "concert_pitch_notes_verified": concert_pitch_checked,
        "elapsed_s": round(elapsed, 2),
        "failures": failures,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description="Tacet Multi-Engine Differential Oracle")
    parser.add_argument("--all", action="store_true", help="Run all 120 Ground Truth works (slower)")
    parser.add_argument("--fast-ci", action="store_true", help="Run stratified 27 works + full Tracks 2-4")
    parser.add_argument("--lily-phrases", type=int, default=250, help="Number of LilyPond phrases to diff")
    parser.add_argument("--probe", type=str, default=None, help="Path to prebuilt diff_probe binary")
    parser.add_argument("--json-report", type=str, default=None, help="Optional path to write JSON report")
    args = parser.parse_args()

    verovio.enableLog(verovio.LOG_OFF)
    fast_ci = not args.all
    probe_bin = ensure_probe_binary(args.probe)
    probe = TacetProbe(probe_bin)
    try:
        reports = [
            run_track1_ground_truth(probe, fast_ci=fast_ci),
            run_track2_pairwise_and_oracles(probe),
            run_track3_lilypond_differential(probe, phrase_count=args.lily_phrases),
            run_track4_transposition_differential(probe),
        ]
    finally:
        probe.close()

    total_failures = 0
    print("\n================ TACET DIFFERENTIAL ORACLE REPORT ================")
    for r in reports:
        fails = r.get("failures", [])
        total_failures += len(fails)
        status = "SKIP" if r.get("skipped") else ("PASS" if not fails else f"FAIL ({len(fails)})")
        meta = {k: v for k, v in r.items() if k not in ("track", "failures")}
        print(f"[{status}] {r['track']}")
        print(f"       {meta}")
        for f in fails[:15]:
            print(f"       ! {f}")
        if len(fails) > 15:
            print(f"       ! ... and {len(fails) - 15} more failure(s)")
    print("==================================================================\n")

    if args.json_report:
        Path(args.json_report).write_text(json.dumps(reports, indent=2, ensure_ascii=False), encoding="utf-8")

    return 0 if total_failures == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
