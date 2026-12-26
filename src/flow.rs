//! Nonstop sight-reading: two lines of new music at a time, always one more while you play, with
//! a steady beat that doesn't wait. The notes can vanish just before they're due, and the tempo and
//! the level follow how well it goes.

use crate::drills::{self, Mark, Out, Rng, Target};
use crate::score::Score;
use crate::settings::FlowCfg;

/// Beats in a bar.
pub const BEATS: f64 = 4.0;
const SLOWEST: f32 = 40.0;
const FASTEST: f32 = 140.0;

/// One line of music and when it starts.
#[derive(Clone, Debug, Default)]
pub struct Line {
    pub score: Score,
    pub notes: Vec<Target>,
    pub key: u8,
    pub minor: bool,
    pub hands: String,
    /// when beat 1 is (only the line playing and the one after a finished one know)
    start: f64,
    pub bpm: f32,
    wrong: u32,
    pressed: bool,
}

impl Line {
    fn len(&self) -> f64 {
        self.score.measures.last().map_or(0.0, |m| m.end)
    }
    fn beat(&self) -> f64 {
        60.0 / self.bpm.max(1.0) as f64
    }
    fn end(&self) -> f64 {
        self.start + self.len() * self.beat()
    }
    /// Notes right, out of the notes and the wrong keys.
    fn accuracy(&self) -> f32 {
        let hit = self.notes.iter().filter(|n| matches!(n.mark, Mark::Hit | Mark::Early | Mark::Late)).count();
        // a last note may still be on its way when the line ends
        let judged = self.notes.iter().filter(|n| n.mark != Mark::Open).count();
        hit as f32 / (judged as u32 + self.wrong).max(1) as f32
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Phase {
    Ready,
    Playing,
    /// paused, with how it went
    Over,
}

/// How a run went.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tally {
    pub lines: u32,
    pub notes: u32,
    pub hit: u32,
    /// of those, a little early or late
    pub off: u32,
    pub wrong: u32,
}

impl Tally {
    pub fn accuracy(&self) -> f32 {
        self.hit as f32 / (self.notes + self.wrong).max(1) as f32
    }
}

pub struct Flow {
    pub cfg: Option<FlowCfg>,
    /// how much each key needs practice
    pub weights: [f32; 12],
    pub phase: Phase,
    pub lines: [Line; 2],
    /// the line being played, 0 or 1
    pub cur: usize,
    /// the other line was played and is about to be replaced
    pub stale: bool,
    pub tally: Tally,
    /// the last wrong key: (pitch, when)
    pub wrong: Option<(u8, f64)>,
    clicked: i64,
    made: u32,
    key: u8,
    idle: u32,
    rng: Rng,
}

impl Default for Flow {
    fn default() -> Self {
        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64);
        Self::seeded(seed)
    }
}

/// Bars on a line. Busier music gets fewer, so it stays big enough to read.
fn bars_for(level: u8, hands: &str) -> u8 {
    match (level, hands) {
        (0, _) => 4,
        (1, "both") => 3,
        (1, _) => 4,
        _ => 2,
    }
}

/// The next tempo and level after a line played this accurately.
pub fn adapt(level: u8, bpm: f32, accuracy: f32) -> (u8, f32) {
    let b = if accuracy >= 0.92 {
        (bpm * 1.05).round().max(bpm + 1.0)
    } else if accuracy < 0.7 {
        (bpm * 0.92).round()
    } else {
        bpm
    };
    if b > 100.0 && level < 2 && accuracy >= 0.92 {
        (level + 1, 60.0)
    } else if b < SLOWEST && level > 0 {
        (level - 1, 76.0)
    } else {
        (level, b.clamp(SLOWEST, FASTEST))
    }
}

impl Flow {
    pub fn seeded(seed: u64) -> Self {
        Flow {
            cfg: None,
            weights: [1.0; 12],
            phase: Phase::Ready,
            lines: Default::default(),
            cur: 0,
            stale: false,
            tally: Tally::default(),
            wrong: None,
            clicked: 0,
            made: 0,
            key: 0,
            idle: 0,
            rng: Rng::new(seed),
        }
    }

    pub fn active(&self) -> bool {
        self.cfg.is_some()
    }

    /// Follow the menu. Tempo, level and vanishing change as it plays; other hands or another key
    /// start over.
    pub fn set_cfg(&mut self, cfg: Option<FlowCfg>) {
        let what = |c: &Option<FlowCfg>| c.as_ref().map(|c| (c.hands.clone(), c.key, c.key_every, c.minor));
        let restart = what(&self.cfg) != what(&cfg);
        let waiting = self.phase != Phase::Playing && self.cfg.as_ref().map(|c| c.level) != cfg.as_ref().map(|c| c.level);
        self.cfg = cfg;
        if restart || waiting {
            self.reset();
        } else if self.phase == Phase::Ready {
            if let Some(c) = &self.cfg {
                self.lines.iter_mut().for_each(|l| l.bpm = c.bpm);
            }
        }
    }

    fn reset(&mut self) {
        self.phase = Phase::Ready;
        self.tally = Tally::default();
        self.wrong = None;
        self.cur = 0;
        self.stale = false;
        self.made = 0;
        self.idle = 0;
        if self.active() {
            self.lines = [self.line(), self.line()];
        }
    }

    /// New music, in a new key when it's time for one.
    fn line(&mut self) -> Line {
        let Some(c) = self.cfg.clone() else { return Line::default() };
        let level = c.level.min(2);
        if c.key_every == 0 {
            self.key = c.key % 12;
        } else if self.made % c.key_every as u32 == 0 {
            let but = (self.made > 0).then_some(self.key);
            self.key = drills::pick_key(level, c.minor, but, &self.weights, &mut self.rng);
        }
        self.made += 1;
        let (score, notes) = drills::phrase(&c.hands, level, self.key, c.minor, bars_for(level, &c.hands), &mut self.rng);
        Line { score, notes, key: self.key, minor: c.minor, hands: c.hands, bpm: c.bpm.clamp(SLOWEST, FASTEST), ..Default::default() }
    }

    fn start(&mut self, now: f64) {
        self.phase = Phase::Playing;
        let l = &mut self.lines[self.cur];
        l.start = now + 0.15 + BEATS * l.beat();
        self.clicked = -(BEATS as i64) - 1;
    }

    /// Space: start, stop, or start over with new music.
    pub fn space(&mut self, now: f64) {
        match self.phase {
            Phase::Ready => self.start(now),
            Phase::Playing => self.stop(),
            Phase::Over => {
                self.reset();
                self.start(now);
            }
        }
    }

    /// Stop and show how it went. The line cut short counts for the part that was played.
    pub fn stop(&mut self) {
        if self.phase != Phase::Playing {
            return;
        }
        if self.stale {
            self.count(1 - self.cur, false);
        }
        self.count(self.cur, true);
        self.phase = Phase::Over;
    }

    fn count(&mut self, i: usize, part: bool) {
        let l = &self.lines[i];
        if !l.pressed {
            return; // you were away
        }
        let n = |m: Mark| l.notes.iter().filter(|n| n.mark == m).count() as u32;
        let (hit, off) = (n(Mark::Hit), n(Mark::Early) + n(Mark::Late));
        self.tally.lines += u32::from(!part);
        self.tally.hit += hit + off;
        self.tally.off += off;
        self.tally.notes += hit + off + n(Mark::Missed);
        self.tally.wrong += l.wrong;
    }

    /// Beats into the line being played (negative in the count-in).
    pub fn pos(&self, now: f64) -> f64 {
        let l = &self.lines[self.cur];
        (now - l.start) / l.beat()
    }

    /// (on time, still counts), in seconds.
    fn windows(beat: f64) -> (f64, f64) {
        ((beat * 0.16).clamp(0.07, 0.13), (beat * 0.42).clamp(0.14, 0.32))
    }

    pub fn on_press(&mut self, pitch: u8, t: f64, offset: f64) {
        if !self.active() {
            return;
        }
        if self.phase == Phase::Ready {
            // the first note works as Start: no reaching for the computer
            if self.lines[self.cur].notes.first().is_some_and(|n| n.pitch == pitch) {
                self.start(t);
            }
            return;
        }
        if self.phase != Phase::Playing {
            return;
        }
        let t = t - offset;
        let next_start = self.lines[self.cur].end();
        let mut best: Option<(usize, usize, f64)> = None;
        for (i, l) in self.lines.iter().enumerate() {
            let start = if i == self.cur || self.stale { l.start } else { next_start };
            let (_, wide) = Self::windows(l.beat());
            for (j, n) in l.notes.iter().enumerate() {
                let d = t - (start + n.at * l.beat());
                if n.mark == Mark::Open && n.pitch == pitch && d.abs() <= wide && best.is_none_or(|b| d.abs() < b.2.abs()) {
                    best = Some((i, j, d));
                }
            }
        }
        match best {
            Some((i, j, d)) => {
                let (tight, _) = Self::windows(self.lines[i].beat());
                self.lines[i].pressed = true;
                self.lines[i].notes[j].mark = if d.abs() <= tight { Mark::Hit } else if d < 0.0 { Mark::Early } else { Mark::Late };
            }
            None => {
                let l = &mut self.lines[self.cur];
                if t < l.start - Self::windows(l.beat()).1 {
                    return; // finding your place during the count-in
                }
                l.pressed = true;
                l.wrong += 1;
                self.wrong = Some((pitch, t));
            }
        }
    }

    /// Each frame: clicks, missed notes, on to the next line. Returns a new (level, tempo) when
    /// they should change.
    pub fn tick(&mut self, now: f64, out: &mut Vec<Out>) -> Option<(u8, f32)> {
        let c = self.cfg.clone()?;
        if self.phase != Phase::Playing {
            return None;
        }
        let k = (self.pos(now) + 1e-6).floor() as i64;
        let len = self.lines[self.cur].len();
        if k > self.clicked && (k as f64) < len {
            self.clicked = k;
            // the count-in always clicks
            if (c.clicks || k < 0) && k >= -(BEATS as i64) {
                out.push(Out::Click(k.rem_euclid(BEATS as i64) == 0));
            }
        }
        for (i, l) in self.lines.iter_mut().enumerate() {
            if i != self.cur && !self.stale {
                continue;
            }
            let (_, wide) = Self::windows(60.0 / l.bpm as f64);
            for n in &mut l.notes {
                if n.mark == Mark::Open && now > l.start + n.at * 60.0 / l.bpm as f64 + wide + 0.05 {
                    n.mark = Mark::Missed;
                }
            }
        }
        // the finished line stays for a beat, then new music takes its place
        if self.stale && self.pos(now) >= 1.0 {
            let old = 1 - self.cur;
            self.count(old, false);
            self.idle = if self.lines[old].pressed { 0 } else { self.idle + 1 };
            if self.idle >= 2 {
                self.stop(); // nobody's playing
                return None;
            }
            self.lines[old] = self.line();
            self.stale = false;
        }
        let mut new = None;
        if now >= self.lines[self.cur].end() {
            let done = &self.lines[self.cur];
            let (end, acc, played) = (done.end(), done.accuracy(), done.pressed);
            let (mut level, mut bpm) = (c.level, c.bpm);
            if c.adapt && played {
                (level, bpm) = adapt(c.level, c.bpm, acc);
                new = ((level, bpm) != (c.level, c.bpm)).then_some((level, bpm));
            }
            if let Some(c) = &mut self.cfg {
                (c.level, c.bpm) = (level, bpm);
            }
            self.cur = 1 - self.cur;
            self.stale = true;
            self.clicked = -1;
            let l = &mut self.lines[self.cur];
            l.start = end;
            // music already on the page keeps a tempo that suits it when the level changes
            l.bpm = if level == c.level { bpm } else { c.bpm }.clamp(SLOWEST, FASTEST);
            if self.pos(now) >= 0.0 {
                self.clicked = 0;
                if c.clicks {
                    out.push(Out::Click(true));
                }
            }
        }
        new
    }

    /// Notes of the line being played that are due now.
    pub fn due(&self, now: f64) -> Vec<u8> {
        let (l, pos) = (&self.lines[self.cur], self.pos(now));
        l.notes.iter().filter(|n| self.phase == Phase::Playing && n.mark == Mark::Open && n.at <= pos).map(|n| n.pitch).collect()
    }

    /// The line's position the notes are hidden up to.
    pub fn cover(&self, i: usize, now: f64) -> Option<f64> {
        let lead = self.cfg.as_ref().map_or(-1.0, |c| c.vanish) as f64;
        if lead < 0.0 || self.phase != Phase::Playing {
            return None;
        }
        let pos = self.pos(now) + lead;
        if i == self.cur {
            (pos > 0.0).then_some(pos)
        } else if !self.stale {
            let over = pos - self.lines[self.cur].len();
            (over > 0.0).then_some(over)
        } else {
            None // finished: shows how it went
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flow(cfg: FlowCfg) -> Flow {
        let mut f = Flow::seeded(3);
        f.set_cfg(Some(cfg));
        f
    }

    /// Plays for `secs`, hitting each note `late` seconds after it's due when `hit(n)`.
    fn play(f: &mut Flow, from: f64, secs: f64, late: f64, hit: impl Fn(u32) -> bool) -> (Vec<Out>, f64) {
        let (mut t, mut out, mut n) = (from, vec![], 0);
        while t < from + secs {
            t += 0.005;
            if let Some((level, bpm)) = f.tick(t, &mut out) {
                let mut c = f.cfg.clone().unwrap();
                (c.level, c.bpm) = (level, bpm);
                f.set_cfg(Some(c));
            }
            if f.phase != Phase::Playing {
                break;
            }
            let l = &f.lines[f.cur];
            let due: Vec<(usize, u8)> = l.notes.iter().enumerate().filter(|(_, x)| x.mark == Mark::Open && t >= l.start + x.at * l.beat() + late).map(|(i, x)| (i, x.pitch)).collect();
            for (i, p) in due {
                n += 1;
                if hit(n) {
                    f.on_press(p, t, 0.0);
                } else {
                    f.lines[f.cur].notes[i].mark = Mark::Missed;
                }
            }
        }
        (out, t)
    }

    #[test]
    fn it_never_stops_and_speeds_up() {
        let mut f = flow(FlowCfg { hands: "both".into(), ..Default::default() });
        assert_eq!(f.phase, Phase::Ready);
        f.on_press(f.lines[0].notes[0].pitch, 1.0, 0.0);
        assert_eq!(f.phase, Phase::Playing);
        let (out, t) = play(&mut f, 1.0, 100.0, 0.01, |_| true);
        assert_eq!(f.phase, Phase::Playing);
        assert!(f.cfg.as_ref().unwrap().bpm > 70.0);
        f.space(t);
        assert_eq!(f.phase, Phase::Over);
        assert_eq!((f.tally.wrong, f.tally.off), (0, 0));
        assert_eq!(f.tally.hit, f.tally.notes);
        assert!(f.tally.lines >= 5, "{:?}", f.tally);
        // one click on every beat, with an accent each fourth
        for (i, c) in out.iter().enumerate() {
            assert_eq!(*c, Out::Click(i % 4 == 0), "{i}");
        }
    }

    #[test]
    fn the_level_goes_up_and_down() {
        assert_eq!(adapt(0, 60.0, 1.0), (0, 63.0));
        assert_eq!(adapt(0, 98.0, 1.0), (1, 60.0));
        assert_eq!(adapt(1, 60.0, 0.8), (1, 60.0));
        assert_eq!(adapt(1, 41.0, 0.3), (0, 76.0));
        assert_eq!(adapt(0, 41.0, 0.3), (0, SLOWEST));
        assert_eq!(adapt(2, 139.0, 1.0), (2, FASTEST));
        let mut f = flow(FlowCfg { bpm: 96.0, ..Default::default() });
        f.space(0.0);
        play(&mut f, 0.0, 60.0, 0.01, |_| true);
        assert!(f.cfg.as_ref().unwrap().level >= 1);
        assert_eq!(f.phase, Phase::Playing);
    }

    #[test]
    fn missing_slows_down_and_leaving_stops() {
        let mut f = flow(FlowCfg::default());
        f.space(0.0);
        let (_, t) = play(&mut f, 0.0, 60.0, 0.01, |n| n % 2 == 0);
        assert!(f.cfg.as_ref().unwrap().bpm < 60.0);
        assert_eq!(f.phase, Phase::Playing);
        play(&mut f, t, 120.0, 0.0, |_| false);
        assert_eq!(f.phase, Phase::Over);
        assert!((0.3..0.6).contains(&f.tally.accuracy()), "{:?}", f.tally);
    }

    #[test]
    fn notes_vanish_ahead_and_keys_change() {
        let mut f = flow(FlowCfg { vanish: 1.0, key_every: 1, ..Default::default() });
        assert_ne!(f.lines[0].key, f.lines[1].key);
        assert_eq!(f.cover(0, 0.0), None);
        f.space(0.0);
        let start = f.lines[0].start;
        assert_eq!(f.cover(0, start - 2.0), None);
        assert!((f.cover(0, start + 1.0).unwrap() - 2.0).abs() < 1e-6);
        assert!((f.cover(1, start + 15.5).unwrap() - 0.5).abs() < 1e-6);
    }
}
