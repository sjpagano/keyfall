//! Music theory for the practice tools: scales and arpeggios spelled the way sheet music spells
//! them, the trainer that walks you through one note at a time, and soft backing chords to
//! improvise over.

/// (id, menu name, notes as (semitones above the root, scale degree 1..7)). The degree picks the
/// letter, so F# major gets an E# and not an F.
pub const SCALES: &[(&str, &str, &[(u8, u8)])] = &[
    ("major", "Major", &[(0, 1), (2, 2), (4, 3), (5, 4), (7, 5), (9, 6), (11, 7)]),
    ("minor", "Natural minor", &[(0, 1), (2, 2), (3, 3), (5, 4), (7, 5), (8, 6), (10, 7)]),
    ("harmonic", "Harmonic minor", &[(0, 1), (2, 2), (3, 3), (5, 4), (7, 5), (8, 6), (11, 7)]),
    ("melodic", "Melodic minor", &[(0, 1), (2, 2), (3, 3), (5, 4), (7, 5), (9, 6), (11, 7)]),
    ("pent", "Major pentatonic", &[(0, 1), (2, 2), (4, 3), (7, 5), (9, 6)]),
    ("mpent", "Minor pentatonic", &[(0, 1), (3, 3), (5, 4), (7, 5), (10, 7)]),
    ("blues", "Blues", &[(0, 1), (3, 3), (5, 4), (6, 5), (7, 5), (10, 7)]),
    ("dorian", "Dorian", &[(0, 1), (2, 2), (3, 3), (5, 4), (7, 5), (9, 6), (10, 7)]),
    ("mixolydian", "Mixolydian", &[(0, 1), (2, 2), (4, 3), (5, 4), (7, 5), (9, 6), (10, 7)]),
    ("lydian", "Lydian", &[(0, 1), (2, 2), (4, 3), (6, 4), (7, 5), (9, 6), (11, 7)]),
    ("phrygian", "Phrygian", &[(0, 1), (1, 2), (3, 3), (5, 4), (7, 5), (8, 6), (10, 7)]),
    ("locrian", "Locrian", &[(0, 1), (1, 2), (3, 3), (5, 4), (6, 5), (8, 6), (10, 7)]),
];

/// (id, menu name, chord symbol suffix, chord tones). "key" is special: the chords of the key.
pub const ARPS: &[(&str, &str, &str, &[(u8, u8)])] = &[
    ("key", "Chords of the key", "", &[]),
    ("key7", "Seventh chords of the key", "", &[]),
    ("maj", "Major", "", &[(0, 1), (4, 3), (7, 5)]),
    ("min", "Minor", "m", &[(0, 1), (3, 3), (7, 5)]),
    ("dom7", "Dominant 7th", "7", &[(0, 1), (4, 3), (7, 5), (10, 7)]),
    ("maj7", "Major 7th", "maj7", &[(0, 1), (4, 3), (7, 5), (11, 7)]),
    ("min7", "Minor 7th", "m7", &[(0, 1), (3, 3), (7, 5), (10, 7)]),
    ("m7b5", "Half diminished", "m7b5", &[(0, 1), (3, 3), (6, 5), (10, 7)]),
    ("dim7", "Diminished 7th", "dim7", &[(0, 1), (3, 3), (6, 5), (9, 7)]),
    ("dim", "Diminished", "dim", &[(0, 1), (3, 3), (6, 5)]),
    ("aug", "Augmented", "aug", &[(0, 1), (4, 3), (8, 5)]),
    ("sus4", "Sus 4", "sus4", &[(0, 1), (5, 4), (7, 5)]),
];

/// (id, menu name)
pub const PROGRESSIONS: &[(&str, &str)] = &[
    ("pop", "Pop  I V vi IV"),
    ("ballad", "Ballad  I vi IV V"),
    ("jazz", "Jazz  ii V I"),
    ("blues", "12-bar blues"),
    ("drone", "Drone (just the key)"),
];

/// The twelve keys around the circle of fifths, starting at C and going clockwise.
pub const FIFTHS: [u8; 12] = [0, 7, 2, 9, 4, 11, 6, 1, 8, 3, 10, 5];

const LETTERS: [&str; 7] = ["C", "D", "E", "F", "G", "A", "B"];
const NATURAL: [u8; 7] = [0, 2, 4, 5, 7, 9, 11];
/// Root spelling (letter index, accidental) for major-sounding and minor-sounding keys.
const MAJOR_ROOTS: [(u8, i8); 12] = [(0, 0), (1, -1), (1, 0), (2, -1), (2, 0), (3, 0), (3, 1), (4, 0), (5, -1), (5, 0), (6, -1), (6, 0)];
const MINOR_ROOTS: [(u8, i8); 12] = [(0, 0), (0, 1), (1, 0), (2, -1), (2, 0), (3, 0), (3, 1), (4, 0), (4, 1), (5, 0), (6, -1), (6, 0)];

fn accidental(a: i8) -> &'static str {
    match a {
        -2 => "bb",
        -1 => "b",
        1 => "#",
        2 => "x",
        _ => "",
    }
}

fn minorish(scale: &str) -> bool {
    matches!(scale, "minor" | "harmonic" | "melodic" | "mpent" | "blues" | "dorian" | "phrygian" | "locrian")
}

fn scale_notes(id: &str) -> &'static [(u8, u8)] {
    SCALES.iter().find(|s| s.0 == id).map_or(SCALES[0].2, |s| s.2)
}

pub fn scale_name(id: &str) -> &'static str {
    SCALES.iter().find(|s| s.0 == id).map_or("Major", |s| s.1)
}

/// The name of the key's root as it's written in this scale: "F♯", "E♭"...
pub fn root_name(key: u8, minor: bool) -> String {
    let (l, a) = if minor { MINOR_ROOTS } else { MAJOR_ROOTS }[(key % 12) as usize];
    format!("{}{}", LETTERS[l as usize], accidental(a))
}

/// Spell the note `semis` above the root on scale degree `degree` (1-based).
fn spell(key: u8, minor: bool, semis: u8, degree: u8) -> String {
    let (rl, _) = if minor { MINOR_ROOTS } else { MAJOR_ROOTS }[(key % 12) as usize];
    let l = (rl + degree - 1) % 7;
    let pc = (key + semis) % 12;
    let mut d = pc as i8 - NATURAL[l as usize] as i8;
    if d > 6 {
        d -= 12;
    }
    if d < -6 {
        d += 12;
    }
    format!("{}{}", LETTERS[l as usize], accidental(d))
}

/// The pitch classes of a scale (root first).
pub fn scale_pcs(key: u8, scale: &str) -> Vec<u8> {
    scale_notes(scale).iter().map(|(s, _)| (key + s) % 12).collect()
}

/// A seven-note scale to build the key's chords from (pentatonics borrow their parent's).
fn parent(scale: &str) -> &'static str {
    match scale {
        "pent" => "major",
        "mpent" | "blues" => "minor",
        s if scale_notes(s).len() == 7 => SCALES.iter().find(|x| x.0 == s).map_or("major", |x| x.0),
        _ => "major",
    }
}

fn quality(iv: &[u8]) -> &'static str {
    match iv {
        [4, 7] => "",
        [3, 7] => "m",
        [3, 6] => "dim",
        [4, 8] => "aug",
        [4, 7, 11] => "maj7",
        [4, 7, 10] => "7",
        [3, 7, 10] => "m7",
        [3, 6, 10] => "m7b5",
        [3, 6, 9] => "dim7",
        [3, 7, 11] => "m(maj7)",
        [4, 8, 11] => "maj7#5",
        _ => "",
    }
}

const ROMAN: [&str; 7] = ["I", "II", "III", "IV", "V", "VI", "VII"];

/// A chord built on one degree of a key.
#[derive(Clone, Debug, PartialEq)]
pub struct Chord {
    /// "Dm7"
    pub name: String,
    /// "ii" (lowercase for minor and diminished chords)
    pub roman: String,
    /// semitones above the key's root, root first, each tone higher than the last
    pub tones: Vec<u8>,
    /// spelled note names, root first
    pub spelled: Vec<String>,
}

/// The chord on `degree` (0-based) of a seven-note scale, a triad or a seventh chord.
pub fn degree_chord(key: u8, scale: &str, degree: usize, sevenths: bool) -> Chord {
    let notes = scale_notes(scale);
    let minor = minorish(scale);
    let n = notes.len();
    let count = if sevenths { 4 } else { 3 };
    let mut tones = Vec::new();
    let mut spelled = Vec::new();
    for k in 0..count {
        let i = degree + 2 * k;
        let (s, d) = notes[i % n];
        tones.push(s + 12 * (i / n) as u8);
        spelled.push(spell(key, minor, s, d));
    }
    let iv: Vec<u8> = tones[1..].iter().map(|t| t - tones[0]).collect();
    let q = quality(&iv);
    let lower = q.starts_with('m') && !q.starts_with("maj") || q.starts_with("dim");
    let mut roman = ROMAN[degree % 7].to_string();
    if lower {
        roman = roman.to_lowercase();
    }
    // flat degrees in minor-sounding scales: ♭III, ♭VI, ♭VII
    let (s, _) = notes[degree % n];
    if s != [0, 2, 4, 5, 7, 9, 11][degree % 7] && s < [0, 2, 4, 5, 7, 9, 11][degree % 7] {
        roman = format!("b{roman}");
    }
    match q {
        "dim" => roman.push('\u{b0}'),
        "m7b5" => roman.push('\u{f8}'),
        "aug" => roman.push('+'),
        _ => {}
    }
    if sevenths && !q.is_empty() && q != "dim" && q != "aug" {
        roman.push_str(if q.starts_with("maj") || q.ends_with("(maj7)") { "maj7" } else { "7" });
    }
    Chord { name: format!("{}{}", spelled[0], q), roman, tones, spelled }
}

/// One practice run: the keys to press, in order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Exercise {
    pub title: String,
    pub notes: Vec<u8>,
    pub labels: Vec<String>,
    /// (index of the first note, label): the chord each part of a "chords of the key" run plays
    pub groups: Vec<(usize, String)>,
    /// the key's pitch class and the scale's pitch classes, for the wheel and the key lights
    pub root: u8,
    pub pcs: Vec<u8>,
}

/// What to practice (from the settings).
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// "scale", "arpeggio" or "improvise"
    pub mode: String,
    pub key: u8,
    pub scale: String,
    pub arp: String,
    pub octaves: u8,
    pub updown: bool,
}

fn base_pitch(key: u8) -> u8 {
    // the root near middle C, so two octaves fit on any keyboard
    if key <= 6 {
        60 + key
    } else {
        48 + key
    }
}

fn run(base: u8, tones: &[(u8, String)], octaves: u8, updown: bool) -> (Vec<u8>, Vec<String>) {
    let mut notes = Vec::new();
    let mut labels = Vec::new();
    for o in 0..octaves.max(1) {
        for (s, l) in tones {
            notes.push(base + 12 * o + s);
            labels.push(l.clone());
        }
    }
    notes.push(base + 12 * octaves.max(1));
    labels.push(tones[0].1.clone());
    if updown {
        let n = notes.len();
        for i in (0..n - 1).rev() {
            notes.push(notes[i]);
            labels.push(labels[i].clone());
        }
    }
    (notes, labels)
}

impl Plan {
    pub fn exercise(&self) -> Exercise {
        let key = self.key % 12;
        let base = base_pitch(key);
        let scale = if SCALES.iter().any(|s| s.0 == self.scale) { self.scale.as_str() } else { "major" };
        let minor = minorish(scale);
        let pcs = scale_pcs(key, scale);
        let dir = if self.updown { "up and down" } else { "up" };
        let oct = if self.octaves.max(1) == 1 { "1 octave".to_string() } else { format!("{} octaves", self.octaves) };
        let key_name = root_name(key, minor);
        if self.mode == "arpeggio" {
            if self.arp == "key" || self.arp == "key7" {
                let sevenths = self.arp == "key7";
                let par = parent(scale);
                let mut ex = Exercise {
                    title: format!("{key_name} {}: {} \u{b7} {dir}", scale_name(scale).to_lowercase(), if sevenths { "seventh chords" } else { "chords" }),
                    root: key,
                    pcs,
                    ..Default::default()
                };
                for d in 0..8 {
                    let c = degree_chord(key, par, d % 7, sevenths);
                    let low = base + c.tones[0] + if d == 7 { 12 } else { 0 };
                    let low = if low > base + 12 && d < 7 { low - 12 } else { low };
                    ex.groups.push((ex.notes.len(), format!("{}  {}", c.roman, c.name)));
                    let mut up: Vec<(u8, String)> = c.tones.iter().zip(&c.spelled).map(|(t, s)| (low + t - c.tones[0], s.clone())).collect();
                    up.push((low + 12, c.spelled[0].clone()));
                    let mut seq = up.clone();
                    if self.updown {
                        seq.extend(up[..up.len() - 1].iter().rev().cloned());
                    }
                    for (p, l) in seq {
                        ex.notes.push(p);
                        ex.labels.push(l);
                    }
                }
                return ex;
            }
            let (_, name, suf, tones) = ARPS.iter().find(|a| a.0 == self.arp).copied().unwrap_or(ARPS[2]);
            let minor = suf.starts_with('m') && !suf.starts_with("maj") || suf.starts_with("dim");
            let spelled: Vec<(u8, String)> = tones.iter().map(|&(s, d)| (s, spell(key, minor, s, d))).collect();
            let (notes, labels) = run(base, &spelled, self.octaves, self.updown);
            return Exercise {
                title: format!("{}{suf} arpeggio ({}) \u{b7} {dir} \u{b7} {oct}", root_name(key, minor), name.to_lowercase()),
                notes,
                labels,
                groups: vec![],
                root: key,
                pcs: tones.iter().map(|(s, _)| (key + s) % 12).collect(),
            };
        }
        let spelled: Vec<(u8, String)> = scale_notes(scale).iter().map(|&(s, d)| (s, spell(key, minor, s, d))).collect();
        let (notes, labels) = run(base, &spelled, self.octaves, self.updown);
        Exercise { title: format!("{key_name} {} scale \u{b7} {dir} \u{b7} {oct}", scale_name(scale).to_lowercase()), notes, labels, groups: vec![], root: key, pcs }
    }
}

/// The run as a song, one note per beat (a beat's rest before each chord of a "chords of the
/// key" run), to practice as falling notes.
pub fn exercise_song(ex: &Exercise, bpm: f32) -> crate::song::Song {
    use crate::song::{Song, SongEvent};
    let beat = 60.0 / bpm.clamp(30.0, 240.0) as f64;
    let mut events = Vec::new();
    let mut k = 0.0;
    for (i, &p) in ex.notes.iter().enumerate() {
        if i > 0 && ex.groups.iter().any(|g| g.0 == i) {
            k += 1.0;
        }
        events.push(SongEvent { t: k * beat, bytes: [0x90, p, 84], track: 1 });
        events.push(SongEvent { t: (k + 0.9) * beat, bytes: [0x80, p, 0], track: 1 });
        k += 1.0;
    }
    events.sort_by(|a, b| a.t.partial_cmp(&b.t).unwrap());
    let duration = (k + 1.0) * beat;
    let mut song = Song::from_events(ex.title.clone(), events, duration);
    let bars = (k / 4.0).ceil() as usize + 1;
    song.beats = (0..bars * 4).map(|b| (b as f64 * beat, b % 4 == 0)).collect();
    song
}

/// How many sharps or flats a run's notes use ("2 sharps"), for the key picker.
pub fn signature(ex: &Exercise) -> String {
    let mut seen: Vec<&String> = Vec::new();
    for l in &ex.labels {
        if !seen.contains(&l) {
            seen.push(l);
        }
    }
    let sharps = seen.iter().filter(|l| l.contains('#') || l.contains('x')).count();
    let flats = seen.iter().filter(|l| l.len() > 1 && l.ends_with('b')).count();
    match (sharps, flats) {
        (0, 0) => "no sharps or flats".into(),
        (1, 0) => "1 sharp".into(),
        (n, 0) => format!("{n} sharps"),
        (0, 1) => "1 flat".into(),
        (0, n) => format!("{n} flats"),
        (a, b) => format!("{a} sharps, {b} flats"),
    }
}

/// A finished run.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lap {
    pub secs: f64,
    pub mistakes: u32,
}

/// Walks you through an exercise one key at a time.
#[derive(Default)]
pub struct Trainer {
    pub plan: Option<Plan>,
    pub ex: Exercise,
    /// semitones the run was moved to start where you started it
    shift: i32,
    pub idx: usize,
    pub mistakes: u32,
    start: f64,
    /// the run was just finished at this time
    pub done_at: Option<f64>,
    pub last: Option<Lap>,
    pub best: Option<f64>,
    pub laps: u32,
    /// a wrong key: (pitch, when)
    pub wrong: Option<(u8, f64)>,
    /// improvising: notes in the scale and all notes
    pub in_key: u32,
    pub played: u32,
}

impl Trainer {
    /// Use this plan (or none); a changed plan starts over.
    pub fn set_plan(&mut self, plan: Option<Plan>) {
        if self.plan != plan {
            *self = Trainer { ex: plan.as_ref().map(|p| p.exercise()).unwrap_or_default(), plan, ..Default::default() };
        }
    }

    pub fn active(&self) -> bool {
        self.plan.is_some()
    }

    pub fn improvising(&self) -> bool {
        self.plan.as_ref().is_some_and(|p| p.mode == "improvise")
    }

    pub fn restart(&mut self) {
        let plan = self.plan.take();
        self.set_plan(plan);
    }

    /// The key to press next.
    pub fn next(&self) -> Option<u8> {
        if !self.active() || self.improvising() {
            return None;
        }
        // once a run is done, its first key starts the next one
        let i = if self.done_at.is_some() { 0 } else { self.idx };
        self.ex.notes.get(i).map(|&p| (p as i32 + self.shift).clamp(0, 127) as u8)
    }

    /// All keys of the run from the current one on (to show where it goes).
    pub fn ahead(&self) -> impl Iterator<Item = u8> + '_ {
        let from = if self.done_at.is_some() { 0 } else { self.idx };
        self.ex.notes.iter().skip(from).map(move |&p| (p as i32 + self.shift).clamp(0, 127) as u8)
    }

    /// Every key of the run where it's being played (moved to the octave you started in).
    pub fn ahead_all(&self) -> Vec<u8> {
        self.ex.notes.iter().map(|&p| (p as i32 + self.shift).clamp(0, 127) as u8).collect()
    }

    pub fn on_press(&mut self, pitch: u8, t: f64) {
        if !self.active() || self.ex.notes.is_empty() {
            return;
        }
        if self.improvising() {
            self.played += 1;
            if self.ex.pcs.contains(&(pitch % 12)) {
                self.in_key += 1;
            } else {
                self.wrong = Some((pitch, t));
            }
            return;
        }
        if self.done_at.is_some() {
            self.done_at = None;
            self.idx = 0;
        }
        if self.idx == 0 {
            // start on the first note in any octave
            if pitch % 12 == self.ex.notes[0] % 12 {
                self.shift = pitch as i32 - self.ex.notes[0] as i32;
                self.mistakes = 0;
                self.start = t;
                self.idx = 1;
                self.wrong = None;
            } else {
                self.wrong = Some((pitch, t));
            }
        } else if Some(pitch) == self.next() {
            self.idx += 1;
            self.wrong = None;
        } else {
            self.mistakes += 1;
            self.wrong = Some((pitch, t));
            return;
        }
        if self.idx >= self.ex.notes.len() {
            let lap = Lap { secs: t - self.start, mistakes: self.mistakes };
            self.last = Some(lap);
            self.laps += 1;
            if lap.mistakes == 0 && self.best.is_none_or(|b| lap.secs < b) {
                self.best = Some(lap.secs);
            }
            self.done_at = Some(t);
        }
    }

}

/// Soft chords to improvise over, one per bar.
pub struct Backing {
    pub chords: Vec<Chord>,
    /// absolute pitches of each chord's voicing (bass first)
    voicings: Vec<Vec<u8>>,
    start: f64,
    bar: i64,
    sounding: Vec<u8>,
    pub id: (u8, String, String, u32),
}

impl Backing {
    pub fn new(key: u8, scale: &str, prog: &str, bpm: f32, now: f64) -> Self {
        let key = key % 12;
        let par = parent(scale);
        let minor = minorish(par);
        let chords: Vec<Chord> = match prog {
            "blues" => {
                let dom = |off: u8, deg: usize| {
                    let r = spell(key, false, off, [1, 4, 5][deg]);
                    Chord { name: format!("{r}7"), roman: ["I7", "IV7", "V7"][deg].into(), tones: vec![off, off + 4, off + 7, off + 10], spelled: vec![r] }
                };
                [0, 0, 0, 0, 1, 1, 0, 0, 2, 1, 0, 2].iter().map(|&d| dom([0, 5, 7][d], d)).collect()
            }
            "drone" => {
                let r = root_name(key, minor);
                vec![Chord { name: format!("{r}"), roman: "I".into(), tones: vec![0, 7, 12], spelled: vec![r] }]
            }
            _ => {
                let vamp: Option<&[usize]> = match scale {
                    "dorian" => Some(&[0, 3]),
                    "mixolydian" => Some(&[0, 6]),
                    "lydian" | "phrygian" | "locrian" => Some(&[0, 1]),
                    _ => None,
                };
                let sev = prog == "jazz";
                let degs: &[usize] = match (vamp, prog, minor) {
                    (Some(v), _, _) => v,
                    (_, "ballad", false) => &[0, 5, 3, 4],
                    (_, "ballad", true) => &[0, 3, 6, 2],
                    (_, "jazz", _) => &[1, 4, 0, 0],
                    (_, _, false) => &[0, 4, 5, 3],
                    (_, _, true) => &[0, 5, 2, 6],
                };
                let sc = if vamp.is_some() { scale } else { par };
                degs.iter()
                    .map(|&d| {
                        let mut c = degree_chord(key, sc, d, sev);
                        if minor && d == 4 && sev {
                            // a minor key's V is major in jazz (borrowed from harmonic minor)
                            c = degree_chord(key, "harmonic", 4, true);
                        }
                        c
                    })
                    .collect()
            }
        };
        let voicings = chords
            .iter()
            .map(|c| {
                let root = (key + c.tones[0]) % 12;
                let mut v = vec![36 + root];
                for t in &c.tones {
                    let pc = (key + t) % 12;
                    let p = 55 + (pc + 12 - 7) % 12; // between G3 and F#4
                    if !v.contains(&p) {
                        v.push(p);
                    }
                }
                v
            })
            .collect();
        Backing { chords, voicings, start: now, bar: -1, sounding: vec![], id: (key, scale.into(), prog.into(), bpm.to_bits()) }
    }

    fn bar_at(&self, now: f64, bpm: f32) -> i64 {
        ((now - self.start) / (4.0 * 60.0 / bpm.clamp(30.0, 240.0) as f64)).floor() as i64
    }

    /// The chord playing now.
    pub fn current(&self) -> Option<&Chord> {
        (self.bar >= 0).then(|| &self.chords[self.bar as usize % self.chords.len()])
    }

    /// The chord after this one.
    pub fn upcoming(&self) -> Option<&Chord> {
        (self.bar >= 0).then(|| &self.chords[(self.bar + 1) as usize % self.chords.len()])
    }

    /// MIDI to send this frame: note-offs and note-ons when a new bar starts.
    pub fn tick(&mut self, now: f64, bpm: f32, out: &mut Vec<[u8; 3]>) {
        let bar = self.bar_at(now, bpm).max(0);
        if bar == self.bar {
            return;
        }
        self.bar = bar;
        self.stop(out);
        let v = &self.voicings[bar as usize % self.voicings.len()];
        for (i, &p) in v.iter().enumerate() {
            out.push([0x90, p, if i == 0 { 52 } else { 40 }]);
            self.sounding.push(p);
        }
    }

    pub fn stop(&mut self, out: &mut Vec<[u8; 3]>) {
        for p in self.sounding.drain(..) {
            out.push([0x80, p, 0]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(mode: &str, key: u8, scale: &str, arp: &str) -> Plan {
        Plan { mode: mode.into(), key, scale: scale.into(), arp: arp.into(), octaves: 1, updown: false }
    }

    #[test]
    fn scales_are_spelled_by_letter() {
        let ex = plan("scale", 6, "major", "").exercise();
        assert_eq!(ex.labels, ["F#", "G#", "A#", "B", "C#", "D#", "E#", "F#"]);
        let ex = plan("scale", 3, "minor", "").exercise();
        assert_eq!(ex.labels.join(" "), "Eb F Gb Ab Bb Cb Db Eb");
        let ex = plan("scale", 5, "major", "").exercise();
        assert_eq!(ex.labels.join(" "), "F G A Bb C D E F");
        assert_eq!(ex.notes, [65, 67, 69, 70, 72, 74, 76, 77]);
    }

    #[test]
    fn up_and_down_two_octaves() {
        let mut p = plan("scale", 0, "major", "");
        p.octaves = 2;
        p.updown = true;
        let ex = p.exercise();
        assert_eq!(ex.notes.len(), 29);
        assert_eq!(ex.notes[14], 84);
        assert_eq!(*ex.notes.last().unwrap(), 60);
    }

    #[test]
    fn chords_of_the_key() {
        let names: Vec<String> = (0..7).map(|d| degree_chord(0, "major", d, false).name).collect();
        assert_eq!(names, ["C", "Dm", "Em", "F", "G", "Am", "Bdim"]);
        let c = degree_chord(9, "minor", 2, false);
        assert_eq!((c.name.as_str(), c.roman.as_str()), ("C", "bIII"));
        assert_eq!(degree_chord(0, "major", 1, true).roman, "ii7");
        assert_eq!(degree_chord(0, "major", 0, true).roman, "Imaj7");
        assert_eq!(degree_chord(7, "major", 4, true).name, "D7");
        let ex = plan("arpeggio", 0, "major", "key").exercise();
        assert_eq!(ex.groups.len(), 8);
        assert_eq!(&ex.notes[..4], &[60, 64, 67, 72]);
        assert_eq!(&ex.notes[4..8], &[62, 65, 69, 74]);
    }

    #[test]
    fn arpeggio_spelling() {
        let ex = plan("arpeggio", 1, "major", "min7").exercise();
        assert_eq!(ex.labels.join(" "), "C# E G# B C#");
    }

    #[test]
    fn trainer_starts_in_any_octave_and_counts_mistakes() {
        let mut t = Trainer::default();
        t.set_plan(Some(plan("scale", 0, "major", "")));
        t.on_press(50, 0.0); // a D: not the start
        assert_eq!(t.idx, 0);
        t.on_press(48, 1.0); // C3 starts it an octave down
        assert_eq!(t.next(), Some(50));
        t.on_press(51, 1.2); // wrong
        assert_eq!(t.mistakes, 1);
        for (i, p) in [50, 52, 53, 55, 57, 59, 60].iter().enumerate() {
            t.on_press(*p, 1.5 + i as f64 * 0.5);
        }
        assert_eq!(t.last, Some(Lap { secs: 3.5, mistakes: 1 }));
        assert!(t.best.is_none());
        assert_eq!(t.next(), Some(48));
        // the next run starts over and a clean one sets the best time
        for (i, p) in [48, 50, 52, 53, 55, 57, 59, 60].iter().enumerate() {
            t.on_press(*p, 10.0 + i as f64 * 0.25);
        }
        assert_eq!(t.best, Some(1.75));
        assert_eq!(t.laps, 2);
    }

    #[test]
    fn run_as_song() {
        let ex = plan("arpeggio", 0, "major", "key").exercise();
        let song = exercise_song(&ex, 120.0);
        assert_eq!(song.notes.len(), ex.notes.len());
        // a beat's rest before the second chord
        assert!((song.notes[4].start - 2.5).abs() < 1e-9);
        assert_eq!(signature(&plan("scale", 2, "major", "").exercise()), "2 sharps");
        assert_eq!(signature(&plan("scale", 3, "minor", "").exercise()), "6 flats");
    }

    #[test]
    fn backing_plays_bars() {
        let mut b = Backing::new(0, "major", "pop", 120.0, 0.0);
        let mut out = vec![];
        b.tick(0.0, 120.0, &mut out);
        assert_eq!(b.current().unwrap().name, "C");
        assert!(out.iter().any(|m| m[1] == 36));
        out.clear();
        b.tick(2.1, 120.0, &mut out);
        assert_eq!(b.current().unwrap().name, "G");
        assert!(out.iter().any(|m| m[0] == 0x80 && m[1] == 36));
        let j = Backing::new(9, "minor", "jazz", 100.0, 0.0);
        let names: Vec<&str> = j.chords.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["Bm7b5", "E7", "Am7", "Am7"]);
    }
}
