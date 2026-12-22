//! Half pedaling: a continuous sustain pedal, fitted to the player's own by a short calibration, and
//! the drills for it.
//!
//! What the pedal sends is evened out right where it comes in (`from_keyboard`), so everything after
//! that (sound, light, trainer, recordings, Play together) sees 0 = up, 127 = all the way down and
//! 64 = halfway, whatever the pedal itself sends. The dampers are off the strings a little from
//! `LIFT` and clear of them from `CLEAR`; in between, held notes fade (see `half_pedal_damping`).

use crate::settings::Settings;
use crate::theory;
use rustysynth::{half_pedal_damping, pedal_lift};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

/// From here down the dampers start to lift: below it the pedal is up.
pub const LIFT: u8 = 32;
/// From here down they no longer touch the strings.
pub const CLEAR: u8 = 96;

// -- from the pedal to the app -------------------------------------------------------------------

/// The calibration for the MIDI threads: on, up, down, half (of 255), one byte each.
static FIT: AtomicU32 = AtomicU32::new(0);
/// The last value a pedal really sent, and how many came before it.
static RAW: AtomicU32 = AtomicU32::new(0);
/// Which values it has sent since the calibration started (a bit per value).
static SEEN: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];

/// How fast (dB per second) a note stops with the pedal up: about 80 on the piano sound as recorded,
/// 40 with the default release length.
static RELEASE: AtomicU32 = AtomicU32::new(40f32.to_bits());

/// Use these settings for the pedal from now on.
pub fn configure(s: &Settings) {
    let m = &s.midi;
    let half = (m.pedal_half.clamp(0.2, 0.8) * 255.0).round();
    RELEASE.store((80.0 / s.audio.release_scale.clamp(0.5, 4.0)).to_bits(), Ordering::Relaxed);
    FIT.store(u32::from_le_bytes([s.audio.half_pedal as u8, m.pedal_up, m.pedal_down, half as u8]), Ordering::Relaxed);
}

/// A message straight from a keyboard: its pedal, evened out (when the continuous pedal is on).
pub fn from_keyboard(mut b: [u8; 3]) -> [u8; 3] {
    if b[0] & 0xF0 == 0xB0 && b[1] == 64 {
        let raw = b[2] & 0x7F;
        SEEN[(raw / 64) as usize].fetch_or(1 << (raw % 64), Ordering::Relaxed);
        let n = RAW.load(Ordering::Relaxed) >> 8;
        RAW.store((n.wrapping_add(1) << 8) | raw as u32, Ordering::Release);
        let [on, up, down, half] = FIT.load(Ordering::Relaxed).to_le_bytes();
        if on != 0 {
            b[2] = fit(raw, up, down, half as f32 / 255.0);
        }
    }
    b
}

/// The value the pedal sent last (None until it's used).
pub fn raw() -> Option<(u32, u8)> {
    let r = RAW.load(Ordering::Acquire);
    (r != 0).then_some((r >> 8, r as u8))
}

/// How many different values it has sent since `forget`.
fn seen() -> u32 {
    SEEN.iter().map(|s| s.load(Ordering::Relaxed).count_ones()).sum()
}

fn forget() {
    SEEN.iter().for_each(|s| s.store(0, Ordering::Relaxed));
}

/// `raw` on a pedal that sends `up`..`down` (either way around), with its halfway point moved to 64.
pub fn fit(raw: u8, up: u8, down: u8, half: f32) -> u8 {
    let span = down as f32 - up as f32;
    if span.abs() < 1.0 {
        return raw;
    }
    // a little slack at both ends: pedals rarely come back to exactly the same value
    let x = (((raw as f32 - up as f32) / span - 0.04) / 0.92).clamp(0.0, 1.0);
    let h = half.clamp(0.2, 0.8);
    let y = if x < h { 0.5 * x / h } else { 0.5 + 0.5 * (x - h) / (1.0 - h) };
    (y * 127.0).round() as u8
}

/// The calibration: press all the way and hold, then let go.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Press,
    LetGo,
    /// what the pedal sends (up, down)
    Done(u8, u8),
    /// it only ever sent two values: an on/off pedal
    OnOff,
}

pub struct Calibration {
    pub step: Step,
    msg: u32,
    v: Option<u8>,
    /// the value it has stayed near, and since when
    near: u8,
    since: f64,
    down: u8,
    lo: u8,
    hi: u8,
}

impl Calibration {
    pub fn new() -> Self {
        forget();
        Self { step: Step::Press, msg: raw().map_or(0, |r| r.0), v: None, near: 0, since: 0.0, down: 0, lo: 127, hi: 0 }
    }

    /// Once a frame.
    pub fn update(&mut self, now: f64) {
        self.feed(raw().filter(|r| r.0 != self.msg), seen(), now);
    }

    fn feed(&mut self, new: Option<(u32, u8)>, seen: u32, now: f64) {
        if let Some((n, v)) = new {
            self.msg = n;
            if self.v.is_none() || v.abs_diff(self.near) > 3 {
                self.near = v;
                self.since = now;
            }
            self.v = Some(v);
            self.lo = self.lo.min(v);
            self.hi = self.hi.max(v);
        }
        let Some(v) = self.v.filter(|_| now - self.since > 0.8) else { return };
        match self.step {
            Step::Press => {
                self.down = v;
                self.step = Step::LetGo;
            }
            Step::LetGo if v.abs_diff(self.down) >= 20 => {
                // in case it was pressed a little further after settling
                let down = if v < self.down { self.hi } else { self.lo };
                self.step = if seen <= 2 { Step::OnOff } else { Step::Done(v, down) };
            }
            _ => {}
        }
    }
}

// -- fading under half-lifted dampers --------------------------------------------------------------

/// How far (dB) a note fades in `dt` seconds with the pedal at `depth`; none left once it's up.
pub fn fade(key: u8, depth: u8, dt: f64) -> f32 {
    let release = f32::from_bits(RELEASE.load(Ordering::Relaxed));
    match pedal_lift(depth as i32) {
        l if l <= 0.0 => f32::INFINITY,
        l if l >= 1.0 => 0.0,
        l => half_pedal_damping(key as i32, l) * release * dt.max(0.0) as f32,
    }
}

/// The pedal's depth over time, for drawing.
#[derive(Default)]
pub struct DepthLog(VecDeque<(f64, u8)>);

impl DepthLog {
    pub fn push(&mut self, t: f64, depth: u8) {
        self.0.push_back((t, depth));
    }

    /// Forget what's older than `from` (keeping the depth it was at then).
    pub fn trim(&mut self, from: f64) {
        while self.0.len() > 1 && self.0[1].0 < from {
            self.0.pop_front();
        }
    }

    pub fn list(&self) -> Vec<(f64, u8)> {
        self.0.iter().copied().collect()
    }
}

// -- the drills --------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// "find" or "bass"
    pub what: String,
    pub key: u8,
    pub minor: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grade {
    Clean,
    /// find: slipped out of the band before the time was up
    Wobbly,
    /// bass: the pedal stayed down
    Held,
    /// bass: old notes hardly faded
    Little,
    /// bass: an old key was still down
    Stuck,
    /// bass: the bass went with the chord
    BassLost,
}

impl Grade {
    pub fn name(self) -> &'static str {
        match self {
            Grade::Clean => "Clean",
            Grade::Wobbly => "Wobbly",
            Grade::Held => "Blurred",
            Grade::Little => "Not enough",
            Grade::Stuck => "Old key held",
            Grade::BassLost => "Bass lost",
        }
    }

    pub fn tip(self) -> &'static str {
        match self {
            Grade::Clean => "",
            Grade::Wobbly => "Rest your heel on the floor and move only your ankle.",
            Grade::Held => "The pedal stayed down. Ease it up to halfway with each new chord.",
            Grade::Little => "Come up a little higher, or stay there a moment longer.",
            Grade::Stuck => "Let go of the old chord before you ease the pedal up.",
            Grade::BassLost => "Too high or too long. Stop halfway, then press again.",
        }
    }
}

/// What to do now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cue {
    /// press all the way down
    Down,
    /// ease up into the band
    Ease,
    /// in the band: stay
    Stay,
    /// play the bass note and the chord together
    Start,
    /// let go of the keys, the pedal holds them
    LetGo,
    /// play the next chord
    Play,
}

/// "find": how long to hold, and how far off the target still counts.
pub const HOLD: f64 = 2.0;
const BAND: f32 = 0.1;
/// "bass": old notes should fade this much (dB) while the bass loses no more than that.
const THIN: f32 = 8.0;
const BASS: f32 = 12.0;
/// Pressed all the way again.
const FULL: u8 = 108;
const TARGETS: [f32; 8] = [0.5, 0.5, 0.6, 0.4, 0.5, 0.65, 0.35, 0.5];

/// A chord over the held bass.
#[derive(Clone, Debug, PartialEq)]
pub struct Chord {
    pub notes: Vec<u8>,
    pub label: String,
}

struct Change {
    /// old notes that should clear, and how far (dB) they and the bass have faded
    old: Vec<(u8, f32)>,
    bass: f32,
    eased: bool,
}

pub struct Coach {
    pub plan: Option<Plan>,
    pub bass: u8,
    pub chords: Vec<Chord>,
    /// the target or chord to do next
    pub idx: usize,
    pub results: Vec<Grade>,
    pub rounds: u32,
    pub last: Option<(Grade, f64)>,
    pub wrong: Option<(u8, f64)>,
    pub depth: u8,
    pub log: DepthLog,
    down: [bool; 128],
    clock: f64,
    /// find: pressed all the way since the last target, in the band since, slipped out
    ready: bool,
    within: Option<f64>,
    slipped: bool,
    /// bass: keys of the chord being played, and the change being judged
    got: Vec<u8>,
    change: Option<Change>,
}

impl Default for Coach {
    fn default() -> Self {
        Self {
            plan: None,
            bass: 36,
            chords: vec![],
            idx: 0,
            results: vec![],
            rounds: 0,
            last: None,
            wrong: None,
            depth: 0,
            log: DepthLog::default(),
            down: [false; 128],
            clock: 0.0,
            ready: false,
            within: None,
            slipped: false,
            got: vec![],
            change: None,
        }
    }
}

/// Chords that share a bass note: the tonic stays while they change above it.
fn chords(key: u8, minor: bool) -> (u8, Vec<Chord>) {
    let k = key as i32 % 12;
    // the bass stays low and the chords high, where the pedal tells them apart best
    let low = if k > 6 { k - 12 } else { k };
    // I IV I V I vi IV V I (in minor: i iv i V i VI iv V i), as (semitones, root, minor chord)
    let (one, four, five, six) = if minor {
        (([0, 3, 7], 0, true), ([0, 5, 8], 5, true), ([-1, 2, 7], 7, false), ([0, 3, 8], 8, false))
    } else {
        (([0, 4, 7], 0, false), ([0, 5, 9], 5, false), ([-1, 2, 7], 7, false), ([0, 4, 9], 9, true))
    };
    let list = [one, four, one, five, one, six, four, five, one];
    let name = |root: i32, m: bool| {
        let r = theory::root_name(((k + root) % 12) as u8, m);
        if m {
            format!("{r}m")
        } else {
            r
        }
    };
    let chords = list.iter().map(|&(n, root, m)| Chord { notes: n.iter().map(|s| (60 + k + s) as u8).collect(), label: name(root, m) }).collect();
    ((36 + low) as u8, chords)
}

impl Coach {
    pub fn set_plan(&mut self, plan: Option<Plan>) {
        if self.plan != plan {
            let (bass, chords) = plan.as_ref().filter(|p| p.what == "bass").map_or((36, vec![]), |p| chords(p.key, p.minor));
            *self = Coach { plan, bass, chords, depth: self.depth, log: std::mem::take(&mut self.log), down: self.down, clock: self.clock, ..Default::default() };
        }
    }

    pub fn active(&self) -> bool {
        self.plan.is_some()
    }

    pub fn restart(&mut self) {
        let p = self.plan.take();
        self.set_plan(p);
    }

    pub fn find(&self) -> bool {
        self.plan.as_ref().is_some_and(|p| p.what != "bass")
    }

    /// Things to do in a round.
    pub fn count(&self) -> usize {
        if self.find() {
            TARGETS.len()
        } else {
            self.chords.len().saturating_sub(1)
        }
    }

    pub fn over(&self) -> bool {
        self.active() && self.results.len() >= self.count()
    }

    pub fn clean(&self) -> usize {
        self.results.iter().filter(|g| **g == Grade::Clean).count()
    }

    pub fn stars(&self) -> usize {
        match self.clean() * 100 / self.count().max(1) {
            85.. => 3,
            60.. => 2,
            _ => 1,
        }
    }

    /// The most common problem of the round.
    pub fn worst(&self) -> Option<Grade> {
        let n = |g: Grade| self.results.iter().filter(|r| **r == g).count();
        self.results.iter().copied().filter(|g| *g != Grade::Clean).max_by_key(|&g| n(g))
    }

    /// The stretch of depth (0..1) to be in.
    pub fn band(&self) -> (f32, f32) {
        if self.find() {
            let t = TARGETS[self.idx % TARGETS.len()];
            (t - BAND, t + BAND)
        } else {
            (0.36, 0.64)
        }
    }

    fn in_band(&self) -> bool {
        let (a, b) = self.band();
        (a..=b).contains(&(self.depth as f32 / 127.0))
    }

    /// How much of the hold is done, 0..1.
    pub fn held(&self, now: f64) -> f32 {
        self.within.map_or(0.0, |t| ((now - t) / HOLD).clamp(0.0, 1.0) as f32)
    }

    pub fn next(&self) -> Option<&Chord> {
        self.chords.get(if self.over() { 0 } else { self.idx })
    }

    /// The keys to press next.
    pub fn next_keys(&self) -> Vec<u8> {
        match (self.cue(), self.next()) {
            (Cue::Start, Some(c)) => c.notes.iter().copied().chain([self.bass]).collect(),
            (Cue::Play, Some(c)) => c.notes.clone(),
            _ => vec![],
        }
    }

    pub fn cue(&self) -> Cue {
        if self.find() {
            return if !self.ready {
                Cue::Down
            } else if self.in_band() {
                Cue::Stay
            } else {
                Cue::Ease
            };
        }
        if self.idx == 0 || self.over() {
            return Cue::Start;
        }
        match &self.change {
            Some(c) if self.thinned(c) => Cue::Down,
            Some(c) if c.old.iter().any(|o| self.down[o.0 as usize]) => Cue::LetGo,
            Some(_) => Cue::Ease,
            None if self.depth < FULL => Cue::Down,
            None if (0..60).any(|k| self.down[k]) => Cue::LetGo,
            None => Cue::Play,
        }
    }

    fn thinned(&self, c: &Change) -> bool {
        c.old.iter().all(|o| o.1 >= THIN)
    }

    fn finish(&mut self, g: Grade, t: f64) {
        self.results.push(g);
        self.last = Some((g, t));
        if self.over() {
            self.rounds += 1;
        }
    }

    /// One live MIDI message at `t`.
    pub fn midi(&mut self, b: [u8; 3], t: f64) {
        let (st, k, v) = (b[0] & 0xF0, b[1] & 0x7F, b[2] & 0x7F);
        self.run(t);
        match st {
            0x90 if v > 0 => {
                self.down[k as usize] = true;
                if self.active() && !self.find() {
                    self.press(k, t);
                }
            }
            0x80 | 0x90 => self.down[k as usize] = false,
            0xB0 if k == 64 => {
                self.depth = v;
                self.log.push(t, v);
                self.moved(t);
            }
            0xB0 if k == 120 || k == 123 => self.down = [false; 128],
            _ => {}
        }
    }

    /// Once a frame.
    pub fn tick(&mut self, now: f64) {
        self.run(now);
        self.log.trim(now - 12.0);
        if self.find() && !self.over() && self.held(now) >= 1.0 {
            self.finish(if self.slipped { Grade::Wobbly } else { Grade::Clean }, now);
            self.idx += 1;
            (self.ready, self.within, self.slipped) = (false, None, false);
        }
    }

    /// Fade what the pedal holds, up to `t`.
    fn run(&mut self, t: f64) {
        let dt = (t - self.clock).max(0.0);
        self.clock = self.clock.max(t);
        let (depth, down, bass) = (self.depth, self.down, self.bass);
        if let Some(c) = self.change.as_mut() {
            for o in c.old.iter_mut().filter(|o| !down[o.0 as usize]) {
                o.1 += fade(o.0, depth, dt);
            }
            if !down[bass as usize] {
                c.bass += fade(bass, depth, dt);
            }
        }
    }

    /// The pedal moved.
    fn moved(&mut self, t: f64) {
        if self.find() {
            if self.depth >= FULL {
                if self.over() {
                    // pressing it again starts the next round
                    self.results.clear();
                    self.idx = 0;
                }
                self.ready = true;
            }
            let was = self.within;
            self.within = (self.ready && self.in_band()).then(|| was.unwrap_or(t));
            // passing through on the way to it isn't a slip
            self.slipped |= self.within.is_none() && was.is_some_and(|w| t - w > 0.35);
            return;
        }
        let depth = self.depth;
        let Some(c) = self.change.as_mut() else { return };
        c.eased |= depth < CLEAR;
        if depth < LIFT {
            // all the way up: everything the pedal held stops at once
            for o in c.old.iter_mut().filter(|o| !self.down[o.0 as usize]) {
                o.1 = f32::INFINITY;
            }
            if !self.down[self.bass as usize] {
                c.bass = f32::INFINITY;
            }
        }
        if c.eased && depth >= FULL {
            self.judge(t);
        }
    }

    fn judge(&mut self, t: f64) {
        let Some(c) = self.change.take() else { return };
        let g = if c.bass > BASS {
            Grade::BassLost
        } else if self.thinned(&c) {
            Grade::Clean
        } else if !c.eased {
            Grade::Held
        } else if c.old.iter().any(|o| self.down[o.0 as usize]) {
            Grade::Stuck
        } else {
            Grade::Little
        };
        self.finish(g, t);
    }

    fn press(&mut self, k: u8, t: f64) {
        if self.over() {
            self.results.clear();
            self.idx = 0;
            self.got.clear();
        }
        let Some(want) = self.chords.get(self.idx).cloned() else { return };
        let first = self.idx == 0;
        if first && k % 12 == self.bass % 12 && k < 55 {
            self.bass = k; // in whatever octave it's played
        } else if !want.notes.iter().any(|n| n % 12 == k % 12) {
            if k % 12 != self.bass % 12 {
                self.wrong = Some((k, t));
            }
            return;
        }
        self.got.push(k);
        let bass_ok = !first || self.got.contains(&self.bass);
        if !bass_ok || !want.notes.iter().all(|n| self.got.iter().any(|g| g % 12 == n % 12 && *g != self.bass)) {
            return;
        }
        self.got.clear();
        self.wrong = None;
        if !first {
            self.judge(t); // the last change, if the pedal never came back down
            let old = self.chords[self.idx - 1].notes.iter().filter(|n| !want.notes.contains(n)).map(|&n| (n, 0.0)).collect();
            self.change = Some(Change { old, bass: 0.0, eased: false });
        }
        self.idx += 1;
    }
}

/// The app plays the bass drill's first chords itself, clearing them with half the pedal or all of it.
pub struct Demo {
    pub half: bool,
    pub coach: Coach,
    events: Vec<(f64, [u8; 3])>,
    start: f64,
    next: usize,
}

impl Demo {
    pub fn new(key: u8, minor: bool, half: bool, now: f64) -> Self {
        let mut coach = Coach { clock: now, ..Default::default() };
        coach.set_plan(Some(Plan { what: "bass".into(), key, minor }));
        coach.log.push(now, 0);
        let (at, len) = (0.3, 1.9);
        let mut ev: Vec<(f64, [u8; 3])> = vec![(at, [0x90, coach.bass, 84]), (at + 0.6, [0x80, coach.bass, 0])];
        let mut pedal = |t: f64, from: f64, to: f64| {
            for i in 1..=8 {
                let v = from + (to - from) * i as f64 / 8.0;
                ev.push((t + i as f64 * 0.012, [0xB0, 64, v.round() as u8]));
            }
        };
        pedal(at + 0.15, 0.0, 127.0);
        let low = if half { 64.0 } else { 0.0 };
        for i in 1..5 {
            let t = at + i as f64 * len;
            pedal(t + 0.08, 127.0, low);
            pedal(t + if half { 0.6 } else { 0.3 }, low, 127.0);
        }
        pedal(at + 5.0 * len + 0.8, 127.0, 0.0);
        for (i, c) in coach.chords.iter().take(5).enumerate() {
            let t = at + i as f64 * len;
            for &n in &c.notes {
                ev.push((t, [0x90, n, 66]));
                ev.push((t + len - 0.25, [0x80, n, 0]));
            }
        }
        ev.sort_by(|a, b| a.0.total_cmp(&b.0));
        Self { half, coach, events: ev, start: now, next: 0 }
    }

    /// MIDI due this frame.
    pub fn tick(&mut self, now: f64, out: &mut Vec<[u8; 3]>) {
        while let Some(&(t, b)) = self.events.get(self.next).filter(|e| self.start + e.0 <= now) {
            self.coach.midi(b, self.start + t);
            out.push(b);
            self.next += 1;
        }
        self.coach.tick(now);
    }

    pub fn done(&self) -> bool {
        self.next >= self.events.len()
    }

    /// Let go of everything.
    pub fn stop(&self, out: &mut Vec<[u8; 3]>) {
        out.extend((0..128u8).filter(|&p| self.coach.down[p as usize]).map(|p| [0x80, p, 0]));
        out.push([0xB0, 64, 0]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fits_the_pedal() {
        for (up, down) in [(0u8, 127u8), (12, 101), (127, 0), (90, 20)] {
            assert_eq!(fit(up, up, down, 0.5), 0);
            assert_eq!(fit(down, up, down, 0.5), 127);
            let mid = ((up as i32 + down as i32) / 2) as u8;
            assert!((62..=66).contains(&fit(mid, up, down, 0.5)), "{up} {down}");
        }
        // beyond the ends, and with the halfway point moved
        assert_eq!(fit(120, 12, 101, 0.5), 127);
        assert_eq!(fit(3, 12, 101, 0.5), 0);
        assert!((62..=66).contains(&fit(38, 0, 127, 0.28)));
        // always the same way
        for h in [0.2, 0.5, 0.8] {
            assert!((1..=127).all(|v| fit(v, 5, 118, h) >= fit(v - 1, 5, 118, h)));
        }
        // the synth agrees on where the dampers lift
        assert_eq!(pedal_lift(LIFT as i32 - 1), 0.0);
        assert!(pedal_lift(LIFT as i32) > 0.0 && pedal_lift(CLEAR as i32 - 1) < 1.0);
        assert_eq!(pedal_lift(CLEAR as i32), 1.0);
    }

    /// Feed (time, value) moves, with frames in between.
    fn calibrate(moves: &[(f64, u8)], seen: u32) -> Step {
        let mut c = Calibration { step: Step::Press, msg: 0, v: None, near: 0, since: 0.0, down: 0, lo: 127, hi: 0 };
        let mut n = 0;
        for f in 0..600 {
            let now = f as f64 / 100.0;
            let mut new = None;
            while let Some(m) = moves.get(n).filter(|m| m.0 <= now) {
                n += 1;
                new = Some((n as u32, m.1));
            }
            c.feed(new, seen, now);
        }
        c.step
    }

    #[test]
    fn calibration() {
        let ramp = |t: f64, a: i32, b: i32| (0..=20).map(move |i| (t + i as f64 * 0.01, (a + (b - a) * i / 20) as u8));
        // an ordinary pedal that never quite reaches the ends, with a little jitter while held
        let mut m: Vec<_> = ramp(0.5, 6, 110).collect();
        m.extend([(0.9, 111), (1.1, 109), (1.3, 112)]);
        m.extend(ramp(3.0, 110, 7));
        assert_eq!(calibrate(&m, 40), Step::Done(7, 112));
        // one that works the other way around
        let m: Vec<_> = ramp(0.5, 127, 3).chain(ramp(3.0, 3, 125)).collect();
        assert_eq!(calibrate(&m, 40), Step::Done(125, 3));
        // a switch
        assert_eq!(calibrate(&[(0.5, 127), (3.0, 0)], 2), Step::OnOff);
        // still held, or not touched
        assert_eq!(calibrate(&[(0.5, 127)], 1), Step::LetGo);
        assert_eq!(calibrate(&[], 0), Step::Press);
    }

    fn coach(what: &str) -> Coach {
        let mut c = Coach::default();
        c.set_plan(Some(Plan { what: what.into(), key: 0, minor: false }));
        c
    }

    fn ped(c: &mut Coach, t: f64, v: u8) {
        c.midi([0xB0, 64, v], t);
    }

    #[test]
    fn finding_halfway() {
        let mut c = coach("find");
        assert_eq!(c.cue(), Cue::Down);
        ped(&mut c, 0.0, 64);
        c.tick(3.0);
        assert!(c.results.is_empty(), "has to come from all the way down");
        for i in 0..8 {
            let t = 10.0 * (i + 1) as f64;
            ped(&mut c, t, 127);
            assert_eq!(c.cue(), Cue::Ease);
            let v = (TARGETS[i] * 127.0) as u8;
            ped(&mut c, t + 0.5, v);
            assert_eq!(c.cue(), Cue::Stay);
            if i == 1 {
                ped(&mut c, t + 1.5, 20);
                ped(&mut c, t + 1.7, v);
                c.tick(t + 2.6);
                assert_eq!(c.results.len(), 1, "the time starts over");
            }
            c.tick(t + 4.0);
            assert_eq!(c.results.len(), i + 1);
        }
        assert_eq!(c.results[1], Grade::Wobbly);
        assert_eq!((c.clean(), c.stars(), c.over(), c.rounds), (7, 3, true, 1));
        ped(&mut c, 100.0, 127);
        assert!(!c.over() && c.idx == 0);
    }

    fn keys(c: &mut Coach, t: f64, notes: &[u8], on: bool) {
        for &n in notes {
            c.midi([if on { 0x90 } else { 0x80 }, n, 80], t);
        }
    }

    /// The bass and first chord, pedal down, then the second chord at 2.0 with the first let go.
    fn second(c: &mut Coach) {
        assert_eq!(c.cue(), Cue::Start);
        keys(c, 0.0, &[36, 60, 64, 67], true);
        assert_eq!(c.cue(), Cue::Down);
        ped(c, 0.3, 127);
        assert_eq!(c.cue(), Cue::LetGo);
        keys(c, 1.0, &[36, 60, 64, 67], false);
        assert_eq!(c.cue(), Cue::Play);
        assert_eq!(c.next_keys(), [60, 65, 69]);
        keys(c, 2.0, &[60, 65, 69], true);
        assert_eq!(c.cue(), Cue::Ease);
    }

    #[test]
    fn keeping_the_bass() {
        let dip = |v: u8, len: f64| {
            let mut c = coach("bass");
            second(&mut c);
            ped(&mut c, 2.1, v);
            c.tick(2.1 + len);
            ped(&mut c, 2.1 + len, 127);
            c.results.first().copied()
        };
        assert_eq!(dip(64, 0.35), Some(Grade::Clean));
        assert_eq!(dip(64, 0.05), Some(Grade::Little));
        assert_eq!(dip(64, 3.0), Some(Grade::BassLost));
        assert_eq!(dip(0, 0.1), Some(Grade::BassLost));
        assert_eq!(dip(80, 0.3), Some(Grade::Little));
        // never eased up: judged when the next chord comes
        let mut c = coach("bass");
        second(&mut c);
        keys(&mut c, 4.0, &[60, 64, 67], true);
        assert_eq!(c.results, [Grade::Held]);
        // the old chord's keys still down
        let mut c = coach("bass");
        keys(&mut c, 0.0, &[36, 60, 64, 67], true);
        ped(&mut c, 0.3, 127);
        keys(&mut c, 2.0, &[65, 69, 60], true);
        assert_eq!(c.cue(), Cue::LetGo);
        ped(&mut c, 2.1, 64);
        ped(&mut c, 2.4, 127);
        assert_eq!(c.results, [Grade::Stuck]);
    }

    #[test]
    fn examples_show_the_difference() {
        for key in 0..12 {
            for minor in [false, true] {
                for half in [true, false] {
                    let mut d = Demo::new(key, minor, half, 5.0);
                    let mut out = vec![];
                    for f in 0..1300 {
                        d.tick(5.0 + f as f64 / 100.0, &mut out);
                    }
                    assert!(d.done());
                    let want = if half { Grade::Clean } else { Grade::BassLost };
                    assert_eq!(d.coach.results, [want; 4], "{key} {minor}");
                }
            }
        }
    }
}
