//! Ear and sight-reading drills: short rounds of "hear it, play it" and "read it, play it".
//! This file makes the questions and judges the answers; drills_ui.rs draws them.

use crate::score::{self, Head, Item, Measure, Score};
use crate::settings::DrillCfg;
use crate::theory;

/// Questions in a round.
pub const ROUND: usize = 10;
/// Wrong tries before the answer shows.
const TRIES: u32 = 3;

pub const LETTERS: [&str; 7] = ["C", "D", "E", "F", "G", "A", "B"];
const NATURAL: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];

/// (semitones, name)
const INTERVALS: [&str; 13] = [
    "Unison",
    "Minor 2nd",
    "Major 2nd",
    "Minor 3rd",
    "Major 3rd",
    "Perfect 4th",
    "Tritone",
    "Perfect 5th",
    "Minor 6th",
    "Major 6th",
    "Minor 7th",
    "Major 7th",
    "Octave",
];

/// Small random numbers (xorshift), so a round can be repeated in tests.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed ^ 0x9E37_79B9_7F4A_7C15 | 1)
    }
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    /// 0..n
    pub fn below(&mut self, n: usize) -> usize {
        ((self.next() >> 11) % n.max(1) as u64) as usize
    }
    /// lo..=hi
    fn range(&mut self, lo: i32, hi: i32) -> i32 {
        lo + self.below((hi - lo + 1).max(1) as usize) as i32
    }
    pub fn chance(&mut self, p: f64) -> bool {
        ((self.next() >> 11) as f64 / (1u64 << 53) as f64) < p
    }
    pub fn pick<T: Copy>(&mut self, v: &[T]) -> T {
        v[self.below(v.len())]
    }
}

/// What to drill (from the menu).
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// hear and play (true) or read and play (false)
    pub ear: bool,
    /// ear: "note", "interval", "chord", "melody"; reading: "note", "chord", "bar", or "shift"
    /// (read a tune, then play it in two other keys without the notes)
    pub kind: String,
    /// 0 easy, 1 medium, 2 hard
    pub level: u8,
    pub key: u8,
    pub minor: bool,
    /// a new key every question
    pub any_key: bool,
    /// reading: "right", "left" or "both"
    pub hands: String,
    pub bars: u8,
    /// reading bars: with a count-in and the beat (true) or at your own pace
    pub timed: bool,
    pub bpm: f32,
}

impl Plan {
    /// Questions in a round. A tune in new keys is three of them.
    pub fn round(&self) -> usize {
        if self.kind == "shift" { 9 } else { ROUND }
    }

    /// None when no drill is on (`mode` is "ear", "read" or anything else for off).
    pub fn new(mode: &str, c: &DrillCfg) -> Option<Plan> {
        if mode == "shift" {
            return Some(Plan {
                ear: false,
                kind: "shift".into(),
                level: c.read_level.min(2),
                key: 0,
                minor: c.minor,
                any_key: true,
                hands: if c.hands == "left" { "left" } else { "right" }.into(),
                bars: 2,
                timed: false,
                bpm: 90.0,
            });
        }
        let ear = match mode {
            "ear" => true,
            "read" => false,
            _ => return None,
        };
        let kind = if ear {
            ["interval", "chord", "melody"].iter().find(|k| **k == c.ear).unwrap_or(&"note")
        } else {
            ["note", "chord"].iter().find(|k| **k == c.read).unwrap_or(&"bar")
        };
        let bars = !ear && *kind == "bar";
        // settings that don't matter to this drill stay at fixed values, so changing them doesn't restart it
        let keyed = !(ear && *kind == "interval");
        Some(Plan {
            ear,
            kind: kind.to_string(),
            level: if ear { c.ear_level } else { c.read_level }.min(2),
            key: if keyed && !c.any_key { c.key % 12 } else { 0 },
            minor: keyed && c.minor,
            any_key: keyed && c.any_key,
            hands: if ear { "right" } else if c.hands == "left" { "left" } else if c.hands == "both" { "both" } else { "right" }.into(),
            bars: if bars { c.bars.clamp(1, 4) } else { 1 },
            timed: bars && c.timed,
            bpm: if bars && c.timed { c.bpm.clamp(30.0, 200.0) } else { 80.0 },
        })
    }

    /// What a best score is kept under.
    pub fn best_id(&self) -> String {
        let mut s = format!("{}-{}-{}", if self.ear { "ear" } else { "read" }, self.kind, self.level);
        if !self.ear {
            s += &format!("-{}", self.hands);
            if self.kind == "bar" {
                s += &format!("-{}{}", self.bars, if self.timed { "-timed" } else { "" });
            }
        }
        s
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Open,
    Hit,
    Early,
    Late,
    Missed,
}

/// One note to play.
#[derive(Clone, Debug)]
pub struct Target {
    pub pitch: u8,
    /// quarters from the start
    pub at: f64,
    pub mark: Mark,
}

#[derive(Clone, Debug, Default)]
pub struct Question {
    pub key: u8,
    pub minor: bool,
    /// key signature: sharps (> 0) or flats (< 0)
    pub fifths: i8,
    /// in playing order
    pub notes: Vec<Target>,
    /// any octave and any order, all held together (ear chords)
    pub chord: bool,
    /// keys shown from the start (the home note, or a melody's first note)
    pub given: Vec<u8>,
    /// what it was: "G, the 5th of C major"
    pub answer: String,
    /// (seconds, pitch, seconds held)
    sound: Vec<(f64, u8, f64)>,
    /// answers count from here (seconds into the sound)
    from: f64,
    /// reading: the music. A head's `note` is its index in `notes`.
    pub score: Option<Score>,
    /// a tune in new keys: 0 while it's read, then 1 and 2 as it's played from memory in others
    pub stage: u8,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Phase {
    /// timed reading: waiting for Start
    Ready,
    Asking,
    /// answered: when, and whether to move on by itself
    Done { at: f64, next: bool },
    /// the round is over
    Over,
}

/// Something to send to the piano sound this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Out {
    Midi([u8; 3]),
    /// a metronome click (true on the first beat of a bar)
    Click(bool),
}

pub struct Drill {
    pub plan: Option<Plan>,
    /// how much each key needs practice: the likelier ones when any key may come
    pub weights: [f32; 12],
    /// a daily session goes on without stopping for the round's score
    pub endless: bool,
    pub q: Question,
    pub phase: Phase,
    /// question number in the round, from 0
    pub n: usize,
    /// right on the first try or not, for each question answered
    pub results: Vec<bool>,
    /// the last wrong key: (pitch, when)
    pub wrong: Option<(u8, f64)>,
    /// the answer is showing
    pub shown: bool,
    /// this question can't count as first try anymore
    spoiled: bool,
    tries: u32,
    /// playing this bar again after a miss (doesn't count)
    retry: bool,
    /// when the question was asked
    asked: f64,
    /// seconds each right answer took
    times: Vec<f64>,
    /// timed reading: when beat 1 of the first bar is
    pub downbeat: f64,
    clicked: i64,
    /// the round's score, once, for the best list
    finished: Option<(String, u8)>,
    held: [bool; 128],
    queue: Vec<(f64, [u8; 3])>,
    sounding: Vec<u8>,
    rng: Rng,
}

impl Default for Drill {
    fn default() -> Self {
        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64);
        Self::seeded(seed)
    }
}

impl Drill {
    pub fn seeded(seed: u64) -> Self {
        Drill {
            plan: None,
            weights: [1.0; 12],
            endless: false,
            q: Question::default(),
            phase: Phase::Ready,
            n: 0,
            results: vec![],
            wrong: None,
            shown: false,
            spoiled: false,
            tries: 0,
            retry: false,
            asked: 0.0,
            times: vec![],
            downbeat: 0.0,
            clicked: 0,
            finished: None,
            held: [false; 128],
            queue: vec![],
            sounding: vec![],
            rng: Rng::new(seed),
        }
    }

    pub fn active(&self) -> bool {
        self.plan.is_some()
    }

    fn timed(&self) -> bool {
        self.plan.as_ref().is_some_and(|p| p.timed)
    }

    /// Seconds per quarter note.
    pub fn beat(&self) -> f64 {
        60.0 / self.plan.as_ref().map_or(80.0, |p| p.bpm) as f64
    }

    fn beats_per_bar(&self) -> i64 {
        self.q.score.as_ref().and_then(|s| s.measures.first()).map_or(4, |m| m.beats as i64)
    }

    /// Follow the menu; a changed plan starts a new round.
    pub fn set_plan(&mut self, plan: Option<Plan>, now: f64) {
        if self.plan != plan {
            self.plan = plan;
            self.new_round(now);
        }
    }

    pub fn new_round(&mut self, now: f64) {
        self.n = 0;
        self.results.clear();
        self.times.clear();
        self.queue.clear();
        if self.plan.is_some() {
            self.ask(now + 0.5);
        }
    }

    /// Make the next question and start it.
    fn ask(&mut self, now: f64) {
        let Some(plan) = self.plan.clone() else { return };
        if plan.kind == "shift" && self.n % 3 != 0 && self.q.score.is_some() {
            self.q = moved(&self.q, plan.level, &self.weights, &mut self.rng);
        } else {
            let before: Vec<u8> = self.q.notes.iter().map(|t| t.pitch).collect();
            for _ in 0..8 {
                self.q = make(&plan, &self.weights, &mut self.rng);
                if self.q.notes.iter().map(|t| t.pitch).ne(before.iter().copied()) {
                    break;
                }
            }
        }
        self.retry = false;
        self.spoiled = false;
        self.shown = false;
        self.tries = 0;
        self.wrong = None;
        self.asked = now;
        self.queue.clear();
        if plan.timed {
            if self.n == 0 {
                self.phase = Phase::Ready;
            } else {
                self.count_in(now);
            }
        } else {
            self.phase = Phase::Asking;
            if plan.ear {
                self.play_sound(now);
            }
        }
    }

    /// Timed reading: a bar of clicks, then the music.
    fn count_in(&mut self, now: f64) {
        for t in &mut self.q.notes {
            t.mark = Mark::Open;
        }
        self.wrong = None;
        self.queue.clear();
        self.phase = Phase::Asking;
        self.downbeat = now + 0.15 + self.beats_per_bar() as f64 * self.beat();
        self.clicked = -self.beats_per_bar() - 1;
    }

    fn play_sound(&mut self, now: f64) {
        self.queue.retain(|e| e.1[0] == 0x80); // let sounding notes end
        for &(t, p, d) in &self.q.sound {
            self.queue.push((now + t, [0x90, p, 74]));
            self.queue.push((now + t + d, [0x80, p, 0]));
        }
        self.queue.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    }

    /// Hear the question again. Hearing a bar you were meant to read gives it away.
    pub fn hear(&mut self, now: f64) {
        if !self.active() || matches!(self.phase, Phase::Ready | Phase::Over) || (self.timed() && self.phase == Phase::Asking) {
            return;
        }
        if self.plan.as_ref().is_some_and(|p| !p.ear) && self.phase == Phase::Asking {
            self.spoiled = true;
        }
        if let Phase::Done { at, .. } = &mut self.phase {
            *at = now + self.q.sound.iter().map(|s| s.0 + s.2).fold(0.0, f64::max) - 0.8;
        }
        self.play_sound(now);
    }

    /// Show the answer on the keys. It still has to be played.
    pub fn show(&mut self) {
        if self.phase == Phase::Asking && !self.timed() {
            self.shown = true;
            self.spoiled = true;
        }
    }

    /// Space: start, hear it again, try again or go on.
    pub fn space(&mut self, now: f64) {
        match self.phase {
            Phase::Ready => self.count_in(now),
            Phase::Over => self.new_round(now),
            Phase::Done { next: false, .. } => {
                self.retry = true;
                self.count_in(now);
            }
            Phase::Asking if self.timed() => {
                // stop and get ready again
                if now > self.downbeat && !self.retry {
                    self.results.push(false);
                    self.retry = true;
                }
                self.count_in(now);
            }
            _ => self.hear(now),
        }
    }

    /// Enter: on to the next question. An unanswered one counts as missed.
    pub fn skip(&mut self, now: f64) {
        match self.phase {
            Phase::Asking => {
                if !self.retry {
                    self.results.push(false);
                }
                self.advance(now);
            }
            Phase::Done { .. } => self.advance(now),
            Phase::Ready => self.count_in(now),
            Phase::Over => self.new_round(now),
        }
    }

    fn advance(&mut self, now: f64) {
        self.queue.retain(|e| e.1[0] == 0x80);
        self.n += 1;
        let round = self.plan.as_ref().map_or(ROUND, |p| p.round());
        if self.n >= round && self.endless {
            self.n = 0;
            self.results.clear();
        }
        if self.n >= round {
            self.n = round;
            self.phase = Phase::Over;
            self.finished = self.plan.as_ref().map(|p| (p.best_id(), self.right() as u8));
        } else {
            self.ask(now + 0.15);
        }
    }

    /// First-try answers so far.
    pub fn right(&self) -> usize {
        self.results.iter().filter(|r| **r).count()
    }

    /// Average seconds per right answer.
    pub fn pace(&self) -> Option<f64> {
        (!self.times.is_empty()).then(|| self.times.iter().sum::<f64>() / self.times.len() as f64)
    }

    /// A round's score when it has just ended: (best_id, right answers).
    pub fn take_finished(&mut self) -> Option<(String, u8)> {
        self.finished.take()
    }

    /// Seconds this question has been waiting for an answer.
    pub fn waiting(&self, now: f64) -> f64 {
        now - self.asked
    }

    /// Index of the next note to play (not for ear chords).
    pub fn current(&self) -> Option<usize> {
        self.q.notes.iter().position(|t| t.mark == Mark::Open)
    }

    fn done(&mut self, right: bool, next: bool, now: f64) {
        if !self.retry {
            self.results.push(right);
            if right {
                self.times.push((now - self.asked - self.q.from).max(0.0));
            }
        }
        self.phase = Phase::Done { at: now, next };
    }

    fn miss(&mut self, pitch: u8, t: f64) {
        // the keys of one wrong chord land together: that's one try
        if !self.wrong.is_some_and(|w| t - w.1 < 0.25) {
            self.tries += 1;
        }
        self.wrong = Some((pitch, t));
        self.spoiled = true;
        if self.tries >= TRIES {
            self.shown = true;
        }
    }

    pub fn on_release(&mut self, pitch: u8) {
        self.held[pitch as usize & 127] = false;
    }

    /// A key you pressed at `t` (`offset`: seconds of latency to forgive, for timed reading).
    pub fn on_press(&mut self, pitch: u8, t: f64, offset: f64) {
        self.held[pitch as usize & 127] = true;
        if !self.active() || self.phase != Phase::Asking {
            return;
        }
        if self.timed() {
            self.press_timed(pitch, t - offset);
            return;
        }
        if t < self.asked + self.q.from {
            return; // still listening
        }
        if self.q.chord {
            let want: Vec<u8> = self.q.notes.iter().map(|n| n.pitch % 12).collect();
            if !want.contains(&(pitch % 12)) {
                self.miss(pitch, t);
                return;
            }
            let held: Vec<u8> = (0..128u8).filter(|&p| self.held[p as usize]).map(|p| p % 12).collect();
            if want.iter().all(|w| held.contains(w)) && held.iter().all(|h| want.contains(h)) {
                self.q.notes.iter_mut().for_each(|n| n.mark = Mark::Hit);
                self.done(!self.spoiled, true, t);
            }
            return;
        }
        let Some(cur) = self.current() else { return };
        // a tune in a new key may start in any octave
        if self.q.stage > 0 && cur == 0 && self.q.notes[0].pitch % 12 == pitch % 12 {
            let by = pitch as i32 - self.q.notes[0].pitch as i32;
            if self.q.notes.iter().all(|n| (0..128).contains(&(n.pitch as i32 + by))) {
                self.q.notes.iter_mut().for_each(|n| n.pitch = (n.pitch as i32 + by) as u8);
            }
        }
        let at = self.q.notes[cur].at;
        let same = |n: &Target| (n.at - at).abs() < 1e-6 && n.pitch == pitch;
        if let Some(n) = self.q.notes.iter_mut().find(|n| same(n) && n.mark == Mark::Open) {
            n.mark = Mark::Hit;
            self.tries = 0;
            self.wrong = None;
            if self.current().is_none() {
                self.done(!self.spoiled, true, t);
            }
        } else if self.q.notes.iter().any(same) {
            // that part of the chord again
        } else if self.plan.as_ref().is_some_and(|p| p.ear && p.kind != "melody") && self.q.given.contains(&pitch) {
            // finding your place from the home note isn't a mistake
        } else {
            self.miss(pitch, t);
        }
    }

    /// How far off a timed note may be: (on time, still counts), in seconds.
    fn windows(&self) -> (f64, f64) {
        let b = self.beat();
        ((b * 0.16).clamp(0.07, 0.13), (b * 0.42).clamp(0.14, 0.32))
    }

    fn press_timed(&mut self, pitch: u8, t: f64) {
        let (tight, wide) = self.windows();
        let (beat, start) = (self.beat(), self.downbeat);
        if t < start - wide {
            return; // finding your place during the count-in
        }
        let off = |n: &Target| t - (start + n.at * beat);
        let near = self
            .q
            .notes
            .iter_mut()
            .filter(|n| n.mark == Mark::Open && n.pitch == pitch && off(n).abs() <= wide)
            .min_by(|a, b| off(a).abs().partial_cmp(&off(b).abs()).unwrap());
        match near {
            Some(n) => {
                let d = off(n);
                n.mark = if d.abs() <= tight { Mark::Hit } else if d < 0.0 { Mark::Early } else { Mark::Late };
            }
            None => {
                self.wrong = Some((pitch, t));
                self.spoiled = true;
            }
        }
    }

    /// Each frame: sounds and clicks that are due, notes missed, moving on.
    pub fn tick(&mut self, now: f64, out: &mut Vec<Out>) {
        if !self.active() {
            self.queue.clear();
            for p in self.sounding.drain(..) {
                out.push(Out::Midi([0x80, p, 0]));
            }
            return;
        }
        // sounds
        let due = self.queue.partition_point(|e| e.0 <= now);
        for (_, b) in self.queue.drain(..due).collect::<Vec<_>>() {
            if b[0] == 0x90 {
                self.sounding.push(b[1]);
                out.push(Out::Midi(b));
            } else if let Some(i) = self.sounding.iter().position(|p| *p == b[1]) {
                self.sounding.remove(i);
                // a key you're holding keeps its sound
                if !self.held[b[1] as usize] && !self.sounding.contains(&b[1]) {
                    out.push(Out::Midi(b));
                }
            }
        }
        if self.timed() && self.phase == Phase::Asking {
            let beat = self.beat();
            let per = self.beats_per_bar();
            let len: f64 = self.q.score.as_ref().map_or(4.0, |s| s.measures.iter().map(|m| m.len).sum());
            let k = ((now - self.downbeat) / beat + 1e-6).floor() as i64;
            if k > self.clicked && k >= -per && (k as f64) < len {
                self.clicked = k;
                out.push(Out::Click(k.rem_euclid(per) == 0));
            }
            let (_, wide) = self.windows();
            for n in &mut self.q.notes {
                if n.mark == Mark::Open && now > self.downbeat + n.at * beat + wide + 0.05 {
                    n.mark = Mark::Missed;
                    self.spoiled = true;
                }
            }
            if now >= self.downbeat + len * beat && self.current().is_none() {
                let right = !self.q.notes.iter().any(|n| n.mark == Mark::Missed) && !(self.wrong.is_some());
                let first = right && !self.spoiled;
                self.done(first, right, now);
            }
        }
        if let Phase::Done { at, next: true } = self.phase {
            let lifted = !self.held.iter().any(|h| *h);
            if now - at > if lifted { 1.3 } else { 3.0 } {
                self.advance(now);
            }
        }
    }

    /// Key lights: 2 for keys given to you, 3 for the answer once it's showing.
    pub fn lights(&self, g: &mut [u8; 128]) {
        if !self.active() || matches!(self.phase, Phase::Over | Phase::Ready) {
            return;
        }
        for &p in &self.q.given {
            g[p as usize & 127] = 2;
        }
        if self.shown && self.phase == Phase::Asking {
            for p in self.answer_keys() {
                g[p as usize & 127] = 3;
            }
        }
    }

    /// The keys to press now.
    pub fn answer_keys(&self) -> Vec<u8> {
        if self.q.chord {
            return self.q.notes.iter().map(|n| n.pitch).collect();
        }
        let Some(at) = self.current().map(|c| self.q.notes[c].at) else { return vec![] };
        self.q.notes.iter().filter(|n| n.mark == Mark::Open && (n.at - at).abs() < 1e-6).map(|n| n.pitch).collect()
    }
}

// ---------------------------------------------------------------------------------------------
// Making questions

/// The key signature of a key.
pub fn fifths_of(key: u8, minor: bool) -> i8 {
    if minor {
        // E flat minor, not D sharp minor (the same name the Scales page uses)
        match score::transpose_key(0, (key as i32 + 3) % 12) {
            6 => -6,
            f => f,
        }
    } else {
        score::transpose_key(0, key as i32 % 12)
    }
}

/// Letter (C = 0) of the key's home note.
fn tonic_letter(fifths: i8, minor: bool) -> i32 {
    (fifths as i32 * 4 + if minor { 5 } else { 0 }).rem_euclid(7)
}

/// The MIDI pitch of a staff step (C4 = 28) with an alteration.
fn pitch_of(step: i32, alter: i8) -> i32 {
    (step.div_euclid(7) + 1) * 12 + NATURAL[step.rem_euclid(7) as usize] + alter as i32
}

/// What the key signature does to a staff step.
fn in_key(step: i32, fifths: i8) -> i8 {
    score::key_alters(fifths)[step.rem_euclid(7) as usize]
}

/// "F#", "Bb", "Fx"
pub fn step_name(step: i32, alter: i8) -> String {
    let a = match alter {
        -2 => "bb",
        -1 => "b",
        1 => "#",
        2 => "x",
        _ => "",
    };
    format!("{}{a}", LETTERS[step.rem_euclid(7) as usize])
}

/// "C major", "F# minor"
pub fn key_name(key: u8, minor: bool) -> String {
    format!("{} {}", theory::root_name(key, minor), if minor { "minor" } else { "major" })
}

pub fn ordinal(n: i32) -> String {
    let s = match n {
        2 => "nd",
        3 => "rd",
        _ => "th",
    };
    format!("{n}{s}")
}

/// A key with a signature friendly enough for the level, the ones that need practice more often.
pub fn pick_key(level: u8, minor: bool, but: Option<u8>, weights: &[f32; 12], rng: &mut Rng) -> u8 {
    let most = [2, 4, 7][level.min(2) as usize];
    let ok: Vec<u8> = (0..12).filter(|&k| fifths_of(k, minor).abs() <= most && Some(k) != but).collect();
    let total: f64 = ok.iter().map(|&k| weights[k as usize].max(0.05) as f64).sum();
    let mut x = rng.below(1 << 20) as f64 / (1u32 << 20) as f64 * total;
    for &k in &ok {
        x -= weights[k as usize].max(0.05) as f64;
        if x < 0.0 {
            return k;
        }
    }
    ok[ok.len() - 1]
}

/// The same tune in another key, to play without seeing it.
fn moved(q: &Question, level: u8, weights: &[f32; 12], rng: &mut Rng) -> Question {
    let key = pick_key(level, q.minor, Some(q.key), weights, rng);
    let fifths = fifths_of(key, q.minor);
    // the shorter way to the new home note
    let by = (tonic_letter(fifths, q.minor) - tonic_letter(q.fifths, q.minor) + 3).rem_euclid(7) - 3;
    let mut score = q.score.clone().unwrap_or_default();
    let mut notes = Vec::new();
    for m in &mut score.measures {
        m.fifths = fifths;
        for it in &mut m.items {
            for h in &mut it.heads {
                let change = h.alter - in_key(h.step, q.fifths);
                h.step += by;
                h.alter = in_key(h.step, fifths) + change;
                h.pitch = pitch_of(h.step, h.alter).clamp(0, 127) as u8;
                if change != 0 {
                    // passing notes get the plainest name
                    (h.step, h.alter) = score::spell(h.pitch, fifths);
                }
                notes.push(target(h.pitch, m.start + it.at));
            }
        }
    }
    score::finish(&mut score);
    let sound = q.sound.iter().zip(&notes).map(|(s, n)| (s.0, n.pitch, s.2)).collect();
    Question { key, minor: q.minor, fifths, notes, sound, score: Some(score), stage: q.stage + 1, ..Default::default() }
}

/// Bars of new music for one or both hands, always in 4/4: (music, notes to play).
pub fn phrase(hands: &str, level: u8, key: u8, minor: bool, bars_: u8, rng: &mut Rng) -> (Score, Vec<Target>) {
    let plan = Plan { ear: false, kind: "bar".into(), level, key, minor, any_key: false, hands: hands.into(), bars: bars_, timed: true, bpm: 60.0 };
    let q = Question { key, minor, fifths: fifths_of(key, minor), ..Default::default() };
    bars(&q, &plan, staves_of(hands), tonic_letter(q.fifths, minor), 4, rng).finish()
}

/// 0 treble, 1 bass
pub fn staves_of(hands: &str) -> &'static [u8] {
    match hands {
        "left" => &[1],
        "both" => &[0, 1],
        _ => &[0],
    }
}

/// A new question.
fn make(plan: &Plan, weights: &[f32; 12], rng: &mut Rng) -> Question {
    let key = if plan.any_key {
        pick_key(plan.level, plan.minor, None, weights, rng)
    } else {
        plan.key % 12
    };
    let mut q = Question { key, minor: plan.minor, fifths: fifths_of(key, plan.minor), ..Default::default() };
    match (plan.ear, plan.kind.as_str()) {
        (true, "interval") => ear_interval(&mut q, plan.level, rng),
        (true, "chord") => ear_chord(&mut q, plan.level, rng),
        (true, "melody") => ear_melody(&mut q, plan.level, rng),
        (true, _) => ear_note(&mut q, plan.level, rng),
        (false, _) => reading(&mut q, plan, rng),
    }
    q
}

fn target(pitch: u8, at: f64) -> Target {
    Target { pitch, at, mark: Mark::Open }
}

/// The home note, near middle C, as (step, pitch).
fn home(q: &Question) -> (i32, u8) {
    let l = tonic_letter(q.fifths, q.minor);
    let mut step = 28 + l;
    if pitch_of(step, in_key(step, q.fifths)) > 66 {
        step -= 7;
    }
    (step, pitch_of(step, in_key(step, q.fifths)) as u8)
}

fn ear_note(q: &mut Question, level: u8, rng: &mut Rng) {
    let (hs, hp) = home(q);
    let (step, alter) = if level == 2 {
        // any key within an octave or so
        let mut p = hp;
        while p == hp {
            p = rng.range(hp as i32 - 5, hp as i32 + 14) as u8;
        }
        score::spell(p, q.fifths)
    } else {
        let s = hs + rng.range(1, if level == 0 { 4 } else { 7 });
        (s, in_key(s, q.fifths))
    };
    let p = pitch_of(step, alter) as u8;
    q.notes = vec![target(p, 0.0)];
    q.given = vec![hp];
    q.sound = vec![(0.0, hp, 0.8), (0.95, p, 1.3)];
    q.from = 0.95;
    let name = step_name(step, alter);
    let deg = (step - hs).rem_euclid(7) + 1;
    q.answer = if alter != in_key(step, q.fifths) {
        format!("{name}, outside {}", key_name(q.key, q.minor))
    } else if deg == 1 {
        format!("{name}, the home note an octave up")
    } else {
        format!("{name}, the {} of {}", ordinal(deg), key_name(q.key, q.minor))
    };
}

fn ear_interval(q: &mut Question, level: u8, rng: &mut Rng) {
    let semis = match level {
        0 => rng.pick(&[2, 4, 5, 7, 12]),
        _ => rng.range(1, 12),
    };
    let down = level == 2 && rng.chance(0.5);
    let a = if down { rng.range(60, 72) } else { rng.range(55, 67) };
    let b = if down { a - semis } else { a + semis };
    q.notes = vec![target(b as u8, 0.0)];
    q.given = vec![a as u8];
    q.sound = vec![(0.0, a as u8, 0.8), (0.95, b as u8, 1.3)];
    q.from = 0.95;
    q.answer = format!("{} {}", INTERVALS[semis as usize], if down { "down" } else { "up" });
}

fn ear_chord(q: &mut Question, level: u8, rng: &mut Rng) {
    let scale = if q.minor { "minor" } else { "major" };
    // hard: seventh chords; otherwise triads (easy leaves the diminished one out)
    let mut c = theory::degree_chord(q.key, scale, rng.below(7), level == 2);
    while level == 0 && c.name.ends_with("dim") {
        c = theory::degree_chord(q.key, scale, rng.below(7), false);
    }
    let (_, hp) = home(q);
    let mut base = hp as i32;
    if base + c.tones[0] as i32 > 66 {
        base -= 12;
    }
    let mut p: Vec<i32> = c.tones.iter().map(|t| base + *t as i32).collect();
    if level > 0 {
        // turn it over
        for _ in 0..rng.below(3) {
            let low = p.remove(0);
            p.push(low + 12);
        }
    }
    let p: Vec<u8> = p.into_iter().map(|x| x as u8).collect();
    q.chord = true;
    q.notes = p.iter().map(|&x| target(x, 0.0)).collect();
    // easy gives you the chord's lowest note, harder ones only the key's home note
    let g = if level == 0 { p[0] } else { hp };
    q.given = vec![g];
    q.sound.push((0.0, g, 0.8));
    for (i, &x) in p.iter().enumerate() {
        q.sound.push((0.95, x, 1.4));
        if level < 2 {
            // then one note at a time
            q.sound.push((2.5 + 0.35 * i as f64, x, 0.6));
        }
    }
    q.from = 0.95;
    q.answer = format!("{}  ({})  {}", c.name, c.roman, c.spelled.join(" "));
}

fn ear_melody(q: &mut Question, level: u8, rng: &mut Rng) {
    let (hs, hp) = home(q);
    let n = [3, 4, 6][level as usize];
    let hi = [4, 7, 9][level as usize];
    let mut d = if level == 0 { 0 } else { rng.pick(&[0, 2, 4]) };
    let mut steps = vec![hs + d];
    while steps.len() < n {
        d = walk(d, level, 0, hi, rng);
        steps.push(hs + d);
    }
    let gap = [0.6, 0.5, 0.42][level as usize];
    let mut names = Vec::new();
    for (i, s) in steps.iter().enumerate() {
        let a = in_key(*s, q.fifths);
        let p = pitch_of(*s, a) as u8;
        q.notes.push(target(p, i as f64));
        q.sound.push((0.95 + gap * i as f64, p, gap * if i + 1 == n { 1.8 } else { 0.95 }));
        names.push(step_name(*s, a));
    }
    // the home note sets the key, and the first note is given
    q.sound.insert(0, (0.0, hp, 0.7));
    q.given = vec![q.notes[0].pitch];
    q.from = 0.95;
    q.answer = names.join(" ");
}

/// The next step of a melody, staying within lo..=hi.
fn walk(d: i32, level: u8, lo: i32, hi: i32, rng: &mut Rng) -> i32 {
    let size = match (level, rng.below(100)) {
        (0, 0..=84) => 1,
        (0, _) => 2,
        (1, 0..=4) => 0,
        (1, 5..=59) => 1,
        (1, 60..=89) => 2,
        (1, _) => 3,
        (_, 0..=4) => 0,
        (_, 5..=44) => 1,
        (_, 45..=69) => 2,
        (_, 70..=84) => 3,
        (_, 85..=94) => 4,
        _ => 5,
    };
    let up = rng.chance(0.5);
    let a = if up { d + size } else { d - size };
    let b = if up { d - size } else { d + size };
    if (lo..=hi).contains(&a) {
        a
    } else {
        b.clamp(lo, hi)
    }
}

/// A note value: (quarters, kind, dots, rest).
type Value = (f64, u8, u8, bool);
const WHOLE: Value = (4.0, 0, 0, false);
const DOTTED_HALF: Value = (3.0, 1, 1, false);
const HALF: Value = (2.0, 1, 0, false);
const QUARTER: Value = (1.0, 2, 0, false);
const EIGHTH: Value = (0.5, 3, 0, false);
const SIXTEENTH: Value = (0.25, 4, 0, false);

/// A bar's rhythm.
fn rhythm(level: u8, beats: u32, last: bool, rng: &mut Rng) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    let mut at = 0;
    while at < beats {
        let room = beats - at;
        let two = room >= 2 && at % 2 == 0;
        if last && room == 2 {
            // end on something long
            out.push(HALF);
            at += 2;
            continue;
        }
        let r = rng.below(100);
        let part: &[Value] = match level {
            0 if two && r < 35 => &[HALF],
            0 => &[QUARTER],
            1 if two && r < 18 => &[HALF],
            1 if r < 55 => &[EIGHTH, EIGHTH],
            1 => &[QUARTER],
            _ if two && r < 10 => &[HALF],
            _ if two && r < 32 => &[(1.5, 2, 1, false), EIGHTH],
            _ if r < 60 => &[EIGHTH, EIGHTH],
            _ if r < 70 => &[EIGHTH, SIXTEENTH, SIXTEENTH],
            _ if r < 78 && at > 0 => &[(1.0, 2, 0, true)],
            _ if r < 85 && at > 0 => &[(0.5, 3, 0, true), EIGHTH],
            _ => &[QUARTER],
        };
        out.extend_from_slice(part);
        at += part.iter().map(|v| v.0).sum::<f64>().round() as u32;
    }
    out
}

/// Notes go in with a staff, position, value and staff steps.
struct Writer {
    fifths: i8,
    score: Score,
    /// (measure, item, head) comes from the sorted score afterwards
    len: f64,
}

impl Writer {
    fn new(fifths: i8, bars: usize, beats: u32) -> Self {
        let len = beats as f64;
        let measures = (0..bars)
            .map(|i| Measure { start: i as f64 * len, end: (i + 1) as f64 * len, beats, beat_type: 4, fifths, clefs: [0, 1], len, ..Default::default() })
            .collect();
        Writer { fifths, score: Score { title: String::new(), measures }, len }
    }

    /// `steps`: (staff step, change from the key signature).
    fn put(&mut self, staff: u8, bar: usize, at: f64, v: Value, steps: &[(i32, i8)]) {
        let heads = steps
            .iter()
            .map(|&(step, change)| {
                let alter = in_key(step, self.fifths) + change;
                Head { pitch: pitch_of(step, alter).clamp(0, 127) as u8, step, alter, note: score::NONE, ..Default::default() }
            })
            .collect();
        self.score.measures[bar].items.push(Item { staff, voice: 1, at, dur: v.0, kind: v.1, dots: v.2, rest: v.3, heads: if v.3 { vec![] } else { heads }, ..Default::default() });
    }

    fn rest_bar(&mut self, staff: u8, bar: usize) {
        let len = self.len;
        self.score.measures[bar].items.push(Item { staff, voice: 1, dur: len, rest: true, whole_bar: true, ..Default::default() });
    }

    /// Beams and accidentals, and every note as a target in playing order.
    fn finish(mut self) -> (Score, Vec<Target>) {
        score::finish(&mut self.score);
        let mut notes = Vec::new();
        for m in &mut self.score.measures {
            for it in &mut m.items {
                for h in &mut it.heads {
                    h.note = notes.len() as u32;
                    notes.push(target(h.pitch, m.start + it.at));
                }
            }
        }
        (self.score, notes)
    }
}

/// The lowest home-note step for a staff that keeps five fingers on or near it.
fn hand_base(staff: u8, letter: i32) -> i32 {
    if staff == 0 {
        28 + letter
    } else if letter <= 2 {
        21 + letter
    } else {
        14 + letter
    }
}

fn reading(q: &mut Question, plan: &Plan, rng: &mut Rng) {
    let staves = staves_of(&plan.hands);
    let letter = tonic_letter(q.fifths, q.minor);
    let level = plan.level;
    let w = match plan.kind.as_str() {
        "bar" | "shift" => {
            let beats = if level > 0 && rng.chance(0.3) { 3 } else { 4 };
            bars(q, plan, staves, letter, beats, rng)
        }
        kind => {
            let mut w = Writer::new(q.fifths, 1, 4);
            let st = rng.pick(staves);
            // on the staff, then two and three ledger lines out
            let (lo, hi) = if st == 0 { (30, 38) } else { (18, 26) };
            let out = [0, 4, 6][level as usize];
            let (lo, hi) = (lo - out, hi + out);
            let steps: Vec<(i32, i8)> = if kind == "chord" {
                let count = if level == 2 { 4 } else { 3 };
                let mut c: Vec<i32> = (0..count).map(|i| 2 * i).collect();
                if level > 0 {
                    for _ in 0..rng.below(count as usize) {
                        let low = c.remove(0);
                        c.push(low + 7);
                    }
                }
                let span = c[c.len() - 1] - c[0];
                let root = rng.range(lo + 1, (hi - 1 - span).max(lo + 1)) - c[0];
                c.iter().map(|d| (root + d, 0)).collect()
            } else {
                let s = rng.range(lo, hi);
                vec![(s, if level == 2 && rng.chance(0.4) { sharpen_or_flatten(s, q.fifths, rng) } else { 0 })]
            };
            w.put(st, 0, 0.0, WHOLE, &steps);
            for &o in staves.iter().filter(|&&o| o != st) {
                w.rest_bar(o, 0);
            }
            w
        }
    };
    let (score, notes) = w.finish();
    let names: Vec<String> = score.measures.iter().flat_map(|m| m.items.iter().flat_map(|i| i.heads.iter().map(|h| step_name(h.step, h.alter)))).collect();
    q.answer = if matches!(plan.kind.as_str(), "bar" | "shift") {
        String::new()
    } else if plan.kind == "chord" {
        let p: Vec<u8> = notes.iter().map(|n| n.pitch).collect();
        match crate::chords::name(&p, q.fifths < 0) {
            Some(n) => format!("{n}   {}", names.join(" ")),
            None => names.join(" "),
        }
    } else {
        names.join(" ")
    };
    let beat = 60.0 / plan.bpm as f64;
    let mut durs = score.measures.iter().flat_map(|m| m.items.iter().flat_map(|i| i.heads.iter().map(|_| i.dur)));
    q.sound = notes.iter().map(|n| (0.1 + n.at * beat, n.pitch, durs.next().unwrap_or(1.0) * beat * 0.95)).collect();
    q.notes = notes;
    q.score = Some(score);
}

/// A sharp or flat (or natural) that reads normally on this step: no double accidentals, and no
/// Cb, E#, Fb or B# outside the key.
fn sharpen_or_flatten(step: i32, fifths: i8, rng: &mut Rng) -> i8 {
    let a = in_key(step, fifths);
    let l = step.rem_euclid(7);
    let ok = |c: i8| match a + c {
        0 => true,
        1 => l != 2 && l != 6,
        -1 => l != 0 && l != 3,
        _ => false,
    };
    let c = if rng.chance(0.5) { 1 } else { -1 };
    if ok(c) {
        c
    } else if ok(-c) {
        -c
    } else {
        0
    }
}

/// Bars of music: a melody, over held notes or chords when both hands play.
fn bars(q: &Question, plan: &Plan, staves: &[u8], letter: i32, beats: u32, rng: &mut Rng) -> Writer {
    let level = plan.level;
    let count = plan.bars as usize;
    let mut w = Writer::new(q.fifths, count, beats);
    let melody = staves[0];
    let base = hand_base(melody, letter);
    // steps above the home note
    let (lo, hi) = match level {
        0 => (0, 4),
        1 => (-1, 7),
        _ => (-2, 9),
    };
    let (slo, shi) = if melody == 0 { (26, 42) } else { (14, 30) };
    let (lo, hi) = (lo.max(slo - base), hi.min(shi - base));
    let mut d = rng.pick(&[0, 2, 4]).clamp(lo, hi);
    let mut first = true;
    for bar in 0..count {
        let last = bar + 1 == count;
        let mut at = 0.0;
        let values = rhythm(level, beats, last && level < 2, rng);
        let n = values.len();
        for (i, v) in values.into_iter().enumerate() {
            if v.3 {
                w.put(melody, bar, at, v, &[]);
                at += v.0;
                continue;
            }
            let before = d;
            if !first {
                d = walk(d, level, lo, hi, rng);
            }
            first = false;
            if last && i + 1 == n {
                // come to rest on a note of the home chord
                d = [-7, -5, -3, 0, 2, 4, 7, 9].into_iter().filter(|c| (lo..=hi).contains(c)).min_by_key(|c| (c - d).abs()).unwrap_or(d);
            }
            // accidentals only where the tune moves by step, so they read like passing notes
            let change = if level == 2 && (d - before).abs() == 1 && v.0 <= 1.0 && !(last && i + 1 == n) && rng.chance(0.25) { sharpen_or_flatten(base + d, q.fifths, rng) } else { 0 };
            let mut steps = vec![(base + d, change)];
            if level == 2 && v.0 >= 1.0 && change == 0 && rng.chance(0.3) {
                steps.push((base + d + 2, 0));
            }
            w.put(melody, bar, at, v, &steps);
            at += v.0;
        }
    }
    if staves.len() > 1 {
        let base = hand_base(1, letter);
        for bar in 0..count {
            let root = if bar + 1 == count && count > 1 { 0 } else { rng.pick(&[0, 0, 4, 3]) };
            // keep the chord's top under middle C
            let root = if base + root + 4 > 27 { root - 7 } else { root };
            let long = if beats == 3 { DOTTED_HALF } else { WHOLE };
            match level {
                0 => w.put(1, bar, 0.0, long, &[(base + root, 0)]),
                1 if beats == 4 => {
                    w.put(1, bar, 0.0, HALF, &[(base + root, 0)]);
                    w.put(1, bar, 2.0, HALF, &[(base + root + rng.pick(&[2, 4]), 0)]);
                }
                1 => w.put(1, bar, 0.0, long, &[(base + root, 0), (base + root + 4, 0)]),
                _ => {
                    let chord = [(base + root, 0), (base + root + 2, 0), (base + root + 4, 0)];
                    if rng.chance(0.5) {
                        w.put(1, bar, 0.0, QUARTER, &chord[..1]);
                        for b in 1..beats {
                            w.put(1, bar, b as f64, QUARTER, &chord[1..]);
                        }
                    } else {
                        w.put(1, bar, 0.0, long, &chord);
                    }
                }
            }
        }
    }
    w
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(mode: &str, kind: &str, level: u8) -> Plan {
        let mut c = DrillCfg { ear_level: level, read_level: level, ..Default::default() };
        c.ear = kind.into();
        c.read = kind.into();
        c.timed = false;
        Plan::new(mode, &c).unwrap()
    }

    fn started(p: Plan) -> Drill {
        let mut d = Drill::seeded(7);
        d.set_plan(Some(p), 0.0);
        d
    }

    #[test]
    fn signatures() {
        assert_eq!(fifths_of(0, false), 0);
        assert_eq!(fifths_of(2, false), 2);
        assert_eq!(fifths_of(9, true), 0);
        assert_eq!(fifths_of(3, true), -6);
        for k in 0..12 {
            for minor in [false, true] {
                // the home note's letter matches the name the Scales page shows
                let f = fifths_of(k, minor);
                let l = tonic_letter(f, minor);
                assert_eq!(step_name(l, in_key(l, f)), theory::root_name(k, minor));
                assert_eq!(pitch_of(28 + l, in_key(l, f)) % 12, k as i32);
            }
        }
    }

    #[test]
    fn every_question_is_playable_and_adds_up() {
        let mut rng = Rng::new(3);
        for (mode, kinds) in [("ear", ["note", "interval", "chord", "melody"].as_slice()), ("read", ["note", "chord", "bar"].as_slice())] {
            for kind in kinds {
                for level in 0..3 {
                    for hands in ["right", "left", "both"] {
                        for i in 0..120 {
                            let mut p = plan(mode, kind, level);
                            p.hands = hands.into();
                            p.any_key = i % 2 == 0;
                            p.minor = i % 3 == 0;
                            p.bars = 1 + (i % 4) as u8;
                            let q = make(&p, &[1.0; 12], &mut rng);
                            assert!(!q.notes.is_empty());
                            assert!(q.notes.iter().all(|n| (32..=96).contains(&n.pitch)), "{kind} {level} {:?}", q.notes);
                            assert!(q.notes.windows(2).all(|w| w[0].at <= w[1].at));
                            let Some(s) = &q.score else { continue };
                            for m in &s.measures {
                                for st in 0..2u8 {
                                    let len: f64 = m.items.iter().filter(|i| i.staff == st).map(|i| i.dur).sum();
                                    let used = hands == "both" || (hands == "left") == (st == 1);
                                    assert!((len - if used { m.len } else { 0.0 }).abs() < 1e-9, "staff {st}: {len}");
                                }
                                for it in m.items.iter().filter(|i| !i.whole_bar) {
                                    assert!((score::value_len(it.kind, it.dots) - it.dur).abs() < 1e-9);
                                    for h in &it.heads {
                                        assert_eq!(q.notes[h.note as usize].pitch, h.pitch);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn ear_note_wrong_then_shown_then_right() {
        let mut d = started(plan("ear", "note", 0));
        let p = d.q.notes[0].pitch;
        d.on_press(p, 0.6, 0.0); // before the note has sounded
        assert_eq!(d.phase, Phase::Asking);
        d.on_press(d.q.given[0], 3.0, 0.0); // the home note is free
        assert!(d.wrong.is_none());
        for t in [4.0, 5.0, 6.0] {
            d.on_press(p + 20, t, 0.0);
        }
        assert!(d.shown);
        assert_eq!(d.answer_keys(), [p]);
        d.on_press(p, 7.0, 0.0);
        assert!(matches!(d.phase, Phase::Done { next: true, .. }));
        assert_eq!(d.results, [false]);
    }

    #[test]
    fn ear_chord_in_any_octave_held_together() {
        let mut d = started(plan("ear", "chord", 0));
        let c: Vec<u8> = d.q.notes.iter().map(|n| n.pitch - 12).collect();
        d.on_press(c[0], 3.0, 0.0);
        d.on_release(c[0]);
        d.on_press(c[1], 3.1, 0.0);
        d.on_press(c[2], 3.2, 0.0);
        assert_eq!(d.phase, Phase::Asking);
        d.on_press(c[0], 3.3, 0.0);
        assert!(matches!(d.phase, Phase::Done { .. }));
        assert_eq!(d.results, [true]);
        // moves on once the keys are up
        let mut out = vec![];
        c.iter().for_each(|&p| d.on_release(p));
        d.tick(5.0, &mut out);
        assert_eq!((d.n, d.phase), (1, Phase::Asking));
    }

    #[test]
    fn one_wrong_chord_is_one_try() {
        let mut d = started(plan("ear", "chord", 0));
        let want: Vec<u8> = d.q.notes.iter().map(|n| n.pitch % 12).collect();
        let bad: Vec<u8> = (60..72).filter(|p| !want.contains(&(p % 12))).take(3).collect();
        for (i, p) in bad.iter().enumerate() {
            d.on_press(*p, 3.0 + i as f64 * 0.01, 0.0);
        }
        assert_eq!(d.tries, 1);
        assert!(!d.shown);
    }

    #[test]
    fn reading_at_your_own_pace() {
        let mut p = plan("read", "bar", 2);
        p.hands = "both".into();
        let mut d = started(p);
        let mut t = 1.0;
        while d.phase == Phase::Asking {
            let keys = d.answer_keys();
            assert!(!keys.is_empty());
            for k in keys {
                d.on_press(k, t, 0.0);
                d.on_release(k);
                t += 0.3;
            }
        }
        assert_eq!(d.results, [true]);
    }

    fn timed() -> Drill {
        let mut p = plan("read", "bar", 0);
        p.timed = true;
        p.bars = 1;
        p.bpm = 60.0;
        let mut d = started(p);
        assert_eq!(d.phase, Phase::Ready);
        d.space(10.0);
        d
    }

    #[test]
    fn reading_in_time() {
        let mut d = timed();
        assert!((d.downbeat - 14.15).abs() < 1e-9);
        let mut out = vec![];
        let ns: Vec<(u8, f64)> = d.q.notes.iter().map(|n| (n.pitch, n.at)).collect();
        for (i, (p, at)) in ns.iter().enumerate() {
            // the second one a little late
            d.on_press(*p, d.downbeat + at + if i == 1 { 0.2 } else { 0.02 }, 0.0);
            d.on_release(*p);
        }
        assert_eq!(d.q.notes[0].mark, Mark::Hit);
        assert_eq!(d.q.notes[1].mark, Mark::Late);
        let mut t = 10.0;
        while t < 18.2 {
            d.tick(t, &mut out);
            t += 0.01;
        }
        assert_eq!(out, [true, false, false, false, true, false, false, false].map(Out::Click));
        assert_eq!(d.results, [true]);
    }

    #[test]
    fn a_missed_bar_waits_and_can_be_retried() {
        let mut d = timed();
        let mut out = vec![];
        d.tick(30.0, &mut out);
        assert!(matches!(d.phase, Phase::Done { next: false, .. }));
        assert_eq!(d.results, [false]);
        d.space(31.0);
        assert!(d.q.notes.iter().all(|n| n.mark == Mark::Open));
        for (p, at) in d.q.notes.iter().map(|n| (n.pitch, n.at)).collect::<Vec<_>>() {
            d.on_press(p, d.downbeat + at, 0.0);
            d.on_release(p);
        }
        d.tick(d.downbeat + 4.01, &mut out);
        // played right this time, so it moves on; the round still counts the first try
        assert!(matches!(d.phase, Phase::Done { next: true, .. }));
        assert_eq!(d.results, [false]);
    }

    #[test]
    fn a_round_ends_with_a_score() {
        let mut d = started(plan("read", "note", 0));
        let mut out = vec![];
        let mut t = 1.0;
        for i in 0..ROUND {
            if i == 3 {
                d.skip(t);
            } else {
                let p = d.answer_keys()[0];
                d.on_press(p, t + 1.0, 0.0);
                d.on_release(p);
                d.tick(t + 3.0, &mut out);
            }
            t += 4.0;
        }
        assert_eq!(d.phase, Phase::Over);
        assert_eq!(d.take_finished(), Some(("read-note-0-right".into(), 9)));
        assert_eq!(d.take_finished(), None);
        d.space(t);
        assert_eq!((d.n, d.results.len()), (0, 0));
    }

    #[test]
    fn a_tune_moves_to_other_keys() {
        for seed in 0..60 {
            let mut c = DrillCfg { read_level: (seed % 3) as u8, minor: seed % 2 == 0, ..Default::default() };
            c.hands = if seed % 5 == 0 { "left" } else { "right" }.into();
            let mut d = Drill::seeded(seed);
            d.set_plan(Plan::new("shift", &c), 0.0);
            let shape = |q: &Question| q.notes.iter().map(|n| n.pitch as i32 - q.notes[0].pitch as i32).collect::<Vec<_>>();
            let tune = shape(&d.q);
            let mut t = 1.0;
            for stage in 0..3u8 {
                assert_eq!((d.q.stage, d.phase), (stage, Phase::Asking));
                assert_eq!(shape(&d.q), tune, "the same tune");
                assert_eq!(d.q.fifths, fifths_of(d.q.key, d.q.minor));
                assert_eq!(d.q.score.as_ref().unwrap().measures[0].fifths, d.q.fifths);
                for h in d.q.score.as_ref().unwrap().measures.iter().flat_map(|m| &m.items).flat_map(|i| &i.heads) {
                    assert_eq!(pitch_of(h.step, h.alter), h.pitch as i32);
                    assert_eq!(d.q.notes[h.note as usize].pitch, h.pitch);
                }
                // new keys count in any octave
                let up = if stage == 2 { 12 } else { 0 };
                while d.phase == Phase::Asking {
                    let lift = if d.current() == Some(0) { up } else { 0 };
                    for k in d.answer_keys() {
                        d.on_press(k + lift, t, 0.0);
                        d.on_release(k + lift);
                    }
                    t += 0.3;
                }
                d.tick(t + 2.0, &mut vec![]);
                t += 3.0;
            }
            assert_eq!(d.results, [true; 3]);
            assert_eq!((d.n, d.q.stage), (3, 0));
        }
    }

    #[test]
    fn weak_keys_come_more_often() {
        let mut w = [0.2; 12];
        w[7] = 1.2;
        let mut rng = Rng::new(4);
        let n = (0..1000).filter(|_| pick_key(2, false, None, &w, &mut rng) == 7).count();
        assert!((250..450).contains(&n), "{n}");
        assert!((0..100).all(|_| pick_key(0, false, Some(7), &w, &mut rng) != 7));
    }

    #[test]
    fn a_key_you_hold_keeps_its_sound() {
        let mut d = started(plan("ear", "note", 0));
        let p = d.q.notes[0].pitch;
        let mut out = vec![];
        d.tick(1.5, &mut out);
        assert!(out.contains(&Out::Midi([0x90, p, 74])));
        d.on_press(p, 1.6, 0.0);
        out.clear();
        d.tick(2.9, &mut out);
        assert!(!out.contains(&Out::Midi([0x80, p, 0])));
    }
}
