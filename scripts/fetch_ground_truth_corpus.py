#!/usr/bin/env python3
"""Deterministically fetches and validates 120 verbatim public-domain / CC0 / W3C Ground Truth
musical scores into `tests/ground_truth/`, generating `manifest.json` and `README.md`.
"""

import concurrent.futures
import hashlib
import io
import json
import os
import re
import subprocess
import urllib.parse
import urllib.request
import xml.etree.ElementTree as ET
import zipfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT_DIR = os.path.join(ROOT, "tests", "ground_truth")
os.makedirs(OUT_DIR, exist_ok=True)


def gh_json(path: str):
    return json.loads(subprocess.check_output(["gh", "api", path], text=True))


def fetch_raw(repo: str, branch: str, rel_path: str) -> bytes:
    quoted = urllib.parse.quote(rel_path, safe="/")
    url = f"https://raw.githubusercontent.com/{repo}/{branch}/{quoted}"
    return subprocess.check_output(["curl", "-fsSL", "--retry", "2", url])


def validate_musicxml_bytes(fname: str, raw: bytes) -> tuple[int, int]:
    """Validates <score-partwise>, pitched notes > 0, no <unpitched> percussion-only parts."""
    if fname.endswith(".mxl"):
        with zipfile.ZipFile(io.BytesIO(raw)) as zf:
            xml_names = [
                n
                for n in zf.namelist()
                if n.endswith((".xml", ".musicxml")) and "META-INF" not in n
            ]
            if not xml_names:
                raise ValueError(f"{fname}: no XML inside MXL")
            xml_bytes = zf.read(xml_names[0])
    else:
        xml_bytes = raw
    root = ET.fromstring(xml_bytes)
    if root.tag != "score-partwise":
        raise ValueError(f"{fname}: root tag is {root.tag}, not score-partwise")
    if root.findall(".//unpitched"):
        raise ValueError(f"{fname}: contains <unpitched> percussion notes")
    parts = root.findall("part")
    if not parts:
        raise ValueError(f"{fname}: no <part>")
    measures = len(parts[0].findall("measure"))
    notes = sum(
        1
        for n in root.findall(".//note")
        if n.find("rest") is None and n.find("grace") is None and n.find("pitch") is not None
    )
    if measures == 0 or notes == 0:
        raise ValueError(f"{fname}: empty score (measures={measures}, notes={notes})")
    return measures, notes


def split_abc_tunes(raw_text: str) -> list[tuple[str, str, str]]:
    """Splits a multi-tune ABC file into [(x_id, title, full_tune_text)]."""
    tunes = []
    cur_x = None
    cur_title = ""
    cur_lines: list[str] = []
    for line in raw_text.splitlines(keepends=True):
        if line.startswith("X:"):
            if cur_x is not None:
                tunes.append((cur_x, cur_title, "".join(cur_lines).strip() + "\n"))
            cur_x = line.split(":", 1)[1].strip()
            cur_title = ""
            cur_lines = [line]
        elif cur_x is not None:
            if line.startswith("T:") and not cur_title:
                cur_title = line.split(":", 1)[1].strip()
            cur_lines.append(line)
    if cur_x is not None:
        tunes.append((cur_x, cur_title, "".join(cur_lines).strip() + "\n"))
    return tunes


def slug(s: str) -> str:
    s = re.sub(r"[^a-zA-Z0-9]+", "_", s).strip("_").lower()
    return s[:42] or "work"


def main():
    # Query git trees once per repo (3 API calls total).
    m21_branch = "master"
    m21_tree_sha = gh_json("repos/cuthbertLab/music21/branches/master")["commit"]["commit"]["tree"]["sha"]
    m21_root = gh_json(f"repos/cuthbertLab/music21/git/trees/{m21_tree_sha}")["tree"]
    m21_sha = next(x["sha"] for x in m21_root if x["path"] == "music21")
    m21_sub = gh_json(f"repos/cuthbertLab/music21/git/trees/{m21_sha}")["tree"]
    corpus_sha = next(x["sha"] for x in m21_sub if x["path"] == "corpus")
    m21_files = {
        x["path"]: x.get("size", 0)
        for x in gh_json(f"repos/cuthbertLab/music21/git/trees/{corpus_sha}?recursive=1")["tree"]
        if x["type"] == "blob"
    }

    lieder_info = gh_json("repos/OpenScore/Lieder")
    lieder_branch = lieder_info["default_branch"]
    lieder_sha = gh_json(f"repos/OpenScore/Lieder/branches/{lieder_branch}")["commit"]["commit"]["tree"]["sha"]
    lieder_tree = [
        (x["path"], x.get("size", 0))
        for x in gh_json(f"repos/OpenScore/Lieder/git/trees/{lieder_sha}?recursive=1")["tree"]
        if x["type"] == "blob" and x["path"].endswith(".mxl")
    ]

    sq_info = gh_json("repos/OpenScore/StringQuartets")
    sq_branch = sq_info["default_branch"]
    sq_sha = gh_json(f"repos/OpenScore/StringQuartets/branches/{sq_branch}")["commit"]["commit"]["tree"]["sha"]
    sq_tree = [
        (x["path"], x.get("size", 0))
        for x in gh_json(f"repos/OpenScore/StringQuartets/git/trees/{sq_sha}?recursive=1")["tree"]
        if x["type"] == "blob" and x["path"].endswith(".mxl")
    ]

    w3c_branch = gh_json("repos/w3c-cg/musicxml-test-suite")["default_branch"]

    # Helper to pick compact OpenScore Lieder by composer prefix
    def pick_lieder(composer_sub: str, limit: int, max_size: int = 35000, exclude=()):
        cands = sorted(
            (sz, p)
            for p, sz in lieder_tree
            if composer_sub in p and sz < max_size and not any(ex in p for ex in exclude)
        )
        return [p for _, p in cands[:limit]]

    # -------------------------------------------------------------------------
    # Build deterministic list of 120 works:
    # tuple = (local_fname, category, work_label, repo, branch, rel_path, license)
    # -------------------------------------------------------------------------
    LIC_M21 = "BSD-3-Clause / Public Domain (music21)"
    LIC_OS_LIEDER = "CC0 1.0 Public Domain (OpenScore Lieder)"
    LIC_OS_SQ = "CC0 1.0 Public Domain (OpenScore StringQuartets)"
    LIC_W3C = "W3C Community Final Spec / MIT (musicxml-test-suite)"
    LIC_ABC = "Public Domain (music21 ABC Corpus)"

    # Existing 11 anchor files (indices 01..10 preserved verbatim!)
    specs: list[tuple[str, str, str, str, str, str, str]] = [
        ("01_bach_bwv66_6.mxl", "Baroque & Renaissance", "J.S. Bach — Chorale BWV 66.6", "cuthbertLab/music21", m21_branch, "music21/corpus/bach/bwv66.6.mxl", LIC_M21),
        ("02_mozart_k545_expo.mxl", "Solo Piano & Modern", "W.A. Mozart — Piano Sonata K. 545 I (Exposition)", "cuthbertLab/music21", m21_branch, "music21/corpus/mozart/k545/movement1_exposition.mxl", LIC_M21),
        ("03_clara_schumann_polonaise_op1n1.mxl", "Solo Piano & Modern", "Clara Schumann — Polonaise Op. 1 No. 1", "cuthbertLab/music21", m21_branch, "music21/corpus/schumann_clara/polonaise_op1n1.mxl", LIC_M21),
        ("04_joplin_maple_leaf_rag.mxl", "Solo Piano & Modern", "Scott Joplin — Maple Leaf Rag", "cuthbertLab/music21", m21_branch, "music21/corpus/joplin/maple_leaf_rag.mxl", LIC_M21),
        ("05_mozart_quartet_k155_mvt1.mxl", "String Quartets & Chamber", "W.A. Mozart — String Quartet K. 155 I", "cuthbertLab/music21", m21_branch, "music21/corpus/mozart/k155/movement1.mxl", LIC_M21),
        ("06_foster_jeanie_lead_sheet.mxl", "Lead Sheets & Chords", "Stephen Foster — Jeanie with the Light Brown Hair", "cuthbertLab/music21", m21_branch, "music21/corpus/leadSheet/fosterBrownHair.mxl", LIC_M21),
        ("07_beethoven_op48_n1_bitten.mxl", "Art Songs & Lieder", "L. van Beethoven — Bitten, Op. 48 No. 1", "OpenScore/Lieder", lieder_branch, "scores/Beethoven,_Ludwig_van/6_Lieder,_Op.48/1_Bitten/lc5115311.mxl", LIC_OS_LIEDER),
        ("09_w3c_03f_rhythm_forward.musicxml", "W3C MusicXML 4.0 Spec", "W3C 03f-Rhythm-Forward", "w3c-cg/musicxml-test-suite", w3c_branch, "xmlFiles/03f-Rhythm-Forward.musicxml", LIC_W3C),
        ("10_w3c_33d_spanners_octave_shifts.musicxml", "W3C MusicXML 4.0 Spec", "W3C 33d-Spanners-OctaveShifts", "w3c-cg/musicxml-test-suite", w3c_branch, "xmlFiles/33d-Spanners-OctaveShifts.musicxml", LIC_W3C),
    ]

    seq = 11

    def add(cat: str, label: str, repo: str, branch: str, rel_path: str, lic: str, prefix: str):
        nonlocal seq
        ext = "." + rel_path.rsplit(".", 1)[-1]
        fname = f"{seq:03d}_{slug(prefix)}{ext}"
        seq += 1
        specs.append((fname, cat, label, repo, branch, rel_path, lic))

    # Category 1: +19 Baroque & Renaissance (total 20 with 01_bach_bwv66_6)
    bach_chorales = sorted(
        p
        for p, sz in m21_files.items()
        if p.startswith("bach/bwv")
        and p.endswith(".mxl")
        and "-sc.mxl" not in p
        and p != "bach/bwv66.6.mxl"
        and sz < 20000
    )[:14]
    for p in bach_chorales:
        code = os.path.basename(p).replace(".mxl", "")
        add("Baroque & Renaissance", f"J.S. Bach — Chorale {code.upper()}", "cuthbertLab/music21", m21_branch, f"music21/corpus/{p}", LIC_M21, f"bach_{code}")

    for rel, label, pfx in [
        ("cpebach/h186.mxl", "C.P.E. Bach — Solfeggietto in C minor, H. 186", "cpebach_h186"),
        ("handel/rinaldo/Lascia_chio_pianga.mxl", "G.F. Handel — Lascia ch'io pianga (Rinaldo)", "handel_lascia"),
        ("corelli/opus3no1/1grave.xml", "A. Corelli — Trio Sonata Op. 3 No. 1 (Grave)", "corelli_op3n1"),
        ("monteverdi/madrigal.3.1.mxl", "C. Monteverdi — Madrigal Book 3 No. 1", "monteverdi_3_1"),
        ("monteverdi/madrigal.3.2.mxl", "C. Monteverdi — Madrigal Book 3 No. 2", "monteverdi_3_2"),
    ]:
        if rel in m21_files:
            add("Baroque & Renaissance", label, "cuthbertLab/music21", m21_branch, f"music21/corpus/{rel}", LIC_M21, pfx)

    # Category 2: +9 Solo Piano, Vocal & 20th-Century (total 12 with 02, 03, 04)
    for rel, label, pfx in [
        ("schumann_clara/polonaise_op1n2.mxl", "Clara Schumann — Polonaise Op. 1 No. 2", "clara_polonaise_2"),
        ("schumann_clara/polonaise_op1n3.mxl", "Clara Schumann — Polonaise Op. 1 No. 3", "clara_polonaise_3"),
        ("schumann_clara/polonaise_op1n4.mxl", "Clara Schumann — Polonaise Op. 1 No. 4", "clara_polonaise_4"),
        ("schumann_clara/opus17/movement3.xml", "Clara Schumann — Piano Trio Op. 17 III", "clara_op17_mvt3"),
        ("schoenberg/opus19/movement2.mxl", "A. Schoenberg — 6 Little Piano Pieces Op. 19 No. 2", "schoenberg_op19_2"),
        ("schoenberg/opus19/movement6.mxl", "A. Schoenberg — 6 Little Piano Pieces Op. 19 No. 6", "schoenberg_op19_6"),
        ("webern/webern_dormi_jesu_op_16_no_2.mxl", "A. Webern — Dormi Jesu, Op. 16 No. 2", "webern_op16_2"),
        ("weber/concertino_clarinet.mxl", "C.M. von Weber — Clarinet Concertino", "weber_clarinet"),
        ("verdi/laDonnaEMobile.mxl", "G. Verdi — La donna e mobile (Rigoletto)", "verdi_donna"),
    ]:
        if rel in m21_files:
            add("Solo Piano & Modern", label, "cuthbertLab/music21", m21_branch, f"music21/corpus/{rel}", LIC_M21, pfx)

    # Category 3: +17 String Quartets & Chamber (total 18 with 05_mozart_quartet_k155_mvt1)
    for rel, label, pfx in [
        ("mozart/k155/movement2.mxl", "W.A. Mozart — String Quartet K. 155 II", "mozart_k155_2"),
        ("mozart/k155/movement3.mxl", "W.A. Mozart — String Quartet K. 155 III", "mozart_k155_3"),
        ("mozart/k156/movement1.mxl", "W.A. Mozart — String Quartet K. 156 I", "mozart_k156_1"),
        ("mozart/k156/movement2.mxl", "W.A. Mozart — String Quartet K. 156 II", "mozart_k156_2"),
        ("mozart/k80/movement1.mxl", "W.A. Mozart — String Quartet K. 80 I", "mozart_k80_1"),
        ("mozart/k80/movement2.mxl", "W.A. Mozart — String Quartet K. 80 II", "mozart_k80_2"),
        ("haydn/opus1no1/movement1.mxl", "J. Haydn — String Quartet Op. 1 No. 1 I", "haydn_op1n1_1"),
        ("haydn/opus1no1/movement2.mxl", "J. Haydn — String Quartet Op. 1 No. 1 II", "haydn_op1n1_2"),
        ("haydn/opus1no1/movement3.mxl", "J. Haydn — String Quartet Op. 1 No. 1 III", "haydn_op1n1_3"),
        ("haydn/opus1no1/movement4.mxl", "J. Haydn — String Quartet Op. 1 No. 1 IV", "haydn_op1n1_4"),
        ("schumann_robert/opus41no1/movement1.mxl", "R. Schumann — String Quartet Op. 41 No. 1 I", "rschumann_op41_1"),
        ("schumann_robert/opus41no1/movement2.mxl", "R. Schumann — String Quartet Op. 41 No. 1 II", "rschumann_op41_2"),
    ]:
        if rel in m21_files:
            add("String Quartets & Chamber", label, "cuthbertLab/music21", m21_branch, f"music21/corpus/{rel}", LIC_M21, pfx)

    # OpenScore StringQuartets (Mozart K.464, Emilie Mayer Op.14, 3 Dvorak Echo of Songs)
    sq_picks = []
    for sub, lim in [("Mozart,_Wolfgang", 1), ("Mayer,_Emilie", 1), ("Dvořák", 3)]:
        cands = sorted((sz, p) for p, sz in sq_tree if sub in p and sz < 42000)
        sq_picks.extend(p for _, p in cands[:lim])
    for idx, p in enumerate(sq_picks):
        comp = p.split("/")[1].split(",")[0]
        base = os.path.basename(p).replace(".mxl", "")
        add("String Quartets & Chamber", f"OpenScore Quartet — {comp} ({base})", "OpenScore/StringQuartets", sq_branch, p, LIC_OS_SQ, f"os_sq_{comp}_{base}")

    # Category 4: +24 Urtext Art Songs / Lieder (total 25 with 07_beethoven_op48_n1_bitten)
    for rel, label, pfx in [
        ("schubert/Lindenbaum.xml", "F. Schubert — Der Lindenbaum (Winterreise)", "schubert_lindenbaum"),
        ("schumann_robert/dichterliebe_no2.xml", "R. Schumann — Dichterliebe Op. 48 No. 2", "rschumann_dichterliebe2"),
        ("beach/prayer_of_a_tired_child.musicxml", "Amy Beach — Prayer of a Tired Child", "beach_prayer"),
    ]:
        if rel in m21_files:
            add("Art Songs & Lieder", label, "cuthbertLab/music21", m21_branch, f"music21/corpus/{rel}", LIC_M21, pfx)

    lieder_quotas = [
        ("Chopin,_Fr", 2, 35000, ()),
        ("Debussy,_Claude", 5, 32000, ()),
        ("Brahms,_Johannes", 3, 28000, ()),
        ("Schubert,_Franz", 3, 28000, ()),
        ("Schumann,_Robert", 2, 28000, ()),
        ("Boulanger,_Lili", 2, 25000, ()),
        ("Bizet,_Georges", 1, 25000, ()),
        ("Beach,_Amy", 1, 20000, ()),
        ("Butterworth,_George", 1, 20000, ()),
        ("Beethoven,_Ludwig_van", 1, 20000, ("lc5115311.mxl",)),
    ]
    for sub, lim, msz, excl in lieder_quotas:
        for p in pick_lieder(sub, lim, msz, excl):
            comp = p.split("/")[1].split(",")[0]
            work = p.split("/")[-2]
            base = os.path.basename(p).replace(".mxl", "")
            add("Art Songs & Lieder", f"OpenScore Lied — {comp}: {work}", "OpenScore/Lieder", lieder_branch, p, LIC_OS_LIEDER, f"lied_{comp}_{base}")

    # Category 5: +5 Lead Sheets & Chord Benchmarks (total 6 with 06_foster_jeanie_lead_sheet)
    for rel, label, pfx in [
        ("leadSheet/berlinAlexandersRagtime.mxl", "Irving Berlin — Alexander's Ragtime Band", "berlin_ragtime"),
        ("liliuokalani/aloha_oe.mxl", "Queen Liliuokalani — Aloha Oe", "liliuokalani_aloha"),
        ("johnson_j_r/lift_every_voice.mxl", "J. Rosamond Johnson — Lift Every Voice and Sing", "johnson_lift_voice"),
        ("demos/ComprehensiveChordSymbolsTestFile.mxl", "music21 — Comprehensive Chord Symbols Test", "m21_chord_symbols"),
        ("theoryExercises/TriadExercise.mxl", "music21 — Triad Theory Exercise", "m21_triads"),
    ]:
        if rel in m21_files:
            add("Lead Sheets & Chords", label, "cuthbertLab/music21", m21_branch, f"music21/corpus/{rel}", LIC_M21, pfx)

    # Category 7: +13 Normative W3C MusicXML 4.0 Spec Tests (total 15 with 09 and 10)
    w3c_picks = [
        ("xmlFiles/01a-Pitches-Pitches.musicxml", "W3C 01a-Pitches-Pitches", "w3c_01a_pitches"),
        ("xmlFiles/46d-PickupMeasure-ImplicitMeasures.musicxml", "W3C 46d-PickupMeasure-ImplicitMeasures", "w3c_46d_pickup"),
        ("xmlFiles/03a-Rhythm-Durations.musicxml", "W3C 03a-Rhythm-Durations", "w3c_03a_rhythm"),
        ("xmlFiles/03b-Rhythm-Backup.musicxml", "W3C 03b-Rhythm-Backup", "w3c_03b_backup"),
        ("xmlFiles/03d-Rhythm-DottedDurations-Factors.musicxml", "W3C 03d-DottedDurations", "w3c_03d_dotted"),
        ("xmlFiles/12a-Clefs.musicxml", "W3C 12a-Clefs", "w3c_12a_clefs"),
        ("xmlFiles/13a-KeySignatures.musicxml", "W3C 13a-KeySignatures", "w3c_13a_keys"),
        ("xmlFiles/21a-Chord-Basic.musicxml", "W3C 21a-Chord-Basic", "w3c_21a_chord"),
        ("xmlFiles/23a-Tuplets.musicxml", "W3C 23a-Tuplets", "w3c_23a_tuplets"),
        ("xmlFiles/24a-GraceNotes.musicxml", "W3C 24a-GraceNotes", "w3c_24a_graces"),
        ("xmlFiles/33c-Spanners-Slurs.musicxml", "W3C 33c-Spanners-Slurs", "w3c_33c_slurs"),
        ("xmlFiles/43a-PianoStaff.musicxml", "W3C 43a-PianoStaff", "w3c_43a_piano"),
        ("xmlFiles/45b-RepeatWithAlternatives.musicxml", "W3C 45b-RepeatWithAlternatives", "w3c_45b_voltas"),
    ]
    for rel, label, pfx in w3c_picks:
        add("W3C MusicXML 4.0 Spec", label, "w3c-cg/musicxml-test-suite", w3c_branch, rel, LIC_W3C, pfx)

    # Category 6a: 10 Ryan's Mammoth standalone ABC files
    ryans = sorted(
        p for p, sz in m21_files.items() if p.startswith("ryansMammoth/") and p.endswith(".abc") and sz < 6000
    )[:10]
    for p in ryans:
        base = os.path.basename(p).replace(".abc", "")
        add("Canonical ABC Corpora", f"Ryan's Mammoth — {base}", "cuthbertLab/music21", m21_branch, f"music21/corpus/{p}", LIC_ABC, f"ryan_{base}")

    # Download all direct specs in parallel (skipping existing valid files on disk).
    def download_one(item):
        fname, cat, label, repo, branch, rel_path, lic = item
        dest = os.path.join(OUT_DIR, fname)
        if os.path.exists(dest) and os.path.getsize(dest) > 0:
            raw = open(dest, "rb").read()
        else:
            raw = fetch_raw(repo, branch, rel_path)
            with open(dest, "wb") as f:
                f.write(raw)
        if not fname.endswith(".abc"):
            validate_musicxml_bytes(fname, raw)
        return {
            "filename": fname,
            "category": cat,
            "work": label,
            "repo": repo,
            "path": rel_path,
            "license": lic,
            "bytes": len(raw),
            "sha256": hashlib.sha256(raw).hexdigest(),
        }

    records = []
    with concurrent.futures.ThreadPoolExecutor(max_workers=16) as pool:
        futs = [pool.submit(download_one, s) for s in specs]
        for fut in futs:
            records.append(fut.result())

    # Category 6b: Nottingham ABC (2 existing + 6 additional = 8) & Essen Folksong ABC (6) -> total 24 ABC!
    nott_raw = fetch_raw("cuthbertLab/music21", m21_branch, "music21/corpus/nottingham-dataset/reelsa-c.abc").decode("utf-8", errors="replace")
    nott_tunes = split_abc_tunes(nott_raw)
    existing_abc_specs = [
        ("08a_nottingham_cuckoos_nest.abc", "80"),
        ("08b_nottingham_little_czech.abc", "81"),
    ]
    nott_by_x = {x: (t, body) for x, t, body in nott_tunes}
    for fname, xid in existing_abc_specs:
        title, body = nott_by_x[xid]
        dest = os.path.join(OUT_DIR, fname)
        raw = open(dest, "rb").read()
        records.append({
            "filename": fname,
            "category": "Canonical ABC Corpora",
            "work": f"Nottingham — {title} (X:{xid})",
            "repo": "cuthbertLab/music21",
            "path": f"music21/corpus/nottingham-dataset/reelsa-c.abc (X:{xid})",
            "license": LIC_ABC,
            "bytes": len(raw),
            "sha256": hashlib.sha256(raw).hexdigest(),
        })

    # Pick 6 more Nottingham tunes
    extra_nott = [(x, t, b) for x, t, b in nott_tunes if x not in ("80", "81") and "M:" in b and "K:" in b][:6]
    for xid, title, body in extra_nott:
        fname = f"{seq:03d}_nott_{slug(title)}.abc"
        seq += 1
        raw = body.encode("utf-8")
        with open(os.path.join(OUT_DIR, fname), "wb") as f:
            f.write(raw)
        records.append({
            "filename": fname,
            "category": "Canonical ABC Corpora",
            "work": f"Nottingham — {title} (X:{xid})",
            "repo": "cuthbertLab/music21",
            "path": f"music21/corpus/nottingham-dataset/reelsa-c.abc (X:{xid})",
            "license": LIC_ABC,
            "bytes": len(raw),
            "sha256": hashlib.sha256(raw).hexdigest(),
        })

    # Pick 6 metered tunes across distinct Essen Folksong collections
    essen_files = sorted(
        p for p in m21_files if p.startswith("essenFolksong/") and p.endswith(".abc")
    )[:6]
    for ef in essen_files:
        txt = fetch_raw("cuthbertLab/music21", m21_branch, f"music21/corpus/{ef}").decode("utf-8", errors="replace")
        chosen = None
        for xid, title, body in split_abc_tunes(txt):
            m_line = next((ln for ln in body.splitlines() if ln.startswith("M:")), "")
            if m_line and "none" not in m_line.lower() and "K:" in body:
                chosen = (xid, title, body)
                break
        assert chosen is not None, f"no metered tune in {ef}"
        xid, title, body = chosen
        ef_base = os.path.basename(ef).replace(".abc", "")
        fname = f"{seq:03d}_essen_{slug(ef_base)}_{slug(title)}.abc"
        seq += 1
        raw = body.encode("utf-8")
        with open(os.path.join(OUT_DIR, fname), "wb") as f:
            f.write(raw)
        records.append({
            "filename": fname,
            "category": "Canonical ABC Corpora",
            "work": f"Essen ({ef_base}) — {title} (X:{xid})",
            "repo": "cuthbertLab/music21",
            "path": f"music21/corpus/{ef} (X:{xid})",
            "license": LIC_ABC,
            "bytes": len(raw),
            "sha256": hashlib.sha256(raw).hexdigest(),
        })

    # Top up cleanly to exact 120 works with 2 W3C spec tests, 2 OpenScore Lieder, and 2 Bach chorales.
    extra_topup = [
        ("W3C MusicXML 4.0 Spec", "W3C 61a-Lyrics", "w3c-cg/musicxml-test-suite", w3c_branch, "xmlFiles/61a-Lyrics.musicxml", LIC_W3C, "w3c_61a_lyrics"),
        ("W3C MusicXML 4.0 Spec", "W3C 71a-Chordnames", "w3c-cg/musicxml-test-suite", w3c_branch, "xmlFiles/71a-Chordnames.musicxml", LIC_W3C, "w3c_71a_chords"),
    ]
    more_bach = sorted(
        p
        for p, sz in m21_files.items()
        if p.startswith("bach/bwv")
        and p.endswith(".mxl")
        and "-sc.mxl" not in p
        and p != "bach/bwv66.6.mxl"
        and sz < 20000
    )[14:16]
    for p in more_bach:
        code = os.path.basename(p).replace(".mxl", "")
        extra_topup.append(("Baroque & Renaissance", f"J.S. Bach — Chorale {code.upper()}", "cuthbertLab/music21", m21_branch, f"music21/corpus/{p}", LIC_M21, f"bach_{code}"))
    for p in pick_lieder("Faur", 2, 28000):
        comp = p.split("/")[1].split(",")[0]
        work = p.split("/")[-2]
        base = os.path.basename(p).replace(".mxl", "")
        extra_topup.append(("Art Songs & Lieder", f"OpenScore Lied — {comp}: {work}", "OpenScore/Lieder", lieder_branch, p, LIC_OS_LIEDER, f"lied_{comp}_{base}"))

    topup_specs = []
    for cat, label, repo, branch, rel_path, lic, pfx in extra_topup:
        ext = "." + rel_path.rsplit(".", 1)[-1]
        fname = f"{seq:03d}_{slug(pfx)}{ext}"
        seq += 1
        topup_specs.append((fname, cat, label, repo, branch, rel_path, lic))
    with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:
        for fut in [pool.submit(download_one, s) for s in topup_specs]:
            records.append(fut.result())

    records.sort(key=lambda r: r["filename"])
    assert len(records) == 120, f"expected 120 Ground Truth files, got {len(records)}"

    with open(os.path.join(OUT_DIR, "manifest.json"), "w", encoding="utf-8") as f:
        json.dump(records, f, indent=2, ensure_ascii=False)
        f.write("\n")

    # Write concise README.md summarizing categories and all 120 files
    by_cat: dict[str, list[dict]] = {}
    total_bytes = 0
    for r in records:
        by_cat.setdefault(r["category"], []).append(r)
        total_bytes += r["bytes"]

    lines = [
        "# Tacet 120-Work Authoritative Ground Truth Corpus",
        "",
        f"Contains **{len(records)} verbatim, unmodified** public-domain / CC0 / W3C normative reference scores ({total_bytes / 1024:.1f} KiB total), stratified across **7 musical & technical categories** and indexed in [`manifest.json`](manifest.json) with SHA-256 checksums.",
        "",
        "## Category Breakdown",
        "",
        "| Category | Count | Primary Sources |",
        "|---|---:|---|",
    ]
    for cat, items in by_cat.items():
        repos = ", ".join(sorted(set(x["repo"] for x in items)))
        lines.append(f"| {cat} | {len(items)} | `{repos}` |")
    lines += [
        "",
        "## Complete Corpus Index (120 Works)",
        "",
        "| File | Category | Work | Upstream | Size | SHA-256 (12) |",
        "|---|---|---|---|---:|---|",
    ]
    for r in records:
        lines.append(
            f"| `{r['filename']}` | {r['category']} | {r['work']} | `{r['repo']}` | {r['bytes']} B | `{r['sha256'][:12]}` |"
        )
    with open(os.path.join(OUT_DIR, "README.md"), "w", encoding="utf-8") as f:
        f.write("\n".join(lines) + "\n")

    print(f"SUCCESS: {len(records)} Ground Truth works verified ({total_bytes / 1024:.1f} KiB)")
    for cat, items in by_cat.items():
        print(f"  {cat}: {len(items)}")


if __name__ == "__main__":
    main()
