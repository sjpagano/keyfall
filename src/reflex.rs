//! "Know your keys": quick questions about what's in a key, answered on the piano without hints.
//! What you miss or have to think about comes back sooner (progress.rs keeps track).

use crate::drills::{self, Rng};
use crate::progress::{Progress, Skill};
use crate::settings::ReflexCfg;
use crate::theory;

/// Questions in a round.
pub const ROUND: usize = 20;
/// Seconds for reading the question, before the clock starts.
const READING: f64 = 1.2;
/// New or shaky things being learned at one time.
const LEARNING: usize = 8;
/// Keys opened up at one time, in the order of the circle of fifths.
const OPEN_KEYS: usize = 3;
/// The order keys are met in: one new sharp or flat at a time.
const ORDER: [u8; 12] = [0, 7, 5, 2, 10, 9, 3, 4, 8, 11, 1, 6];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// every black key in the key
    Blacks,
    /// is this pitch class in the key?
    InOut(u8),
    /// the note on a degree (1 = the 2nd)
    Degree(u8),
    /// the chord on a degree (0 = I)
    Chord(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Item {
    pub key: u8,
    pub minor: bool,
    pub ask: Ask,
}

impl Item {
    /// What it's kept under: "2M-deg5"
    pub fn id(&self) -> String {
        let k = format!("{}{}", self.key, if self.minor { "m" } else { "M" });
        match self.ask {
            Ask::Blacks => format!("{k}-black"),
            Ask::InOut(p) => format!("{k}-in{p}"),
            Ask::Degree(d) => format!("{k}-deg{d}"),
            Ask::Chord(d) => format!("{k}-ch{d}"),
        }
    }

    fn scale(&self) -> &'static str {
        if self.minor { "minor" } else { "major" }
    }

    pub fn scale_pcs(&self) -> Vec<u8> {
        theory::scale_pcs(self.key, self.scale())
    }

    /// The pitch classes to play (in or out: the ones that count as right).
    pub fn want(&self) -> Vec<u8> {
        let pcs = self.scale_pcs();
        match self.ask {
            Ask::Blacks => pcs.into_iter().filter(|p| crate::practice_ui::is_black(*p)).collect(),
            Ask::InOut(p) if pcs.contains(&p) => vec![p],
            // a note outside the key sits between two that are in it
            Ask::InOut(p) => vec![(p + 11) % 12, (p + 1) % 12],
            Ask::Degree(d) => vec![pcs[d as usize % 7]],
            Ask::Chord(d) => theory::degree_chord(self.key, self.scale(), d as usize, false).tones.iter().map(|t| (self.key + t) % 12).collect(),
        }
    }

    /// Seconds an answer may take, after reading the question, and still count as known by heart.
    pub fn target(&self) -> f32 {
        match self.ask {
            Ask::InOut(_) => 2.5,
            Ask::Degree(_) => 3.0,
            Ask::Chord(_) => 4.5,
            Ask::Blacks => 3.0 + 0.6 * self.want().len() as f32,
        }
    }

    /// "the 6th of D major"
    pub fn name(&self) -> String {
        let k = drills::key_name(self.key, self.minor);
        match self.ask {
            Ask::Blacks => format!("the black keys of {k}"),
            Ask::InOut(p) => format!("{} in {k}", self.spell(p)),
            Ask::Degree(d) => format!("the {} of {k}", drills::ordinal(d as i32 + 1)),
            Ask::Chord(d) => format!("the {} chord of {k}", self.roman(d)),
        }
    }

    pub fn roman(&self, d: u8) -> String {
        theory::degree_chord(self.key, self.scale(), d as usize, false).roman
    }

    /// The name a pitch class has in this key.
    pub fn spell(&self, pc: u8) -> String {
        let (st, a) = crate::score::spell(60 + pc % 12, drills::fifths_of(self.key, self.minor));
        drills::step_name(st, a)
    }

    /// The whole answer in words.
    pub fn answer(&self) -> String {
        let k = drills::key_name(self.key, self.minor);
        let names = |v: &[u8]| v.iter().map(|&p| self.spell(p)).collect::<Vec<_>>().join(" ");
        match self.ask {
            Ask::Blacks => names(&self.want()),
            Ask::InOut(p) if self.scale_pcs().contains(&p) => format!("{} is in {k}", self.spell(p)),
            Ask::InOut(p) => format!("{} isn't in {k}", self.spell(p)),
            Ask::Degree(_) => names(&self.want()),
            Ask::Chord(d) => {
                let c = theory::degree_chord(self.key, self.scale(), d as usize, false);
                format!("{}   {}", c.name, c.spelled.join(" "))
            }
        }
    }
}

/// What to ask about (from the menu).
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// "mix", "black", "in", "degree" or "chord"
    pub what: String,
    /// just this key, or all of them
    pub key: Option<u8>,
    pub minor: bool,
}

impl Plan {
    pub fn new(c: &ReflexCfg) -> Plan {
        let what = ["black", "in", "degree", "chord"].iter().find(|k| **k == c.what).unwrap_or(&"mix");
        Plan { what: what.to_string(), key: (!c.all_keys).then_some(c.key % 12), minor: c.minor }
    }
}

/// Everything there is to ask about one key.
pub fn items_of(key: u8, minor: bool, what: &str) -> Vec<Item> {
    let on = |k: &str| what == k || what == "mix";
    let mut v = Vec::new();
    let mut add = |ask| v.push(Item { key, minor, ask });
    if on("black") {
        add(Ask::Blacks);
    }
    if on("in") {
        (0..12).filter(|p| *p != key).for_each(|p| add(Ask::InOut(p)));
    }
    if on("degree") {
        (1..7).for_each(|d| add(Ask::Degree(d)));
    }
    if on("chord") {
        (0..7).for_each(|d| add(Ask::Chord(d)));
    }
    // no black keys in C major or A minor
    v.retain(|i| !i.want().is_empty());
    v
}

/// How much of each key is known by heart, 0..1.
pub fn solid_map(p: &Progress, minor: bool) -> [f32; 12] {
    std::array::from_fn(|k| {
        let v = items_of(k as u8, minor, "mix");
        v.iter().filter(|i| p.get(&i.id()).solid()).count() as f32 / v.len() as f32
    })
}

/// The next thing to ask: what's due first (the shakiest first), then something new, then
/// whatever comes due soonest. `recent` was just asked.
fn choose(plan: &Plan, p: &Progress, recent: &[Item], now: u64, rng: &mut Rng) -> Item {
    let keys: Vec<u8> = plan.key.map_or(ORDER.to_vec(), |k| vec![k]);
    let all: Vec<(Item, Skill)> = keys.iter().flat_map(|&k| items_of(k, plan.minor, &plan.what)).map(|i| (i, p.get(&i.id()))).collect();
    // a small pool (one key's black keys) has to repeat sooner
    let gap = recent.len().min(3).min(all.len().saturating_sub(1));
    let recent = &recent[recent.len() - gap..];
    let ok = |i: &Item| !recent.contains(i);
    // a different key than last time where there's a choice: switching is the point
    let last = recent.last().map(|i| i.key);
    let mix = |mut v: Vec<Item>, rng: &mut Rng| -> Option<Item> {
        if v.iter().any(|i| Some(i.key) != last) {
            v.retain(|i| Some(i.key) != last);
        }
        (!v.is_empty()).then(|| rng.pick(&v))
    };
    let mut due: Vec<&(Item, Skill)> = all.iter().filter(|(i, s)| s.seen > 0 && s.due() <= now && ok(i)).collect();
    if let Some(low) = due.iter().map(|x| x.1.level).min() {
        // a new thing now and then keeps a long list of reviews from blocking the way
        if low < crate::progress::SOLID || rng.chance(0.75) {
            due.retain(|x| x.1.level == low);
            if let Some(i) = mix(due.into_iter().map(|x| x.0).collect(), rng) {
                return i;
            }
        }
    }
    let shaky = all.iter().filter(|(_, s)| s.seen > 0 && !s.solid()).count();
    if shaky < LEARNING {
        let open: Vec<u8> = keys.iter().copied().filter(|k| all.iter().any(|(i, s)| i.key == *k && s.seen == 0)).take(OPEN_KEYS).collect();
        let new = all.iter().filter(|(i, s)| s.seen == 0 && open.contains(&i.key) && ok(i)).map(|x| x.0).collect();
        if let Some(i) = mix(new, rng) {
            return i;
        }
    }
    let mut rest: Vec<&(Item, Skill)> = all.iter().filter(|(i, s)| s.seen > 0 && ok(i)).collect();
    rest.sort_by_key(|x| x.1.due());
    rest.truncate(4);
    mix(rest.into_iter().map(|x| x.0).collect(), rng).unwrap_or(all[0].0)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Phase {
    Asking,
    /// right (or played after it was shown), and when
    Done(f64),
    /// the round is over
    Over,
}

/// How one question went.
#[derive(Clone, Copy, Debug)]
pub struct Result {
    pub item: Item,
    pub right: bool,
    pub secs: f32,
    /// how long it could take and still count as known by heart
    pub target: f32,
}

impl Result {
    pub fn fast(&self) -> bool {
        self.right && self.secs <= self.target
    }
}

pub struct Reflex {
    pub plan: Option<Plan>,
    pub item: Item,
    pub phase: Phase,
    pub results: Vec<Result>,
    /// the answer is showing (it was missed)
    pub shown: bool,
    /// the last wrong key: (pitch, when)
    pub wrong: Option<(u8, f64)>,
    /// in or out: the lit key
    pub lit: Option<u8>,
    /// black keys: the ones found
    pub found: Vec<u8>,
    /// a daily session goes on without stopping for the round's score
    pub endless: bool,
    /// time to answer, compared to normal (more is easier)
    pub pace: f32,
    asked: f64,
    held: [bool; 128],
    recent: Vec<Item>,
    rng: Rng,
}

impl Default for Reflex {
    fn default() -> Self {
        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64);
        Self::seeded(seed)
    }
}

impl Reflex {
    pub fn seeded(seed: u64) -> Self {
        Reflex {
            plan: None,
            item: Item { key: 0, minor: false, ask: Ask::Degree(1) },
            phase: Phase::Over,
            results: vec![],
            shown: false,
            wrong: None,
            lit: None,
            found: vec![],
            endless: false,
            pace: 1.0,
            asked: 0.0,
            held: [false; 128],
            recent: vec![],
            rng: Rng::new(seed),
        }
    }

    pub fn active(&self) -> bool {
        self.plan.is_some()
    }

    /// Follow the menu; a changed plan starts a new round.
    pub fn set_plan(&mut self, plan: Option<Plan>, p: &Progress, now: f64, unix: u64) {
        if self.plan != plan {
            self.plan = plan;
            self.new_round(p, now, unix);
        }
    }

    pub fn new_round(&mut self, p: &Progress, now: f64, unix: u64) {
        self.results.clear();
        self.recent.clear();
        if self.plan.is_some() {
            self.ask(p, now + 0.4, unix);
        }
    }

    fn ask(&mut self, p: &Progress, now: f64, unix: u64) {
        let Some(plan) = &self.plan else { return };
        self.item = choose(plan, p, &self.recent, unix, &mut self.rng);
        self.recent.push(self.item);
        if self.recent.len() > 3 {
            self.recent.remove(0);
        }
        self.lit = match self.item.ask {
            Ask::InOut(pc) => Some(60 + pc),
            _ => None,
        };
        self.phase = Phase::Asking;
        self.shown = false;
        self.wrong = None;
        self.found.clear();
        self.asked = now;
    }

    pub fn on_release(&mut self, pitch: u8) {
        self.held[pitch as usize & 127] = false;
    }

    pub fn on_press(&mut self, pitch: u8, t: f64, p: &mut Progress, unix: u64) {
        self.held[pitch as usize & 127] = true;
        if !self.active() || self.phase != Phase::Asking || t < self.asked {
            return;
        }
        let pc = pitch % 12;
        let want = self.item.want();
        let right = match (self.item.ask, self.lit) {
            // the lit key itself, or a key right beside it
            (Ask::InOut(_), Some(l)) if want.len() == 1 => pitch == l,
            (Ask::InOut(_), Some(l)) => pitch.abs_diff(l) == 1,
            _ => want.contains(&pc),
        };
        if !right {
            self.wrong = Some((pitch, t));
            self.miss(t, p, unix);
            return;
        }
        let done = match self.item.ask {
            Ask::Blacks => {
                if !self.found.contains(&pc) {
                    self.found.push(pc);
                }
                self.found.len() == want.len()
            }
            Ask::Chord(_) => {
                let held: Vec<u8> = (0..128u8).filter(|&k| self.held[k as usize]).map(|k| k % 12).collect();
                want.iter().all(|w| held.contains(w)) && held.iter().all(|h| want.contains(h))
            }
            _ => true,
        };
        if done {
            if !self.shown {
                self.record(true, t, p, unix);
            }
            self.phase = Phase::Done(t);
        }
    }

    fn record(&mut self, right: bool, t: f64, p: &mut Progress, unix: u64) {
        let secs = (t - self.asked - READING).max(0.1) as f32;
        let target = self.item.target() * self.pace;
        p.answer(&self.item.id(), right, secs, target, unix);
        self.results.push(Result { item: self.item, right, secs, target });
    }

    /// One wrong key is a miss: the answer shows, and playing it goes on.
    fn miss(&mut self, t: f64, p: &mut Progress, unix: u64) {
        if !self.shown {
            self.shown = true;
            self.found.clear();
            self.record(false, t, p, unix);
        }
    }

    /// Space: show the answer (a miss), or another round.
    pub fn space(&mut self, now: f64, p: &mut Progress, unix: u64) {
        match self.phase {
            Phase::Asking => self.miss(now, p, unix),
            Phase::Done(_) => {}
            Phase::Over => self.new_round(p, now, unix),
        }
    }

    /// Enter: on to the next question. An unanswered one counts as missed.
    pub fn skip(&mut self, now: f64, p: &mut Progress, unix: u64) {
        match self.phase {
            Phase::Asking => {
                self.miss(now, p, unix);
                self.advance(p, now, unix);
            }
            Phase::Done(_) => self.advance(p, now, unix),
            Phase::Over => self.new_round(p, now, unix),
        }
    }

    fn advance(&mut self, p: &Progress, now: f64, unix: u64) {
        if self.results.len() >= ROUND && !self.endless {
            self.phase = Phase::Over;
        } else {
            self.ask(p, now, unix);
        }
    }

    /// Seconds this question has been waiting for an answer.
    pub fn waiting(&self, now: f64) -> f64 {
        now - self.asked
    }

    /// Each frame: on to the next question once the keys are up.
    pub fn tick(&mut self, now: f64, p: &Progress, unix: u64) {
        if !self.active() {
            return;
        }
        if let Phase::Done(at) = self.phase {
            let lifted = !self.held.iter().any(|h| *h);
            // a missed one stays a little longer to sink in
            let wait = if self.shown { 1.2 } else { 0.45 };
            if now - at > if lifted { wait } else { 3.0 } {
                self.advance(p, now, unix);
            }
        }
    }

    /// Key lights: 2 for the key in question, 3 for the answer once it's showing.
    pub fn lights(&self, g: &mut [u8; 128]) {
        if !self.active() || self.phase != Phase::Asking {
            return;
        }
        if let Some(l) = self.lit {
            g[l as usize] = 2;
        }
        if self.shown {
            for k in self.answer_keys() {
                g[k as usize] = 3;
            }
        }
    }

    /// Where the answer is, around middle C.
    pub fn answer_keys(&self) -> Vec<u8> {
        let want = self.item.want();
        match (self.item.ask, self.lit) {
            (Ask::InOut(_), Some(l)) if want.len() == 1 => vec![l],
            (Ask::InOut(_), Some(l)) => vec![l - 1, l + 1],
            (Ask::Chord(_), _) => {
                // stacked up from the root
                let mut v: Vec<u8> = Vec::new();
                for w in want {
                    let mut k = 60 + w;
                    while v.last().is_some_and(|l| k <= *l) {
                        k += 12;
                    }
                    v.push(k);
                }
                v
            }
            _ => want.iter().map(|w| 60 + w).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(key: u8, minor: bool, ask: Ask) -> Item {
        Item { key, minor, ask }
    }

    #[test]
    fn answers() {
        assert_eq!(item(2, false, Ask::Blacks).want(), [6, 1]);
        assert_eq!(item(2, false, Ask::Degree(5)).answer(), "B");
        assert_eq!(item(4, false, Ask::Degree(2)).answer(), "G#");
        assert_eq!(item(2, false, Ask::Chord(4)).want(), [9, 1, 4]);
        assert_eq!(item(2, false, Ask::InOut(5)).want(), [4, 6]);
        assert_eq!(item(2, false, Ask::InOut(6)).want(), [6]);
        assert_eq!(item(2, false, Ask::InOut(6)).answer(), "F# is in D major");
        assert_eq!(item(2, false, Ask::Degree(5)).name(), "the 6th of D major");
    }

    #[test]
    fn a_note_outside_always_sits_between_two_inside() {
        for minor in [false, true] {
            for key in 0..12 {
                let pcs = theory::scale_pcs(key, if minor { "minor" } else { "major" });
                for i in items_of(key, minor, "in") {
                    assert!(i.want().iter().all(|w| pcs.contains(w)), "{}", i.name());
                }
            }
        }
        assert!(items_of(0, false, "black").is_empty());
        assert_eq!(items_of(2, false, "mix").len(), 1 + 11 + 6 + 7);
    }

    fn plan(what: &str) -> Option<Plan> {
        Some(Plan { what: what.into(), key: None, minor: false })
    }

    /// Plays the right answer at `t`.
    fn play(r: &mut Reflex, p: &mut Progress, t: f64, unix: u64) {
        for k in r.answer_keys() {
            r.on_press(k, t, p, unix);
            if matches!(r.item.ask, Ask::InOut(_)) {
                break;
            }
        }
        (0..128).for_each(|k| r.on_release(k));
    }

    #[test]
    fn a_miss_shows_the_answer_and_comes_back() {
        let mut p = Progress::default();
        let mut r = Reflex::seeded(5);
        r.set_plan(plan("degree"), &p, 0.0, 1000);
        let missed = r.item;
        r.on_press(r.answer_keys()[0] + 1, 1.0, &mut p, 1000);
        assert!(r.shown && r.phase == Phase::Asking);
        play(&mut r, &mut p, 2.0, 1001);
        assert!(matches!(r.phase, Phase::Done(_)));
        assert_eq!(r.results.len(), 1, "playing it after it's shown doesn't count");
        let (mut t, mut back) = (2.0, None);
        for n in 1..12 {
            t += 5.0;
            r.tick(t, &p, 1000 + t as u64);
            if r.item == missed {
                back = Some(n);
                break;
            }
            play(&mut r, &mut p, t + 1.0, 1000 + t as u64);
        }
        assert!(back.is_some_and(|n| n > 2), "{back:?}");
    }

    #[test]
    fn knowing_everything_walks_through_every_key() {
        let mut p = Progress::default();
        let mut r = Reflex::seeded(9);
        r.endless = true;
        r.set_plan(plan("mix"), &p, 0.0, 1000);
        let (mut t, mut same, mut n) = (1.0, 0, 0);
        let total: usize = (0..12).map(|k| items_of(k, false, "mix").len()).sum();
        let mut last = 99;
        while solid_map(&p, false).iter().any(|s| *s < 1.0) && n < 2000 {
            same += usize::from(r.item.key == last);
            last = r.item.key;
            play(&mut r, &mut p, t + 1.0, 1000 + t as u64);
            t += 2.0;
            r.tick(t, &p, 1000 + t as u64);
            t += 0.1;
            n += 1;
        }
        assert_eq!(n, total, "each thing asked once when it's known");
        assert!(same < 30, "{same} times the same key twice in a row");
    }

    #[test]
    fn slow_answers_are_not_solid() {
        let mut p = Progress::default();
        let mut r = Reflex::seeded(2);
        r.set_plan(Some(Plan { what: "chord".into(), key: Some(2), minor: false }), &p, 0.0, 1000);
        let id = r.item.id();
        play(&mut r, &mut p, 9.0, 1009);
        assert!(!p.get(&id).solid() && r.results[0].right && !r.results[0].fast());
    }

    #[test]
    fn reading_time_is_free_and_the_pace_counts() {
        for (pace, secs, fast) in [(1.0, 1.0, true), (1.0, 4.0, true), (1.0, 4.4, false), (1.6, 5.8, true), (0.6, 3.1, false)] {
            let mut p = Progress::default();
            let mut r = Reflex::seeded(2);
            r.pace = pace;
            r.set_plan(plan("degree"), &p, 0.0, 1000);
            let asked = r.asked;
            play(&mut r, &mut p, asked + secs, 1000);
            assert_eq!(r.results[0].fast(), fast, "{pace} {secs}");
            assert_eq!(p.get(&r.item.id()).solid(), fast);
        }
    }

    #[test]
    fn a_round_of_one_question_kind_ends() {
        let mut p = Progress::default();
        let mut r = Reflex::seeded(2);
        // only one thing to ask: it has to repeat
        r.set_plan(Some(Plan { what: "black".into(), key: Some(2), minor: false }), &p, 0.0, 1000);
        let mut t = 1.0;
        while r.phase != Phase::Over {
            play(&mut r, &mut p, t, 1000 + t as u64);
            t += 1.0;
            r.tick(t, &p, 1000 + t as u64);
            t += 1.0;
            assert!(t < 100.0);
        }
        assert_eq!(r.results.len(), ROUND);
        r.space(t, &mut p, 2000);
        assert_eq!((r.phase, r.results.len()), (Phase::Asking, 0));
    }
}
