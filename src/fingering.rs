//! Finger numbers worked out for each hand when a file doesn't come with them.
//!
//! Each hand's notes become a chain of moments (a note, or a chord). A search keeps the cheapest
//! ways to finger the chain so far, remembering where every finger is and which keys are still
//! held, so a finger is never asked to be in two places. The costs follow what pianists do:
//!
//! * comfortable and widest spans between each pair of fingers, and the price of weak fingers and
//!   of a thumb or little finger on a black key (Parncutt et al. 1997, "An ergonomic model of
//!   keyboard fingering for melodic fragments")
//! * only the thumb passes under the hand (or a finger over the thumb); other fingers never cross
//! * scale runs prefer the fingering taught for that key, so F major goes 1 2 3 4 1 2 3 4 in the
//!   right hand and Bb, Eb, Ab and Db major start on a finger that keeps the thumb on white keys

use crate::song::SongNote;

/// Fill in `finger` for every note (except drums) from the hand the note belongs to.
pub fn auto(notes: &mut [SongNote], upper: &dyn Fn(&SongNote) -> bool) {
    let keys = Keys::find(notes);
    for right in [true, false] {
        let idx: Vec<usize> = (0..notes.len()).filter(|&i| notes[i].ch != 9 && upper(&notes[i]) == right).collect();
        hand(notes, &idx, right, &keys);
    }
}

pub fn is_black(p: u8) -> bool {
    matches!(p % 12, 1 | 3 | 6 | 8 | 10)
}

/// Where a key's middle is, in white-key widths (C-1 starts at 0).
pub fn key_pos(p: u8) -> f32 {
    const IN_OCTAVE: [f32; 12] = [0.5, 0.95, 1.5, 2.05, 2.5, 3.5, 3.92, 4.5, 5.0, 5.5, 6.08, 6.5];
    (p / 12) as f32 * 7.0 + IN_OCTAVE[(p % 12) as usize]
}

// ---------------------------------------------------------------------------------------------
// The key the music is in, over time

pub struct Keys {
    /// (from this time on, tonic 0..11, minor)
    spans: Vec<(f64, u8, bool)>,
}

impl Keys {
    pub fn find(notes: &[SongNote]) -> Keys {
        // Krumhansl & Kessler's key profiles
        const MAJ: [f32; 12] = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
        const MIN: [f32; 12] = [6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];
        let end = notes.iter().map(|n| n.start).fold(0.0, f64::max);
        let step = 2.0;
        let n = (end / step) as usize + 1;
        let mut hist = vec![[0f32; 12]; n];
        for x in notes.iter().filter(|x| x.ch != 9) {
            hist[((x.start / step) as usize).min(n - 1)][(x.pitch % 12) as usize] += ((x.end - x.start) as f32).clamp(0.05, 1.5);
        }
        let corr = |h: &[f32; 12], prof: &[f32; 12], tonic: usize| -> f32 {
            let (mh, mp) = (h.iter().sum::<f32>() / 12.0, prof.iter().sum::<f32>() / 12.0);
            let (mut a, mut b, mut c) = (0.0, 0.0, 0.0);
            for i in 0..12 {
                let (x, y) = (h[(i + tonic) % 12] - mh, prof[i] - mp);
                a += x * y;
                b += x * x;
                c += y * y;
            }
            if b <= 0.0 { 0.0 } else { a / (b * c).sqrt() }
        };
        // best path through the 24 keys: a change of key has to earn its keep
        let mut score = [0f32; 24];
        let mut back: Vec<[u8; 24]> = Vec::with_capacity(n);
        for i in 0..n {
            let mut h = [0f32; 12];
            for (j, hj) in hist.iter().enumerate().take((i + 5).min(n)).skip(i.saturating_sub(4)) {
                let w = 1.0 - (j as f32 - i as f32).abs() * 0.18;
                for k in 0..12 {
                    h[k] += hj[k] * w;
                }
            }
            let top = (0..24).max_by(|&a, &b| score[a].total_cmp(&score[b])).unwrap_or(0);
            let mut next = [0f32; 24];
            let mut from = [0u8; 24];
            for k in 0..24 {
                let (s, f) = if score[top] - 1.2 > score[k] { (score[top] - 1.2, top) } else { (score[k], k) };
                next[k] = s + corr(&h, if k < 12 { &MAJ } else { &MIN }, k % 12);
                from[k] = f as u8;
            }
            score = next;
            back.push(from);
        }
        let mut k = (0..24).max_by(|&a, &b| score[a].total_cmp(&score[b])).unwrap_or(0);
        let mut path = vec![0usize; n];
        for i in (0..n).rev() {
            path[i] = k;
            k = back[i][k] as usize;
        }
        let mut spans: Vec<(f64, u8, bool)> = Vec::new();
        for (i, &k) in path.iter().enumerate() {
            let s = ((k % 12) as u8, k >= 12);
            if spans.last().is_none_or(|l| (l.1, l.2) != s) {
                spans.push((if i == 0 { f64::NEG_INFINITY } else { i as f64 * step }, s.0, s.1));
            }
        }
        Keys { spans }
    }

    /// (tonic 0..11, minor) at time `t`.
    pub fn at(&self, t: f64) -> (u8, bool) {
        let i = self.spans.partition_point(|s| s.0 <= t).max(1) - 1;
        self.spans.get(i).map_or((0, false), |s| (s.1, s.2))
    }
}

/// The finger the usual scale fingering for this key puts on `pitch`, or 0 if it isn't in the
/// scale. Minor keys use the harmonic scale's fingering for both kinds of 6th and 7th.
pub fn scale_finger(tonic: u8, minor: bool, right: bool, pitch: u8) -> u8 {
    // one octave up from the tonic, seven degrees (the octave repeats the pattern)
    const RH_MAJ: [[u8; 7]; 12] = [
        [1, 2, 3, 1, 2, 3, 4], // C
        [2, 3, 1, 2, 3, 4, 1], // Db
        [1, 2, 3, 1, 2, 3, 4], // D
        [3, 1, 2, 3, 4, 1, 2], // Eb
        [1, 2, 3, 1, 2, 3, 4], // E
        [1, 2, 3, 4, 1, 2, 3], // F
        [2, 3, 4, 1, 2, 3, 1], // F#
        [1, 2, 3, 1, 2, 3, 4], // G
        [3, 4, 1, 2, 3, 1, 2], // Ab
        [1, 2, 3, 1, 2, 3, 4], // A
        [4, 1, 2, 3, 1, 2, 3], // Bb
        [1, 2, 3, 1, 2, 3, 4], // B
    ];
    const LH_MAJ: [[u8; 7]; 12] = [
        [1, 4, 3, 2, 1, 3, 2], // C (starts on 5)
        [3, 2, 1, 4, 3, 2, 1], // Db
        [1, 4, 3, 2, 1, 3, 2], // D
        [3, 2, 1, 4, 3, 2, 1], // Eb
        [1, 4, 3, 2, 1, 3, 2], // E
        [1, 4, 3, 2, 1, 3, 2], // F
        [4, 3, 2, 1, 3, 2, 1], // F#
        [1, 4, 3, 2, 1, 3, 2], // G
        [3, 2, 1, 4, 3, 2, 1], // Ab
        [1, 4, 3, 2, 1, 3, 2], // A
        [3, 2, 1, 4, 3, 2, 1], // Bb
        [1, 3, 2, 1, 4, 3, 2], // B (starts on 4)
    ];
    const RH_MIN: [[u8; 7]; 12] = [
        [1, 2, 3, 1, 2, 3, 4], // C
        [3, 4, 1, 2, 3, 1, 2], // C#
        [1, 2, 3, 1, 2, 3, 4], // D
        [3, 1, 2, 3, 4, 1, 2], // Eb
        [1, 2, 3, 1, 2, 3, 4], // E
        [1, 2, 3, 4, 1, 2, 3], // F
        [3, 4, 1, 2, 3, 1, 2], // F#
        [1, 2, 3, 1, 2, 3, 4], // G
        [3, 4, 1, 2, 3, 1, 2], // G#
        [1, 2, 3, 1, 2, 3, 4], // A
        [4, 1, 2, 3, 1, 2, 3], // Bb
        [1, 2, 3, 1, 2, 3, 4], // B
    ];
    const LH_MIN: [[u8; 7]; 12] = [
        [1, 4, 3, 2, 1, 3, 2], // C
        [3, 2, 1, 4, 3, 2, 1], // C#
        [1, 4, 3, 2, 1, 3, 2], // D
        [2, 1, 4, 3, 2, 1, 3], // Eb
        [1, 4, 3, 2, 1, 3, 2], // E
        [1, 4, 3, 2, 1, 3, 2], // F
        [4, 3, 2, 1, 3, 2, 1], // F#
        [1, 4, 3, 2, 1, 3, 2], // G
        [3, 2, 1, 4, 3, 2, 1], // G#
        [1, 4, 3, 2, 1, 3, 2], // A
        [2, 1, 3, 2, 1, 4, 3], // Bb
        [1, 3, 2, 1, 4, 3, 2], // B
    ];
    let rel = (pitch + 12 - tonic % 12) % 12;
    let degree = if minor {
        match rel {
            0 => 0,
            2 => 1,
            3 => 2,
            5 => 3,
            7 => 4,
            8 | 9 => 5,
            10 | 11 => 6,
            _ => return 0,
        }
    } else {
        match rel {
            0 => 0,
            2 => 1,
            4 => 2,
            5 => 3,
            7 => 4,
            9 => 5,
            11 => 6,
            _ => return 0,
        }
    };
    let t = match (minor, right) {
        (false, true) => &RH_MAJ,
        (false, false) => &LH_MAJ,
        (true, true) => &RH_MIN,
        (true, false) => &LH_MIN,
    };
    t[(tonic % 12) as usize][degree]
}

// ---------------------------------------------------------------------------------------------
// The search

struct Moment {
    /// Note indices, rising along the hand (thumb side first): pitch up for the right hand, down for the left.
    notes: Vec<usize>,
    start: f64,
    /// Finger the key's scale fingering wants here (0 = not in a scale run).
    book: u8,
}

/// Spans in semitones between two fingers a < b, thumb side to little-finger side:
/// (least comfortable, least relaxed, most relaxed, most comfortable, widest reach).
fn span(a: u8, b: u8) -> (i32, i32, i32, i32, i32) {
    match (a, b) {
        (1, 2) => (-3, 1, 5, 8, 10),
        (1, 3) => (-2, 3, 7, 10, 12),
        (1, 4) => (-1, 5, 9, 12, 14),
        (1, 5) => (1, 7, 10, 13, 15),
        (2, 3) => (1, 1, 2, 3, 5),
        (2, 4) => (1, 3, 4, 5, 7),
        (2, 5) => (2, 5, 6, 8, 10),
        (3, 4) => (1, 1, 2, 2, 4),
        (3, 5) => (1, 3, 4, 5, 7),
        _ => (1, 1, 2, 3, 5), // 4-5
    }
}

/// The widest two notes one hand can hold down together, in semitones.
pub const REACH: i32 = 15;

/// Whether fingers `a` and `b` of one hand can hold keys `d` semitones apart (+ = b's key is
/// further toward the little finger than a's).
pub fn holds(a: u8, b: u8, d: i32) -> bool {
    let (a, b, d) = if a < b { (a, b, d) } else { (b, a, -d) };
    let (_, _, _, comfortable, reach) = span(a, b);
    d <= (comfortable + reach) / 2 && (d > 0 || (a == 1 && b < 5 && d >= -4))
}

/// Cost of fingers a < b being `d` semitones apart (+ = toward the little finger).
fn stretch(a: u8, b: u8, d: i32) -> f32 {
    let (cmin, rmin, rmax, cmax, reach) = span(a, b);
    let k = if a == 1 { 0.35 } else { 0.7 };
    (rmin - d).max(0) as f32 * k
        + (d - rmax).max(0) as f32 * k
        + (cmin - d).max(0) as f32 * 1.0
        + (d - cmax).max(0) as f32 * 1.0
        + (d - reach).max(0) as f32 * 4.0
}

/// Where each finger sits relative to the middle finger when the hand is relaxed, in white keys.
const REST: [f32; 5] = [-2.0, -1.0, 0.0, 1.0, 2.0];

#[derive(Clone, Copy, Default)]
struct Finger {
    /// key, mirrored for the left hand so + is toward the little finger
    key: i32,
    pos: f32,
    black: bool,
    on: f64,
    off: f64,
    used: bool,
}

#[derive(Clone)]
struct State {
    f: [Finger; 5],
    /// where the hand is: the middle finger's resting place, in white keys
    at: f32,
    cost: f32,
    back: usize,
    pick: u8,
}

fn hand(notes: &mut [SongNote], idx: &[usize], right: bool, keys: &Keys) {
    let key = |p: u8| if right { p as i32 } else { -(p as i32) };
    let pos = |p: u8| if right { key_pos(p) } else { -key_pos(p) };
    // moments: notes starting within 40 ms of each other
    let mut moments: Vec<Moment> = Vec::new();
    for &i in idx {
        let n = &notes[i];
        match moments.last_mut() {
            Some(m) if n.start - m.start < 0.04 => {
                if !m.notes.iter().any(|&j| notes[j].pitch == n.pitch) {
                    m.notes.push(i);
                }
            }
            _ => moments.push(Moment { notes: vec![i], start: n.start, book: 0 }),
        }
    }
    for m in &mut moments {
        m.notes.sort_by_key(|&i| key(notes[i].pitch));
        if m.notes.len() > 5 {
            // more notes than fingers: the outer ones matter most
            let (a, b) = (m.notes[..2].to_vec(), m.notes[m.notes.len() - 3..].to_vec());
            m.notes = [a, b].concat();
        }
    }
    mark_scales(notes, &mut moments, right, keys);

    // fingerings of k notes: rising finger numbers along the hand, as bit masks
    let masks: Vec<Vec<u8>> = (0..=5).map(|k| (0u8..32).filter(|m| m.count_ones() as usize == k).collect()).collect();
    const BEAM: usize = 72;
    let mut layers: Vec<Vec<State>> = Vec::with_capacity(moments.len());
    for (mi, m) in moments.iter().enumerate() {
        let first = [State { f: Default::default(), at: f32::NAN, cost: 0.0, back: usize::MAX, pick: 0 }];
        let prev: &[State] = if mi == 0 { &first } else { &layers[mi - 1] };
        let since = if mi == 0 { 10.0 } else { m.start - moments[mi - 1].start };
        let mut next: Vec<State> = Vec::with_capacity(prev.len() * 6);
        for (pi, st) in prev.iter().enumerate() {
            for &mask in &masks[m.notes.len()] {
                let mut fs = [0u8; 5];
                let mut k = 0;
                for b in 0..5u8 {
                    if mask >> b & 1 == 1 {
                        fs[k] = b + 1;
                        k += 1;
                    }
                }
                let fs = &fs[..k];
                let mut s = st.clone();
                s.back = pi;
                s.pick = mask;
                s.cost += place(notes, m, fs, st, &mut s, since, &key, &pos);
                next.push(s);
            }
        }
        next.sort_by(|a, b| a.cost.total_cmp(&b.cost));
        // keep one way to reach each arrangement of the hand
        let mut seen: Vec<[i32; 6]> = Vec::with_capacity(BEAM);
        next.retain(|s| {
            if seen.len() >= BEAM {
                return false;
            }
            let mut sig = [s.pick as i32, 0, 0, 0, 0, 0];
            for (i, f) in s.f.iter().enumerate() {
                sig[i + 1] = if f.used && (f.off > m.start || f.on > m.start - 0.6) { f.key } else { 999 };
            }
            if seen.contains(&sig) {
                false
            } else {
                seen.push(sig);
                true
            }
        });
        layers.push(next);
    }
    // walk back from the cheapest end
    let mut at = 0;
    for (mi, m) in moments.iter().enumerate().rev() {
        let s = &layers[mi][at];
        let mut k = 0;
        for b in 0..5u8 {
            if s.pick >> b & 1 == 1 {
                notes[m.notes[k]].finger = b + 1;
                k += 1;
            }
        }
        at = s.back;
    }
}

/// Cost of playing moment `m` with fingers `fs` from state `st`; updates `s` to the new state.
#[allow(clippy::too_many_arguments)]
fn place(notes: &[SongNote], m: &Moment, fs: &[u8], st: &State, s: &mut State, since: f64, key: &dyn Fn(u8) -> i32, pos: &dyn Fn(u8) -> f32) -> f32 {
    let t = m.start;
    // moving the hand is free when there's time for it
    let hurry = (0.45 / since.max(0.05)).clamp(0.25, 1.6) as f32;
    let single = fs.len() == 1;
    let mut c = 0.0;
    let mut at = 0.0;
    for (w, &f) in fs.iter().enumerate() {
        let p = notes[m.notes[w]].pitch;
        let (x, black) = (key(p), is_black(p));
        at += pos(p) - REST[f as usize - 1];
        // weak fingers, and short fingers on black keys
        c += match f {
            4 => 0.35,
            5 => 0.25,
            _ => 0.0,
        };
        if black && f == 1 {
            c += if single { 1.6 } else { 0.8 };
        }
        if black && f == 5 {
            c += if single { 0.7 } else { 0.3 };
        }
        // the rest of this chord
        if w > 0 {
            let wide = pos(p) - pos(notes[m.notes[w - 1]].pitch) - (f - fs[w - 1]) as f32;
            c += wide.abs() * 0.3; // a relaxed hand has one finger per white key
            c += stretch(fs[w - 1], f, x - key(notes[m.notes[w - 1]].pitch)) * 1.1;
            if w > 1 {
                c += stretch(fs[0], f, x - key(notes[m.notes[0]].pitch)) * 0.5;
            }
        }
        for g in 1..=5u8 {
            let o = &st.f[g as usize - 1];
            if !o.used {
                continue;
            }
            let held = o.off > t + 0.03;
            let recent = t - o.on < since + 0.045; // struck in the moment just before
            if !held && !recent {
                continue;
            }
            let d = x - o.key;
            if f == g {
                if d != 0 {
                    // the same finger on another key: it has to let go and jump
                    c += if t - o.on < 0.1 { 15.0 } else if held { 5.0 } else { (2.6 + d.abs().min(12) as f32 * 0.12) * hurry.min(1.0) };
                }
                continue;
            }
            if d == 0 {
                // the same key with another finger
                c += if held { 6.0 } else { 0.9 };
                continue;
            }
            let k = if held { 1.0 } else { 0.8 * hurry.min(1.0) };
            let (lo, hi, up) = if g < f { (g, f, d) } else { (f, g, -d) };
            if up > 0 {
                let wide = (pos(p) - o.pos).abs() - (hi - lo) as f32;
                c += (wide.abs() * 0.25).min(1.0) * k;
                let far = if held { 1.0 } else { hurry.min(1.0) };
                c += stretch(lo, hi, up).min(if held { 4.0 } else { 7.0 }) * k * far;
                if (lo, hi) == (3, 4) || (lo, hi) == (4, 5) {
                    c += 0.12;
                }
            } else if lo == 1 && hi < 5 && -up <= 5 {
                // the thumb passes under, or a finger goes over it
                let (thumb_black, other_black) = if f == 1 { (black, o.black) } else { (o.black, black) };
                c += 1.0 + (-up) as f32 * 0.25;
                c += match (thumb_black, other_black) {
                    (true, false) => 2.5,
                    (true, true) => 1.0,
                    (false, true) => -0.3,
                    _ => 0.0,
                };
                if !single {
                    c += 1.5;
                }
                c += if held { 1.0 } else { 0.0 };
            } else {
                // fingers crossing over each other: only if the hand has time to lift and move
                c += if held { 12.0 } else if since > 0.6 { 1.5 } else { 11.0 * hurry.clamp(0.7, 1.0) };
            }
        }
        // a leap to a single note: land on the outside of the hand going out, the inside coming in
        if single && st.at.is_finite() {
            let d = pos(p) - st.at;
            if d.abs() > 6.0 {
                c += if d > 0.0 { [2.0, 1.2, 0.7, 0.2, 0.0] } else { [0.0, 0.2, 0.6, 1.2, 1.5] }[f as usize - 1];
            }
        }
        if m.book != 0 && f != m.book {
            // the little finger may end a run where the pattern has a thumb
            c += if (f == 5 && (m.book == 1 || m.book == 4)) || (f == 1 && m.book == 4) { 0.5 } else { 1.8 };
        }
    }
    at /= fs.len() as f32;
    if st.at.is_finite() {
        // a hand that stays put is steadier than one that keeps shifting
        let mv = (at - st.at).abs();
        c += ((mv - 0.6).max(0.0) * 0.35).min(2.5) * hurry;
    }
    s.at = if st.at.is_finite() && single { st.at + (at - st.at) * 0.8 } else { at };
    for (w, &f) in fs.iter().enumerate() {
        let n = &notes[m.notes[w]];
        s.f[f as usize - 1] = Finger { key: key(n.pitch), pos: pos(n.pitch), black: is_black(n.pitch), on: t, off: n.end, used: true };
    }
    c
}

/// Find stretches of five or more single notes moving by step the same way, all in the key.
fn mark_scales(notes: &[SongNote], moments: &mut [Moment], right: bool, keys: &Keys) {
    let n = moments.len();
    let single = |m: &Moment| if m.notes.len() == 1 { Some(notes[m.notes[0]].pitch as i32) } else { None };
    let mut a = 0;
    while a < n {
        let mut b = a;
        let mut dir = 0;
        while b + 1 < n {
            let (Some(x), Some(y)) = (single(&moments[b]), single(&moments[b + 1])) else { break };
            let d = y - x;
            if d == 0 || d.abs() > 3 || (dir != 0 && d.signum() != dir) || moments[b + 1].start - moments[b].start > 0.8 {
                break;
            }
            dir = d.signum();
            b += 1;
        }
        if b - a >= 5 {
            let (tonic, minor) = keys.at(moments[(a + b) / 2].start);
            for m in &mut moments[a..=b] {
                let p = notes[m.notes[0]].pitch;
                m.book = scale_finger(tonic, minor, right, p);
            }
        }
        a = b.max(a + 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(pitches: &[u8], track: u8) -> Vec<SongNote> {
        pitches
            .iter()
            .enumerate()
            .map(|(i, &p)| SongNote { pitch: p, vel: 80, ch: 0, track, start: i as f64 * 0.4, end: i as f64 * 0.4 + 0.38, finger: 0 })
            .collect()
    }

    fn fingers(n: &[SongNote]) -> Vec<u8> {
        n.iter().map(|n| n.finger).collect()
    }

    #[test]
    fn five_finger_position() {
        let mut n = line(&[60, 62, 64, 65, 67, 65, 64, 62, 60], 0);
        auto(&mut n, &|_| true);
        assert_eq!(fingers(&n), vec![1, 2, 3, 4, 5, 4, 3, 2, 1]);
    }

    #[test]
    fn scale_passes_the_thumb_under() {
        let mut n = line(&[60, 62, 64, 65, 67, 69, 71, 72], 0);
        auto(&mut n, &|_| true);
        let f = fingers(&n);
        assert_eq!(f[0], 1);
        assert_eq!(*f.last().unwrap(), 5);
        // exactly one thumb crossing, onto the F or the G
        assert_eq!(f.iter().filter(|&&x| x == 1).count(), 2, "{f:?}");
    }

    /// Two octaves up and down in every key, against the fingerings taught for them.
    #[test]
    fn scales_use_the_usual_fingerings() {
        for tonic in 0..12u8 {
            for minor in [false, true] {
                let steps: [u8; 7] = if minor { [0, 2, 3, 5, 7, 8, 11] } else { [0, 2, 4, 5, 7, 9, 11] };
                for right in [true, false] {
                    let base = if right { 60 } else { 36 } + tonic;
                    let mut p: Vec<u8> = (0..2).flat_map(|o| steps.iter().map(move |s| base + o * 12 + s)).collect();
                    p.push(base + 24);
                    let down: Vec<u8> = p.iter().rev().skip(1).copied().collect();
                    p.extend(down);
                    let mut n = line(&p, 0);
                    for (i, x) in n.iter_mut().enumerate() {
                        x.start = i as f64 * 0.15;
                        x.end = x.start + 0.15;
                    }
                    auto(&mut n, &|_| right);
                    let bad = n.iter().enumerate().filter(|(i, x)| {
                        let want = scale_finger(tonic, minor, right, x.pitch);
                        let turn = *i < 2 || *i + 2 >= p.len() || (i.abs_diff(p.len() / 2)) < 2;
                        x.finger != want && !(turn && x.finger != 1 || turn && want != 1)
                    });
                    assert_eq!(bad.count(), 0, "tonic {tonic} minor {minor} right {right}: {:?}", fingers(&n));
                    // the thumb stays off the black keys
                    assert!(n.iter().all(|x| x.finger != 1 || !is_black(x.pitch)), "{:?}", fingers(&n));
                }
            }
        }
    }

    /// A held key keeps its finger: the notes under it use the others, in order.
    #[test]
    fn held_notes_keep_their_finger() {
        let mut n = line(&[79, 72, 74, 76, 74, 72], 0);
        n[0].end = 3.0;
        auto(&mut n, &|_| true);
        let f = fingers(&n);
        assert_eq!(f[0], 5, "{f:?}");
        assert!(f[1..].iter().all(|&x| x < 5), "{f:?}");
        assert!(f[1] < f[2] && f[2] < f[3], "{f:?}");
    }

    #[test]
    fn left_hand_mirrors() {
        // C3 G3 C3 under the left hand: little finger on the low C, thumb on the G
        let mut n = line(&[48, 55, 48], 1);
        auto(&mut n, &|_| false);
        assert_eq!(fingers(&n), vec![5, 1, 5]);
        // a C major triad in the left hand: 5 3 1 from the bottom
        let mut c: Vec<SongNote> = [48u8, 52, 55].iter().map(|&p| SongNote { pitch: p, vel: 80, ch: 0, track: 1, start: 0.0, end: 1.0, finger: 0 }).collect();
        auto(&mut c, &|_| false);
        assert_eq!(fingers(&c), vec![5, 3, 1]);
    }
}

#[cfg(test)]
mod compare {
    /// How close the automatic fingering gets to the free songs' written fingering.
    #[test]
    #[ignore]
    fn against_free_songs() {
        for e in std::fs::read_dir("assets/songs").unwrap() {
            let p = e.unwrap().path();
            if p.extension().is_some_and(|x| x == "musicxml") {
                let s = crate::song::Song::load(&p).unwrap();
                let mut auto = s.notes.clone();
                super::auto(&mut auto, &|n| n.track == 0);
                let same = auto.iter().zip(&s.notes).filter(|(a, b)| a.finger == b.finger).count();
                println!("{}: {same}/{} match", p.display(), s.notes.len());
                for hand in [0u8, 1] {
                    let f: String = s.notes.iter().filter(|n| n.track == hand).take(40).map(|n| (b'0' + n.finger) as char).collect();
                    let a: String = auto.iter().zip(&s.notes).filter(|(_, n)| n.track == hand).take(40).map(|(n, _)| (b'0' + n.finger) as char).collect();
                    println!("  file {f}\n  auto {a}");
                }
            }
        }
    }
}
