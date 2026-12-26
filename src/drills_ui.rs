//! The ear and sight-reading drills on screen: the card over the scene and the menu page.

use crate::drills::{self, Mark, Phase, Question};
use crate::glass::{self, toggle, Icon};
use crate::page;
use crate::practice_ui::{ascii, card_icon, is_black, key_wheel, mini_keys, option_card, KeyLook, GOLD, GREEN, RED};
use crate::settings::Settings;
use crate::ui::UiAction;
use egui::{Color32, Rect, RichText, Sense, Stroke, Ui};

/// What the drill is doing, for the card.
pub struct DrillView {
    pub plan: drills::Plan,
    pub q: Question,
    pub phase: Phase,
    pub n: usize,
    pub results: Vec<bool>,
    /// the last wrong key: (pitch, seconds ago)
    pub wrong: Option<(u8, f32)>,
    pub shown: bool,
    pub right: usize,
    pub pace: Option<f64>,
    /// the keys to press now
    pub answer_keys: Vec<u8>,
    pub current: Option<usize>,
    /// timed reading: beats since the music started (negative during the count-in)
    pub beat: f64,
    /// the best round, out of 10
    pub best: Option<u8>,
    /// ear training needs the built-in piano
    pub silent: bool,
}

/// A drill button on the card, or its key.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DrillAct {
    /// start, hear it again, try again or a new round
    Space,
    Hear,
    Show,
    Skip,
    /// daily session: on to its next part
    NextStep,
}

pub const AMBER: Color32 = Color32::from_rgb(255, 205, 110);

fn title(v: &DrillView) -> &'static str {
    match (v.plan.ear, v.plan.kind.as_str()) {
        (true, "interval") => "Hear the interval",
        (true, "chord") => "Hear the chord",
        (true, "melody") => "Hear the melody",
        (true, _) => "Hear the note",
        (false, "note") => "Read the note",
        (false, "chord") => "Read the chord",
        (false, "shift") => if v.q.stage == 0 { "Read the tune" } else { "Same tune, new key" },
        (false, _) => if v.plan.bars == 1 { "Read the bar" } else { "Read the bars" },
    }
}

pub const LEVELS: [&str; 3] = ["Easy", "Medium", "Hard"];

impl crate::ui::SettingsPanel {
    /// The drill card at the top of the free space; returns where it ends.
    pub(crate) fn drill_card(&mut self, ctx: &egui::Context, s: &mut Settings, v: &DrillView, room: (f32, f32), top: f32, acts: &mut Vec<UiAction>) -> f32 {
        let most = if v.plan.kind == "bar" || v.plan.kind == "shift" { 860.0 } else { 520.0 };
        let w = (room.1 - room.0 - 72.0).clamp(320.0, most);
        let x = (room.0 + room.1) / 2.0 - (w + 44.0) / 2.0;
        let now = ctx.input(|i| i.time) as f32;
        let shown = egui::Area::new(egui::Id::unique("drill-card")).order(egui::Order::Middle).fixed_pos(egui::pos2(x, top)).show(ctx, |ui| {
            egui::Frame::new()
                .fill(Color32::from_rgba_unmultiplied(22, 18, 48, 200))
                .stroke(Stroke::new(1.0, Color32::from_white_alpha(28)))
                .corner_radius(22)
                .inner_margin(egui::Margin::symmetric(22, 16))
                .show(ui, |ui| {
                    ui.set_width(w);
                    ui.set_max_width(w);
                    ui.spacing_mut().item_spacing.y = 8.0;
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.label(RichText::new(title(v)).font(glass::semibold(21.0)).color(glass::INK));
                            let mut sub = vec![if v.plan.ear { "Ear training" } else { "Sight-reading" }.to_string(), LEVELS[v.plan.level as usize].to_string()];
                            if v.plan.kind != "interval" {
                                sub.push(drills::key_name(v.q.key, v.q.minor));
                            }
                            if v.plan.timed {
                                sub.push(format!("{:.0} BPM", v.plan.bpm));
                            }
                            ui.label(RichText::new(sub.join("  \u{b7}  ")).size(12.5).color(glass::FAINT));
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                            if glass::icon_button(ui, Icon::Close, 26.0, "Stop").clicked() {
                                self.drill = String::new();
                            }
                            if glass::icon_button(ui, Icon::Gear, 26.0, "Drill settings").clicked() {
                                self.open = true;
                                self.set_tab("ear");
                            }
                        });
                    });
                    round_dots(ui, v);
                    if v.phase == Phase::Over {
                        over_body(ui, v, acts);
                        return;
                    }
                    if v.silent && v.plan.ear {
                        ui.label(RichText::new("Keyfall's piano sound is off, so there's nothing to hear. Turn it on in Menu > Sound.").color(AMBER));
                    }
                    if v.plan.ear {
                        ear_keys(ui, v, now);
                    } else {
                        paper(ui, s, v);
                    }
                    status(ui, v);
                    buttons(ui, v, acts);
                })
        });
        self.glass.push((shown.response.rect, 22.0));
        shown.response.rect.bottom()
    }

    /// Menu page: the settings of ear training or sight-reading.
    pub(crate) fn ear_read_page(&mut self, ui: &mut Ui, s: &mut Settings, ear: bool) {
        let c = &mut s.drills;
        let w = ui.available_width();
        crate::ui::section(ui, if ear { "What to listen for" } else { "What to read" });
        let rows: &[&[(&str, &str, &str)]] = if ear {
            &[
                &[("note", "Notes", "The home note plays first. Find the second one."), ("interval", "Intervals", "Two notes. The first is marked, find the second.")],
                &[("chord", "Chords", "Hold down the chord you hear, in any octave."), ("melody", "Melodies", "Hear a short tune, then play it back by ear.")],
            ]
        } else {
            &[&[("note", "Notes", "One at a time."), ("chord", "Chords", "All at once."), ("bar", "Bars", "A short tune.")]]
        };
        let kind = if ear { &mut c.ear } else { &mut c.read };
        for row in rows {
            let k = row.len() as f32;
            let cw = (w - 8.0 * (k - 1.0)) / k;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                for (id, name, sub) in *row {
                    if option_card(ui, cw, name, sub, kind == id, card_icon(id)).clicked() {
                        *kind = id.to_string();
                    }
                }
            });
        }
        let kind = kind.clone();
        crate::ui::section(ui, "Level");
        let level = if ear { &mut c.ear_level } else { &mut c.read_level };
        let mut l = (*level).min(2).to_string();
        glass::segmented(ui, &mut l, &[("0", "Easy"), ("1", "Medium"), ("2", "Hard")]);
        *level = l.parse().unwrap_or(0);
        ui.label(RichText::new(level_text(ear, &kind, *level)).color(glass::DIM));

        if !ear {
            crate::ui::section(ui, "Hands");
            glass::segmented(ui, &mut c.hands, &[("left", "Left (bass)"), ("both", "Both"), ("right", "Right (treble)")]);
            if kind == "bar" {
                crate::ui::section(ui, "Bars");
                crate::ui::row(ui, "At a time", |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for n in [1u8, 2, 4] {
                        if glass::chip(ui, &format!("  {n}  "), c.bars == n).clicked() {
                            c.bars = n;
                        }
                    }
                });
                let mut t = if c.timed { "beat" } else { "own" }.to_string();
                crate::ui::row(ui, "Pace", |ui| glass::segmented(ui, &mut t, &[("own", "My own pace"), ("beat", "With the beat")]));
                c.timed = t == "beat";
                if c.timed {
                    crate::ui::slider(ui, "Tempo (BPM)", &mut c.bpm, 40.0..=140.0);
                    ui.label(RichText::new("One bar of clicks to look ahead, then play. Rhythm counts too.").color(glass::DIM));
                }
            }
        }
        if !(ear && kind == "interval") {
            crate::ui::section(ui, "Key");
            let mut m = if c.minor { "minor" } else { "major" }.to_string();
            glass::segmented(ui, &mut m, &[("major", "Major"), ("minor", "Minor")]);
            c.minor = m == "minor";
            ui.add_space(4.0);
            toggle(ui, &mut c.any_key, "A new key every question");
            if !c.any_key {
                let sig = signature(drills::fifths_of(c.key, c.minor));
                let label = ascii(&drills::key_name(c.key, c.minor));
                key_wheel(ui, &mut c.key, c.minor, &sig, &label);
            }
        }
        if let Some(b) = drills::Plan::new(&self.drill, c).and_then(|p| c.best.get(&p.best_id()).copied()) {
            ui.add_space(10.0);
            ui.label(RichText::new(format!("Your best round here: {b} of {}", drills::ROUND)).font(glass::semibold(14.0)).color(GOLD));
        }
    }
}

/// "2 sharps"
pub fn signature(fifths: i8) -> String {
    match fifths {
        0 => "no sharps or flats".to_string(),
        1 => "1 sharp".into(),
        -1 => "1 flat".into(),
        f if f > 0 => format!("{f} sharps"),
        f => format!("{} flats", -f),
    }
}

pub fn level_text(ear: bool, kind: &str, level: u8) -> &'static str {
    match (ear, kind, level) {
        (true, "interval", 0) => "Big steps, 4ths, 5ths and octaves, going up.",
        (true, "interval", 1) => "Every interval up to an octave, going up.",
        (true, "interval", _) => "Every interval, going up or down.",
        (true, "chord", 0) => "Major and minor chords. Their lowest note is shown.",
        (true, "chord", 1) => "All the key's chords, turned over too. Only the home note is shown.",
        (true, "chord", _) => "Seventh chords, turned over too, without hearing them note by note.",
        (true, "melody", 0) => "3 notes that move by step.",
        (true, "melody", 1) => "4 notes with small jumps.",
        (true, "melody", _) => "6 quicker notes with bigger jumps.",
        (true, _, 0) => "The first five notes of the key.",
        (true, _, 1) => "The whole scale, up to the octave.",
        (true, _, _) => "Any key, black or white, above or below.",
        (false, "note", 0) => "Notes on the staff.",
        (false, "note", 1) => "Up to two ledger lines above and below.",
        (false, "note", _) => "Three ledger lines, with sharps, flats and naturals.",
        (false, "chord", 0) => "Three-note chords, stacked in thirds.",
        (false, "chord", 1) => "Three-note chords in any inversion.",
        (false, "chord", _) => "Seventh chords in any inversion.",
        (false, _, 0) => "Quarter and half notes under five fingers.",
        (false, _, 1) => "Eighth notes, small jumps, and some bars in 3/4.",
        (false, _, _) => "Dotted notes, 16ths, rests, accidentals and two-note chords.",
    }
}

/// The round so far: a dot per question.
fn round_dots(ui: &mut Ui, v: &DrillView) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 12.0), Sense::hover());
    let p = ui.painter();
    let round = v.plan.round();
    for i in 0..round {
        let c = egui::pos2(r.left() + 6.0 + i as f32 * 18.0, r.center().y);
        match v.results.get(i) {
            Some(true) => {
                p.circle_filled(c, 5.0, GREEN);
            }
            Some(false) => {
                p.circle_filled(c, 5.0, RED);
            }
            None => {
                p.circle_filled(c, 5.0, glass::tint(22));
            }
        }
        if i == v.n && v.phase != Phase::Over {
            p.circle_stroke(c, 7.0, Stroke::new(1.5, glass::ACCENT_LIGHT));
        }
    }
    let t = format!("{} of {round}", (v.n + 1).min(round));
    p.text(egui::pos2(r.right(), r.center().y), egui::Align2::RIGHT_CENTER, t, egui::FontId::proportional(12.5), glass::FAINT);
}

/// Ear training: a little keyboard with the given note, wrong keys, and the answer once it's found.
fn ear_keys(ui: &mut Ui, v: &DrillView, now: f32) {
    let done = matches!(v.phase, Phase::Done { .. });
    // the same three octaves for every question in a key, so the range doesn't give the answer away
    let (lo, hi) = match (v.plan.kind.as_str(), v.plan.level) {
        ("interval", _) => (48, 83),
        ("chord", _) => (48, 83),
        ("note", 0) | ("melody", 0) => (48, 83),
        _ => (48, 95),
    };
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 74.0), Sense::hover());
    let wrong = v.wrong.filter(|w| w.1 < 0.7).map(|w| w.0);
    let flats = v.q.fifths < 0;
    let name = |p: u8| {
        let (st, a) = crate::score::spell(p, if flats { v.q.fifths.min(-1) } else { v.q.fifths });
        drills::step_name(st, a)
    };
    let found: Vec<u8> = v.q.notes.iter().filter(|n| n.mark == Mark::Hit).map(|n| n.pitch).collect();
    mini_keys(ui.painter(), rect, lo, hi, now, |k| {
        let mut l = KeyLook::default();
        if Some(k) == wrong {
            l.fill = Some(RED);
            l.label = Some(name(k));
        } else if v.shown && !done && v.answer_keys.contains(&k) {
            l.fill = Some(glass::ACCENT);
            l.label_ink = Some(Color32::WHITE);
            l.label = Some(name(k));
            l.glow = true;
        } else if found.contains(&k) {
            l.fill = Some(if is_black(k) { Color32::from_rgb(60, 160, 115) } else { Color32::from_rgb(170, 235, 200) });
            l.label = Some(name(k));
        } else if v.q.given.contains(&k) {
            l.fill = Some(if is_black(k) { Color32::from_rgb(92, 78, 170) } else { Color32::from_rgb(208, 200, 255) });
            l.label = Some(name(k));
        }
        l
    });
}

/// Sight-reading: the music on paper.
fn paper(ui: &mut Ui, s: &Settings, v: &DrillView) {
    let Some(score) = &v.q.score else { return };
    let staves: &[u8] = match v.plan.hands.as_str() {
        "left" => &[1],
        "both" => &[0, 1],
        _ => &[0],
    };
    let single = matches!(v.plan.kind.as_str(), "note" | "chord");
    // a tune in a new key: the notes stay hidden until it's done or given away
    if v.q.stage > 0 && v.phase == Phase::Asking && !v.shown {
        from_memory(ui, v);
        return;
    }
    let max = if staves.len() == 1 { 13.0 } else { 10.0 };
    let w = ui.available_width();
    let h = page::card_height(score, staves, w, max);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, h), Sense::hover());
    let asking = v.phase == Phase::Asking;
    let mark = |n: u32| -> Option<[f32; 3]> {
        let t = v.q.notes.get(n as usize)?;
        match t.mark {
            Mark::Hit => Some([0.02, 0.36, 0.13]),
            Mark::Early | Mark::Late => Some([0.72, 0.30, 0.0]),
            Mark::Missed => Some([0.72, 0.05, 0.05]),
            Mark::Open => None,
        }
    };
    let here = v.current.map(|c| v.q.notes[c].at);
    let cursor = if v.plan.timed { (asking && v.beat > -4.0).then_some(v.beat) } else { here.filter(|_| asking && !single) };
    let wrong = v.wrong.filter(|w| w.1 < 1.8 && asking).map(|(p, _)| {
        let st = if staves.len() > 1 { u8::from(p < 60) } else { staves[0] };
        let (step, alter) = crate::score::spell(p, v.q.fifths);
        (if v.plan.timed { v.beat.max(0.0) } else { here.unwrap_or(0.0) }, st, step, alter)
    });
    page::draw_card(ui.painter(), rect, s, &page::Card { score, staves, cursor, mark: &mark, wrong, cover: None }, max);
}

fn name_of(p: u8, fifths: i8) -> String {
    let (st, a) = crate::score::spell(p, fifths);
    drills::step_name(st, a)
}

/// A tune to play in a new key: just the key's name, and a dot for each note found.
fn from_memory(ui: &mut Ui, v: &DrillView) {
    ui.vertical_centered(|ui| {
        ui.add_space(8.0);
        ui.label(RichText::new(ascii(&drills::key_name(v.q.key, v.q.minor))).font(glass::semibold(46.0)).color(glass::INK));
    });
    let n = v.q.notes.len();
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 26.0), Sense::hover());
    let step = (r.width() / n.max(1) as f32).min(26.0);
    let x0 = r.center().x - step * (n as f32 - 1.0) / 2.0;
    for (i, t) in v.q.notes.iter().enumerate() {
        let c = egui::pos2(x0 + i as f32 * step, r.center().y);
        ui.painter().circle_filled(c, (step * 0.3).min(7.0), if t.mark == Mark::Hit { GREEN } else { glass::tint(30) });
    }
    ui.add_space(8.0);
}

/// One line saying what to do or how it went.
fn status(ui: &mut Ui, v: &DrillView) {
    let missed = v.q.notes.iter().filter(|n| n.mark == Mark::Missed).count();
    let off = |m: Mark| v.q.notes.iter().filter(|n| n.mark == m).count();
    let (text, col) = match v.phase {
        Phase::Ready => ("Find your starting note, then press Space. You get one bar of clicks first.".to_string(), glass::DIM),
        Phase::Done { .. } if v.plan.timed => {
            let (early, late) = (off(Mark::Early), off(Mark::Late));
            if missed > 0 || v.wrong.is_some() {
                let mut m = match missed {
                    0 => "All there, but with a wrong key".to_string(),
                    1 => "1 note missed".into(),
                    n => format!("{n} notes missed"),
                };
                m += ". Space tries it again.";
                (m, RED)
            } else if early + late == 0 {
                ("Every note right and in time!".into(), GREEN)
            } else {
                let mut m = Vec::new();
                if early > 0 {
                    m.push(format!("{early} a little early"));
                }
                if late > 0 {
                    m.push(format!("{late} a little late"));
                }
                (format!("All the notes. {}.", m.join(", ")), GREEN)
            }
        }
        Phase::Done { .. } => {
            let first = v.results.last().copied().unwrap_or(false);
            let lead = if first { "Yes!" } else { "Got it." };
            (if v.q.answer.is_empty() { lead.to_string() } else { format!("{lead}  {}", ascii(&v.q.answer)) }, GREEN)
        }
        Phase::Asking if v.plan.timed && v.beat < 0.0 => {
            let per = v.q.score.as_ref().and_then(|s| s.measures.first()).map_or(4, |m| m.beats as i64);
            let k = per + v.beat.floor() as i64;
            (if k < 0 { "Get ready...".into() } else { format!("{}", k + 1) }, glass::ACCENT_LIGHT)
        }
        Phase::Asking => match v.wrong.filter(|w| w.1 < 2.5) {
            Some((p, _)) => {
                let n = name_of(p, v.q.fifths);
                let m = if v.plan.timed {
                    format!("{n} isn't there.")
                } else if v.shown {
                    format!("That was {n}. Play the lit {}.", if v.answer_keys.len() > 1 { "keys" } else { "key" })
                } else if v.q.chord {
                    format!("There's no {n} in it.")
                } else if v.plan.ear {
                    let want = v.answer_keys.first().copied().unwrap_or(p);
                    format!("That was {n}. Go {}.", if want > p { "higher" } else { "lower" })
                } else {
                    format!("That was {n}. Look again.")
                };
                (m, RED)
            }
            None => (
                match (v.plan.ear, v.plan.kind.as_str()) {
                    _ if v.plan.timed => "Keep going, even if you slip.",
                    _ if v.shown => "Play the lit keys.",
                    (false, "shift") if v.q.stage == 0 => "Play it, and remember how it goes.",
                    (false, "shift") => "Now the same tune here, from memory. Any octave.",
                    (true, "interval") => "The first note is marked. Play the second one.",
                    (true, "chord") if v.plan.level == 0 => "Its lowest note is marked. Hold down the whole chord.",
                    (true, "chord") => "The home note is marked. Hold down the chord that follows it.",
                    (true, "melody") => "It starts on the marked key. Play it back.",
                    (true, _) => "The home note is marked. Play the note after it.",
                    (false, "note") => "Play this note.",
                    (false, "chord") => "Play this chord.",
                    (false, _) => "Play it at your own pace.",
                }
                .to_string(),
                glass::DIM,
            ),
        },
        Phase::Over => return,
    };
    ui.label(RichText::new(text).font(glass::semibold(15.0)).color(col));
}

fn buttons(ui: &mut Ui, v: &DrillView, acts: &mut Vec<UiAction>) {
    let mut go = |a: DrillAct| acts.push(UiAction::Drill(a));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        match v.phase {
            Phase::Ready => {
                if glass::pill_button(ui, None, "Start (Space)", true).clicked() {
                    go(DrillAct::Space);
                }
            }
            Phase::Asking if v.plan.timed => {
                if glass::pill_button(ui, None, "Start over (Space)", false).clicked() {
                    go(DrillAct::Space);
                }
                if glass::pill_button(ui, None, "Skip (Enter)", false).clicked() {
                    go(DrillAct::Skip);
                }
            }
            Phase::Asking => {
                if v.plan.ear {
                    if glass::pill_button(ui, None, "Hear it again (Space)", true).clicked() {
                        go(DrillAct::Hear);
                    }
                } else if glass::pill_button(ui, None, "Hear it (Space)", false).on_hover_text("Plays it for you. It won't count as a first try.").clicked() {
                    go(DrillAct::Hear);
                }
                if !v.shown && glass::pill_button(ui, None, "Show me", false).on_hover_text("Lights the keys. It won't count as a first try.").clicked() {
                    go(DrillAct::Show);
                }
                if glass::pill_button(ui, None, "Skip (Enter)", false).clicked() {
                    go(DrillAct::Skip);
                }
            }
            Phase::Done { next: false, .. } => {
                if glass::pill_button(ui, None, "Try again (Space)", true).clicked() {
                    go(DrillAct::Space);
                }
                if glass::pill_button(ui, None, "Hear it", false).clicked() {
                    go(DrillAct::Hear);
                }
                if glass::pill_button(ui, None, "Next (Enter)", false).clicked() {
                    go(DrillAct::Skip);
                }
            }
            Phase::Done { .. } => {
                if glass::pill_button(ui, None, "Next (Enter)", false).clicked() {
                    go(DrillAct::Skip);
                }
            }
            Phase::Over => {}
        }
    });
}

fn over_body(ui: &mut Ui, v: &DrillView, acts: &mut Vec<UiAction>) {
    let round = v.plan.round();
    let stars = match v.right {
        n if n >= round => 3,
        n if n >= 7 => 2,
        n if n >= 4 => 1,
        _ => 0,
    };
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let (sr, _) = ui.allocate_exact_size(egui::vec2(104.0, 34.0), Sense::hover());
        for i in 0..3 {
            glass::star(ui.painter(), egui::pos2(sr.left() + 15.0 + i as f32 * 34.0, sr.center().y), 14.0, i < stars, GOLD);
        }
        ui.label(RichText::new(format!("{} of {round} on the first try", v.right)).font(glass::semibold(19.0)).color(glass::INK));
    });
    let mut m = Vec::new();
    if let Some(p) = v.pace.filter(|_| !v.plan.timed) {
        m.push(format!("{p:.1} s per right answer"));
    }
    if let Some(b) = v.best.filter(|b| *b > 0) {
        m.push(format!("best round {b} of {round}"));
    }
    if !m.is_empty() {
        ui.label(RichText::new(m.join("  \u{b7}  ")).color(glass::DIM));
    }
    if v.right + 1 >= round && v.plan.level < 2 {
        ui.label(RichText::new(format!("You're ready for {}. Change the level in the drill settings.", LEVELS[v.plan.level as usize + 1])).color(GREEN));
    }
    ui.add_space(2.0);
    if glass::pill_button(ui, None, "Another round (Space)", true).clicked() {
        acts.push(UiAction::Drill(DrillAct::Space));
    }
}

/// The little staff on the Sight-reading card.
pub fn staff_icon(p: &egui::Painter, c: egui::Pos2, col: Color32) {
    for i in -2..=2 {
        p.line_segment([egui::pos2(c.x - 11.0, c.y + i as f32 * 4.0), egui::pos2(c.x + 11.0, c.y + i as f32 * 4.0)], Stroke::new(1.0, col));
    }
    p.circle_filled(egui::pos2(c.x - 1.0, c.y + 4.0), 3.2, col);
    p.rect_filled(Rect::from_min_max(egui::pos2(c.x + 1.0, c.y - 9.0), egui::pos2(c.x + 2.4, c.y + 4.0)), 0.0, col);
}
