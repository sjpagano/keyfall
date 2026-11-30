//! Learning mode for MIDI files.
//!
//! * Play along: the song runs at the chosen speed and every note you are meant to play is graded
//!   Perfect / Good / Miss by timing; extra keys count as wrong notes.
//! * Wait: the song stops at each note or chord of your part until you press all of its keys.
//!
//! You can practice one hand while the other plays itself, and loop a section with an optional
//! speed-up after each good pass.

use crate::settings::LearnCfg;
use crate::song::{Song, SongEvent};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Grade {
    Pending,
    Perfect,
    Good,
    Missed,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Off,
    Play,
    Wait,
}

pub struct Popup {
    pub pitch: u8,
    pub text: &'static str,
    pub color: [f32; 3],
    pub t0: f64,
}

#[derive(Default, Clone, Copy, Debug)]
pub struct Tally {
    pub perfect: u32,
    pub good: u32,
    pub missed: u32,
    pub wrong: u32,
}

impl Tally {
    pub fn judged(&self) -> u32 {
        self.perfect + self.good + self.missed
    }
    /// 0..1. Good notes count 70%, and each wrong key costs half a note.
    pub fn accuracy(&self) -> f32 {
        let d = self.judged() as f32 + self.wrong as f32 * 0.5;
        if d <= 0.0 {
            1.0
        } else {
            (self.perfect as f32 + 0.7 * self.good as f32) / d
        }
    }
    fn add(&mut self, g: Grade, k: i32) {
        let f = |v: &mut u32| *v = (*v as i32 + k).max(0) as u32;
        match g {
            Grade::Perfect => f(&mut self.perfect),
            Grade::Good => f(&mut self.good),
            Grade::Missed => f(&mut self.missed),
            Grade::Pending => {}
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Split {
    /// (right-hand id, left-hand id); anything else falls back to the pitch split
    Tracks(u8, u8),
    Channels(u8, u8),
    Pitch,
}

pub const PERFECT_COLOR: [f32; 3] = [1.0, 0.86, 0.45];
pub const GOOD_COLOR: [f32; 3] = [0.45, 1.0, 0.6];
pub const MISS_COLOR: [f32; 3] = [1.0, 0.38, 0.38];

pub struct Learn {
    pub mode: Mode,
    /// per song note: 0 = left hand, 1 = right hand
    pub hand: Vec<u8>,
    /// per song note: is it yours to play?
    pub target: Vec<bool>,
    pub grade: Vec<Grade>,
    split: Split,
    split_note: u8,
    want: (bool, bool), // (left, right) are yours
    /// whole song so far
    pub tally: Tally,
    /// the current pass of the loop (for auto speed-up)
    pub pass: Tally,
    pub streak: u32,
    pub best_streak: u32,
    miss_cursor: usize,
    wait_cursor: usize,
    /// wait mode: (note index, pitch, pressed) of the chord being waited for
    group: Vec<(usize, u8, bool)>,
    group_wrong: bool,
    pub waiting: bool,
    pub popups: Vec<Popup>,
    /// end-of-song results are showing
    pub results: bool,
    /// a short message shown over the notes (text, time shown)
    pub banner: Option<(String, f64)>,
    /// your playing during the current run: (song time, MIDI bytes, was it a wrong key)
    pub take: Vec<(f64, [u8; 3], bool)>,
    /// watching the last take back (nothing is graded)
    pub review: bool,
    review_cursor: usize,
    cfg_key: String,
}

impl Learn {
    pub fn new(song: &Song, cfg: &LearnCfg) -> Self {
        let n = song.notes.len();
        let mut l = Self {
            mode: Mode::Off,
            hand: vec![1; n],
            target: vec![true; n],
            grade: vec![Grade::Pending; n],
            split: Split::Pitch,
            split_note: 60,
            want: (true, true),
            tally: Tally::default(),
            pass: Tally::default(),
            streak: 0,
            best_streak: 0,
            miss_cursor: 0,
            wait_cursor: 0,
            group: Vec::new(),
            group_wrong: false,
            waiting: false,
            popups: Vec::new(),
            results: false,
            banner: None,
            take: Vec::new(),
            review: false,
            review_cursor: 0,
            cfg_key: String::new(),
        };
        l.configure(song, cfg, -1e9);
        l
    }

    /// Re-read the settings; if who-plays-what changed, re-assign the notes and start scoring over.
    pub fn configure(&mut self, song: &Song, cfg: &LearnCfg, pos: f64) {
        let key = format!("{}|{}|{}|{}", cfg.mode, cfg.hands, cfg.hand_split, cfg.split_note);
        if key == self.cfg_key {
            return;
        }
        self.cfg_key = key;
        self.mode = match cfg.mode.to_lowercase().as_str() {
            "play" => Mode::Play,
            "wait" => Mode::Wait,
            _ => Mode::Off,
        };
        self.split_note = cfg.split_note;
        self.split = detect_split(song, &cfg.hand_split);
        self.want = match cfg.hands.to_lowercase().as_str() {
            "left" => (true, false),
            "right" => (false, true),
            _ => (true, true),
        };
        for (i, n) in song.notes.iter().enumerate() {
            let h = self.hand_of(n.track, n.ch, n.pitch);
            self.hand[i] = h;
            self.target[i] = if h == 0 { self.want.0 } else { self.want.1 };
        }
        self.reset_all(song, pos);
    }

    pub fn active(&self) -> bool {
        self.mode != Mode::Off
    }

    pub fn hand_of(&self, track: u8, ch: u8, pitch: u8) -> u8 {
        match self.split {
            Split::Tracks(r, l) if track == r || track == l => (track == r) as u8,
            Split::Channels(r, l) if ch == r || ch == l => (ch == r) as u8,
            _ => (pitch >= self.split_note) as u8,
        }
    }

    /// Note on/off events of your part (muted unless you want to hear them).
    pub fn is_my_note_event(&self, e: &SongEvent) -> bool {
        let st = e.bytes[0] & 0xF0;
        if st != 0x90 && st != 0x80 {
            return false;
        }
        let h = self.hand_of(e.track, e.bytes[0] & 0x0F, e.bytes[1] & 0x7F);
        if h == 0 { self.want.0 } else { self.want.1 }
    }

    fn reset_all(&mut self, song: &Song, pos: f64) {
        self.grade.iter_mut().for_each(|g| *g = Grade::Pending);
        self.tally = Tally::default();
        self.pass = Tally::default();
        self.streak = 0;
        self.best_streak = 0;
        self.results = false;
        self.popups.clear();
        self.take.clear();
        self.review = false;
        self.after_seek(song, pos);
    }

    fn after_seek(&mut self, song: &Song, pos: f64) {
        let i = song.notes.partition_point(|n| n.start < pos - 1e-6);
        self.miss_cursor = i;
        self.wait_cursor = i;
        self.group.clear();
        self.group_wrong = false;
        self.waiting = false;
    }

    /// The position jumped: notes from there on are un-graded so they can be played again.
    pub fn on_seek(&mut self, song: &Song, pos: f64) {
        if self.review {
            self.review_cursor = self.take.partition_point(|e| e.0 < pos - 1e-6);
            self.miss_cursor = song.notes.partition_point(|n| n.start < pos - 1e-6);
            self.results = false;
            self.popups.clear();
            return;
        }
        let first = song.notes.iter().zip(&self.target).find(|(_, t)| **t).map_or(0.0, |(n, _)| n.start);
        if pos <= first + 0.01 {
            self.reset_all(song, pos);
            return;
        }
        for (i, n) in song.notes.iter().enumerate() {
            if n.start >= pos - 1e-6 && self.grade[i] != Grade::Pending {
                self.tally.add(self.grade[i], -1);
                self.grade[i] = Grade::Pending;
            }
        }
        self.pass = Tally::default();
        self.results = false;
        self.after_seek(song, pos);
    }

    fn hit(&mut self, i: usize, g: Grade, pitch: u8, now: f64, popup: bool) {
        self.grade[i] = g;
        self.tally.add(g, 1);
        self.pass.add(g, 1);
        if g == Grade::Missed {
            self.streak = 0;
        } else {
            self.streak += 1;
            self.best_streak = self.best_streak.max(self.streak);
        }
        if popup {
            let (text, color) = match g {
                Grade::Perfect => ("Perfect", PERFECT_COLOR),
                Grade::Good => ("Good", GOOD_COLOR),
                _ => ("Miss", MISS_COLOR),
            };
            self.push_popup(pitch, text, color, now);
        }
    }

    fn push_popup(&mut self, pitch: u8, text: &'static str, color: [f32; 3], now: f64) {
        // one popup per key at a time, and never a wall of them
        self.popups.retain(|p| p.pitch != pitch);
        if self.popups.len() >= 12 {
            self.popups.remove(0);
        }
        self.popups.push(Popup { pitch, text, color, t0: now });
    }

    fn wrong(&mut self, pitch: u8, now: f64) {
        self.tally.wrong += 1;
        self.pass.wrong += 1;
        self.streak = 0;
        self.push_popup(pitch, "\u{b7}", MISS_COLOR, now);
    }

    /// You pressed a key. `t` is the song position at that moment.
    pub fn on_press(&mut self, song: &Song, cfg: &LearnCfg, pitch: u8, t: f64, speed: f64, now: f64) {
        if self.results || self.review {
            return;
        }
        let wrong_before = self.tally.wrong;
        self.on_press_inner(song, cfg, pitch, t, speed, now);
        self.take.push((t, [0x90, pitch, 90], self.tally.wrong > wrong_before));
    }

    /// Key released during a run (kept so the take can be replayed).
    pub fn on_release(&mut self, pitch: u8, t: f64) {
        if !self.results && !self.review && self.active() {
            self.take.push((t, [0x80, pitch, 0], false));
        }
    }

    fn on_press_inner(&mut self, song: &Song, cfg: &LearnCfg, pitch: u8, t: f64, speed: f64, now: f64) {
        match self.mode {
            Mode::Off => {}
            Mode::Play => {
                let speed = speed.max(0.05);
                let t = t - cfg.offset_ms as f64 / 1000.0 * speed;
                let wg = cfg.good_ms.max(cfg.perfect_ms) as f64 / 1000.0 * speed;
                let lo = song.notes.partition_point(|n| n.start < t - wg);
                let mut best: Option<(usize, f64)> = None;
                for (k, n) in song.notes[lo..].iter().enumerate() {
                    if n.start > t + wg {
                        break;
                    }
                    let i = lo + k;
                    if n.pitch == pitch && self.target[i] && self.grade[i] == Grade::Pending {
                        let d = (n.start - t).abs();
                        if best.is_none_or(|b| d < b.1) {
                            best = Some((i, d));
                        }
                    }
                }
                match best {
                    Some((i, d)) => {
                        let ms = d / speed * 1000.0;
                        let g = if ms <= cfg.perfect_ms as f64 { Grade::Perfect } else { Grade::Good };
                        self.hit(i, g, pitch, now, true);
                    }
                    None if t >= -0.5 => self.wrong(pitch, now),
                    None => {}
                }
            }
            Mode::Wait => {
                if let Some(e) = self.group.iter_mut().find(|e| e.1 == pitch) {
                    e.2 = true;
                } else if !self.group.is_empty() {
                    self.group_wrong = true;
                    self.wrong(pitch, now);
                }
            }
        }
    }

    /// Wait mode: how far the song may run right now (the next chord of yours). Call each frame
    /// before advancing; also moves on once the current chord is complete.
    pub fn limit(&mut self, song: &Song, pos: f64, now: f64) -> f64 {
        if self.mode != Mode::Wait || self.results || self.review {
            self.waiting = false;
            return f64::INFINITY;
        }
        if !self.group.is_empty() && self.group.iter().all(|e| e.2) {
            let g = if self.group_wrong { Grade::Good } else { Grade::Perfect };
            let done: Vec<(usize, u8)> = self.group.iter().map(|e| (e.0, e.1)).collect();
            for (i, p) in done {
                self.hit(i, g, p, now, false);
            }
            self.group.clear();
            self.group_wrong = false;
        }
        if self.group.is_empty() {
            let notes = &song.notes;
            while self.wait_cursor < notes.len()
                && (!self.target[self.wait_cursor] || self.grade[self.wait_cursor] != Grade::Pending || notes[self.wait_cursor].start < pos - 0.25)
            {
                self.wait_cursor += 1;
            }
            if self.wait_cursor >= notes.len() {
                self.waiting = false;
                return f64::INFINITY;
            }
            let s0 = notes[self.wait_cursor].start;
            let mut i = self.wait_cursor;
            while i < notes.len() && notes[i].start <= s0 + 0.045 {
                if self.target[i] && self.grade[i] == Grade::Pending && !self.group.iter().any(|e| e.1 == notes[i].pitch) {
                    self.group.push((i, notes[i].pitch, false));
                }
                i += 1;
            }
        }
        let s0 = self.group.first().map_or(f64::INFINITY, |e| song.notes[e.0].start);
        self.waiting = pos >= s0 - 1e-3;
        s0
    }

    /// Watch the last run back: your own playing replays over the song, misses marked.
    pub fn start_review(&mut self) -> bool {
        if self.take.is_empty() {
            return false;
        }
        self.review = true;
        self.results = false;
        self.review_cursor = 0;
        self.miss_cursor = 0;
        self.banner = None;
        true
    }

    /// Review: your recorded events that are due by `pos` (bytes, was it a wrong key).
    pub fn review_due(&mut self, pos: f64, now: f64, out: &mut Vec<[u8; 3]>) {
        while self.review_cursor < self.take.len() && self.take[self.review_cursor].0 <= pos {
            let (_, b, wrong) = self.take[self.review_cursor];
            out.push(b);
            if wrong {
                self.push_popup(b[1], "\u{b7}", MISS_COLOR, now);
            }
            self.review_cursor += 1;
        }
    }

    /// Keys to light up as a hint (wait mode): the ones of the current chord not pressed yet.
    pub fn hint(&self, p: u8) -> bool {
        self.mode == Mode::Wait && self.group.iter().any(|e| e.1 == p && !e.2)
    }

    /// Play mode: grade notes that went by without being played. Also ages the popups.
    pub fn update(&mut self, song: &Song, cfg: &LearnCfg, pos: f64, speed: f64, now: f64) {
        self.popups.retain(|p| now - p.t0 < 0.9);
        if self.review {
            // show where notes were missed as they go by
            while self.miss_cursor < song.notes.len() && song.notes[self.miss_cursor].start < pos {
                let i = self.miss_cursor;
                if self.target[i] && self.grade[i] == Grade::Missed {
                    self.push_popup(song.notes[i].pitch, "Miss", MISS_COLOR, now);
                }
                self.miss_cursor += 1;
            }
            return;
        }
        if self.mode != Mode::Play || self.results {
            return;
        }
        let wg = cfg.good_ms.max(cfg.perfect_ms) as f64 / 1000.0 * speed.max(0.05);
        let late = pos - wg - cfg.offset_ms as f64 / 1000.0 * speed;
        while self.miss_cursor < song.notes.len() && song.notes[self.miss_cursor].start < late {
            let i = self.miss_cursor;
            if self.target[i] && self.grade[i] == Grade::Pending {
                self.hit(i, Grade::Missed, song.notes[i].pitch, now, true);
            }
            self.miss_cursor += 1;
        }
    }
}

/// Which notes the right hand plays, told apart the automatic way (for printed music and fingering).
pub fn auto_upper(song: &Song) -> impl Fn(&crate::song::SongNote) -> bool {
    let split = detect_split(song, "auto");
    move |n| match split {
        Split::Tracks(r, l) if n.track == r || n.track == l => n.track == r,
        Split::Channels(r, l) if n.ch == r || n.ch == l => n.ch == r,
        _ => n.pitch >= 60,
    }
}

fn detect_split(song: &Song, how: &str) -> Split {
    let how = how.to_lowercase();
    if how == "pitch" {
        return Split::Pitch;
    }
    // the two busiest tracks (or channels); the one with the higher average pitch is the right hand
    let pick = |key: &dyn Fn(&crate::song::SongNote) -> u8| -> Option<(u8, u8)> {
        let mut cnt = [0usize; 256];
        let mut sum = [0f64; 256];
        for n in &song.notes {
            let k = key(n) as usize;
            cnt[k] += 1;
            sum[k] += n.pitch as f64;
        }
        let mut ids: Vec<usize> = (0..256).filter(|&k| cnt[k] > 0).collect();
        ids.sort_by_key(|&k| std::cmp::Reverse(cnt[k]));
        if ids.len() < 2 || cnt[ids[1]] * 20 < song.notes.len() {
            return None;
        }
        let (a, b) = (ids[0], ids[1]);
        let (ma, mb) = (sum[a] / cnt[a] as f64, sum[b] / cnt[b] as f64);
        Some(if ma >= mb { (a as u8, b as u8) } else { (b as u8, a as u8) })
    };
    let tracks = || pick(&|n| n.track).map(|(r, l)| Split::Tracks(r, l));
    let chans = || pick(&|n| n.ch).map(|(r, l)| Split::Channels(r, l));
    match how.as_str() {
        "tracks" => tracks().unwrap_or(Split::Pitch),
        "channels" => chans().unwrap_or(Split::Pitch),
        _ => tracks().or_else(chans).unwrap_or(Split::Pitch),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::SongNote;

    fn song() -> Song {
        // right hand (track 1): C D E, left hand (track 2): a C3 chord under the first note
        let n = |pitch, track, start: f64| SongNote { pitch, vel: 80, ch: 0, track, start, end: start + 0.4, finger: 0 };
        let mut notes = vec![n(60, 1, 1.0), n(62, 1, 1.5), n(64, 1, 2.0), n(48, 2, 1.0), n(52, 2, 1.0)];
        notes.sort_by(|a, b| a.start.partial_cmp(&b.start).unwrap());
        Song::from_parts("t".into(), Vec::new(), notes, 3.0, Vec::new())
    }

    fn cfg(mode: &str, hands: &str) -> LearnCfg {
        LearnCfg { mode: mode.into(), hands: hands.into(), ..Default::default() }
    }

    #[test]
    fn hands_from_tracks() {
        let s = song();
        let l = Learn::new(&s, &cfg("play", "right"));
        for (i, n) in s.notes.iter().enumerate() {
            assert_eq!(l.target[i], n.pitch >= 60, "note {}", n.pitch);
        }
    }

    #[test]
    fn play_along_grades() {
        let s = song();
        let c = cfg("play", "right");
        let mut l = Learn::new(&s, &c);
        l.on_press(&s, &c, 60, 1.02, 1.0, 0.0); // 20 ms late: perfect
        l.on_press(&s, &c, 62, 1.62, 1.0, 0.0); // 120 ms late: good
        l.on_press(&s, &c, 70, 1.8, 1.0, 0.0); // nothing there: wrong
        l.update(&s, &c, 2.5, 1.0, 0.0); // E went by: missed
        assert_eq!((l.tally.perfect, l.tally.good, l.tally.missed, l.tally.wrong), (1, 1, 1, 1));
        // at half speed the same real-time error is twice as far in song time
        let mut l = Learn::new(&s, &c);
        l.on_press(&s, &c, 60, 1.03, 0.5, 0.0);
        assert_eq!(l.tally.perfect, 1);
    }

    #[test]
    fn wait_mode_holds_until_chord_is_played() {
        let s = song();
        let c = cfg("wait", "both");
        let mut l = Learn::new(&s, &c);
        assert_eq!(l.limit(&s, 0.0, 0.0), 1.0);
        l.on_press(&s, &c, 60, 1.0, 1.0, 0.0);
        l.on_press(&s, &c, 48, 1.0, 1.0, 0.0);
        assert_eq!(l.limit(&s, 1.0, 0.0), 1.0, "52 still missing");
        assert!(l.hint(52) && !l.hint(60));
        l.on_press(&s, &c, 50, 1.0, 1.0, 0.0); // wrong key
        l.on_press(&s, &c, 52, 1.0, 1.0, 0.0);
        assert_eq!(l.limit(&s, 1.0, 0.0), 1.5);
        assert_eq!((l.tally.good, l.tally.wrong), (3, 1));
    }
}
