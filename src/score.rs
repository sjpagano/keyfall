//! Printed music for the sheet-music page: measures holding notes and rests in reading order.
//! A MusicXML file brings its own. For a MIDI file the rhythm is worked out from its beat grid.

use crate::song::SongNote;

/// No song note behind a note head.
pub const NONE: u32 = u32::MAX;

#[derive(Clone, Debug, Default)]
pub struct Score {
    pub title: String,
    pub measures: Vec<Measure>,
}

#[derive(Clone, Debug, Default)]
pub struct Measure {
    /// Seconds.
    pub start: f64,
    pub end: f64,
    pub beats: u32,
    pub beat_type: u32,
    /// Key signature: sharps (> 0) or flats (< 0).
    pub fifths: i8,
    /// Clef of each staff: 0 treble, 1 bass. Staff 0 is the upper staff (right hand).
    pub clefs: [u8; 2],
    /// Length in quarter notes.
    pub len: f64,
    /// Sorted by position, then staff.
    pub items: Vec<Item>,
    /// (quarters from the start of the measure, seconds), rising. Places the cursor.
    pub clock: Vec<(f64, f64)>,
}

#[derive(Clone, Debug, Default)]
pub struct Item {
    pub staff: u8,
    pub voice: u8,
    /// Quarters from the start of the measure.
    pub at: f64,
    /// Quarters.
    pub dur: f64,
    /// 0 whole, 1 half, 2 quarter, 3 eighth, 4 16th, 5 32nd
    pub kind: u8,
    pub dots: u8,
    pub rest: bool,
    /// A rest that fills the whole measure (drawn as a whole rest in the middle).
    pub whole_bar: bool,
    /// Rising pitch.
    pub heads: Vec<Head>,
    /// Beam group: notes with the same nonzero id share a beam.
    pub beam: u32,
    /// Tuplet number to print over the group (3 for triplets), 0 for none.
    pub tuplet: u8,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Head {
    pub pitch: u8,
    /// Diatonic step: C4 = 28, D4 = 29 ...
    pub step: i32,
    pub alter: i8,
    /// Print an accidental (worked out from the key and earlier notes in the measure).
    pub show_acc: bool,
    /// Tied to the next note.
    pub tie: bool,
    /// Continues a tie from the previous note.
    pub tied: bool,
    /// Index into Song::notes, or NONE.
    pub note: u32,
}

impl Measure {
    /// Quarters from the start of the measure at time t (seconds).
    pub fn quarters_at(&self, t: f64) -> f64 {
        let c = &self.clock;
        if c.is_empty() {
            return 0.0;
        }
        let i = c.partition_point(|p| p.1 <= t);
        if i == 0 {
            return c[0].0;
        }
        if i >= c.len() {
            return c[c.len() - 1].0;
        }
        let (a, b) = (c[i - 1], c[i]);
        let k = if b.1 > a.1 { (t - a.1) / (b.1 - a.1) } else { 0.0 };
        a.0 + (b.0 - a.0) * k
    }
}

impl Score {
    /// Index of the measure playing at time t.
    pub fn measure_at(&self, t: f64) -> usize {
        self.measures.partition_point(|m| m.start <= t).saturating_sub(1)
    }
}

/// Quarters <-> seconds through a tempo map.
#[derive(Clone, Debug)]
pub struct Clock {
    /// (quarter, seconds at that quarter, seconds per quarter), rising.
    map: Vec<(f64, f64, f64)>,
}

impl Clock {
    /// From (quarter, quarter notes per minute) changes.
    pub fn from_bpm(mut changes: Vec<(f64, f64)>) -> Clock {
        changes.retain(|c| c.1 > 0.0);
        changes.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        let mut map: Vec<(f64, f64, f64)> = vec![(0.0, 0.0, 0.5)];
        for (q, bpm) in changes {
            let last = *map.last().unwrap();
            let s = last.1 + (q - last.0).max(0.0) * last.2;
            if (q - last.0).abs() < 1e-9 {
                map.pop();
                map.push((last.0, last.1, 60.0 / bpm));
            } else {
                map.push((q, s, 60.0 / bpm));
            }
        }
        Clock { map }
    }

    pub fn from_map(map: Vec<(f64, f64, f64)>) -> Clock {
        Clock { map: if map.is_empty() { vec![(0.0, 0.0, 0.5)] } else { map } }
    }

    pub fn secs(&self, q: f64) -> f64 {
        let i = self.map.partition_point(|x| x.0 <= q).max(1) - 1;
        let (q0, s0, spq) = self.map[i];
        s0 + (q - q0) * spq
    }

    pub fn quarters(&self, s: f64) -> f64 {
        let i = self.map.partition_point(|x| x.1 <= s).max(1) - 1;
        let (q0, s0, spq) = self.map[i];
        q0 + (s - s0) / spq.max(1e-9)
    }
}

/// (diatonic step, alteration) of a MIDI pitch in a key.
pub fn spell(pitch: u8, fifths: i8) -> (i32, i8) {
    const SHARP: [(i32, i8); 12] = [(0, 0), (0, 1), (1, 0), (1, 1), (2, 0), (3, 0), (3, 1), (4, 0), (4, 1), (5, 0), (5, 1), (6, 0)];
    const FLAT: [(i32, i8); 12] = [(0, 0), (1, -1), (1, 0), (2, -1), (2, 0), (3, 0), (4, -1), (4, 0), (5, -1), (5, 0), (6, -1), (6, 0)];
    // C major / A minor: the usual spellings (C# D# F# G# Bb)
    const PLAIN: [(i32, i8); 12] = [(0, 0), (0, 1), (1, 0), (1, 1), (2, 0), (3, 0), (3, 1), (4, 0), (4, 1), (5, 0), (6, -1), (6, 0)];
    let pc = (pitch % 12) as usize;
    let (deg, alter) = match fifths {
        f if f > 0 => SHARP[pc],
        f if f < 0 => FLAT[pc],
        _ => PLAIN[pc],
    };
    ((pitch as i32 / 12 - 1) * 7 + deg, alter)
}

/// The key `k` semitones away from `fifths`, as few sharps or flats as possible.
pub fn transpose_key(fifths: i8, k: i32) -> i8 {
    let pc = (fifths as i32 * 7 + k).rem_euclid(12);
    (-7i32..=7)
        .filter(|f| (f * 7).rem_euclid(12) == pc)
        .min_by_key(|f| (f.abs(), if k < 0 { *f } else { -*f }))
        .unwrap_or(0) as i8
}

/// The same music `k` semitones higher (or lower), spelled for the new key.
pub fn transpose(sc: &Score, k: i32) -> Score {
    let mut out = sc.clone();
    for m in &mut out.measures {
        m.fifths = transpose_key(m.fifths, k);
        for it in &mut m.items {
            for h in &mut it.heads {
                h.pitch = (h.pitch as i32 + k).clamp(0, 127) as u8;
                let (step, alter) = spell(h.pitch, m.fifths);
                h.step = step;
                h.alter = alter;
            }
        }
    }
    finish(&mut out);
    out
}

/// Alteration the key signature gives each letter (C = 0 ... B = 6).
pub fn key_alters(fifths: i8) -> [i8; 7] {
    const SHARPS: [usize; 7] = [3, 0, 4, 1, 5, 2, 6];
    const FLATS: [usize; 7] = [6, 2, 5, 1, 4, 0, 3];
    let mut a = [0i8; 7];
    for i in 0..(fifths.unsigned_abs() as usize).min(7) {
        if fifths > 0 {
            a[SHARPS[i]] = 1;
        } else {
            a[FLATS[i]] = -1;
        }
    }
    a
}

/// Quarters a note value lasts.
pub fn value_len(kind: u8, dots: u8) -> f64 {
    let base = 4.0 / (1u32 << kind.min(6)) as f64;
    let mut v = base;
    let mut add = base;
    for _ in 0..dots {
        add *= 0.5;
        v += add;
    }
    v
}

/// After building: accidentals, beams and reading order.
pub fn finish(score: &mut Score) {
    let mut beam_id = 1u32;
    for m in &mut score.measures {
        m.items.sort_by(|a, b| a.at.partial_cmp(&b.at).unwrap().then(a.staff.cmp(&b.staff)).then(a.voice.cmp(&b.voice)));
        for it in &mut m.items {
            it.heads.sort_by_key(|h| (h.step, h.pitch));
        }
        // accidentals: the key signature, then whatever earlier notes in the measure changed
        let key = key_alters(m.fifths);
        for staff in 0..2u8 {
            let mut state: std::collections::HashMap<i32, i8> = Default::default();
            for it in m.items.iter_mut().filter(|i| i.staff == staff && !i.rest) {
                for h in &mut it.heads {
                    let cur = *state.get(&h.step).unwrap_or(&key[h.step.rem_euclid(7) as usize]);
                    h.show_acc = !h.tied && cur != h.alter;
                    state.insert(h.step, h.alter);
                }
            }
        }
        // beams: eighths and shorter in the same beat, one group per run
        let win = if m.beat_type >= 8 && m.beats % 3 == 0 { 1.5 } else { 1.0 };
        let mut voices: Vec<(u8, u8)> = m.items.iter().map(|i| (i.staff, i.voice)).collect();
        voices.sort();
        voices.dedup();
        for (st, vo) in voices {
            let idx: Vec<usize> = (0..m.items.len()).filter(|&i| m.items[i].staff == st && m.items[i].voice == vo).collect();
            let mut run: Vec<usize> = Vec::new();
            let mut run_beat = -1i64;
            let mut flush = |run: &mut Vec<usize>, items: &mut Vec<Item>| {
                if run.len() >= 2 {
                    for &i in run.iter() {
                        items[i].beam = beam_id;
                    }
                    beam_id += 1;
                }
                run.clear();
            };
            for i in idx {
                let it = &m.items[i];
                let beat = ((it.at + 1e-6) / win).floor() as i64;
                let beamable = !it.rest && it.kind >= 3;
                if !beamable || beat != run_beat {
                    flush(&mut run, &mut m.items);
                }
                if beamable {
                    run.push(i);
                    run_beat = beat;
                } else {
                    run_beat = -1;
                }
            }
            flush(&mut run, &mut m.items);
        }
        // the cursor's clock: every onset
        if m.clock.is_empty() {
            m.clock = vec![(0.0, m.start), (m.len, m.end)];
        }
    }
}

/// Note values for a stretch of `len` 16ths starting `pos` 16ths into a measure:
/// (kind, dots, 16ths), longest first, each starting where it reads naturally.
fn split_value(mut pos: i64, mut len: i64) -> Vec<(u8, u8, i64)> {
    // (16ths, kind, dots, alignment)
    const VALUES: [(i64, u8, u8, i64); 8] =
        [(16, 0, 0, 16), (12, 1, 1, 4), (8, 1, 0, 4), (6, 2, 1, 2), (4, 2, 0, 4), (3, 3, 1, 4), (2, 3, 0, 2), (1, 4, 0, 1)];
    let mut out = Vec::new();
    while len > 0 {
        let v = VALUES.iter().find(|v| v.0 <= len && pos % v.3 == 0).copied().unwrap_or((1, 4, 0, 1));
        out.push((v.1, v.2, v.0));
        pos += v.0;
        len -= v.0;
    }
    out
}

/// Work out printed music from a MIDI file's notes.
/// `sigs`: (quarter, beats, beat type); `keys`: (quarter, fifths); `upper`: true for right-hand notes.
pub fn from_midi(
    title: &str,
    notes: &[SongNote],
    clock: &Clock,
    sigs: &[(f64, u32, u32)],
    keys: &[(f64, i8)],
    upper: &dyn Fn(&SongNote) -> bool,
) -> Option<Score> {
    // (note, onset in 16ths, end in 16ths unrounded)
    let notes_q: Vec<(usize, i64, f64)> = notes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.ch != 9)
        .map(|(i, n)| {
            let on = ((clock.quarters(n.start) * 4.0).round() as i64).max(0);
            (i, on, (clock.quarters(n.end) * 4.0).max(on as f64 + 0.5))
        })
        .collect();
    let last = notes_q.iter().map(|n| n.2.round().max(n.1 as f64 + 1.0) as i64).max()?;
    // bars, in 16ths
    let sig_at = |q: f64| -> (u32, u32) {
        let i = sigs.partition_point(|s| s.0 <= q + 1e-6);
        if i == 0 { (4, 4) } else { (sigs[i - 1].1.max(1), sigs[i - 1].2.max(1)) }
    };
    let key_at = |q: f64| -> i8 {
        let i = keys.partition_point(|s| s.0 <= q + 1e-6);
        if i == 0 { 0 } else { keys[i - 1].1.clamp(-7, 7) }
    };
    let mut bars: Vec<(i64, i64, u32, u32)> = Vec::new(); // start, len (16ths), beats, beat type
    let mut at = 0i64;
    while at < last && bars.len() < 20_000 {
        let (b, t) = sig_at(at as f64 / 4.0);
        let len = ((b as i64 * 16) / t as i64).max(1);
        bars.push((at, len, b, t));
        at += len;
    }
    let mut score = Score { title: title.to_string(), measures: Vec::new() };
    for &(st, len, b, t) in &bars {
        let q0 = st as f64 / 4.0;
        score.measures.push(Measure {
            start: clock.secs(q0),
            end: clock.secs((st + len) as f64 / 4.0),
            beats: b,
            beat_type: t,
            fifths: key_at(q0),
            clefs: [0, 1],
            len: len as f64 / 4.0,
            ..Default::default()
        });
    }
    let bar_of = |u: i64| bars.partition_point(|b| b.0 <= u).saturating_sub(1);
    for staff in 0..2u8 {
        // chords: notes starting together
        let mut chords: Vec<(i64, f64, Vec<usize>)> = Vec::new();
        let mut mine: Vec<&(usize, i64, f64)> = notes_q.iter().filter(|n| upper(&notes[n.0]) == (staff == 0)).collect();
        mine.sort_by_key(|n| (n.1, notes[n.0].pitch));
        for n in mine {
            match chords.last_mut() {
                Some(c) if c.0 == n.1 => {
                    c.1 = c.1.max(n.2);
                    c.2.push(n.0);
                }
                _ => chords.push((n.1, n.2, vec![n.0])),
            }
        }
        // one voice: a chord lasts until the next one. Held for most of the way there is legato
        // (no rest); otherwise it ends where it rounds to.
        let chords: Vec<(i64, i64, Vec<usize>)> = (0..chords.len())
            .map(|i| {
                let (on, off_raw, idx) = chords[i].clone();
                let mut off = (off_raw.round() as i64).max(on + 1);
                if let Some(nx) = chords.get(i + 1).map(|c| c.0) {
                    off = if off_raw >= on as f64 + 0.75 * (nx - on) as f64 { nx } else { off.min(nx) };
                }
                (on, off, idx)
            })
            .collect();
        // walk the bars: rests in the gaps, chords split at bar lines and into note values
        let mut cursor = 0i64;
        let push_rest = |score: &mut Score, from: i64, to: i64| {
            let mut u = from;
            while u < to {
                let bi = bar_of(u);
                let (bs, bl, _, _) = bars[bi];
                let end = to.min(bs + bl);
                let m = &mut score.measures[bi];
                if u == bs && end == bs + bl {
                    m.items.push(Item { staff, voice: 1, at: 0.0, dur: m.len, kind: 0, rest: true, whole_bar: true, ..Default::default() });
                } else {
                    let mut p = u - bs;
                    for (kind, dots, n) in split_value(p, end - u) {
                        m.items.push(Item { staff, voice: 1, at: p as f64 / 4.0, dur: n as f64 / 4.0, kind, dots, rest: true, ..Default::default() });
                        p += n;
                    }
                }
                u = end;
            }
        };
        for (on, off, idx) in &chords {
            if *on > cursor {
                push_rest(&mut score, cursor, *on);
            }
            let mut u = *on;
            let mut first = true;
            while u < *off {
                let bi = bar_of(u);
                let (bs, bl, _, _) = bars[bi];
                let end = (*off).min(bs + bl);
                let fifths = score.measures[bi].fifths;
                let pieces = split_value(u - bs, end - u);
                let mut p = u - bs;
                for (k, (kind, dots, n)) in pieces.iter().enumerate() {
                    let last_piece = end == *off && k + 1 == pieces.len();
                    let heads = idx
                        .iter()
                        .map(|&ni| {
                            let (step, alter) = spell(notes[ni].pitch, fifths);
                            Head { pitch: notes[ni].pitch, step, alter, show_acc: false, tie: !last_piece, tied: !first, note: ni as u32 }
                        })
                        .collect();
                    score.measures[bi].items.push(Item {
                        staff,
                        voice: 1,
                        at: p as f64 / 4.0,
                        dur: *n as f64 / 4.0,
                        kind: *kind,
                        dots: *dots,
                        heads,
                        ..Default::default()
                    });
                    first = false;
                    p += n;
                }
                u = end;
            }
            cursor = *off;
        }
        let total = bars.last().map(|b| b.0 + b.1).unwrap_or(0);
        if cursor < total {
            push_rest(&mut score, cursor, total);
        }
    }
    // clefs: a left hand that stays high reads better in treble clef, a low right hand in bass
    let mut cur = [0u8, 1];
    for m in &mut score.measures {
        for st in 0..2usize {
            let p: Vec<u8> = m.items.iter().filter(|i| i.staff as usize == st).flat_map(|i| i.heads.iter().map(|h| h.pitch)).collect();
            if !p.is_empty() {
                let lo = *p.iter().min().unwrap();
                let hi = *p.iter().max().unwrap();
                let avg = p.iter().map(|&x| x as f32).sum::<f32>() / p.len() as f32;
                if cur[st] == 1 && lo >= 57 && avg >= 62.0 {
                    cur[st] = 0;
                } else if cur[st] == 0 && (hi <= 60 && avg < 57.0 || lo < 53) && !(st == 0 && hi > 64) {
                    cur[st] = 1;
                }
            }
            m.clefs[st] = cur[st];
        }
    }
    for m in &mut score.measures {
        let mut at: Vec<f64> = m.items.iter().map(|i| i.at).collect();
        at.push(0.0);
        at.push(m.len);
        at.sort_by(|a, b| a.partial_cmp(b).unwrap());
        at.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
        let q0 = clock.quarters(m.start);
        m.clock = at.iter().map(|&a| (a, clock.secs(q0 + a))).collect();
    }
    finish(&mut score);
    Some(score)
}

#[cfg(test)]
mod tests {
    #[test]
    fn transposed_keys() {
        use super::transpose_key;
        assert_eq!(transpose_key(0, 2), 2); // C -> D
        assert_eq!(transpose_key(0, -2), -2); // C -> Bb
        assert_eq!(transpose_key(-3, 3), 6); // Eb -> F#
        assert_eq!(transpose_key(1, -1), -6); // G -> Gb
        assert_eq!(transpose_key(0, 12), 0);
    }

    use super::*;

    #[test]
    fn note_values_read_naturally() {
        // a whole bar, a half from beat 3, a dotted quarter then an eighth
        assert_eq!(split_value(0, 16), vec![(0, 0, 16)]);
        assert_eq!(split_value(8, 8), vec![(1, 0, 8)]);
        assert_eq!(split_value(0, 6), vec![(2, 1, 6)]);
        // a quarter starting on the "and" is an eighth tied to an eighth
        assert_eq!(split_value(2, 4), vec![(3, 0, 2), (3, 0, 2)]);
        assert!((value_len(2, 1) - 1.5).abs() < 1e-9);
    }

    #[test]
    fn spelling_follows_the_key() {
        assert_eq!(spell(61, 2), (28, 1)); // C#4 in D major
        assert_eq!(spell(61, -3), (29, -1)); // Db4 in E flat
        assert_eq!(spell(70, 0), (34, -1)); // Bb4 in C
        assert_eq!(key_alters(2), [1, 0, 0, 1, 0, 0, 0]);
    }

    #[test]
    fn midi_rhythm_becomes_bars() {
        let clock = Clock::from_bpm(vec![(0.0, 120.0)]);
        let n = |pitch, start: f64, end: f64| SongNote { pitch, vel: 80, ch: 0, track: 0, start, end, finger: 0 };
        // C D E F as quarters (0.5 s each at 120 BPM), then a half note G tied over the bar
        let notes = vec![n(60, 0.0, 0.5), n(62, 0.5, 1.0), n(64, 1.0, 1.5), n(65, 1.5, 2.5)];
        let s = from_midi("t", &notes, &clock, &[(0.0, 4, 4)], &[], &|_| true).unwrap();
        assert_eq!(s.measures.len(), 2);
        let m0: Vec<_> = s.measures[0].items.iter().filter(|i| i.staff == 0).collect();
        assert_eq!(m0.len(), 4);
        assert!(m0[3].heads[0].tie);
        let m1: Vec<_> = s.measures[1].items.iter().filter(|i| i.staff == 0 && !i.rest).collect();
        assert!(m1[0].heads[0].tied && !m1[0].heads[0].show_acc);
        // the empty bass staff gets whole-bar rests
        assert!(s.measures[0].items.iter().any(|i| i.staff == 1 && i.whole_bar));
    }
}
