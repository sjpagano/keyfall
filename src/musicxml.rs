//! MusicXML (.musicxml, .xml and compressed .mxl) files: the notes to play and the printed music.

use crate::score::{self, Clock, Head, Item, Measure, Score};
use crate::song::{Song, SongEvent, SongNote};
use roxmltree::Node;
use std::io::Read;
use std::path::Path;

pub fn is_musicxml(path: &Path) -> bool {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    matches!(ext.as_str(), "musicxml" | "mxl" | "xml")
}

/// The XML text of a file, unpacking .mxl.
fn read_text(path: &Path) -> Result<String, String> {
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    if data.starts_with(b"PK") {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(data)).map_err(|e| format!("not a MusicXML file ({e})"))?;
        // META-INF/container.xml names the score; otherwise take the first .xml/.musicxml
        let mut target: Option<String> = None;
        if let Ok(mut f) = zip.by_name("META-INF/container.xml") {
            let mut s = String::new();
            if f.read_to_string(&mut s).is_ok() {
                if let Ok(doc) = roxmltree::Document::parse(&s) {
                    target = doc.descendants().find(|n| n.has_tag_name("rootfile")).and_then(|n| n.attribute("full-path")).map(String::from);
                }
            }
        }
        let names: Vec<String> = zip.file_names().map(String::from).collect();
        let name = target
            .filter(|t| names.contains(t))
            .or_else(|| names.iter().find(|n| !n.starts_with("META-INF") && (n.ends_with(".xml") || n.ends_with(".musicxml"))).cloned())
            .ok_or("no score inside the .mxl file")?;
        let mut f = zip.by_name(&name).map_err(|e| e.to_string())?;
        let mut buf = Vec::new();
        f.read_to_end(&mut buf).map_err(|e| e.to_string())?;
        return Ok(decode(buf));
    }
    Ok(decode(data))
}

/// UTF-8, or UTF-16 with a byte order mark (some exporters write that).
fn decode(data: Vec<u8>) -> String {
    if data.len() >= 2 && (data[0] == 0xFF && data[1] == 0xFE || data[0] == 0xFE && data[1] == 0xFF) {
        let le = data[0] == 0xFF;
        let u: Vec<u16> = data[2..].chunks_exact(2).map(|c| if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) }).collect();
        return String::from_utf16_lossy(&u);
    }
    let s = String::from_utf8_lossy(&data).into_owned();
    s.strip_prefix('\u{feff}').map(String::from).unwrap_or(s)
}

fn child<'a, 'i>(n: Node<'a, 'i>, tag: &str) -> Option<Node<'a, 'i>> {
    n.children().find(|c| c.has_tag_name(tag))
}

fn text_of(n: Node, tag: &str) -> Option<String> {
    child(n, tag).and_then(|c| c.text()).map(|t| t.trim().to_string())
}

fn num<T: std::str::FromStr>(n: Node, tag: &str) -> Option<T> {
    text_of(n, tag).and_then(|t| t.parse().ok())
}

fn kind_of(t: &str) -> u8 {
    match t {
        "breve" | "long" | "maxima" | "whole" => 0,
        "half" => 1,
        "quarter" => 2,
        "eighth" => 3,
        "16th" => 4,
        _ => 5,
    }
}

/// A note as read, before notes are sorted by time.
struct Raw {
    pitch: u8,
    start_q: f64,
    end_q: f64,
    track: u8,
    finger: u8,
    /// (measure, item, head) of each printed head that sounds as this note
    heads: Vec<(usize, usize, usize)>,
}

pub fn load(path: &Path) -> Result<Song, String> {
    let text = read_text(path)?;
    let opt = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    let doc = roxmltree::Document::parse_with_options(&text, opt).map_err(|e| format!("couldn't read the MusicXML ({e})"))?;
    let root = doc.root_element();
    if root.has_tag_name("score-timewise") {
        return Err("this MusicXML is in the timewise layout; save it as partwise".into());
    }
    if !root.has_tag_name("score-partwise") {
        return Err("not a MusicXML score".into());
    }
    let title = child(root, "work")
        .and_then(|w| text_of(w, "work-title"))
        .or_else(|| text_of(root, "movement-title"))
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| crate::library::title(path));
    let parts: Vec<Node> = root.children().filter(|c| c.has_tag_name("part")).collect();
    if parts.is_empty() {
        return Err("the score has no parts".into());
    }
    let n_measures = parts.iter().map(|p| p.children().filter(|c| c.has_tag_name("measure")).count()).max().unwrap_or(0);
    let mut measures: Vec<Measure> = (0..n_measures).map(|_| Measure { beats: 4, beat_type: 4, clefs: [0, 1], ..Default::default() }).collect();
    let mut lens = vec![0.0f64; n_measures]; // quarters
    let mut tempos: Vec<(usize, f64, f64)> = Vec::new(); // (measure, quarter in measure, bpm)
    struct PendingNote {
        m: usize,
        at_q: f64,
        dur_q: f64,
        pitch: Option<u8>,
        step: i32,
        alter: i8,
        staff: u8,
        voice: u8,
        kind: u8,
        dots: u8,
        chord: bool,
        tie_start: bool,
        tie_stop: bool,
        finger: u8,
        tuplet: u8,
        whole_bar: bool,
        part: usize,
    }
    let mut pending: Vec<PendingNote> = Vec::new();
    for (pi, part) in parts.iter().enumerate() {
        let mut divisions = 1.0f64;
        let mut staves = 1u8;
        // grand staff of each of this part's staves (by clef)
        let mut target = [0u8, 1, 1, 1, 1, 1, 1, 1];
        let mut fifths = 0i8;
        let mut sig = (4u32, 4u32);
        let mut clefs = [0u8, 1];
        for (mi, m) in part.children().filter(|c| c.has_tag_name("measure")).enumerate() {
            let mut pos = 0.0f64; // divisions
            // a clef change inside a measure shows from the next one
            let mut bar_clefs = clefs;
            let mut max_pos = 0.0f64;
            let mut last_onset = 0.0f64;
            for c in m.children().filter(|c| c.is_element()) {
                match c.tag_name().name() {
                    "attributes" => {
                        if let Some(d) = num::<f64>(c, "divisions").filter(|d| *d > 0.0) {
                            divisions = d;
                        }
                        if let Some(s) = num::<u8>(c, "staves") {
                            staves = s.clamp(1, 8);
                            if staves >= 2 {
                                target[0] = 0;
                                target[1] = 1;
                            }
                        }
                        if let Some(k) = child(c, "key") {
                            if let Some(f) = num::<i8>(k, "fifths") {
                                fifths = f.clamp(-7, 7);
                            }
                        }
                        if let Some(t) = child(c, "time") {
                            if let (Some(b), Some(bt)) = (text_of(t, "beats"), num::<u32>(t, "beat-type")) {
                                // "3+2" style beats add up
                                let b: u32 = b.split('+').filter_map(|x| x.trim().parse::<u32>().ok()).sum();
                                if b > 0 && bt > 0 {
                                    sig = (b, bt);
                                }
                            }
                        }
                        for cl in c.children().filter(|x| x.has_tag_name("clef")) {
                            let n: usize = cl.attribute("number").and_then(|x| x.parse().ok()).unwrap_or(1);
                            let sign = text_of(cl, "sign").unwrap_or_default();
                            let g = match sign.as_str() {
                                "F" => Some(1),
                                "G" => Some(0),
                                "C" => Some(if num::<u8>(cl, "line").unwrap_or(3) >= 4 { 1 } else { 0 }),
                                _ => None,
                            };
                            if let Some(g) = g {
                                if n >= 1 && n <= 8 {
                                    if staves >= 2 {
                                        // a piano part keeps its staves; the clef only changes how notes sit
                                        if n <= 2 {
                                            clefs[n - 1] = g;
                                            if pos <= 0.0 {
                                                bar_clefs[n - 1] = g;
                                            }
                                        }
                                    } else {
                                        target[n - 1] = g;
                                    }
                                }
                            }
                        }
                    }
                    "backup" => pos = (pos - num::<f64>(c, "duration").unwrap_or(0.0)).max(0.0),
                    "forward" => {
                        pos += num::<f64>(c, "duration").unwrap_or(0.0);
                        max_pos = max_pos.max(pos);
                    }
                    "sound" => {
                        if let Some(t) = c.attribute("tempo").and_then(|t| t.parse::<f64>().ok()) {
                            tempos.push((mi, pos / divisions, t));
                        }
                    }
                    "direction" => {
                        let off = num::<f64>(c, "offset").unwrap_or(0.0);
                        if let Some(t) = child(c, "sound").and_then(|s| s.attribute("tempo")).and_then(|t| t.parse::<f64>().ok()) {
                            tempos.push((mi, (pos + off).max(0.0) / divisions, t));
                        } else if let Some(mt) = c.descendants().find(|d| d.has_tag_name("metronome")) {
                            if let (Some(unit), Some(pm)) = (text_of(mt, "beat-unit"), num::<f64>(mt, "per-minute")) {
                                let dots = mt.children().filter(|d| d.has_tag_name("beat-unit-dot")).count() as u8;
                                let q = score::value_len(kind_of(&unit), dots);
                                tempos.push((mi, (pos + off).max(0.0) / divisions, pm * q));
                            }
                        }
                    }
                    "note" => {
                        if child(c, "grace").is_some() || child(c, "cue").is_some() {
                            continue;
                        }
                        let dur = num::<f64>(c, "duration").unwrap_or(0.0);
                        let chord = child(c, "chord").is_some();
                        let at = if chord { last_onset } else { pos };
                        if !chord {
                            last_onset = pos;
                            pos += dur;
                            max_pos = max_pos.max(pos);
                        }
                        let staff_n: usize = num::<usize>(c, "staff").unwrap_or(1).clamp(1, 8);
                        let staff = if staves >= 2 { (staff_n.min(2) - 1) as u8 } else { target[staff_n - 1] };
                        let voice: u8 = text_of(c, "voice").and_then(|v| v.parse::<u32>().ok()).unwrap_or(1).min(15) as u8 + (pi as u8 % 8) * 16;
                        let rest = child(c, "rest");
                        let (mut pitch, mut step, mut alter) = (None, 0, 0i8);
                        if let Some(p) = child(c, "pitch") {
                            let letter = text_of(p, "step").unwrap_or_default();
                            let deg = "CDEFGAB".find(letter.as_str()).unwrap_or(0) as i32;
                            let oct: i32 = num(p, "octave").unwrap_or(4);
                            let alt: f64 = num(p, "alter").unwrap_or(0.0);
                            alter = alt.round().clamp(-2.0, 2.0) as i8;
                            const SEMI: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];
                            let midi = (oct + 1) * 12 + SEMI[deg as usize] + alter as i32;
                            if !(0..=127).contains(&midi) {
                                continue;
                            }
                            pitch = Some(midi as u8);
                            step = oct * 7 + deg;
                        } else if rest.is_none() {
                            continue; // unpitched (drums)
                        }
                        let kind = text_of(c, "type").map(|t| kind_of(&t));
                        let dots = c.children().filter(|d| d.has_tag_name("dot")).count() as u8;
                        let dur_q = dur / divisions;
                        let whole_bar = rest.is_some_and(|r| r.attribute("measure") == Some("yes")) || (rest.is_some() && kind.is_none());
                        let kind = kind.unwrap_or_else(|| guess_kind(dur_q).0);
                        let ties: Vec<&str> = c
                            .children()
                            .filter(|d| d.has_tag_name("tie"))
                            .chain(c.descendants().filter(|d| d.has_tag_name("tied")))
                            .filter_map(|d| d.attribute("type"))
                            .collect();
                        let finger = c
                            .descendants()
                            .find(|d| d.has_tag_name("fingering"))
                            .and_then(|f| f.text())
                            .and_then(|t| t.trim().chars().find(|ch| ('1'..='5').contains(ch)))
                            .map(|ch| ch as u8 - b'0')
                            .unwrap_or(0);
                        let tuplet = child(c, "time-modification").and_then(|t| num::<u8>(t, "actual-notes")).unwrap_or(0);
                        pending.push(PendingNote {
                            m: mi,
                            at_q: at / divisions,
                            dur_q,
                            pitch,
                            step,
                            alter,
                            staff,
                            voice,
                            kind,
                            dots,
                            chord,
                            tie_start: ties.contains(&"start"),
                            tie_stop: ties.contains(&"stop"),
                            finger,
                            tuplet,
                            whole_bar,
                            part: pi,
                        });
                    }
                    _ => {}
                }
            }
            if mi < measures.len() {
                let me = &mut measures[mi];
                me.fifths = fifths;
                me.beats = sig.0;
                me.beat_type = sig.1;
                if staves >= 2 {
                    me.clefs = bar_clefs;
                }
                lens[mi] = lens[mi].max(max_pos / divisions);
            }
        }
    }
    // measure lengths: what the notes fill, or the time signature for an empty one
    for (i, m) in measures.iter_mut().enumerate() {
        let full = m.beats as f64 * 4.0 / m.beat_type.max(1) as f64;
        m.len = if lens[i] > 1e-6 { lens[i] } else { full };
    }
    let mut offs = vec![0.0f64; n_measures + 1];
    for i in 0..n_measures {
        offs[i + 1] = offs[i] + measures[i].len;
    }
    let clock = Clock::from_bpm(tempos.iter().map(|&(m, q, bpm)| (offs[m] + q, bpm)).collect::<Vec<_>>().into_iter().chain(
        // no tempo at the start: 100 BPM reads better than MIDI's 120 for a practice piece
        if tempos.iter().any(|t| offs[t.0] + t.1 < 1e-6) { None } else { Some((0.0, 100.0)) },
    ).collect());
    for (i, m) in measures.iter_mut().enumerate() {
        m.start = clock.secs(offs[i]);
        m.end = clock.secs(offs[i + 1]);
    }

    // items and sounding notes
    let mut raws: Vec<Raw> = Vec::new();
    let mut open_ties: std::collections::HashMap<(usize, u8, u8), usize> = Default::default(); // (part, staff, pitch) -> raw
    let mut last_item: Option<(usize, usize)> = None;
    let mut fingered = false;
    for p in &pending {
        let mlen = measures[p.m].len;
        let item_idx = if p.chord && last_item.is_some_and(|(m, _)| m == p.m) {
            last_item.unwrap().1
        } else {
            let it = Item {
                staff: p.staff,
                voice: p.voice,
                at: p.at_q,
                dur: p.dur_q,
                kind: if p.whole_bar { 0 } else { p.kind },
                dots: p.dots,
                rest: p.pitch.is_none(),
                whole_bar: p.whole_bar && p.pitch.is_none(),
                tuplet: if p.tuplet > 1 { p.tuplet } else { 0 },
                ..Default::default()
            };
            let at = if it.whole_bar { 0.0 } else { it.at };
            let it = Item { at, dur: if it.whole_bar { mlen } else { it.dur }, ..it };
            measures[p.m].items.push(it);
            measures[p.m].items.len() - 1
        };
        last_item = Some((p.m, item_idx));
        let Some(pitch) = p.pitch else { continue };
        let head_idx = measures[p.m].items[item_idx].heads.len();
        let start_q = offs[p.m] + p.at_q;
        let key = (p.part, p.staff, pitch);
        let mut head = Head { pitch, step: p.step, alter: p.alter, show_acc: false, tie: p.tie_start, tied: false, note: score::NONE };
        let raw_i = match open_ties.get(&key).copied().filter(|_| p.tie_stop) {
            Some(r) => {
                head.tied = true;
                let r_ = &mut raws[r];
                r_.end_q = r_.end_q.max(start_q + p.dur_q);
                r_.heads.push((p.m, item_idx, head_idx));
                r
            }
            None => {
                raws.push(Raw {
                    pitch,
                    start_q,
                    end_q: start_q + p.dur_q.max(0.01),
                    track: p.staff,
                    finger: p.finger,
                    heads: vec![(p.m, item_idx, head_idx)],
                });
                raws.len() - 1
            }
        };
        fingered |= p.finger > 0;
        if p.tie_start {
            open_ties.insert(key, raw_i);
        } else {
            open_ties.remove(&key);
        }
        measures[p.m].items[item_idx].heads.push(head);
    }
    // sort sounding notes by time and point the heads at them
    let mut order: Vec<usize> = (0..raws.len()).collect();
    order.sort_by(|&a, &b| raws[a].start_q.partial_cmp(&raws[b].start_q).unwrap().then(raws[a].pitch.cmp(&raws[b].pitch)));
    let mut notes = Vec::with_capacity(raws.len());
    let mut events = Vec::with_capacity(raws.len() * 2);
    for (ni, &ri) in order.iter().enumerate() {
        let r = &raws[ri];
        let (start, end) = (clock.secs(r.start_q), clock.secs(r.end_q));
        notes.push(SongNote { pitch: r.pitch, vel: 80, ch: 0, track: r.track, start, end: end.max(start + 0.02), finger: r.finger });
        for &(m, i, h) in &r.heads {
            measures[m].items[i].heads[h].note = ni as u32;
        }
        events.push(SongEvent { t: start, bytes: [0x90, r.pitch, 80], track: r.track });
        events.push(SongEvent { t: end.max(start + 0.02) - 0.001, bytes: [0x80, r.pitch, 0], track: r.track });
    }
    // note-offs first at the same time so repeated notes sound again
    events.sort_by(|a, b| a.t.partial_cmp(&b.t).unwrap().then(((a.bytes[0] & 0xF0) == 0x90).cmp(&((b.bytes[0] & 0xF0) == 0x90))));
    for (i, m) in measures.iter_mut().enumerate() {
        let mut at: Vec<f64> = m.items.iter().map(|i| i.at).chain([0.0, m.len]).collect();
        at.sort_by(|a, b| a.partial_cmp(b).unwrap());
        at.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
        m.clock = at.iter().map(|&a| (a, clock.secs(offs[i] + a))).collect();
    }
    let duration = measures.last().map(|m| m.end).unwrap_or(0.0).max(notes.iter().map(|n| n.end).fold(0.0, f64::max));
    let mut beats = Vec::new();
    for m in &measures {
        let step = 4.0 / m.beat_type.max(1) as f64;
        let q0 = clock.quarters(m.start);
        let mut q = 0.0;
        while q < m.len - 1e-6 {
            beats.push((clock.secs(q0 + q), q == 0.0));
            q += step;
        }
    }
    let mut sc = Score { title: title.clone(), measures };
    score::finish(&mut sc);
    let mut song = Song::from_parts(title, events, notes, duration, beats);
    if !fingered {
        crate::fingering::auto(&mut song.notes, &|n: &SongNote| n.track == 0);
    }
    song.file_fingers = fingered;
    song.score = Some(std::sync::Arc::new(sc));
    Ok(song)
}

/// Note value for a duration in quarters (for rests without a written type).
fn guess_kind(q: f64) -> (u8, u8) {
    for kind in 0..6u8 {
        for dots in [1u8, 0] {
            if (score::value_len(kind, dots) - q).abs() < 1e-3 {
                return (kind, dots);
            }
        }
    }
    (2, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOC: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE score-partwise PUBLIC "-//Recordare//DTD MusicXML 4.0 Partwise//EN" "http://www.musicxml.org/dtds/partwise.dtd">
<score-partwise version="4.0">
  <work><work-title>Test</work-title></work>
  <part-list><score-part id="P1"><part-name>Piano</part-name></score-part></part-list>
  <part id="P1">
    <measure number="1">
      <attributes><divisions>2</divisions><key><fifths>1</fifths></key><time><beats>2</beats><beat-type>4</beat-type></time>
        <staves>2</staves><clef number="1"><sign>G</sign><line>2</line></clef><clef number="2"><sign>F</sign><line>4</line></clef></attributes>
      <direction><sound tempo="60"/></direction>
      <note><pitch><step>F</step><alter>1</alter><octave>4</octave></pitch><duration>2</duration><voice>1</voice><type>quarter</type><staff>1</staff>
        <notations><technical><fingering>3</fingering></technical></notations></note>
      <note><pitch><step>G</step><octave>4</octave></pitch><duration>2</duration><tie type="start"/><voice>1</voice><type>quarter</type><staff>1</staff></note>
      <backup><duration>4</duration></backup>
      <note><pitch><step>G</step><octave>2</octave></pitch><duration>4</duration><voice>5</voice><type>half</type><staff>2</staff></note>
      <note><chord/><pitch><step>D</step><octave>3</octave></pitch><duration>4</duration><voice>5</voice><type>half</type><staff>2</staff></note>
    </measure>
    <measure number="2">
      <note><pitch><step>G</step><octave>4</octave></pitch><duration>2</duration><tie type="stop"/><voice>1</voice><type>quarter</type><staff>1</staff></note>
      <note><rest/><duration>2</duration><voice>1</voice><type>quarter</type><staff>1</staff></note>
      <backup><duration>4</duration></backup>
      <note><rest measure="yes"/><duration>4</duration><voice>5</voice><staff>2</staff></note>
    </measure>
  </part>
</score-partwise>"#;

    #[test]
    fn reads_notes_ties_and_fingering() {
        let p = std::env::temp_dir().join(format!("kf-test-{}.musicxml", std::process::id()));
        std::fs::write(&p, DOC).unwrap();
        let s = load(&p).unwrap();
        let _ = std::fs::remove_file(&p);
        assert_eq!(s.name, "Test");
        // F#4, the tied G4 (one sounding note over two bars), G2 + D3
        assert_eq!(s.notes.len(), 4);
        let g = s.notes.iter().find(|n| n.pitch == 67).unwrap();
        assert!((g.start - 1.0).abs() < 1e-6 && (g.end - 3.0).abs() < 1e-6, "60 BPM: {g:?}");
        assert_eq!(s.notes.iter().find(|n| n.pitch == 66).unwrap().finger, 3);
        assert!(s.file_fingers);
        let sc = s.score.as_ref().unwrap();
        assert_eq!(sc.measures.len(), 2);
        // F# is in the key: no accidental printed
        let f = sc.measures[0].items.iter().find(|i| i.heads.iter().any(|h| h.pitch == 66)).unwrap();
        assert!(!f.heads[0].show_acc);
        let chord = sc.measures[0].items.iter().find(|i| i.staff == 1).unwrap();
        assert_eq!(chord.heads.len(), 2);
        assert!(sc.measures[1].items.iter().any(|i| i.staff == 1 && i.whole_bar));
        assert_eq!(sc.measures[1].items.iter().find(|i| i.staff == 0 && !i.rest).unwrap().heads[0].note, s.notes.iter().position(|n| n.pitch == 67).unwrap() as u32);
    }
}

#[cfg(test)]
mod corpus {
    /// Load every MusicXML file in $KF_CORPUS: none may fail to parse or panic.
    #[test]
    #[ignore]
    fn loads_corpus() {
        let Ok(dir) = std::env::var("KF_CORPUS") else { return };
        let mut bad = 0;
        let mut n = 0;
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            n += 1;
            let t = std::time::Instant::now();
            match super::load(&p) {
                Ok(s) => {
                    let sc = s.score.as_ref().unwrap();
                    let ms = t.elapsed().as_millis();
                    if ms > 300 || s.notes.is_empty() {
                        println!("{}: {} notes, {} bars, {ms} ms", p.display(), s.notes.len(), sc.measures.len());
                    }
                }
                Err(e) => {
                    bad += 1;
                    println!("FAIL {}: {e}", p.display());
                }
            }
        }
        println!("{n} files, {bad} failed");
    }
}

#[cfg(test)]
mod to_midi {
    use midly::{Format, Header, MetaMessage, Smf, Timing, TrackEvent, TrackEventKind};

    /// Write $KF_XML as a two-track MIDI file at $KF_MID (to try the MIDI path on real music).
    #[test]
    #[ignore]
    fn convert() {
        let (Ok(src), Ok(dst)) = (std::env::var("KF_XML"), std::env::var("KF_MID")) else { return };
        let s = super::load(std::path::Path::new(&src)).unwrap();
        let m0 = &s.score.as_ref().unwrap().measures[1];
        let spq = (m0.end - m0.start) / m0.len;
        let ppq = 480.0;
        let tick = |t: f64| (t / spq * ppq).round() as u32;
        let mut tracks = Vec::new();
        for hand in [0u8, 1] {
            let mut ev: Vec<(u32, u8, u8, u8)> = Vec::new();
            for n in s.notes.iter().filter(|n| n.track == hand) {
                ev.push((tick(n.start), 0x90, n.pitch, 80));
                ev.push((tick(n.end), 0x80, n.pitch, 0));
            }
            ev.sort_by_key(|e| (e.0, e.1 == 0x90));
            let mut t: Vec<TrackEvent> = Vec::new();
            if hand == 0 {
                t.push(TrackEvent { delta: 0.into(), kind: TrackEventKind::Meta(MetaMessage::Tempo(((spq * 1e6) as u32).into())) });
                t.push(TrackEvent { delta: 0.into(), kind: TrackEventKind::Meta(MetaMessage::TimeSignature(m0.beats as u8, m0.beat_type.trailing_zeros() as u8, 24, 8)) });
                t.push(TrackEvent { delta: 0.into(), kind: TrackEventKind::Meta(MetaMessage::KeySignature(m0.fifths, false)) });
            }
            let mut last = 0;
            for (tk, st, p, v) in ev {
                let message = if st == 0x90 { midly::MidiMessage::NoteOn { key: p.into(), vel: v.into() } } else { midly::MidiMessage::NoteOff { key: p.into(), vel: 0.into() } };
                t.push(TrackEvent { delta: (tk - last).into(), kind: TrackEventKind::Midi { channel: 0.into(), message } });
                last = tk;
            }
            t.push(TrackEvent { delta: 0.into(), kind: TrackEventKind::Meta(MetaMessage::EndOfTrack) });
            tracks.push(t);
        }
        let smf = Smf { header: Header::new(Format::Parallel, Timing::Metrical(480.into())), tracks };
        smf.save(&dst).unwrap();
    }
}
