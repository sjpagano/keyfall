//! Turns the notes of a file into a performance: the way a pianist would play them.
//!
//! The file says which keys and roughly when. This works out the rest:
//!
//! 1. **Hands**: who plays what, so that each hand can reach it.
//! 2. **Voices**: which notes are the tune, which are the bass and which fill in the harmony.
//! 3. **Phrases**: where the tune breathes, and the note each phrase leads to.
//! 4. **Interest**: how predictable each note is, given everything heard so far in the piece. A
//!    pattern that keeps repeating sinks into the background; something new comes forward.
//! 5. **Touch**: loudness from all of the above, tune over accompaniment, phrases that grow and
//!    fall away, long notes that sing and endings that are let go gently.
//! 6. **Time**: phrases that lean forward and relax, the tune a hair ahead of its chords.
//! 7. **Legato and pedal**: fingers join the tune's notes; the pedal is used only where fingers
//!    can't hold what should ring, is changed just after each new harmony, and lifts for rests.

use crate::fingering::{self, REACH};
use crate::song::{Song, SongEvent, SongNote};
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    Melody,
    Bass,
    Inner,
}

#[derive(Clone, Debug)]
pub struct Note {
    pub pitch: u8,
    pub vel: f32,
    /// key goes down / comes up, in seconds
    pub on: f64,
    pub off: f64,
    /// how long the music wants it to sound (the pedal takes over when the finger has to leave)
    pub ring: f64,
    pub right: bool,
    pub finger: u8,
    pub role: Role,
    /// how surprising the note is: about -1 (heard it many times) to 1 (new)
    pub interest: f32,
    file_vel: f32,
}

#[derive(Clone, Debug, Default)]
pub struct Phrase {
    pub start: f64,
    pub end: f64,
    /// where it leads to
    pub peak: f64,
}

/// What the performance did, for the log and for checking.
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub notes: usize,
    pub dropped: usize,
    pub phrases: usize,
    /// average loudness (MIDI velocity) of the tune and of everything else
    pub melody_vel: f32,
    pub other_vel: f32,
    /// share of the time the pedal is down, and how often it changes per minute
    pub pedal_share: f32,
    pub pedal_changes: f32,
}

pub struct Performance {
    pub notes: Vec<Note>,
    #[cfg_attr(not(test), allow(dead_code))]
    pub phrases: Vec<Phrase>,
    /// pedal down / up times
    pub pedal: Vec<(f64, f64)>,
    pub beats: Vec<(f64, bool)>,
    pub duration: f64,
    pub report: Report,
}

#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// 0 = exactly as written, 1 = as described above, more = exaggerated
    pub expression: f32,
    /// longest excerpt in seconds, 0 = the whole piece
    pub max_secs: f64,
    /// where the excerpt starts, None = pick the best part
    pub from: Option<f64>,
}
impl Default for Options {
    fn default() -> Self {
        Self { expression: 1.0, max_secs: 0.0, from: Some(0.0) }
    }
}

pub fn perform(song: &Song, upper: &dyn Fn(&SongNote) -> bool, opt: &Options) -> Result<Performance, String> {
    let ex = opt.expression.clamp(0.0, 1.6);
    let (mut notes, mut dropped) = clean(song);
    if notes.is_empty() {
        return Err("this file has no piano notes".into());
    }
    let grid = Grid::new(&song.beats, notes.iter().map(|n| n.ring).fold(0.0, f64::max));
    let written: HashMap<(u64, u8), (bool, u8)> = song.notes.iter().map(|n| ((n.start.to_bits(), n.pitch), (upper(n), if song.file_fingers { n.finger } else { 0 }))).collect();
    split_hands(&mut notes, &written);
    dropped += fit_hands(&mut notes);

    find_voices(&mut notes, &grid);
    let phrases = find_phrases(&notes, &grid);
    find_interest(&mut notes);

    // the part to play
    let (from, to) = excerpt(&notes, &phrases, &grid, opt);
    notes.retain(|n| n.on >= from - 1e-6 && n.on < to - 1e-6);
    if notes.is_empty() {
        return Err("no notes in the chosen part".into());
    }
    for n in &mut notes {
        n.ring = n.ring.min(to.max(n.on + 0.1));
        n.off = n.off.min(n.ring);
    }
    let phrases: Vec<Phrase> = phrases.into_iter().filter(|p| p.end > from + 0.05 && p.start < to - 0.05).collect();

    set_fingers(&mut notes, &written);
    touch(&mut notes, &phrases, &grid, ex);
    articulate(&mut notes, &phrases, &grid, ex);
    let warp = Warp::new(&notes, &phrases, &grid, from, to, ex);
    for n in &mut notes {
        (n.on, n.off, n.ring) = (warp.at(n.on), warp.at(n.off), warp.at(n.ring));
    }
    let phrases: Vec<Phrase> = phrases.iter().map(|p| Phrase { start: warp.at(p.start), end: warp.at(p.end), peak: warp.at(p.peak) }).collect();
    let beats: Vec<(f64, bool)> = grid.beats.iter().filter(|b| b.0 >= from - 1e-6 && b.0 <= to).map(|b| (warp.at(b.0), b.1)).collect();
    spread(&mut notes, ex);
    leaps(&mut notes);
    settle(&mut notes);
    let pedal = pedal(&mut notes, &beats, &phrases);
    settle(&mut notes);

    let duration = notes.iter().map(|n| n.off.max(n.on)).chain(pedal.iter().map(|p| p.1)).fold(0.0, f64::max);
    let mean = |m: bool| {
        let v: Vec<f32> = notes.iter().filter(|n| (n.role == Role::Melody) == m).map(|n| n.vel).collect();
        v.iter().sum::<f32>() / v.len().max(1) as f32
    };
    let report = Report {
        notes: notes.len(),
        dropped,
        phrases: phrases.len(),
        melody_vel: mean(true),
        other_vel: mean(false),
        pedal_share: (pedal.iter().map(|p| p.1 - p.0).sum::<f64>() / duration.max(0.1)) as f32,
        pedal_changes: (pedal.len() as f64 * 60.0 / duration.max(1.0)) as f32,
    };
    Ok(Performance { notes, phrases, pedal, beats, duration, report })
}

impl Performance {
    /// As a song the player, the synth and the scene understand.
    pub fn song(&self, name: &str) -> Song {
        let mut ev: Vec<(f64, u8, [u8; 3])> = Vec::with_capacity(self.notes.len() * 2 + self.pedal.len() * 2);
        for n in &self.notes {
            let ch = if n.right { 0 } else { 1 };
            ev.push((n.on, 2, [0x90 | ch, n.pitch, n.vel.round().clamp(1.0, 127.0) as u8]));
            ev.push((n.off, 0, [0x80 | ch, n.pitch, 0]));
        }
        for &(a, b) in &self.pedal {
            for ch in 0..2u8 {
                ev.push((a, 1, [0xB0 | ch, 64, 127]));
                ev.push((b, 1, [0xB0 | ch, 64, 0]));
            }
        }
        ev.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let events = ev.iter().map(|e| SongEvent { t: e.0, bytes: e.2, track: e.2[0] & 0x0F }).collect();
        let notes = self
            .notes
            .iter()
            .map(|n| {
                let ch = if n.right { 0 } else { 1 };
                SongNote { pitch: n.pitch, vel: n.vel.round().clamp(1.0, 127.0) as u8, ch, track: ch, start: n.on, end: n.off, finger: n.finger }
            })
            .collect();
        let mut s = Song::from_parts(name.into(), events, notes, self.duration, self.beats.clone());
        s.file_fingers = true;
        s
    }
}

// ---------------------------------------------------------------------------------------------
// The beat

struct Grid {
    beats: Vec<(f64, bool)>,
}

impl Grid {
    fn new(beats: &[(f64, bool)], end: f64) -> Grid {
        if beats.len() >= 4 {
            return Grid { beats: beats.to_vec() };
        }
        Grid { beats: (0..(end / 0.5) as usize + 8).map(|i| (i as f64 * 0.5, i % 4 == 0)).collect() }
    }
    /// beats since the start (fractional)
    fn beat(&self, t: f64) -> f64 {
        let i = self.beats.partition_point(|b| b.0 <= t).clamp(1, self.beats.len() - 1) - 1;
        let (a, b) = (self.beats[i].0, self.beats[i + 1].0);
        i as f64 + (t - a) / (b - a).max(1e-6)
    }
    fn len_at(&self, t: f64) -> f64 {
        let i = self.beats.partition_point(|b| b.0 <= t).clamp(1, self.beats.len() - 1) - 1;
        (self.beats[i + 1].0 - self.beats[i].0).max(0.05)
    }
    /// 1 on the first beat of a bar, 0.5 on a beat, less in between
    fn strength(&self, t: f64) -> f32 {
        let b = self.beat(t + 0.01);
        let f = b.fract();
        if f < 0.06 {
            if self.beats.get(b as usize).is_some_and(|x| x.1) { 1.0 } else { 0.5 }
        } else if (f - 0.5).abs() < 0.06 {
            0.2
        } else {
            0.0
        }
    }
    fn bar_secs(&self, t: f64) -> f64 {
        let i = self.beats.partition_point(|b| b.0 <= t + 0.01);
        let a = self.beats[..i].iter().rposition(|b| b.1);
        let b = self.beats[i..].iter().position(|b| b.1).map(|k| k + i);
        match (a, b) {
            (Some(a), Some(b)) => self.beats[b].0 - self.beats[a].0,
            _ => self.len_at(t) * 4.0,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Hands

/// The piano's notes, without drums, doubled notes, or notes off the keyboard.
fn clean(song: &Song) -> (Vec<Note>, usize) {
    // where the file's own pedal keeps notes ringing
    let mut downs: Vec<(f64, f64)> = Vec::new();
    let mut since = None;
    for e in song.events.iter().filter(|e| e.bytes[0] & 0xF0 == 0xB0 && e.bytes[1] == 64) {
        match (since, e.bytes[2] >= 64) {
            (None, true) => since = Some(e.t),
            (Some(a), false) => {
                downs.push((a, e.t));
                since = None;
            }
            _ => {}
        }
    }
    if let Some(a) = since {
        downs.push((a, song.duration));
    }
    let mut out: Vec<Note> = Vec::new();
    let mut dropped = 0;
    let mut last: [Option<usize>; 128] = [None; 128];
    let mut sorted: Vec<&SongNote> = song.notes.iter().filter(|n| n.ch != 9).collect();
    sorted.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.pitch.cmp(&b.pitch)));
    for n in sorted {
        if !(21..=108).contains(&n.pitch) {
            dropped += 1;
            continue;
        }
        let i = downs.partition_point(|d| d.1 <= n.end);
        let ring = match downs.get(i) {
            Some(d) if d.0 <= n.end => d.1,
            _ => n.end,
        };
        if let Some(j) = last[n.pitch as usize] {
            let o: &mut Note = &mut out[j];
            if n.start - o.on < 0.045 {
                // the same key twice at once: one note
                o.off = o.off.max(n.end);
                o.ring = o.ring.max(ring);
                o.file_vel = o.file_vel.max(n.vel as f32);
                continue;
            }
            o.off = o.off.min(n.start - 0.03).max(o.on + 0.03);
            o.ring = o.ring.min(n.start);
        }
        last[n.pitch as usize] = Some(out.len());
        out.push(Note {
            pitch: n.pitch,
            vel: n.vel as f32,
            file_vel: n.vel as f32,
            on: n.start,
            off: n.end.max(n.start + 0.03),
            ring: ring.max(n.start + 0.03),
            right: true,
            finger: 0,
            role: Role::Inner,
            interest: 0.0,
        });
    }
    (out, dropped)
}

/// Groups of notes that start together: ranges into the (sorted) notes.
fn moments(notes: &[Note]) -> Vec<std::ops::Range<usize>> {
    let mut out: Vec<std::ops::Range<usize>> = Vec::new();
    for i in 0..notes.len() {
        match out.last_mut() {
            Some(r) if notes[i].on - notes[r.start].on < 0.04 => r.end = i + 1,
            _ => out.push(i..i + 1),
        }
    }
    out
}

/// Which hand plays each note: the file's own two parts where a hand can reach them, otherwise
/// the split that keeps both hands compact and moving least.
fn split_hands(notes: &mut [Note], written: &HashMap<(u64, u8), (bool, u8)>) {
    let ms = moments(notes);
    #[derive(Clone)]
    struct St {
        /// middle of the left and right hand (semitones)
        at: [f32; 2],
        /// highest left / lowest right note held, and when they end: keeps hands from crossing
        cost: f32,
        back: usize,
        pick: u32,
    }
    let mut layers: Vec<Vec<St>> = Vec::with_capacity(ms.len());
    for (mi, r) in ms.iter().enumerate() {
        let mut order: Vec<usize> = r.clone().collect();
        order.sort_by_key(|&i| notes[i].pitch);
        let k = order.len();
        let file: Vec<Option<bool>> = order.iter().map(|&i| written.get(&(notes[i].on.to_bits(), notes[i].pitch)).map(|w| w.0)).collect();
        // splits: the lowest j notes to the left hand; and the file's own way
        let mut picks: Vec<u32> = (0..=k.min(31)).map(|j| if j >= 32 { u32::MAX } else { ((1u64 << j) - 1) as u32 }).collect(); // bit = left hand
        let own = file.iter().enumerate().fold(0u32, |a, (b, f)| if *f == Some(false) && b < 32 { a | 1 << b } else { a });
        if !picks.contains(&own) {
            picks.push(own);
        }
        let prev = if mi == 0 { vec![St { at: [48.0, 72.0], cost: 0.0, back: 0, pick: 0 }] } else { layers[mi - 1].clone() };
        let gap = if mi == 0 { 1.0 } else { (notes[r.start].on - notes[ms[mi - 1].start].on) as f32 };
        let mut next: Vec<St> = Vec::new();
        for (pi, st) in prev.iter().enumerate() {
            for &pick in &picks {
                let mut c = 0.0;
                let mut at = st.at;
                for (h, left) in [(0usize, true), (1, false)] {
                    let ps: Vec<f32> = order.iter().enumerate().filter(|(b, _)| (pick >> (*b).min(31) & 1 == 1) == left).map(|(_, &i)| notes[i].pitch as f32).collect();
                    if ps.is_empty() {
                        continue;
                    }
                    let (lo, hi) = (ps[0], ps[ps.len() - 1]);
                    c += (hi - lo - 12.0).max(0.0) * 0.5 + (hi - lo - REACH as f32).max(0.0) * 3.0;
                    c += (ps.len() as f32 - 5.0).max(0.0) * 8.0;
                    let mid = (lo + hi) * 0.5;
                    let mv = (mid - st.at[h]).abs();
                    c += (mv - 4.0).max(0.0) * 0.06 / gap.clamp(0.15, 1.5);
                    // a hand far from its side of the keyboard
                    c += if left { (mid - 64.0).max(0.0) * 0.12 } else { (55.0 - mid).max(0.0) * 0.12 };
                    at[h] = mid;
                }
                for (b, f) in file.iter().enumerate() {
                    let left = pick >> b.min(31) & 1 == 1;
                    if f.is_some_and(|right| right == left) {
                        c += 2.2;
                    }
                }
                if at[0] > at[1] {
                    c += 1.5;
                }
                next.push(St { at, cost: st.cost + c, back: pi, pick });
            }
        }
        next.sort_by(|a, b| a.cost.total_cmp(&b.cost));
        next.truncate(24);
        layers.push(next);
    }
    let mut at = 0;
    for (mi, r) in ms.iter().enumerate().rev() {
        let st = &layers[mi][at];
        let mut order: Vec<usize> = r.clone().collect();
        order.sort_by_key(|&i| notes[i].pitch);
        for (b, &i) in order.iter().enumerate() {
            notes[i].right = st.pick >> b.min(31) & 1 == 0;
        }
        at = st.back;
    }
}

/// Make each hand's part playable: at most five notes at once, no wider than a hand; a finger lets
/// a held key go when the hand has to be somewhere else (the pedal keeps it ringing).
fn fit_hands(notes: &mut Vec<Note>) -> usize {
    let ms = moments(notes);
    let mut kill = vec![false; notes.len()];
    for right in [false, true] {
        let mut held: Vec<usize> = Vec::new();
        for r in &ms {
            let t = notes[r.start].on;
            let mut new: Vec<usize> = r.clone().filter(|&i| notes[i].right == right).collect();
            if new.is_empty() {
                continue;
            }
            new.sort_by_key(|&i| notes[i].pitch);
            // too many: first drop notes doubled an octave away, then the middle ones
            while new.len() > 5 {
                let inner = 1..new.len() - 1;
                let dbl = inner.clone().find(|&k| new.iter().enumerate().any(|(j, &o)| j != k && notes[o].pitch % 12 == notes[new[k]].pitch % 12));
                let k = dbl.unwrap_or(new.len() / 2);
                kill[new.remove(k)] = true;
            }
            held.retain(|&i| notes[i].off > t + 0.02);
            // let go of what's in the way, oldest first
            loop {
                let all: Vec<u8> = held.iter().chain(new.iter()).map(|&i| notes[i].pitch).collect();
                let (lo, hi) = (*all.iter().min().unwrap() as i32, *all.iter().max().unwrap() as i32);
                if held.is_empty() || (all.len() <= 5 && hi - lo <= REACH - 1) {
                    break;
                }
                // prefer the note farthest from the new ones
                let mid = new.iter().map(|&i| notes[i].pitch as f32).sum::<f32>() / new.len() as f32;
                let far = (0..held.len()).max_by(|&a, &b| (notes[held[a]].pitch as f32 - mid).abs().total_cmp(&(notes[held[b]].pitch as f32 - mid).abs())).unwrap();
                let i = held.swap_remove(far);
                notes[i].off = (t - 0.02).max(notes[i].on + 0.05);
            }
            held.extend(&new);
        }
    }
    let mut it = kill.iter();
    notes.retain(|_| !*it.next().unwrap());
    kill.iter().filter(|k| **k).count()
}

/// Finger numbers: the file's own where it has them, otherwise worked out.
fn set_fingers(notes: &mut [Note], written: &HashMap<(u64, u8), (bool, u8)>) {
    let mut sn: Vec<SongNote> = notes
        .iter()
        .map(|n| SongNote { pitch: n.pitch, vel: 80, ch: 0, track: n.right as u8, start: n.on, end: n.off, finger: 0 })
        .collect();
    fingering::auto(&mut sn, &|n| n.track == 1);
    for (n, s) in notes.iter_mut().zip(&sn) {
        n.finger = s.finger.max(1);
    }
    if written.values().any(|w| w.1 > 0) {
        // a chord takes the written fingers only if they make sense together
        for r in moments(notes) {
            for right in [false, true] {
                let mut v: Vec<(usize, u8)> = r
                    .clone()
                    .filter(|&i| notes[i].right == right)
                    .filter_map(|i| written.get(&(notes[i].on.to_bits(), notes[i].pitch)).filter(|w| w.0 == right && w.1 > 0).map(|w| (i, w.1)))
                    .collect();
                let n = r.clone().filter(|&i| notes[i].right == right).count();
                v.sort_by_key(|&(i, _)| notes[i].pitch);
                let ok = v.len() == n && v.windows(2).all(|w| if right { w[0].1 < w[1].1 } else { w[0].1 > w[1].1 });
                if ok {
                    for (i, f) in v {
                        notes[i].finger = f;
                    }
                }
            }
        }
    }
    // a held key is let go when the hand can't stay on it and play what comes next
    for right in [false, true] {
        let ids: Vec<usize> = (0..notes.len()).filter(|&i| notes[i].right == right).collect();
        for (k, &i) in ids.iter().enumerate() {
            let (t, p, f) = (notes[i].on, notes[i].pitch as i32, notes[i].finger);
            for &j in ids[..k].iter().rev().take(40) {
                let o = &mut notes[j];
                let d = (p - o.pitch as i32) * if right { 1 } else { -1 };
                if t - o.on >= 0.04 && o.off > t - 0.01 && o.finger != f && !fingering::holds(o.finger, f, d) {
                    o.off = (t - 0.02).max(o.on + 0.03);
                }
            }
        }
    }
    leaps(notes);
    settle(notes);
}

/// Before a leap the hand leaves early enough to get there (the pedal keeps the sound).
fn leaps(notes: &mut [Note]) {
    let spot = |n: &Note| fingering::key_pos(n.pitch) - (n.finger as f32 - 3.0) * if n.right { 1.0 } else { -1.0 };
    for right in [false, true] {
        let ids: Vec<usize> = (0..notes.len()).filter(|&i| notes[i].right == right).collect();
        for (k, &i) in ids.iter().enumerate() {
            let (t, to) = (notes[i].on, spot(&notes[i]));
            for &j in ids[..k].iter().rev().take(24) {
                let far = (spot(&notes[j]) - to).abs();
                if far > 3.5 && t - notes[j].on > 0.08 {
                    let need = (0.05 + 0.014 * far as f64).min((t - notes[j].on) * 0.6);
                    notes[j].off = notes[j].off.min(t - need).max(notes[j].on + 0.02);
                }
            }
        }
    }
}

/// A finger can only hold one key: it lets go before it's needed again, and a key comes up before
/// it's struck again.
fn settle(notes: &mut [Note]) {
    let mut order: Vec<usize> = (0..notes.len()).collect();
    order.sort_by(|&a, &b| notes[a].on.total_cmp(&notes[b].on));
    let mut finger: HashMap<(bool, u8), usize> = HashMap::new();
    let mut key: HashMap<u8, usize> = HashMap::new();
    for i in order {
        let (on, slot, pitch) = (notes[i].on, (notes[i].right, notes[i].finger), notes[i].pitch);
        for j in [finger.insert(slot, i), key.insert(pitch, i)].into_iter().flatten() {
            let o = &mut notes[j];
            // time to travel: a jump needs more than the next key
            let far = (o.pitch as f64 - pitch as f64).abs();
            let need = if far == 0.0 { 0.045 } else { 0.03 + 0.004 * far.min(20.0) };
            let room = on - o.on;
            o.off = o.off.min((on - need.min(room * 0.45)).max(o.on + 0.02)).min((on - 0.001).max(o.on + 0.0005));
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Voices, phrases, interest

fn find_voices(notes: &mut [Note], grid: &Grid) {
    let ms = moments(notes);
    // the top line of a hand, leaving out notes that run underneath a longer or higher one
    let top_line = |right: bool| -> Vec<usize> {
        let mut top: Vec<usize> = ms.iter().filter_map(|r| r.clone().filter(|&i| notes[i].right == right).max_by_key(|&i| notes[i].pitch)).collect();
        // under a held note
        let mut keep: Vec<usize> = Vec::new();
        for &i in &top {
            let n = &notes[i];
            let covered = keep.iter().rev().take(4).any(|&j| {
                let m = &notes[j];
                m.pitch > n.pitch + 2 && m.off > n.on + 0.6 * (n.off - n.on).min(1.0) && m.off - m.on > 1.4 * (n.off - n.on)
            });
            if !covered {
                keep.push(i);
            }
        }
        top = keep;
        // the low notes of a broken chord, between two higher ones
        for _ in 0..2 {
            let mut k = Vec::with_capacity(top.len());
            for (x, &i) in top.iter().enumerate() {
                let b = grid.len_at(notes[i].on);
                let near = |j: Option<&usize>| j.is_some_and(|&j| (notes[j].on - notes[i].on).abs() < 0.8 * b && notes[j].pitch >= notes[i].pitch + 5);
                if x > 0 && near(k.last()) && near(top.get(x + 1)) {
                    continue;
                }
                k.push(i);
            }
            top = k;
        }
        top
    };
    let mut tune = top_line(true);
    // where the right hand rests, the left hand's top line carries on
    let left = top_line(false);
    let mut fill = Vec::new();
    for &i in &left {
        let t = notes[i].on;
        let bar = grid.bar_secs(t);
        let k = tune.partition_point(|&j| notes[j].on <= t + 0.04);
        let quiet_before = k == 0 || (t - notes[tune[k - 1]].ring > 0.15 * bar && t - notes[tune[k - 1]].on > 0.5 * bar);
        let quiet_after = tune.get(k).is_none_or(|&j| notes[j].on - t > 0.4 * bar);
        if quiet_before && quiet_after && notes[i].pitch >= 45 {
            fill.push(i);
        }
    }
    tune.extend(fill);
    for i in tune {
        notes[i].role = Role::Melody;
    }
    // the bass: the lowest note of a moment, down where a bass lives
    for r in &ms {
        if let Some(i) = r.clone().min_by_key(|&i| notes[i].pitch) {
            if notes[i].role != Role::Melody && notes[i].pitch < 55 && !notes[i].right {
                notes[i].role = Role::Bass;
            }
        }
    }
}

/// The tune's note indices in time order.
fn tune(notes: &[Note]) -> Vec<usize> {
    (0..notes.len()).filter(|&i| notes[i].role == Role::Melody).collect()
}

fn find_phrases(notes: &[Note], grid: &Grid) -> Vec<Phrase> {
    let m = tune(notes);
    let end = notes.iter().map(|n| n.ring).fold(0.0, f64::max);
    if m.len() < 4 {
        let s = notes[0].on;
        return vec![Phrase { start: s, end, peak: s + (end - s) * 0.6 }];
    }
    // how much of a break there is before each note: long gaps, rests, leaps
    let ioi = |k: usize| notes[m[k + 1]].on - notes[m[k]].on;
    let mut brk = vec![0f32; m.len() + 1];
    for k in 1..m.len() {
        let g = ioi(k - 1);
        let lo = k.saturating_sub(5);
        let hi = (k + 4).min(m.len() - 1);
        let mut near: Vec<f64> = (lo..hi).filter(|&j| j != k - 1).map(ioi).collect();
        near.sort_by(f64::total_cmp);
        let med = near.get(near.len() / 2).copied().unwrap_or(g).max(0.05);
        let rest = (notes[m[k]].on - notes[m[k - 1]].off).max(0.0);
        let leap = (notes[m[k]].pitch as f32 - notes[m[k - 1]].pitch as f32).abs();
        let mut b = ((g / med).log2() as f32).clamp(0.0, 2.5) * 0.9;
        b += ((rest / grid.len_at(notes[m[k]].on)) as f32).min(1.5) * 0.7;
        b += (leap / 12.0).min(1.0) * 0.4;
        b += grid.strength(notes[m[k]].on) * 0.35;
        brk[k] = b;
    }
    // best way to cut the tune into phrases of about four bars (6 to 9 seconds)
    let bar = grid.bar_secs(notes[m[0]].on).clamp(0.6, 6.0);
    let ideal = [1.0, 2.0, 4.0, 8.0].into_iter().map(|b| b * bar).min_by(|a, b| (a / 7.5f64).ln().abs().total_cmp(&(b / 7.5f64).ln().abs())).unwrap();
    let start = |k: usize| if k < m.len() { notes[m[k]].on } else { end };
    let mut best = vec![(f32::MAX, 0usize); m.len() + 1];
    best[0] = (0.0, 0);
    for b in 1..=m.len() {
        for a in (0..b).rev() {
            let len = start(b) - start(a);
            if len > ideal * 3.0 && a + 1 < b {
                break;
            }
            if best[a].0 == f32::MAX {
                continue;
            }
            let off = (len / ideal).max(0.02).log2() as f32;
            let few = if b - a < 4 { 1.5 } else { 0.0 };
            let c = best[a].0 + off * off * 0.9 + few - if b < m.len() { brk[b] } else { 0.0 } + 0.6;
            if c < best[b].0 {
                best[b] = (c, a);
            }
        }
    }
    let mut cuts = vec![m.len()];
    while *cuts.last().unwrap() > 0 {
        cuts.push(best[*cuts.last().unwrap()].1);
    }
    cuts.reverse();
    cuts.windows(2)
        .map(|w| {
            let (s, e) = (start(w[0]), start(w[1]));
            // where it leads: a high, long note on a strong beat, somewhat past the middle
            let lo = m[w[0]..w[1]].iter().map(|&i| notes[i].pitch).min().unwrap_or(60) as f32;
            let hi = m[w[0]..w[1]].iter().map(|&i| notes[i].pitch).max().unwrap_or(60) as f32;
            let score = |&&i: &&usize| -> f32 {
                let n = &notes[i];
                let u = ((n.on - s) / (e - s).max(0.1)) as f32;
                let place = 1.0 - ((u - 0.62).abs() / 0.5).min(1.0).powi(2);
                (n.pitch as f32 - lo) / (hi - lo).max(5.0) * 1.2 + place * 1.3 + ((n.off - n.on) as f32).min(1.5) * 0.4 + grid.strength(n.on) * 0.4
            };
            let peak = m[w[0]..w[1]].iter().max_by(|a, b| score(a).total_cmp(&score(b))).map_or(s, |&i| notes[i].on);
            Phrase { start: if w[0] == 0 { s.min(notes[0].on) } else { s }, end: e, peak }
        })
        .collect()
}

/// A listener who learns as the piece goes on: guesses the next note from the last one, two and
/// three (Witten-Bell smoothing over growing contexts). `surprise` is in bits.
#[derive(Default)]
struct Listener {
    seen: HashMap<Vec<i32>, (u32, HashMap<i32, u32>)>,
    past: Vec<i32>,
}

impl Listener {
    fn hear(&mut self, x: i32) -> f32 {
        let mut p = 1.0f32 / 48.0;
        let depth = self.past.len().min(4);
        for k in 0..=depth {
            let ctx = self.past[self.past.len() - k..].to_vec();
            let e = self.seen.entry(ctx).or_default();
            let kinds = e.1.len() as f32;
            if e.0 > 0 {
                p = (e.1.get(&x).copied().unwrap_or(0) as f32 + kinds * p) / (e.0 as f32 + kinds);
            }
            e.0 += 1;
            *e.1.entry(x).or_default() += 1;
        }
        self.past.push(x);
        if self.past.len() > 4 {
            self.past.remove(0);
        }
        -p.max(1e-6).log2()
    }
}

fn find_interest(notes: &mut [Note]) {
    let ms = moments(notes);
    // each layer has its own listener for the exact notes and one for their shape, so a pattern
    // moved to another chord is only half new
    let mut raw = vec![0f32; notes.len()];
    for layer in 0..3 {
        let (mut exact, mut shape) = (Listener::default(), Listener::default());
        let mut last: Option<(f64, i32)> = None;
        for r in &ms {
            let v: Vec<usize> = r
                .clone()
                .filter(|&i| match layer {
                    0 => notes[i].role == Role::Melody,
                    1 => notes[i].role != Role::Melody && !notes[i].right,
                    _ => notes[i].role != Role::Melody && notes[i].right,
                })
                .collect();
            let Some(&lead) = v.iter().max_by_key(|&&i| notes[i].pitch) else { continue };
            let (t, p) = (notes[lead].on, notes[lead].pitch as i32);
            let (gap, step) = last.map_or((8, 0), |l| ((((t - l.0).max(0.03) / 0.03).log2() * 2.0).round() as i32, p - l.1));
            last = Some((t, p));
            let set = v.iter().fold(0i32, |a, &i| a.wrapping_mul(131).wrapping_add(notes[i].pitch as i32));
            let ic = 0.5 * exact.hear(set.wrapping_mul(31).wrapping_add(gap)) + 0.5 * shape.hear(step.clamp(-13, 13) * 32 + gap);
            for &i in &v {
                raw[i] = ic;
            }
        }
        let of = |i: usize| match layer {
            0 => notes[i].role == Role::Melody,
            1 => notes[i].role != Role::Melody && !notes[i].right,
            _ => notes[i].role != Role::Melody && notes[i].right,
        };
        let ids: Vec<usize> = (0..notes.len()).filter(|&i| of(i)).collect();
        if ids.is_empty() {
            continue;
        }
        let mean = ids.iter().map(|&i| raw[i]).sum::<f32>() / ids.len() as f32;
        let sd = (ids.iter().map(|&i| (raw[i] - mean).powi(2)).sum::<f32>() / ids.len() as f32).sqrt().max(0.5);
        // attention drifts over a couple of seconds, but a new event is noticed at once
        let mut level = 0.0f32;
        let mut t = notes[ids[0]].on;
        for &i in &ids {
            let z = (raw[i] - mean) / sd;
            let k = 1.0 - (-((notes[i].on - t) / 1.6) as f32).exp();
            t = notes[i].on;
            level += (z - level) * if z > level { k.max(0.35) } else { k };
            notes[i].interest = (0.7 * level + 0.3 * z).tanh();
        }
    }
}

/// Where to cut: phrase starts and ends only. The best part is the one with the tune that comes
/// back most, played fullest.
fn excerpt(notes: &[Note], phrases: &[Phrase], grid: &Grid, opt: &Options) -> (f64, f64) {
    let end = notes.iter().map(|n| n.ring).fold(0.0, f64::max) + 0.01;
    let first = notes[0].on;
    if opt.max_secs <= 0.0 || end - first <= opt.max_secs {
        let from = opt.from.unwrap_or(first).min(end - 1.0);
        return (if from <= first { first } else { from }, end);
    }
    let len = opt.max_secs;
    // the last phrase end that fits
    let stop = |s: f64| -> f64 {
        let fit = phrases.iter().map(|p| p.end).filter(|&e| e > s + len * 0.45 && e <= s + len).fold(0.0, f64::max);
        if fit > 0.0 {
            return fit;
        }
        // or a bar line
        let b = grid.beats.iter().filter(|b| b.1 && b.0 > s + len * 0.45 && b.0 <= s + len).map(|b| b.0).fold(0.0, f64::max);
        if b > 0.0 { b } else { s + len }
    };
    if let Some(t) = opt.from {
        // the phrase that starts there, or the nearest one
        let s = phrases.iter().map(|p| p.start).min_by(|a, b| (a - t).abs().total_cmp(&(b - t).abs())).filter(|s| (s - t).abs() < 3.0).unwrap_or(t).max(first);
        return (s, stop(s).min(end));
    }
    let m = tune(notes);
    // how often each four-note turn of the tune comes back
    let turn = |k: usize| -> Option<[i32; 3]> {
        let p: Vec<i32> = m.get(k..k + 4)?.iter().map(|&i| notes[i].pitch as i32).collect();
        Some([p[1] - p[0], p[2] - p[1], p[3] - p[2]])
    };
    let mut count: HashMap<[i32; 3], u32> = HashMap::new();
    for k in 0..m.len() {
        if let Some(t) = turn(k) {
            *count.entry(t).or_default() += 1;
        }
    }
    let dens = |a: f64, b: f64| notes.iter().filter(|n| n.on >= a && n.on < b).map(|n| n.file_vel / 80.0).sum::<f32>() / (b - a) as f32;
    let avg = dens(first, end).max(0.1);
    let mut best = (f32::MIN, first);
    for p in phrases {
        let (s, e) = (p.start, stop(p.start));
        if e > end + 0.1 || e - s < len * 0.4 {
            continue;
        }
        let ks: Vec<usize> = (0..m.len()).filter(|&k| notes[m[k]].on >= s && notes[m[k]].on < e).collect();
        if ks.len() < 8 {
            continue;
        }
        let known = ks.iter().filter_map(|&k| turn(k)).filter(|t| *t != [0, 0, 0]).map(|t| (count[&t] as f32).min(12.0).ln()).sum::<f32>() / ks.len() as f32;
        let full = dens(s, e) / avg;
        let fresh = ks.iter().map(|&k| notes[m[k]].interest).sum::<f32>() / ks.len() as f32;
        // people decide in the first seconds: don't start in a hole
        let start = dens(s, s + 4.0) / avg;
        let score = known * 0.6 + full.min(2.0) * 0.8 + fresh * 0.5 + start.min(1.2) * 0.4 + ((e - s) / len) as f32 * 0.4;
        if score > best.0 {
            best = (score, s);
        }
    }
    (best.1, stop(best.1).min(end))
}

// ---------------------------------------------------------------------------------------------
// Touch

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// 0 at the ends of a phrase, 1 where it leads to.
fn arch(p: &Phrase, t: f64) -> f32 {
    if t <= p.peak {
        smooth(((t - p.start) / (p.peak - p.start).max(0.2)) as f32) * 0.85 + 0.15
    } else {
        // let go more slowly at first, then all the way down
        1.0 - smooth(((t - p.peak) / (p.end - p.peak).max(0.2)) as f32).powf(1.2)
    }
}

fn phrase_at(ps: &[Phrase], t: f64) -> usize {
    ps.partition_point(|p| p.start <= t + 0.02).max(1) - 1
}

fn touch(notes: &mut [Note], phrases: &[Phrase], grid: &Grid, ex: f32) {
    let n = notes.len();
    let ms = moments(notes);
    // the big picture: the file's own louds and softs if it has any, else how full the music is
    let mean = notes.iter().map(|x| x.file_vel).sum::<f32>() / n as f32;
    let sd = (notes.iter().map(|x| (x.file_vel - mean).powi(2)).sum::<f32>() / n as f32).sqrt();
    let window = |f: &dyn Fn(&Note) -> f32, half: f64| -> Vec<f32> {
        // sum of f over the notes within `half` seconds
        let (mut a, mut b, mut s) = (0, 0, 0.0f32);
        (0..n)
            .map(|i| {
                while b < n && notes[b].on <= notes[i].on + half {
                    s += f(&notes[b]);
                    b += 1;
                }
                while notes[a].on < notes[i].on - half {
                    s -= f(&notes[a]);
                    a += 1;
                }
                s
            })
            .collect()
    };
    let cnt = window(&|_| 1.0, 3.0);
    let section: Vec<f32> = if sd > 4.0 {
        window(&|x| x.file_vel, 3.0).iter().zip(&cnt).map(|(s, c)| ((s / c.max(1.0) - mean) * 1.1).clamp(-22.0, 18.0)).collect()
    } else {
        let lc: Vec<f32> = cnt.iter().map(|c| c.max(1.0).ln()).collect();
        let m = lc.iter().sum::<f32>() / n as f32;
        let s = (lc.iter().map(|x| (x - m).powi(2)).sum::<f32>() / n as f32).sqrt().max(0.15);
        lc.iter().map(|x| ((x - m) / s * 7.5).clamp(-15.0, 13.0)).collect()
    };
    let m = tune(notes);
    let mut vel = vec![0f32; n];
    // the tune
    for (k, &i) in m.iter().enumerate() {
        let x = &notes[i];
        let pi = phrase_at(phrases, x.on);
        let p = &phrases[pi];
        let mut v = 78.0 + section[i];
        v += (arch(p, x.on) - 0.45) * 27.0;
        // rising lines grow, high notes sing
        let near = &m[k.saturating_sub(8)..(k + 9).min(m.len())];
        let mid = near.iter().map(|&j| notes[j].pitch as f32).sum::<f32>() / near.len() as f32;
        v += ((x.pitch as f32 - mid) * 0.55).clamp(-6.0, 6.0);
        // long notes need more tone to last
        let beat = grid.len_at(x.on);
        let len = ((x.ring - x.on) / beat) as f32;
        v += (len.max(0.25).log2() * 2.2).clamp(-3.0, 5.0);
        v += (grid.strength(x.on) - 0.3) * 4.0;
        v += x.interest * 4.5;
        let next = m.get(k + 1).map(|&j| &notes[j]);
        let prev = k.checked_sub(1).map(|q| &notes[m[q]]);
        // the same note again: don't hammer it, unless it's on its way up to something
        let mut same = 0;
        while same < k && notes[m[k - 1 - same]].pitch == x.pitch && notes[m[k - same]].on - notes[m[k - 1 - same]].on < 1.2 * beat {
            same += 1;
        }
        if same > 0 {
            let up = m[k..(k + 4).min(m.len())].iter().any(|&j| notes[j].pitch > x.pitch + 1) && x.on < p.peak;
            v += if up { (same as f32).min(4.0) } else { -(same as f32 * 2.0).min(8.0) };
        }
        // a leaning note, then its resolution
        if let Some(q) = prev {
            let step = q.pitch as i32 - x.pitch as i32;
            if (1..=2).contains(&step) && grid.strength(q.on) > grid.strength(x.on) + 0.25 && x.on - q.on < 1.5 * beat {
                v -= 3.5;
            }
        }
        // the end of a phrase is put down gently
        if next.is_none_or(|q| phrase_at(phrases, q.on) != pi) {
            v -= 7.0;
        }
        vel[i] = v;
    }
    // smooth out single notes that stick out
    let line: Vec<f32> = m.iter().map(|&i| vel[i]).collect();
    for k in 1..line.len().saturating_sub(1) {
        vel[m[k]] = line[k] * 0.6 + (line[k - 1] + line[k + 1]) * 0.2;
    }
    // everything else sits under the tune
    let mut under = 78.0f32;
    let mut mi = 0;
    let mut chord = 0u16; // pitch classes of the last bass moment
    for r in &ms {
        let t = notes[r.start].on;
        while mi < m.len() && notes[m[mi]].on <= t + 0.04 {
            under = vel[m[mi]];
            mi += 1;
        }
        let playing = mi > 0 && notes[m[mi - 1]].ring > t + 0.02;
        let held = if playing { t - notes[m[mi - 1]].on } else { 0.0 };
        let beat = grid.len_at(t);
        let p = &phrases[phrase_at(phrases, t)];
        let size = r.len();
        for i in r.clone() {
            if notes[i].role == Role::Melody {
                continue;
            }
            let x = &notes[i];
            // follow the tune's loudness, but only in part, and leave its peaks clear
            let mut v = 0.65 * under + 0.35 * (78.0 + section[i]) - 23.0;
            v += (arch(p, t) - 0.45) * 8.0;
            // patterns that have become wallpaper fade, new things come out
            v += x.interest * if x.interest > 0.0 { 7.0 } else { 10.0 };
            v += (grid.strength(t) - 0.3) * 2.5;
            // while the tune holds a long note, what moves underneath can speak
            if held > 1.2 * beat && x.interest > -0.3 {
                v += (((held / beat) as f32 - 1.2) * 4.0).min(5.0);
            }
            if x.role == Role::Bass {
                let pc = 1u16 << (x.pitch % 12);
                v += if chord & pc == 0 { 7.0 } else { 3.0 };
                chord = r.clone().fold(0, |a, j| a | 1 << (notes[j].pitch % 12));
            } else if size > 3 {
                v -= (size as f32 - 3.0) * 1.2;
            }
            vel[i] = v;
        }
    }
    let quiet = if ex <= 1.0 { ex } else { 1.0 };
    let centre = 68.0;
    for (i, x) in notes.iter_mut().enumerate() {
        // a played file keeps some of its own accents
        let own = if sd > 4.0 { (x.file_vel - mean - section[i]).clamp(-14.0, 14.0) * 0.3 } else { 0.0 };
        let v = centre + (vel[i] + own - centre) * ex.max(1.0);
        x.vel = (x.file_vel * (1.0 - quiet) + v * quiet).clamp(20.0, 116.0);
    }
}

/// Join the tune's notes, leave room to breathe, keep short notes short.
fn articulate(notes: &mut [Note], phrases: &[Phrase], grid: &Grid, ex: f32) {
    if ex < 0.05 {
        return;
    }
    for right in [true, false] {
        let tune_only: Vec<usize> = (0..notes.len()).filter(|&i| notes[i].right == right && notes[i].role == Role::Melody).collect();
        let rest: Vec<usize> = (0..notes.len()).filter(|&i| notes[i].right == right && notes[i].role != Role::Melody).collect();
        for line in [tune_only, rest] {
            for w in line.windows(2) {
                let (a, b) = (w[0], w[1]);
                let gap = notes[b].on - notes[a].on;
                if gap < 0.04 {
                    continue;
                }
                let filled = (notes[a].off - notes[a].on) / gap;
                let beat = grid.len_at(notes[a].on);
                if filled < 0.45 || gap > 2.5 * beat {
                    continue; // meant to be short, or a real rest
                }
                let breath = notes[a].role == Role::Melody && phrase_at(phrases, notes[a].on) != phrase_at(phrases, notes[b].on);
                if notes[a].pitch == notes[b].pitch {
                    notes[a].off = notes[a].off.min(notes[b].on - (gap * 0.18).clamp(0.03, 0.09));
                } else if breath {
                    let lift = (gap * 0.2).clamp(0.04, 0.18);
                    notes[a].off = notes[a].off.min(notes[b].on - lift);
                    notes[a].ring = notes[a].ring.min(notes[b].on - lift * 0.5);
                } else if !fingering::holds(notes[a].finger, notes[b].finger, (notes[b].pitch as i32 - notes[a].pitch as i32) * if right { 1 } else { -1 }) {
                    // too far to join: the pedal carries it
                    notes[a].ring = notes[a].ring.max(notes[b].on);
                    notes[a].off = notes[a].off.min(notes[b].on - 0.03).max(notes[a].on + 0.04);
                } else if notes[a].off < notes[b].on + 0.03 {
                    // finger legato: the old key comes up just after the new one goes down
                    notes[a].off = notes[b].on + (gap * 0.12).clamp(0.012, 0.045);
                    notes[a].ring = notes[a].ring.max(notes[a].off);
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Time

/// Maps written time to played time.
struct Warp {
    from: f64,
    step: f64,
    out: Vec<f64>,
}

impl Warp {
    fn new(notes: &[Note], phrases: &[Phrase], grid: &Grid, from: f64, to: f64, ex: f32) -> Warp {
        let step = 0.02;
        let k = ((to - from) / step) as usize + 2;
        // busy, driving music keeps its pulse; slow and sparse music can breathe
        let per_sec = moments(notes).len() as f32 / (to - from).max(1.0) as f32;
        let mut free = (1.0 - (per_sec - 3.0) / 6.0).clamp(0.25, 1.0);
        // a file that was played by hand already has its own timing
        let off_grid = notes
            .iter()
            .map(|n| {
                let b = grid.beat(n.on).fract();
                let d = [12.0, 16.0, 10.0].iter().map(|q| ((b * q).round() / q - b).abs()).fold(1.0, f64::min);
                d * grid.len_at(n.on)
            })
            .sum::<f64>()
            / notes.len() as f64;
        if off_grid > 0.006 {
            free *= 0.25;
        }
        let a = ex * free;
        let final_from = to - grid.bar_secs(to - 0.1).clamp(1.0, 2.6);
        let mut out = Vec::with_capacity(k);
        let mut rate = Vec::with_capacity(k);
        for i in 0..k {
            let t = from + i as f64 * step;
            let p = &phrases[phrase_at(phrases, t)];
            let u = (((t - p.start) / (p.end - p.start).max(0.5)) as f32).clamp(0.0, 1.0);
            // ease in, move on through the middle, relax at the end
            let d = u - 0.45;
            let bend = if d < 0.0 { (d / 0.45).powi(2) * 0.05 } else { (d / 0.55).powi(3) * 0.13 } - 0.035;
            // the same, smaller, for each half
            let h = ((u * 2.0).fract() - 0.45).max(0.0) / 0.55;
            let half = h.powi(3) * 0.035 - 0.008;
            // linger a moment on the note the phrase leads to
            let q = ((t - p.peak) as f32 / 0.22).abs();
            let linger = if q < 1.0 { (1.0 - q) * 0.10 } else { 0.0 };
            let mut r = 1.0 + a * (bend + half + linger);
            if t > final_from {
                let v = ((t - final_from) / (to - final_from)) as f32;
                r += ex.min(1.2) * (0.35 + 0.65 * free) * 0.55 * v * v;
            }
            rate.push(r);
        }
        // no sudden changes of speed
        let w = 6usize;
        let mut acc = 0.0;
        for i in 0..k {
            out.push(acc);
            let (lo, hi) = (i.saturating_sub(w), (i + w + 1).min(k));
            acc += rate[lo..hi].iter().sum::<f32>() as f64 / (hi - lo) as f64 * step;
        }
        Warp { from, step, out }
    }
    fn at(&self, t: f64) -> f64 {
        let x = ((t - self.from) / self.step).max(0.0);
        let i = (x as usize).min(self.out.len() - 2);
        self.out[i] + (x - i as f64) * (self.out[i + 1] - self.out[i])
    }
}

/// Notes written together aren't struck at quite the same instant: a louder key's hammer arrives
/// first (about 20 ms for a tune well above its chords, Goebl 2001), and wide chords are rolled.
fn spread(notes: &mut [Note], ex: f32) {
    if ex < 0.05 {
        return;
    }
    let ms = moments(notes);
    let mut seed = 0x2545F491u32;
    let mut noise = [0f64; 2];
    let mut before = [f64::MIN; 2]; // when each hand last struck
    for r in ms {
        let top = r.clone().filter(|&i| notes[i].role == Role::Melody).map(|i| notes[i].vel).fold(0.0, f32::max);
        for h in 0..2 {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            // a slow wander, a few ms at most
            noise[h] = noise[h] * 0.8 + ((seed >> 8) as f64 / (1 << 24) as f64 - 0.5) * 0.004;
        }
        for right in [false, true] {
            let mut v: Vec<usize> = r.clone().filter(|&i| notes[i].right == right).collect();
            v.sort_by_key(|&i| notes[i].pitch);
            let Some((&lo, &hi)) = v.first().zip(v.last()) else { continue };
            let wide = notes[hi].pitch as i32 - notes[lo].pitch as i32 > REACH - 1;
            let roll = if wide { 0.055 } else { 0.0 };
            let last = v.len() as f64 - 1.0;
            // start the roll ahead of the beat, if the hand is free by then
            let ahead = (last * roll).min((notes[lo].on - before[right as usize] - 0.1).max(0.0));
            before[right as usize] = notes[lo].on + last * roll - ahead;
            for (k, &i) in v.iter().enumerate() {
                let lag = if notes[i].role != Role::Melody && top > 0.0 { ((top - notes[i].vel).clamp(0.0, 40.0) as f64 * 0.0006).min(0.022) } else { 0.0 };
                // rolled from the bottom, the top note on the beat
                let d = (lag + noise[right as usize]) * ex.min(1.3) as f64 + k as f64 * roll - ahead;
                let on = (notes[i].on + d).max(0.0);
                notes[i].off = notes[i].off.max(on + 0.04);
                notes[i].on = on;
                if wide && k + 2 < v.len().max(3) {
                    // the hand moves on up the chord
                    notes[i].off = notes[i].off.min(on + roll * 1.6);
                }
            }
        }
    }
    notes.sort_by(|a, b| a.on.total_cmp(&b.on));
}

// ---------------------------------------------------------------------------------------------
// Pedal

/// How much two notes rub when they ring together: low and close is worst.
fn rub(a: u8, b: u8) -> f32 {
    let (lo, d) = (a.min(b), a.abs_diff(b));
    let k = match d {
        1 => 1.0,
        2 => 0.5,
        11 | 13 => 0.55,
        10 | 14 => 0.12,
        6 => 0.12,
        _ => 0.0,
    };
    let reg = if lo < 48 {
        2.2
    } else if lo < 60 {
        1.3
    } else if lo < 74 {
        0.8
    } else {
        0.35
    };
    k * reg
}

fn pedal(notes: &mut [Note], beats: &[(f64, bool)], phrases: &[Phrase]) -> Vec<(f64, f64)> {
    let ms = moments(notes);
    let bar_at = |t: f64| -> bool { beats.iter().any(|b| b.1 && (b.0 - t).abs() < 0.05) };
    // 1. where the harmony changes, or the sound would get muddy
    let mut changes: Vec<usize> = vec![0];
    let mut ringing: Vec<(u8, f64, f32)> = Vec::new(); // pitch, struck, loudness
    let mut bass: Option<u8> = None;
    let mut mud = 0.0f32;
    let mut since = notes[ms[0].start].on;
    for (k, r) in ms.iter().enumerate() {
        let t = notes[r.start].on;
        let low = r.clone().map(|i| notes[i].pitch).min().unwrap();
        let mut add = 0.0;
        for i in r.clone() {
            for &(p, at, v) in &ringing {
                let age = (t - at) as f32;
                add += rub(p, notes[i].pitch) * (-age / 1.4).exp() * (v / 70.0) * (notes[i].vel / 70.0).max(0.6);
            }
        }
        let new_bass = low < 57 && bass.is_none_or(|b| low <= b + 7 && low % 12 != b % 12) && r.clone().any(|i| notes[i].pitch == low && !notes[i].right);
        // a new bass note under the same chord (an arpeggio) isn't a new harmony
        let known = |p: u8| ringing.iter().any(|x| x.0 % 12 == p % 12);
        let strange = r.clone().filter(|&i| !known(notes[i].pitch)).count() * 2 >= r.len();
        let stale = t - since > 3.2 && bar_at(t);
        if k > 0 && ((new_bass && (strange || add > 0.25)) || mud + add > 1.5 || (bar_at(t) && add > 0.5) || stale) && t - since > 0.16 {
            changes.push(k);
            ringing.clear();
            mud = 0.0;
            since = t;
            bass = None;
        } else {
            mud = mud * 0.85 + add;
        }
        if low < 57 && bass.is_none_or(|b| low < b) {
            bass = Some(low);
        }
        ringing.extend(r.clone().map(|i| (notes[i].pitch, t, notes[i].vel)));
    }
    // a new phrase starts here: let the air in first
    let breathes = |t: f64| phrases.iter().skip(1).any(|p| (p.start - t).abs() < 0.06);
    // 2. for each stretch: is there anything the fingers can't hold on their own?
    let mut out: Vec<(f64, f64)> = Vec::new();
    for (c, &k) in changes.iter().enumerate() {
        let r0 = ms[k].start;
        let r1 = changes.get(c + 1).map_or(notes.len(), |&j| ms[j].start);
        let t0 = notes[r0].on;
        let t1 = if r1 < notes.len() { notes[r1].on } else { f64::MAX };
        let seg = &notes[r0..r1];
        let total: f64 = seg.iter().map(|n| (n.ring - n.on).max(0.05)).sum();
        let lost: f64 = seg.iter().map(|n| (n.ring - n.off).max(0.0)).sum();
        let short = seg.iter().filter(|n| n.off - n.on < 0.16 && n.ring - n.off < 0.02).count();
        // gaps in the sound between notes that are meant to belong together
        let mut end = t0;
        let mut gaps = 0.0;
        for n in seg {
            gaps += (n.on - end).clamp(0.0, 0.5);
            end = end.max(n.off);
        }
        // a left hand jumping between bass and chord
        let jumps = seg.iter().filter(|n| !n.right).collect::<Vec<_>>().windows(2).filter(|w| w[0].pitch.abs_diff(w[1].pitch) > 9 && w[1].on - w[0].on > 0.05).count();
        let staccato = short * 3 > seg.len() * 2 && jumps == 0 && lost < 0.1;
        // broken chords: the harmony is meant to add up
        let mut tones: Vec<u8> = seg.iter().filter(|n| n.role != Role::Melody).map(|n| n.pitch).collect();
        tones.sort();
        tones.dedup();
        let rubs = tones.iter().enumerate().map(|(i, &a)| tones[i + 1..].iter().map(|&b| rub(a, b)).sum::<f32>()).sum::<f32>();
        let broken = tones.len() >= 3 && rubs < 1.0 && !seg.iter().any(|n| n.role != Role::Melody && n.off - n.on > 0.8 * (t1 - t0));
        let need = lost / total > 0.06 || gaps > 0.12 || jumps > 0 || broken;
        if staccato || !need {
            continue;
        }
        // lift when everything written has ended and there's a rest
        let last = seg.iter().map(|n| n.ring.max(n.off)).fold(t0, f64::max);
        let up = if t1 == f64::MAX { last + 0.25 } else if t1 - last > 0.3 { last + 0.08 } else if breathes(t1) { t1 - 0.07 } else { t1 + 0.012 };
        // down again once the new notes have cleared the old ones
        let next = ms.get(k + 1).map_or(t0 + 1.0, |r| notes[r.start].on);
        let wait = ((next - t0) * 0.45).clamp(0.045, 0.13);
        let touching = out.last().is_some_and(|o| o.1 > t0 - 0.03);
        let down = t0 + if touching { wait } else { (wait * 0.6).min(0.06) };
        if up - down < 0.1 {
            continue;
        }
        // the fingers hold the new notes until the pedal has them
        for n in &mut notes[ms[k].clone()] {
            if n.off < down + 0.03 && n.ring > down {
                n.off = down + 0.03;
            }
        }
        out.push((down, up));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(ev: &[(f64, f64, u8, u8)]) -> Song {
        let mut e = Vec::new();
        for &(t, len, p, tr) in ev {
            e.push(SongEvent { t, bytes: [0x90, p, 80], track: tr });
            e.push(SongEvent { t: t + len, bytes: [0x80, p, 0], track: tr });
        }
        e.sort_by(|a, b| a.t.total_cmp(&b.t));
        let d = e.last().unwrap().t;
        let mut s = Song::from_events("t".into(), e, d);
        s.beats = (0..200).map(|i| (i as f64 * 0.5, i % 4 == 0)).collect();
        s
    }

    /// A tune over broken chords that change every bar; the last four bars repeat one chord.
    fn piece() -> Song {
        let mut v = Vec::new();
        let tune = [76, 74, 72, 74, 76, 79, 77, 76, 74, 72, 71, 72, 74, 76, 74, 72];
        for (i, p) in tune.iter().enumerate() {
            v.push((i as f64, 0.95, *p, 0));
        }
        let roots = [48u8, 45, 41, 43, 48, 48, 48, 48];
        for (b, r) in roots.iter().enumerate() {
            for (k, d) in [0u8, 7, 12, 7, 0, 7, 12, 7].iter().enumerate() {
                v.push((b as f64 * 2.0 + k as f64 * 0.25, 0.24, r + d, 1));
            }
        }
        song(&v)
    }

    fn play(s: &Song) -> Performance {
        perform(s, &|n| n.track == 0, &Options::default()).unwrap()
    }

    #[test]
    fn tune_is_brought_out() {
        let p = play(&piece());
        assert!(p.notes.iter().all(|n| (n.role == Role::Melody) == n.right));
        assert!(p.report.melody_vel > p.report.other_vel + 15.0, "{:?}", p.report);
    }

    #[test]
    fn repeated_pattern_fades() {
        let p = play(&piece());
        let lh = |a: f64, b: f64| {
            let v: Vec<f32> = p.notes.iter().filter(|n| !n.right && n.on >= a && n.on < b).map(|n| n.interest).collect();
            v.iter().sum::<f32>() / v.len() as f32
        };
        assert!(lh(0.0, 6.0) > lh(12.0, 16.0) + 0.5, "{} {}", lh(0.0, 6.0), lh(12.0, 16.0));
    }

    #[test]
    fn tune_is_joined_and_the_pedal_follows_the_harmony() {
        let p = play(&piece());
        let m: Vec<&Note> = p.notes.iter().filter(|n| n.right).collect();
        let joined = m.windows(2).filter(|w| w[0].off >= w[1].on).count();
        assert!(joined * 10 >= (m.len() - 1) * 7, "{joined} of {}", m.len());
        // no pedal stretch rings through a change of chord (bars start every 2 s of written time)
        for (a, b) in &p.pedal {
            let roots: std::collections::HashSet<u8> = p.notes.iter().filter(|n| !n.right && n.on > *a && n.on < b - 0.05 && n.pitch < 55 && n.role == Role::Bass).map(|n| n.pitch % 12).collect();
            assert!(roots.len() <= 2, "{roots:?}");
        }
    }

    /// Every finger holds at most one key at a time, and each hand can reach what it holds.
    #[test]
    fn hands_can_play_it() {
        let mut v = Vec::new();
        for i in 0..12u8 {
            // chords far too wide and thick for one track's hand
            for p in [36, 43, 48, 55, 60, 64, 67, 72, 76, 84] {
                v.push((i as f64 * 0.4, 1.5, p + i % 3, 1));
            }
        }
        check(&play(&song(&v)));
        check(&play(&piece()));
    }

    pub fn check(p: &Performance) {
        for (i, a) in p.notes.iter().enumerate() {
            assert!(a.off > a.on, "{a:?}");
            assert!((1..=5).contains(&a.finger));
            for b in p.notes[i + 1..].iter().take_while(|b| b.on < a.off - 0.001) {
                assert!(a.pitch != b.pitch, "one key twice: {a:?} {b:?}");
                if a.right == b.right {
                    assert!(a.finger != b.finger, "one finger, two keys: {a:?} {b:?}");
                }
            }
        }
    }

    /// What it does to real files: PV_MIDI=folder cargo test perform_report -- --nocapture
    #[test]
    fn perform_report() {
        let Ok(dir) = std::env::var("PV_MIDI") else { return };
        let mut files: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
        files.sort();
        for f in files {
            let Ok(s) = Song::load(&f) else { continue };
            let up = crate::learn::auto_upper(&s);
            let opt = Options { max_secs: 50.0, from: None, ..Default::default() };
            let t = std::time::Instant::now();
            let p = perform(&s, &up, &opt).unwrap();
            check(&p);
            // same-hand neighbours whose fingers cross without the thumb
            let mut cross = 0;
            let mut far = 0;
            for right in [true, false] {
                let h: Vec<&Note> = p.notes.iter().filter(|n| n.right == right).collect();
                for w in h.windows(2) {
                    let up = (w[1].pitch > w[0].pitch) == right;
                    let (a, b) = (w[0].finger, w[1].finger);
                    if w[0].pitch != w[1].pitch && a != 1 && b != 1 && a != b && (b > a) != up && w[1].on - w[0].on < 0.5 {
                        cross += 1;
                    }
                    if w[1].on < w[0].off && w[0].pitch.abs_diff(w[1].pitch) as i32 > REACH {
                        far += 1;
                    }
                }
            }
            let r = &p.report;
            println!(
                "{:44.44} {:5.1}s {:4} notes -{:<3} phr {:2} vel {:3.0}/{:3.0} pedal {:3.0}% {:3.0}/min cross {cross} far {far} {:.0}ms",
                f.file_stem().unwrap().to_string_lossy(),
                p.duration,
                r.notes,
                r.dropped,
                r.phrases,
                r.melody_vel,
                r.other_vel,
                r.pedal_share * 100.0,
                r.pedal_changes,
                t.elapsed().as_secs_f64() * 1000.0
            );
        }
    }
}
