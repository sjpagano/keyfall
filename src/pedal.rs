//! Pedal practice: legato pedaling, the habit of lifting the sustain pedal just as a new harmony
//! sounds and pressing it again before the keys are let go, so old notes clear and nothing gaps.
//!
//! The coach follows what is really ringing (keys down plus notes the pedal holds) and judges each
//! change by it: did the old notes clear, how soon, was there a hole before the new ones, and did
//! the pedal catch the new notes?

use crate::{half, theory};
use std::collections::VecDeque;

/// What to practice (from the settings).
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// "single", "chords" or "broken"
    pub what: String,
    pub key: u8,
    pub minor: bool,
    pub progression: String,
    /// "guided" (no tempo), "beat" (with clicks) or "free" (coach whatever is played)
    pub style: String,
}

/// Keys to strike together.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub notes: Vec<u8>,
    /// everything that may ring while this step does (for a broken chord, the whole chord)
    pub harmony: Vec<u8>,
    /// a new harmony: the pedal changes here
    pub change: bool,
    pub label: String,
    /// beats from the start of the round
    pub beat: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Exercise {
    pub title: String,
    pub steps: Vec<Step>,
    /// how long the round is, in beats
    pub beats: f64,
}

fn pcs(notes: &[u8]) -> Vec<u8> {
    let mut v: Vec<u8> = notes.iter().map(|n| n % 12).collect();
    v.sort_unstable();
    v.dedup();
    v
}

impl Plan {
    pub fn free(&self) -> bool {
        self.style == "free"
    }

    pub fn exercise(&self) -> Exercise {
        if self.free() {
            return Exercise { title: "Play anything".into(), ..Default::default() };
        }
        let scale = if self.minor { "minor" } else { "major" };
        let name = format!("{} {}", theory::root_name(self.key, self.minor), scale);
        let mut steps: Vec<Step> = Vec::new();
        let mut beat = 0.0;
        if self.what == "single" {
            let run = theory::Plan { mode: "scale".into(), key: self.key, scale: scale.into(), arp: String::new(), octaves: 1, updown: true }.exercise();
            for (&n, l) in run.notes.iter().zip(&run.labels) {
                steps.push(Step { notes: vec![n], harmony: vec![n % 12], change: true, label: l.clone(), beat });
                beat += 2.0;
            }
            return Exercise { title: format!("One finger, {name} scale"), steps, beats: beat };
        }
        let chords = theory::Backing::new(self.key, scale, &self.progression, 80.0, 0.0).chords;
        let rounds = if chords.len() >= 8 { 1 } else { 2 };
        // twice through, then home
        let count = chords.len() * rounds;
        let base = 48 + self.key % 12 + if self.key % 12 <= 6 { 12 } else { 0 };
        for i in 0..=count {
            let c = &chords[i % chords.len()];
            let root = c.tones[0];
            let low = base + root - if root > 7 { 12 } else { 0 };
            let notes: Vec<u8> = c.tones.iter().map(|t| low + t - root).collect();
            let harmony = pcs(&notes);
            let new = steps.last().is_none_or(|s| s.harmony != harmony);
            if self.what == "broken" && i < count {
                for (k, &t) in [0usize, 1, 2, 1].iter().enumerate() {
                    let label = if k == 0 { c.name.clone() } else { String::new() };
                    steps.push(Step { notes: vec![notes[t]], harmony: harmony.clone(), change: new && k == 0, label, beat });
                    beat += 1.0;
                }
            } else {
                steps.push(Step { notes, harmony, change: new, label: c.name.clone(), beat });
                beat += 4.0;
            }
        }
        let kind = if self.what == "broken" { "Broken chords" } else { "Chords" };
        Exercise { title: format!("{kind} in {name}"), steps, beats: beat }
    }
}

/// How a pedal change went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grade {
    /// old notes gone right away, new ones caught, no gap
    Clean,
    /// the old notes cleared, but only after blurring into the new ones for a while
    Late,
    /// the pedal never came up
    Held,
    /// the pedal came up, but an old key was still down when it went back
    Stuck,
    /// it all went quiet before the new notes
    Gap,
    /// the new keys were let go before the pedal caught them
    Dropped,
    /// the pedal didn't come back down
    NoPedal,
}

pub const GRADES: [Grade; 7] = [Grade::Clean, Grade::Late, Grade::Held, Grade::Stuck, Grade::Gap, Grade::Dropped, Grade::NoPedal];

impl Grade {
    pub fn name(self) -> &'static str {
        match self {
            Grade::Clean => "Clean",
            Grade::Late => "A bit late",
            Grade::Held => "Blurred",
            Grade::Stuck => "Old key held",
            Grade::Gap => "Gap",
            Grade::Dropped => "Dropped",
            Grade::NoPedal => "No pedal",
        }
    }

    /// What to do differently.
    pub fn tip(self) -> &'static str {
        match self {
            Grade::Clean => "Old notes cleared, new ones caught.",
            Grade::Late => "Lift sooner, right as the new notes sound.",
            Grade::Held => "The pedal stayed down. Lift it as the new notes sound.",
            Grade::Stuck => "Let go of the old keys before the pedal goes back down.",
            Grade::Gap => "Too early. Keep the pedal down until the new notes sound.",
            Grade::Dropped => "Hold the new keys until the pedal is back down.",
            Grade::NoPedal => "Press the pedal again after you lift it.",
        }
    }
}

/// A new harmony, on the timeline.
#[derive(Clone, Debug)]
pub struct Mark {
    /// first key down
    pub t: f64,
    /// last key of the chord down
    pub last: f64,
    /// when the last old note went quiet
    pub cleared: Option<f64>,
    pub grade: Option<Grade>,
    pub label: String,
}

/// A change still being judged.
#[derive(Clone, Debug)]
struct Pending {
    t: f64,
    last: f64,
    /// old notes that don't belong to the new harmony
    foreign: Vec<u8>,
    /// silence before the first key, in seconds
    gap: f64,
    /// the pedal came up at some point since the first key
    lifted: bool,
    cleared: Option<f64>,
    struck: Vec<u8>,
    /// nothing to judge (the first chord, or nothing was ringing)
    ungraded: bool,
    label: String,
}

/// A finished round.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Round {
    pub clean: u32,
    pub total: u32,
    /// the most common problem
    pub worst: Option<Grade>,
}

impl Round {
    pub fn stars(&self) -> usize {
        match self.clean * 100 / self.total.max(1) {
            90.. => 3,
            60.. => 2,
            _ => 1,
        }
    }
}

/// What the player should do now (guided practice).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cue {
    /// play the next keys
    Play,
    /// first chord: press the pedal
    Press,
    /// lift it, the old notes are still ringing
    Lift,
    /// the pedal is up but an old key is still down
    LetGo,
    /// press it again
    Again,
}

/// Silence shorter than this isn't heard as a gap.
const GAP: f64 = 0.08;
/// Free playing: keys struck this close together are one chord.
const TOGETHER: f64 = 0.08;
/// How much of the past the timeline keeps.
const KEEP: f64 = 12.0;
/// A note faded this much (dB) no longer blurs into the next harmony.
const GONE: f32 = 12.0;

pub struct Coach {
    pub plan: Option<Plan>,
    pub ex: Exercise,
    /// the next step to play
    pub idx: usize,
    /// keys of the current step struck so far
    got: Vec<u8>,
    /// semitones from the written octave to where it's being played
    pub shift: i32,
    down: [bool; 128],
    /// let go, but the pedal keeps it ringing
    held: [bool; 128],
    pub pedal: bool,
    /// a continuous pedal: how far down it is, and how far (dB) it has faded what it holds
    pub half: bool,
    depth: u8,
    faded: [f32; 128],
    clock: f64,
    pub depth_log: half::DepthLog,
    /// a pedal has been pressed since the start
    pub seen_pedal: bool,
    quiet_since: Option<f64>,
    /// a chord that isn't complete yet, and the change being judged
    forming: Option<Pending>,
    pending: Option<Pending>,
    // free playing
    group: Vec<u8>,
    group_t: f64,
    bass: Option<u8>,
    harmony: Vec<u8>,
    // the timeline
    pub pedal_log: VecDeque<(f64, bool)>,
    pub marks: VecDeque<Mark>,
    // results
    pub counts: [u32; 7],
    pub streak: u32,
    pub best_streak: u32,
    /// seconds from new notes to old ones gone, summed over changes that cleared
    clear_sum: f64,
    clear_n: u32,
    pub last: Option<(Grade, f64)>,
    pub wrong: Option<(u8, f64)>,
    pub round: Option<Round>,
    pub rounds: u32,
    // the beat
    bpm: f32,
    grid: Option<f64>,
    /// grid beat the round started on
    start_beat: i64,
    ticked: i64,
    last_press: f64,
}

impl Default for Coach {
    fn default() -> Self {
        Self {
            plan: None,
            ex: Exercise::default(),
            idx: 0,
            got: vec![],
            shift: 0,
            down: [false; 128],
            held: [false; 128],
            pedal: false,
            half: false,
            depth: 0,
            faded: [0.0; 128],
            clock: 0.0,
            depth_log: Default::default(),
            seen_pedal: false,
            quiet_since: None,
            forming: None,
            pending: None,
            group: vec![],
            group_t: f64::NEG_INFINITY,
            bass: None,
            harmony: vec![],
            pedal_log: VecDeque::new(),
            marks: VecDeque::new(),
            counts: [0; 7],
            streak: 0,
            best_streak: 0,
            clear_sum: 0.0,
            clear_n: 0,
            last: None,
            wrong: None,
            round: None,
            rounds: 0,
            bpm: 60.0,
            grid: None,
            start_beat: 0,
            ticked: i64::MIN,
            last_press: f64::NEG_INFINITY,
        }
    }
}

impl Coach {
    /// Use this plan (or none). A changed plan starts over, but keys and pedal stay as they are.
    pub fn set_plan(&mut self, plan: Option<Plan>, now: f64) {
        if self.plan != plan {
            let ex = plan.as_ref().map(|p| p.exercise()).unwrap_or_default();
            *self = Coach {
                plan,
                ex,
                down: self.down,
                held: self.held,
                pedal: self.pedal,
                half: self.half,
                depth: self.depth,
                faded: self.faded,
                clock: self.clock,
                depth_log: std::mem::take(&mut self.depth_log),
                seen_pedal: self.seen_pedal,
                quiet_since: self.quiet_since,
                bpm: self.bpm,
                last_press: now,
                pedal_log: std::mem::take(&mut self.pedal_log),
                ..Default::default()
            };
        }
    }

    pub fn active(&self) -> bool {
        self.plan.is_some()
    }

    pub fn restart(&mut self, now: f64) {
        let plan = self.plan.take();
        self.set_plan(plan, now);
    }

    fn style(&self) -> &str {
        self.plan.as_ref().map_or("", |p| p.style.as_str())
    }

    fn is_free(&self) -> bool {
        self.style() == "free"
    }

    /// How soon after the new notes the old ones should be gone, in seconds.
    pub fn window(&self) -> f64 {
        match self.style() {
            "guided" => 0.5, // no tempo: learning the motion
            "free" => 0.3,
            _ => 0.25,
        }
    }

    pub fn total(&self) -> u32 {
        self.counts.iter().sum()
    }

    /// Average time for the old notes to clear, in seconds.
    pub fn average_clear(&self) -> Option<f64> {
        (self.clear_n > 0).then(|| self.clear_sum / self.clear_n as f64)
    }

    /// The most common problem so far.
    pub fn worst(&self) -> Option<Grade> {
        GRADES.into_iter().skip(1).filter(|&g| self.counts[g as usize] > 0).max_by_key(|&g| self.counts[g as usize])
    }

    fn sounding(&self, p: u8) -> bool {
        self.down[p as usize] || self.held[p as usize]
    }

    /// Old notes blurring into the new harmony right now.
    pub fn blur(&self) -> Vec<u8> {
        self.forming.as_ref().or(self.pending.as_ref()).map(|c| self.old_notes(c)).unwrap_or_default()
    }

    /// The change's old notes that still ring.
    fn old_notes(&self, c: &Pending) -> Vec<u8> {
        // in free playing a melody or inner voice may be held on purpose: once the pedal came up,
        // only what the pedal holds counts
        let keys = !self.is_free() || !c.lifted;
        c.foreign.iter().copied().filter(|&p| self.held[p as usize] || keys && self.down[p as usize]).collect()
    }

    /// The keys to press next, in the octave being played.
    pub fn next_keys(&self) -> Vec<u8> {
        self.ex.steps.get(self.idx % self.ex.steps.len().max(1)).map_or(vec![], |s| s.notes.iter().map(|&n| (n as i32 + self.shift).clamp(0, 127) as u8).collect())
    }

    /// The step to play next (the first again once a round is over).
    pub fn next_step(&self) -> Option<&Step> {
        self.ex.steps.get(self.idx % self.ex.steps.len().max(1))
    }

    pub fn cue(&self) -> Cue {
        match &self.pending {
            Some(c) if !self.old_notes(c).is_empty() => {
                if !c.lifted || self.old_notes(c).iter().any(|&p| self.held[p as usize]) {
                    Cue::Lift
                } else {
                    Cue::LetGo
                }
            }
            Some(c) if !self.pedal => {
                if c.ungraded {
                    Cue::Press
                } else {
                    Cue::Again
                }
            }
            _ => Cue::Play,
        }
    }

    /// One live MIDI message at `t`.
    pub fn midi(&mut self, b: [u8; 3], t: f64) {
        let (st, d1, d2) = (b[0] & 0xF0, b[1] & 0x7F, b[2] & 0x7F);
        let p = d1 as usize;
        self.fade(t);
        let rang = (0..128u8).any(|k| self.sounding(k));
        match st {
            0x90 if d2 > 0 => {
                let gap = self.quiet_since.map_or(0.0, |q| t - q);
                let before: Vec<u8> = (0..128u8).filter(|&k| self.sounding(k)).collect();
                self.down[p] = true;
                self.held[p] = false;
                self.quiet_since = None;
                self.last_press = t;
                if self.is_free() {
                    self.free_press(d1, t, gap, before);
                } else if self.active() {
                    self.press(d1, t, gap, before);
                }
            }
            0x80 | 0x90 => {
                if self.down[p] && self.pedal {
                    self.held[p] = true;
                    self.faded[p] = 0.0;
                }
                self.down[p] = false;
            }
            0xB0 if d1 == 64 => {
                let on = d2 >= if self.half { half::LIFT } else { 64 };
                self.depth = d2;
                self.depth_log.push(t, d2);
                if self.half && d2 < half::CLEAR {
                    // partly up is a lift too: old notes fade while it's there
                    for c in [self.forming.as_mut(), self.pending.as_mut()].into_iter().flatten() {
                        c.lifted = true;
                    }
                }
                if on != self.pedal {
                    self.pedal = on;
                    self.seen_pedal |= on;
                    self.pedal_log.push_back((t, on));
                    if !on {
                        self.held = [false; 128];
                        for c in [self.forming.as_mut(), self.pending.as_mut()].into_iter().flatten() {
                            c.lifted = true;
                        }
                    }
                }
            }
            0xB0 if d1 == 120 || d1 == 123 => {
                self.down = [false; 128];
                self.held = [false; 128];
            }
            _ => return,
        }
        if rang && !(0..128u8).any(|k| self.sounding(k)) {
            self.quiet_since = Some(t);
        }
        self.check(t);
    }

    /// A continuous pedal partly down: what it holds fades, and is gone once it's this quiet.
    fn fade(&mut self, t: f64) {
        let dt = t - self.clock;
        self.clock = self.clock.max(t);
        if !self.half || !self.pedal || dt <= 0.0 || self.depth >= half::CLEAR {
            return;
        }
        let rang = (0..128u8).any(|k| self.sounding(k));
        for p in 0..128u8 {
            let i = p as usize;
            if self.held[i] {
                self.faded[i] += half::fade(p, self.depth, dt);
                self.held[i] = self.faded[i] < GONE;
            }
        }
        if rang && !(0..128u8).any(|k| self.sounding(k)) {
            self.quiet_since = Some(t);
        }
        self.check(t);
    }

    fn start_change(&self, t: f64, gap: f64, before: &[u8], harmony: &[u8], label: String, first: bool) -> Pending {
        Pending {
            t,
            last: t,
            foreign: before.iter().copied().filter(|p| !harmony.contains(&(p % 12))).collect(),
            gap: if first { 0.0 } else { gap },
            lifted: !self.pedal || self.half && self.depth < half::CLEAR,
            cleared: None,
            struck: vec![],
            ungraded: first,
            label,
        }
    }

    fn press(&mut self, p: u8, t: f64, gap: f64, before: Vec<u8>) {
        if self.idx >= self.ex.steps.len() {
            // the round is over: go again
            self.settle(t);
            self.idx = 0;
            self.got.clear();
            self.round = None;
            self.counts = [0; 7];
        }
        let Some(step) = self.ex.steps.get(self.idx).cloned() else { return };
        let want = pcs(&step.notes);
        if !want.contains(&(p % 12)) {
            // touching the last chord again is fine; anything else is a slip
            let prev = self.idx.checked_sub(1).map(|i| self.ex.steps[i].harmony.clone()).unwrap_or_default();
            if !prev.contains(&(p % 12)) {
                self.wrong = Some((p, t));
            }
            self.got.clear();
            self.forming = None;
            return;
        }
        if self.got.is_empty() && step.change {
            self.forming = Some(self.start_change(t, gap, &before, &step.harmony, step.label.clone(), self.idx == 0));
        }
        self.got.push(p);
        if let Some(c) = self.forming.as_mut() {
            c.last = t;
            c.struck.push(p);
        }
        if want.iter().all(|pc| self.got.iter().any(|g| g % 12 == *pc)) {
            if self.idx == 0 {
                let low = self.got.iter().min().copied().unwrap_or(p) as i32 - step.notes[0] as i32;
                self.shift = (low as f32 / 12.0).round() as i32 * 12;
            }
            self.follow_beat(step.beat, t);
            self.got.clear();
            self.idx += 1;
            self.wrong = None;
            if let Some(c) = self.forming.take() {
                self.settle(t);
                self.begin(c);
            }
        }
    }

    /// Free playing: a new harmony is a chord with new notes in it, or a new bass note.
    fn free_press(&mut self, p: u8, t: f64, gap: f64, before: Vec<u8>) {
        if t - self.group_t > TOGETHER {
            self.group.clear();
            self.group_t = t;
            let c = self.start_change(t, gap, &before, &[], String::new(), false);
            self.forming = Some(c);
        }
        self.group.push(p);
        let group = pcs(&self.group);
        if self.forming.is_some() {
            let low = self.group.iter().min().copied().unwrap_or(p);
            let chord = group.len() >= 3 && group.iter().any(|pc| !self.harmony.contains(pc));
            let bass = low < 60 && self.bass.is_none_or(|b| low <= b + 2 && low % 12 != b % 12);
            if !chord && !bass {
                return;
            }
            let mut c = self.forming.take().unwrap();
            c.struck = self.group.clone();
            c.last = t;
            c.foreign.retain(|f| !group.contains(&(f % 12)));
            // a rest, or nothing ringing: there's nothing for the pedal to clear
            c.ungraded = c.foreign.is_empty() && !(GAP..0.5).contains(&c.gap) || !self.pedal_recent(c.t);
            self.settle(t);
            self.bass = Some(low);
            self.harmony = group;
            self.begin(c);
        } else if let Some(c) = self.pending.as_mut().filter(|c| c.t == self.group_t) {
            // more keys of the same chord
            c.last = t;
            c.struck.push(p);
            c.foreign.retain(|f| f % 12 != p % 12);
            self.bass = self.bass.map(|b| b.min(p));
            self.harmony = group;
            if let Some(m) = self.marks.back_mut() {
                m.last = t;
            }
        }
    }

    /// The pedal was down at `t` or not long before it.
    fn pedal_recent(&self, t: f64) -> bool {
        self.pedal || self.pedal_log.back().is_some_and(|l| t - l.0 < 0.6)
    }

    fn begin(&mut self, c: Pending) {
        self.marks.push_back(Mark { t: c.t, last: c.last, cleared: c.cleared, grade: None, label: c.label.clone() });
        self.pending = Some(c);
    }

    /// See if the old notes are gone and the pedal has caught the new ones.
    fn check(&mut self, t: f64) {
        for forming in [true, false] {
            let c = if forming { &self.forming } else { &self.pending };
            if c.as_ref().is_some_and(|c| c.cleared.is_none() && self.old_notes(c).is_empty()) {
                if let Some(c) = if forming { self.forming.as_mut() } else { self.pending.as_mut() } {
                    c.cleared = Some(t);
                }
                if !forming {
                    if let Some(m) = self.marks.back_mut() {
                        m.cleared = Some(t);
                    }
                }
            }
        }
        // the old notes can come back only through a key that is still down, so once they are
        // gone and the pedal is down, the change is over
        let Some(c) = &self.pending else { return };
        let Some(cleared) = c.cleared.filter(|_| self.pedal && self.forming.as_ref().is_none_or(|_| self.is_free())) else { return };
        if self.is_free() && t - c.t < TOGETHER && self.pedal && !c.lifted {
            return;
        }
        let late = (cleared - c.last).max(0.0);
        let grade = if c.gap > GAP {
            Grade::Gap
        } else if !self.is_free() && c.struck.iter().any(|&p| !self.sounding(p)) {
            Grade::Dropped
        } else if late > self.window() {
            Grade::Late
        } else {
            Grade::Clean
        };
        if !c.ungraded {
            self.clear_sum += late;
            self.clear_n += 1;
        }
        self.grade(grade, t);
    }

    /// The next change starts (or the round ends): judge the last one as it stands.
    fn settle(&mut self, t: f64) {
        let Some(c) = &self.pending else { return };
        let g = match (c.cleared, c.lifted) {
            (None, false) => Grade::Held,
            (None, true) => Grade::Stuck,
            // someone playing without pedal on purpose is not a mistake
            (Some(_), _) if self.is_free() => {
                self.pending = None;
                return;
            }
            (Some(_), _) => Grade::NoPedal,
        };
        self.grade(g, t);
    }

    fn grade(&mut self, g: Grade, t: f64) {
        let Some(c) = self.pending.take() else { return };
        if !c.ungraded {
            self.counts[g as usize] += 1;
            self.last = Some((g, t));
            if g == Grade::Clean {
                self.streak += 1;
                self.best_streak = self.best_streak.max(self.streak);
            } else {
                self.streak = 0;
            }
            if let Some(m) = self.marks.iter_mut().rev().find(|m| m.t == c.t) {
                m.grade = Some(g);
            }
        }
        if !self.is_free() && self.idx >= self.ex.steps.len() && self.round.is_none() {
            self.round = Some(Round { clean: self.counts[0], total: self.total(), worst: self.worst() });
            self.rounds += 1;
        }
    }

    // -- the beat ------------------------------------------------------------------------------

    fn beat_len(&self) -> f64 {
        60.0 / self.bpm.clamp(30.0, 200.0) as f64
    }

    /// Line the round up with the clicks: the first chord picks its beat, and falling behind
    /// moves the rest of the round along.
    fn follow_beat(&mut self, beat: f64, t: f64) {
        let Some(g) = self.grid else { return };
        let at = (t - g) / self.beat_len();
        if self.idx == 0 || (at - self.start_beat as f64 - beat).abs() > 0.5 {
            self.start_beat = (at - beat).round() as i64;
        }
    }

    /// When a step should be played, with the beat.
    pub fn due(&self, step: usize) -> Option<f64> {
        if self.idx == 0 || self.idx >= self.ex.steps.len() {
            return None; // the round starts whenever the player does
        }
        let s = self.ex.steps.get(step)?;
        Some(self.grid? + (self.start_beat as f64 + s.beat) * self.beat_len())
    }

    /// Once a frame. Returns a click to play: true on the first beat of a bar.
    pub fn tick(&mut self, now: f64, bpm: f32) -> Option<bool> {
        self.fade(now);
        self.depth_log.trim(now - KEEP);
        while self.pedal_log.len() > 1 && self.pedal_log[1].0 < now - KEEP {
            self.pedal_log.pop_front();
        }
        while self.marks.front().is_some_and(|m| m.t < now - KEEP) {
            self.marks.pop_front();
        }
        if self.style() != "beat" {
            self.grid = None;
            return None;
        }
        if self.grid.is_none() || self.bpm != bpm {
            self.bpm = bpm;
            // keep the round going from here at the new tempo
            let beat = self.ex.steps.get(self.idx).map_or(0.0, |s| s.beat);
            self.grid = Some(now);
            self.start_beat = 1 - beat as i64;
            self.ticked = -1;
        }
        let n = ((now - self.grid.unwrap()) / self.beat_len()).floor() as i64;
        if n == self.ticked {
            return None;
        }
        self.ticked = n;
        // nobody is playing: stop clicking
        (now - self.last_press < 12.0).then(|| (n - self.start_beat).rem_euclid(4) == 0)
    }

    // -- hearing the difference -----------------------------------------------------------------

    /// The timeline before `now`: pedal down from..to.
    pub fn pedal_spans(&self, now: f64) -> Vec<(f64, f64)> {
        let mut v = Vec::new();
        let mut from = self.pedal_log.front().filter(|l| !l.1).map(|_| f64::NEG_INFINITY);
        for &(t, on) in &self.pedal_log {
            if on {
                from = Some(t);
            } else if let Some(f) = from.take() {
                v.push((f, t));
            }
        }
        if self.pedal {
            v.push((from.unwrap_or(f64::NEG_INFINITY), now));
        }
        v
    }
}

/// The app plays four chords itself, with the pedal changed or just held, to hear the difference.
pub struct Demo {
    pub clean: bool,
    pub coach: Coach,
    events: Vec<(f64, [u8; 3])>,
    start: f64,
    next: usize,
}

impl Demo {
    pub fn new(key: u8, minor: bool, clean: bool, now: f64) -> Self {
        let plan = Plan { what: "chords".into(), key, minor, progression: "pop".into(), style: "guided".into() };
        let mut coach = Coach::default();
        coach.set_plan(Some(plan), now);
        coach.ex.steps.truncate(5);
        let len = 1.5;
        let mut events: Vec<(f64, [u8; 3])> = vec![(0.35, [0xB0, 64, 127])];
        for (i, s) in coach.ex.steps.iter().enumerate() {
            let t = 0.2 + i as f64 * len;
            for &n in &s.notes {
                events.push((t, [0x90, n, 72]));
                // the hand leaves early to jump to the next chord: only the pedal joins them
                events.push((t + len * 0.75, [0x80, n, 0]));
            }
            if clean && i > 0 {
                events.push((t + 0.06, [0xB0, 64, 0]));
                events.push((t + 0.24, [0xB0, 64, 127]));
            }
        }
        events.push((0.2 + 5.0 * len + 0.6, [0xB0, 64, 0]));
        events.sort_by(|a, b| a.0.total_cmp(&b.0));
        Demo { clean, coach, events, start: now, next: 0 }
    }

    /// MIDI due this frame.
    pub fn tick(&mut self, now: f64, out: &mut Vec<[u8; 3]>) {
        while let Some(&(t, b)) = self.events.get(self.next).filter(|e| self.start + e.0 <= now) {
            self.coach.midi(b, self.start + t);
            out.push(b);
            self.next += 1;
        }
    }

    pub fn done(&self) -> bool {
        self.next >= self.events.len()
    }

    /// Let go of everything.
    pub fn stop(&self, out: &mut Vec<[u8; 3]>) {
        for p in (0..128u8).filter(|&p| self.coach.down[p as usize]) {
            out.push([0x80, p, 0]);
        }
        out.push([0xB0, 64, 0]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ON: [u8; 3] = [0xB0, 64, 127];
    const OFF: [u8; 3] = [0xB0, 64, 0];

    fn coach(what: &str, style: &str) -> Coach {
        let mut c = Coach::default();
        c.set_plan(Some(Plan { what: what.into(), key: 0, minor: false, progression: "pop".into(), style: style.into() }), 0.0);
        c
    }

    fn keys(c: &mut Coach, notes: &[u8], on: bool, t: f64) {
        for &n in notes {
            c.midi([if on { 0x90 } else { 0x80 }, n, 80], t);
        }
    }

    const C: [u8; 3] = [60, 64, 67];
    const G: [u8; 3] = [67, 71, 74];

    /// C with the pedal down and the keys let go at 0.8.
    fn first(c: &mut Coach) {
        keys(c, &C, true, 0.0);
        c.midi(ON, 0.2);
        keys(c, &C, false, 0.8);
    }

    #[test]
    fn exercises() {
        let c = coach("chords", "guided");
        assert_eq!(c.ex.steps.len(), 9);
        assert_eq!(c.ex.steps[0].notes, C);
        assert_eq!(c.ex.steps[1].notes, G);
        assert_eq!(c.ex.steps[8].label, "C");
        let b = coach("broken", "beat");
        assert_eq!(b.ex.steps.len(), 33);
        assert_eq!(b.ex.steps.iter().filter(|s| s.change).count(), 9);
        let s = coach("single", "guided");
        assert_eq!(s.ex.steps.len(), 15);
        // a repeated chord needs no change (the 12-bar blues opens with four bars of I)
        for key in 0..12 {
            for (prog, _) in theory::PROGRESSIONS {
                let e = Plan { what: "chords".into(), key, minor: key % 2 == 0, progression: prog.to_string(), style: "beat".into() }.exercise();
                assert!(e.steps.iter().all(|s| s.notes.iter().all(|n| (40..96).contains(n))), "{prog} {key}");
            }
        }
        let e = Plan { what: "chords".into(), key: 0, minor: false, progression: "blues".into(), style: "beat".into() }.exercise();
        assert_eq!(e.steps[..5].iter().map(|s| s.change).collect::<Vec<_>>(), [true, false, false, false, true]);
    }

    #[test]
    fn half_lift_fades_old_notes() {
        let run = |half: bool, low: u8, len: f64| {
            let mut c = coach("chords", "guided");
            c.half = half;
            first(&mut c);
            keys(&mut c, &G, true, 1.0);
            c.midi([0xB0, 64, low], 1.05);
            for i in 0..(len * 100.0) as i32 {
                c.tick(1.05 + i as f64 / 100.0, 60.0);
            }
            c.midi(ON, 1.05 + len);
            (c.total(), c.last.map(|l| l.0))
        };
        // a full lift is a clean change either way
        assert_eq!(run(false, 0, 0.1), (1, Some(Grade::Clean)));
        assert_eq!(run(true, 0, 0.1), (1, Some(Grade::Clean)));
        // nearly up long enough clears them, a touch of half pedal doesn't
        assert_eq!(run(true, 40, 0.4), (1, Some(Grade::Clean)));
        assert_eq!(run(true, 80, 0.4), (0, None));
        // too slow: they fade away late
        assert_eq!(run(true, 70, 0.9), (1, Some(Grade::Late)));
    }

    #[test]
    fn clean_change() {
        let mut c = coach("chords", "guided");
        assert_eq!(c.cue(), Cue::Play);
        keys(&mut c, &C, true, 0.0);
        assert_eq!(c.cue(), Cue::Press);
        c.midi(ON, 0.2);
        assert_eq!(c.cue(), Cue::Play);
        assert_eq!(c.total(), 0); // the first chord has nothing to clear
        keys(&mut c, &C, false, 0.8);
        keys(&mut c, &G, true, 1.0);
        assert_eq!(c.cue(), Cue::Lift);
        assert_eq!(c.blur(), [60, 64]); // G is in both chords
        c.midi(OFF, 1.1);
        assert_eq!(c.cue(), Cue::Again);
        c.midi(ON, 1.3);
        assert_eq!(c.last.unwrap().0, Grade::Clean);
        assert!((c.average_clear().unwrap() - 0.1).abs() < 1e-9);
        assert_eq!(c.streak, 1);
    }

    #[test]
    fn held_down_is_blurred() {
        let mut c = coach("chords", "beat");
        first(&mut c);
        keys(&mut c, &G, true, 1.0);
        keys(&mut c, &G, false, 1.8);
        keys(&mut c, &[69, 72, 76], true, 2.0);
        assert_eq!(c.last.unwrap().0, Grade::Held);
    }

    #[test]
    fn late_early_dropped_and_stuck() {
        let mut c = coach("chords", "beat");
        first(&mut c);
        keys(&mut c, &G, true, 1.0);
        c.midi(OFF, 1.6);
        c.midi(ON, 1.8);
        assert_eq!(c.last.unwrap().0, Grade::Late);

        let mut c = coach("chords", "beat");
        first(&mut c);
        c.midi(OFF, 0.85); // up before the new chord: silence
        keys(&mut c, &G, true, 1.0);
        c.midi(ON, 1.1);
        assert_eq!(c.last.unwrap().0, Grade::Gap);

        let mut c = coach("chords", "beat");
        first(&mut c);
        keys(&mut c, &G, true, 1.0);
        c.midi(OFF, 1.1);
        keys(&mut c, &G, false, 1.15);
        c.midi(ON, 1.3);
        assert_eq!(c.last.unwrap().0, Grade::Dropped);

        let mut c = coach("chords", "beat");
        keys(&mut c, &C, true, 0.0);
        c.midi(ON, 0.2);
        keys(&mut c, &G, true, 1.0); // still holding C and E
        c.midi(OFF, 1.1);
        assert_eq!(c.cue(), Cue::LetGo);
        c.midi(ON, 1.2);
        keys(&mut c, &[69, 72, 76], true, 2.0);
        assert_eq!(c.last.unwrap().0, Grade::Stuck);

        let mut c = coach("chords", "beat");
        first(&mut c);
        keys(&mut c, &G, true, 1.0);
        c.midi(OFF, 1.1);
        keys(&mut c, &[69, 72, 76], true, 2.0);
        assert_eq!(c.last.unwrap().0, Grade::NoPedal);
    }

    #[test]
    fn lifting_while_the_old_keys_are_down_is_fine() {
        let mut c = coach("chords", "beat");
        keys(&mut c, &C, true, 0.0);
        c.midi(ON, 0.2);
        c.midi(OFF, 0.7); // early, but the fingers still hold the chord
        keys(&mut c, &G, true, 1.0);
        keys(&mut c, &[60, 64], false, 1.05);
        c.midi(ON, 1.2);
        assert_eq!(c.last.unwrap().0, Grade::Clean);
    }

    #[test]
    fn rolled_chords_and_slips() {
        let mut c = coach("chords", "beat");
        first(&mut c);
        // rolled over 0.2 s, pedal up in the middle of it
        c.midi([0x90, 67, 80], 1.0);
        c.midi([0x90, 71, 80], 1.1);
        c.midi(OFF, 1.12);
        c.midi([0x90, 74, 80], 1.2);
        assert_eq!(c.total(), 0);
        c.midi(ON, 1.3);
        assert_eq!(c.last.unwrap().0, Grade::Clean);
        c.midi([0x90, 61, 80], 1.5);
        assert_eq!(c.wrong.unwrap().0, 61);
        assert_eq!(c.idx, 2);
    }

    #[test]
    fn round_ends_with_a_score_and_starts_again() {
        let mut c = coach("single", "guided");
        let steps = c.ex.steps.clone();
        for round in 1..=2u32 {
            for (i, s) in steps.iter().enumerate() {
                let t = round as f64 * 100.0 + i as f64;
                let n = s.notes[0] - 12; // an octave down
                c.midi([0x90, n, 80], t);
                c.midi(OFF, t + 0.1);
                c.midi(ON, t + 0.2);
                c.midi([0x80, n, 0], t + 0.8);
            }
            let r = c.round.unwrap();
            assert_eq!((r.clean, r.total, r.stars(), c.rounds), (14, 14, 3, round));
            assert_eq!(c.next_keys(), [48]);
        }
    }

    #[test]
    fn broken_chords_keep_the_pedal_within_a_chord() {
        let mut c = coach("broken", "beat");
        for (i, n) in [60u8, 64, 67, 64].iter().enumerate() {
            let t = i as f64;
            c.midi([0x90, *n, 80], t);
            if i == 0 {
                c.midi(ON, 0.1);
            }
            c.midi([0x80, *n, 0], t + 0.5);
        }
        assert_eq!(c.total(), 0);
        c.midi([0x90, 67, 80], 4.0);
        assert_eq!(c.blur(), [60, 64]);
        c.midi(OFF, 4.1);
        c.midi(ON, 4.2);
        assert_eq!(c.last.unwrap().0, Grade::Clean);
        assert_eq!(c.total(), 1);
    }

    #[test]
    fn free_playing() {
        // the left hand's bass moves C to A; the pedal is held right through
        let mut c = coach("", "free");
        let bar = |c: &mut Coach, bass: u8, t: f64| {
            for (i, n) in [bass, bass + 7, bass + 12, bass + 7].iter().enumerate() {
                c.midi([0x90, *n, 80], t + i as f64 * 0.3);
                c.midi([0x80, *n, 0], t + i as f64 * 0.3 + 0.25);
            }
        };
        c.midi(ON, 0.0);
        bar(&mut c, 48, 0.1);
        assert_eq!(c.total(), 0); // an arpeggio may ring
        bar(&mut c, 45, 2.0);
        bar(&mut c, 43, 4.0);
        assert_eq!(c.counts[Grade::Held as usize], 1);
        // now with a change on each bass note
        for (i, bass) in [41u8, 38, 36].iter().enumerate() {
            let t = 6.0 + i as f64 * 2.0;
            c.midi([0x90, *bass, 80], t);
            c.midi(OFF, t + 0.08);
            c.midi(ON, t + 0.2);
            c.midi([0x80, *bass, 0], t + 1.0);
        }
        assert_eq!(c.counts[Grade::Held as usize], 2);
        assert_eq!(c.counts[Grade::Clean as usize], 3);
        // no pedal at all is not a mistake
        let mut c = coach("", "free");
        for t in 0..4 {
            bar(&mut c, 48 - t, t as f64 * 2.0);
        }
        assert_eq!(c.total(), 0);
    }

    #[test]
    fn free_block_chords() {
        let mut c = coach("", "free");
        keys(&mut c, &C, true, 0.0);
        c.midi(ON, 0.2);
        keys(&mut c, &C, false, 0.8);
        c.midi([0x90, 65, 80], 1.0);
        c.midi([0x90, 69, 80], 1.01);
        c.midi([0x90, 72, 80], 1.02);
        assert_eq!(c.blur(), [64, 67]);
        c.midi(OFF, 1.1);
        c.midi(ON, 1.25);
        assert_eq!(c.last.unwrap().0, Grade::Clean);
    }

    #[test]
    fn beat_follows_the_player() {
        let mut c = coach("chords", "beat");
        let mut clicks = vec![];
        for i in 0..100 {
            if let Some(d) = c.tick(i as f64 * 0.05, 60.0) {
                clicks.push(d);
            }
        }
        assert_eq!(clicks.len(), 5);
        keys(&mut c, &C, true, 5.05);
        assert_eq!(c.due(1), Some(9.0));
        keys(&mut c, &G, true, 11.1); // two beats late: the rest moves along
        assert_eq!(c.due(2), Some(15.0));
    }

    #[test]
    fn demos_grade_themselves() {
        for clean in [true, false] {
            let mut d = Demo::new(0, false, clean, 0.0);
            let mut out = vec![];
            let mut t = 0.0;
            while !d.done() {
                d.tick(t, &mut out);
                t += 0.016;
            }
            let want = if clean { (4, 0) } else { (0, 3) };
            assert_eq!((d.coach.counts[Grade::Clean as usize], d.coach.counts[Grade::Held as usize]), want);
        }
    }
}
