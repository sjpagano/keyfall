//! On screen: "Know your keys", nonstop sight-reading, the daily session and the map of all 12 keys.

use crate::daily;
use crate::drills::{self, Mark};
use crate::drills_ui::{level_text, DrillAct, AMBER, LEVELS};
use crate::flow;
use crate::glass::{self, toggle, Icon};
use crate::page;
use crate::practice_ui::{ascii, card_icon, is_black, key_wheel, mini_keys, option_card, KeyLook, GOLD, GREEN, RED};
use crate::reflex::{self, Ask, Item};
use crate::settings::Settings;
use crate::theory;
use crate::ui::{SettingsPanel, UiAction};
use egui::{Color32, Rect, RichText, Sense, Stroke, Ui};

/// What you know so far, for the menu and the cards.
#[derive(Clone, Default)]
pub struct Known {
    /// how much of each key is known by heart, 0..1: major, minor
    pub solid: [[f32; 12]; 2],
    pub streak: u32,
    /// today's session is done
    pub today: bool,
}

pub struct ReflexView {
    pub item: Item,
    pub phase: reflex::Phase,
    pub results: Vec<reflex::Result>,
    pub shown: bool,
    /// the last wrong key: (pitch, seconds ago)
    pub wrong: Option<(u8, f32)>,
    pub lit: Option<u8>,
    pub found: Vec<u8>,
    pub answer_keys: Vec<u8>,
    pub endless: bool,
}

pub struct FlowView {
    pub phase: flow::Phase,
    pub lines: [flow::Line; 2],
    pub cur: usize,
    pub stale: bool,
    pub tally: flow::Tally,
    /// beats into the line being played (negative in the count-in)
    pub pos: f64,
    pub cover: [Option<f64>; 2],
    pub level: u8,
    pub bpm: f32,
    pub vanish: bool,
}

pub struct DailyView {
    /// `daily::STEPS.len()` when it's done
    pub step: usize,
    pub left: f64,
}

/// The dark glass every practice card sits on; returns its rectangle.
fn card(ctx: &egui::Context, id: &str, x: f32, top: f32, w: f32, add: impl FnOnce(&mut Ui)) -> Rect {
    egui::Area::new(egui::Id::unique(id))
        .order(egui::Order::Middle)
        .fixed_pos(egui::pos2(x, top))
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(Color32::from_rgba_unmultiplied(22, 18, 48, 200))
                .stroke(Stroke::new(1.0, Color32::from_white_alpha(28)))
                .corner_radius(22)
                .inner_margin(egui::Margin::symmetric(22, 16))
                .show(ui, |ui| {
                    ui.set_width(w);
                    ui.set_max_width(w);
                    ui.spacing_mut().item_spacing.y = 8.0;
                    add(ui)
                })
        })
        .response
        .rect
}

impl SettingsPanel {
    /// A card's title, with its settings and stop buttons.
    fn coach_header(&mut self, ui: &mut Ui, title: &str, sub: &str) {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(RichText::new(title).font(glass::semibold(21.0)).color(glass::INK));
                ui.label(RichText::new(sub).size(12.5).color(glass::FAINT));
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
    }

    /// The daily session's strip: which step, and the time left. Its last page when it's done.
    pub(crate) fn daily_card(&mut self, ctx: &egui::Context, v: &DailyView, known: &Known, minor: bool, room: (f32, f32), top: f32, acts: &mut Vec<UiAction>) -> f32 {
        let w = (room.1 - room.0 - 72.0).clamp(320.0, 520.0);
        let x = (room.0 + room.1) / 2.0 - (w + 44.0) / 2.0;
        let Some(step) = daily::STEPS.get(v.step) else {
            let r = card(ctx, "daily-card", x, top, w, |ui| {
                self.coach_header(ui, "Session done", "Daily session");
                let days = match known.streak {
                    _ if !known.today => "The last part was skipped, so today doesn't count yet.".to_string(),
                    0 | 1 => "Come back tomorrow to start a streak.".to_string(),
                    n => format!("{n} days in a row!"),
                };
                ui.label(RichText::new(days).font(glass::semibold(17.0)).color(GOLD));
                key_map(ui, &known.solid[minor as usize], minor, None);
            });
            self.glass.push((r, 22.0));
            return r.bottom();
        };
        let left = v.left.max(0.0).ceil() as u32;
        let r = card(ctx, "daily-card", x, top, w, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("Daily session  {} of {}", v.step + 1, daily::STEPS.len())).font(glass::semibold(15.0)).color(glass::ACCENT_LIGHT));
                ui.label(RichText::new(step.1).color(glass::DIM));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if glass::chip(ui, "Next step", false).clicked() {
                        acts.push(UiAction::Drill(DrillAct::NextStep));
                    }
                    ui.label(RichText::new(format!("{}:{:02}", left / 60, left % 60)).font(glass::semibold(15.0)).color(glass::INK));
                });
            });
        });
        self.glass.push((r, 22.0));
        r.bottom()
    }

    pub(crate) fn reflex_card(&mut self, ctx: &egui::Context, v: &ReflexView, known: &Known, room: (f32, f32), top: f32, acts: &mut Vec<UiAction>) -> f32 {
        let w = (room.1 - room.0 - 72.0).clamp(320.0, 560.0);
        let x = (room.0 + room.1) / 2.0 - (w + 44.0) / 2.0;
        let now = ctx.input(|i| i.time) as f32;
        let r = card(ctx, "reflex-card", x, top, w, |ui| {
            let n = v.results.len() + usize::from(v.phase == reflex::Phase::Asking && !v.shown);
            let sub = if v.endless { format!("Question {}", n.max(1)) } else { format!("{} of {}", n.clamp(1, reflex::ROUND), reflex::ROUND) };
            self.coach_header(ui, "Know your keys", &sub);
            result_dots(ui, v);
            if v.phase == reflex::Phase::Over {
                reflex_over(ui, v, known, acts);
                return;
            }
            let key = ascii(&drills::key_name(v.item.key, v.item.minor));
            let ask = match v.item.ask {
                Ask::Blacks => "Play all its black keys".to_string(),
                Ask::InOut(_) => "Is the lit key in it?".into(),
                Ask::Degree(d) => format!("Play the {}", drills::ordinal(d as i32 + 1)),
                Ask::Chord(d) => format!("Play the {} chord", ascii(&v.item.roman(d))),
            };
            // big: it's read from the piano
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(key).font(glass::semibold(46.0)).color(glass::INK));
                ui.label(RichText::new(ask).font(glass::semibold(24.0)).color(glass::ACCENT_LIGHT));
            });
            reflex_keys(ui, v, now);
            let done = matches!(v.phase, reflex::Phase::Done(_));
            let (text, col) = match v.results.last() {
                Some(r) if done && !v.shown => {
                    let a = ascii(&v.item.answer());
                    if r.fast() {
                        (format!("Yes!  {a}   {:.1} s", r.secs), GREEN)
                    } else {
                        (format!("Right, {a}, but it took {:.1} s. Aim for {:.1} s.", r.secs, r.target), AMBER)
                    }
                }
                _ if done => (ascii(&v.item.answer()), GREEN),
                _ if v.shown => {
                    let a = ascii(&v.item.answer());
                    let what = match v.item.ask {
                        Ask::InOut(_) if v.answer_keys.len() > 1 => "Press a key beside it to go on.",
                        Ask::InOut(_) => "Press it to go on.",
                        _ => "Play it to go on.",
                    };
                    (format!("{a}.  {what}"), RED)
                }
                _ => (
                    match v.item.ask {
                        Ask::InOut(_) => "If it is, press it. If not, press a key right beside it.",
                        Ask::Blacks => "One after the other or all together, anywhere on the piano.",
                        Ask::Chord(_) => "Hold it down, in any octave and any order.",
                        Ask::Degree(_) => "In any octave.",
                    }
                    .to_string(),
                    glass::DIM,
                ),
            };
            ui.label(RichText::new(text).font(glass::semibold(15.0)).color(col));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if !v.shown && !done && glass::pill_button(ui, None, "Show me (Space)", false).on_hover_text("Counts as missed, so it comes back soon.").clicked() {
                    acts.push(UiAction::Drill(DrillAct::Show));
                }
                if glass::pill_button(ui, None, if done { "Next (Enter)" } else { "Skip (Enter)" }, false).clicked() {
                    acts.push(UiAction::Drill(DrillAct::Skip));
                }
            });
        });
        self.glass.push((r, 22.0));
        r.bottom()
    }

    pub(crate) fn flow_card(&mut self, ctx: &egui::Context, s: &Settings, v: &FlowView, room: (f32, f32), top: f32, bottom: f32, acts: &mut Vec<UiAction>) -> f32 {
        // clear of the Menu button in the corner
        let w = (room.1 - room.0 - if self.open { 72.0 } else { 250.0 }).clamp(320.0, 1240.0);
        let x = (room.0 + room.1) / 2.0 - (w + 44.0) / 2.0;
        // as big as both lines fit between here and the keys
        let staves = drills::staves_of(&v.lines[0].hands);
        let height = |sp: f32| v.lines.iter().map(|l| page::card_height(&l.score, staves, w, sp)).sum::<f32>();
        let mut sp = if staves.len() == 1 { 13.0f32 } else { 11.0 };
        while sp > 5.0 && height(sp) > bottom - top - 200.0 {
            sp -= 0.5;
        }
        let r = card(ctx, "flow-card", x, top, w, |ui| {
            let sub = [LEVELS[v.level.min(2) as usize].to_string(), format!("{:.0} BPM", v.bpm)].join("  \u{b7}  ");
            self.coach_header(ui, "Nonstop reading", &sub);
            if v.phase == flow::Phase::Over {
                flow_over(ui, v, acts);
                return;
            }
            for (i, l) in v.lines.iter().enumerate() {
                let playing = i == v.cur;
                // the key by name while it's the one to look at or it's about to change
                let other = &v.lines[1 - i];
                let new = !playing && !v.stale && other.key != l.key;
                let col = if new { AMBER } else if playing { glass::ACCENT_LIGHT } else { glass::FAINT };
                let name = ascii(&drills::key_name(l.key, l.minor));
                ui.label(RichText::new(if new { format!("Next: {name}") } else { name }).font(glass::semibold(13.5)).color(col));
                flow_line(ui, s, v, i, staves, sp);
            }
            let (text, col) = match v.phase {
                flow::Phase::Ready => ("Look it over, then press Space or play the first note. You get one bar of clicks.".to_string(), glass::DIM),
                _ if v.pos < 0.0 && !v.stale && v.tally.lines == 0 => {
                    let k = flow::BEATS as i64 + v.pos.floor() as i64;
                    (if k < 0 { "Get ready...".into() } else { format!("{}", k + 1) }, glass::ACCENT_LIGHT)
                }
                _ if v.tally.notes == 0 => ("Keep going, even if you slip.".into(), glass::DIM),
                _ => (format!("Keep going, even if you slip.   {:.0}% right so far", v.tally.accuracy() * 100.0), glass::DIM),
            };
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                let b = if v.phase == flow::Phase::Ready { "Start (Space)" } else { "Stop (Space)" };
                if glass::pill_button(ui, None, b, v.phase == flow::Phase::Ready).clicked() {
                    acts.push(UiAction::Drill(DrillAct::Space));
                }
                ui.label(RichText::new(text).font(glass::semibold(15.0)).color(col));
            });
        });
        self.glass.push((r, 22.0));
        r.bottom()
    }

    /// Menu page: which drill, and its settings.
    pub(crate) fn tab_drills(&mut self, ui: &mut Ui, s: &mut Settings, known: &Known) {
        let w = ui.available_width();
        let cw = (w - 8.0) / 2.0;
        crate::ui::section(ui, "Drills");
        let mins = s.daily.minutes;
        let daily = if known.today {
            format!("Done for today. {}", if known.streak > 1 { format!("{} days in a row!", known.streak) } else { "See you tomorrow.".into() })
        } else {
            format!("{mins} minutes: your keys, a tune in new keys, then nonstop reading.")
        };
        let rows = [
            [("daily", "Daily session", daily.as_str()), ("keys", "Know your keys", "Which notes and chords are in each key, until you don't have to think.")],
            [("flow", "Nonstop reading", "New music that never stops, and vanishes as you play it."), ("shift", "Same tune, new key", "Read a tune, then play it in two other keys without the notes.")],
            [("read", "Sight-reading", "Notes, chords or a few bars at a time."), ("ear", "Ear training", "Hear something, then find it on your keys.")],
        ];
        for row in rows {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                for (id, name, sub) in row {
                    let on = self.drill == id;
                    if option_card(ui, cw, name, sub, on, card_icon(id)).clicked() {
                        self.drill = if on { String::new() } else { id.into() };
                        if !on {
                            // one kind of practice at a time
                            s.theory.mode = "off".into();
                        }
                    }
                }
            });
        }
        match self.drill.as_str() {
            "ear" => self.ear_read_page(ui, s, true),
            "read" => self.ear_read_page(ui, s, false),
            "keys" => reflex_page(ui, s, known),
            "flow" => flow_page(ui, s),
            "shift" => shift_page(ui, s),
            "daily" => {
                crate::ui::section(ui, "How long");
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for n in [10u32, 15, 25] {
                        if glass::chip(ui, &format!("{n} minutes"), s.daily.minutes == n).clicked() {
                            s.daily.minutes = n;
                        }
                    }
                });
                ui.label(RichText::new("Short and every day works better than long and now and then. Each part uses its own settings: pick a drill above to change them.").color(glass::DIM));
                crate::ui::section(ui, "Your 12 keys");
                key_map(ui, &known.solid[s.reflex.minor as usize], s.reflex.minor, None);
            }
            _ => {
                ui.label(RichText::new("Pick one to start. Click it again to stop.").color(glass::FAINT));
                crate::ui::section(ui, "Your 12 keys");
                key_map(ui, &known.solid[s.reflex.minor as usize], s.reflex.minor, None);
            }
        }
    }
}

/// How the questions went: green by heart, yellow right but slow, red missed.
fn result_dots(ui: &mut Ui, v: &ReflexView) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 12.0), Sense::hover());
    let skip = v.results.len().saturating_sub(reflex::ROUND);
    for i in 0..reflex::ROUND {
        let col = match v.results.get(skip + i) {
            Some(x) if x.fast() => GREEN,
            Some(x) if x.right => AMBER,
            Some(_) => RED,
            None => glass::tint(22),
        };
        ui.painter().circle_filled(egui::pos2(r.left() + 6.0 + i as f32 * 16.0, r.center().y), 4.5, col);
    }
}

/// The question on a little keyboard: the lit key, what's found, and the answer once it's known.
fn reflex_keys(ui: &mut Ui, v: &ReflexView, now: f32) {
    let done = matches!(v.phase, reflex::Phase::Done(_));
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 86.0), Sense::hover());
    let wrong = v.wrong.filter(|w| w.1 < 0.9).map(|w| w.0);
    let in_out = v.lit.is_some();
    // the scale shows after the answer, so each question also shows the whole key once
    let scale = v.item.scale_pcs();
    mini_keys(ui.painter(), rect, 60, 83, now, |k| {
        let mut l = KeyLook::default();
        let name = || Some(ascii(&v.item.spell(k % 12)));
        if Some(k) == wrong {
            l.fill = Some(RED);
            l.label = name();
        } else if v.shown && !done && v.answer_keys.contains(&k) {
            l.fill = Some(glass::ACCENT);
            l.label_ink = Some(Color32::WHITE);
            l.label = name();
            l.glow = true;
        } else if (done && !in_out && v.answer_keys.contains(&k)) || (!done && v.found.contains(&(k % 12)) && k < 72) {
            l.fill = Some(if is_black(k) { Color32::from_rgb(60, 160, 115) } else { Color32::from_rgb(170, 235, 200) });
            l.label = name();
        } else if v.lit == Some(k) {
            l.fill = Some(AMBER);
            l.label_ink = Some(Color32::from_rgb(40, 30, 10));
            if done || v.shown {
                l.label = name();
            }
        } else if done && scale.contains(&(k % 12)) {
            l.fill = Some(if is_black(k) { Color32::from_rgb(92, 78, 170) } else { Color32::from_rgb(208, 200, 255) });
            l.label = name();
        }
        l
    });
}

fn reflex_over(ui: &mut Ui, v: &ReflexView, known: &Known, acts: &mut Vec<UiAction>) {
    let n = v.results.len().max(1);
    let fast = v.results.iter().filter(|r| r.fast()).count();
    let right = v.results.iter().filter(|r| r.right).count();
    ui.horizontal(|ui| {
        let (sr, _) = ui.allocate_exact_size(egui::vec2(104.0, 34.0), Sense::hover());
        let stars = if fast == n { 3 } else if fast * 10 >= n * 7 { 2 } else { usize::from(fast * 10 >= n * 4) };
        for i in 0..3 {
            glass::star(ui.painter(), egui::pos2(sr.left() + 15.0 + i as f32 * 34.0, sr.center().y), 14.0, i < stars, GOLD);
        }
        ui.label(RichText::new(format!("{fast} of {n} without thinking")).font(glass::semibold(19.0)).color(glass::INK));
    });
    if right > 0 {
        let avg = v.results.iter().filter(|r| r.right).map(|r| r.secs).sum::<f32>() / right as f32;
        ui.label(RichText::new(format!("{right} right  \u{b7}  {avg:.1} s on average")).color(glass::DIM));
    }
    // what to work on: misses, then the slowest
    let mut weak: Vec<&reflex::Result> = v.results.iter().filter(|r| !r.fast()).collect();
    weak.sort_by(|a, b| a.right.cmp(&b.right).then(b.secs.total_cmp(&a.secs)));
    let mut names: Vec<String> = Vec::new();
    for r in weak {
        let t = ascii(&r.item.name());
        if !names.iter().any(|n| n.starts_with(&t)) && names.len() < 3 {
            names.push(if r.right { format!("{t} ({:.1} s)", r.secs) } else { t });
        }
    }
    if !names.is_empty() {
        ui.label(RichText::new(format!("Coming back soon: {}.", names.join(", "))).color(AMBER));
    }
    let minor = v.item.minor;
    key_map(ui, &known.solid[minor as usize], minor, None);
    if glass::pill_button(ui, None, "Another round (Space)", true).clicked() {
        acts.push(UiAction::Drill(DrillAct::Space));
    }
}

/// One line of the nonstop music.
fn flow_line(ui: &mut Ui, s: &Settings, v: &FlowView, i: usize, staves: &[u8], sp: f32) {
    let l = &v.lines[i];
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, page::card_height(&l.score, staves, w, sp)), Sense::hover());
    let playing = i == v.cur && v.phase == flow::Phase::Playing;
    let mark = |n: u32| -> Option<[f32; 3]> {
        match l.notes.get(n as usize)?.mark {
            Mark::Hit => Some([0.02, 0.36, 0.13]),
            Mark::Early | Mark::Late => Some([0.72, 0.30, 0.0]),
            Mark::Missed => Some([0.72, 0.05, 0.05]),
            Mark::Open => None,
        }
    };
    // with vanishing notes, the edge of what's hidden is the cursor
    let cursor = (playing && v.pos > -flow::BEATS && !(v.vanish && v.pos > 0.0)).then_some(v.pos);
    page::draw_card(ui.painter(), rect, s, &page::Card { score: &l.score, staves, cursor, mark: &mark, wrong: None, cover: v.cover[i] }, sp);
    if playing {
        ui.painter().rect_stroke(rect, 12.0, Stroke::new(2.5, glass::ACCENT), egui::StrokeKind::Outside);
    }
}

fn flow_over(ui: &mut Ui, v: &FlowView, acts: &mut Vec<UiAction>) {
    let t = &v.tally;
    if t.notes == 0 {
        ui.label(RichText::new("Stopped before any notes were played.").color(glass::DIM));
    } else {
        let a = t.accuracy();
        ui.horizontal(|ui| {
            let (sr, _) = ui.allocate_exact_size(egui::vec2(104.0, 34.0), Sense::hover());
            let stars = if a >= 0.95 { 3 } else if a >= 0.85 { 2 } else { usize::from(a >= 0.6) };
            for i in 0..3 {
                glass::star(ui.painter(), egui::pos2(sr.left() + 15.0 + i as f32 * 34.0, sr.center().y), 14.0, i < stars, GOLD);
            }
            ui.label(RichText::new(format!("{:.0}% right", a * 100.0)).font(glass::semibold(19.0)).color(glass::INK));
        });
        let mut m = vec![format!("{} of {} notes", t.hit, t.notes)];
        if t.lines > 0 {
            m.insert(0, format!("{} {}", t.lines, if t.lines == 1 { "line" } else { "lines" }));
        }
        if t.off > 0 {
            m.push(format!("{} a little early or late", t.off));
        }
        if t.wrong > 0 {
            m.push(format!("{} wrong {}", t.wrong, if t.wrong == 1 { "key" } else { "keys" }));
        }
        ui.label(RichText::new(m.join("  \u{b7}  ")).color(glass::DIM));
        ui.label(RichText::new(format!("Next time starts at {:.0} BPM, {}.", v.bpm, LEVELS[v.level.min(2) as usize].to_lowercase())).color(glass::DIM));
    }
    if glass::pill_button(ui, None, "New music (Space)", true).clicked() {
        acts.push(UiAction::Drill(DrillAct::Space));
    }
}

/// All 12 keys around the circle of fifths, each ringed by how much of it is known by heart.
/// Returns the key that was clicked.
pub fn key_map(ui: &mut Ui, solid: &[f32; 12], minor: bool, picked: Option<u8>) -> Option<u8> {
    let d = 248.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), d), Sense::hover());
    let c = egui::pos2(rect.left() + d / 2.0, rect.center().y);
    let rad = d / 2.0 - 24.0;
    let mut hit = None;
    for (i, &k) in theory::FIFTHS.iter().enumerate() {
        let a = std::f32::consts::TAU * i as f32 / 12.0 - std::f32::consts::FRAC_PI_2;
        let q = egui::pos2(c.x + a.cos() * rad, c.y + a.sin() * rad);
        let resp = ui.interact(Rect::from_center_size(q, egui::vec2(42.0, 42.0)), ui.scope_id().with(("map", k)), Sense::click());
        let part = solid[k as usize].clamp(0.0, 1.0);
        let resp = resp.on_hover_text(format!("{}: {:.0}% known by heart", ascii(&drills::key_name(k, minor)), part * 100.0));
        if resp.clicked() {
            hit = Some(k);
        }
        let p = ui.painter();
        let on = picked == Some(k);
        p.circle_filled(q, 16.0, if on { glass::ACCENT } else if resp.hovered() { glass::tint(30) } else { glass::tint(12) });
        p.circle_stroke(q, 20.0, Stroke::new(4.0, glass::tint(20)));
        if part > 0.0 {
            let n = (part * 40.0).ceil().max(1.0) as usize;
            let arc = (0..=n).map(|j| std::f32::consts::TAU * part * j as f32 / n as f32 - std::f32::consts::FRAC_PI_2).map(|a| egui::pos2(q.x + a.cos() * 20.0, q.y + a.sin() * 20.0)).collect();
            p.add(egui::Shape::line(arc, Stroke::new(4.0, if part >= 0.995 { GOLD } else { GREEN })));
        }
        let name = ascii(&theory::root_name(k, minor));
        p.text(q, egui::Align2::CENTER_CENTER, if minor { format!("{name}m") } else { name }, glass::semibold(12.5), if on { Color32::from_rgb(16, 12, 40) } else { glass::INK });
    }
    let p = ui.painter();
    let all = solid.iter().sum::<f32>() / 12.0;
    p.text(egui::pos2(c.x, c.y - 8.0), egui::Align2::CENTER_CENTER, format!("{:.0}%", all * 100.0), glass::semibold(26.0), glass::INK);
    p.text(egui::pos2(c.x, c.y + 15.0), egui::Align2::CENTER_CENTER, if minor { "of the minor keys" } else { "of the major keys" }, egui::FontId::proportional(12.0), glass::DIM);
    let tx = rect.left() + d + 16.0;
    let g = p.layout(
        "The ring fills with what you know by heart: right, and without stopping to think. Slow answers don't count yet, and a miss takes it back.".into(),
        egui::FontId::proportional(12.5),
        glass::DIM,
        (rect.right() - tx).max(80.0),
    );
    p.galley(egui::pos2(tx, rect.center().y - g.size().y / 2.0), g, glass::DIM);
    hit
}

fn major_minor(ui: &mut Ui, minor: &mut bool) {
    let mut m = if *minor { "minor" } else { "major" }.to_string();
    glass::segmented(ui, &mut m, &[("major", "Major"), ("minor", "Minor")]);
    *minor = m == "minor";
}

fn level_picker(ui: &mut Ui, level: &mut u8) {
    crate::ui::section(ui, "Level");
    let mut l = (*level).min(2).to_string();
    glass::segmented(ui, &mut l, &[("0", "Easy"), ("1", "Medium"), ("2", "Hard")]);
    *level = l.parse().unwrap_or(0);
    ui.label(RichText::new(level_text(false, "bar", *level)).color(glass::DIM));
}

fn reflex_page(ui: &mut Ui, s: &mut Settings, known: &Known) {
    let c = &mut s.reflex;
    crate::ui::section(ui, "What to ask");
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
        for (id, name) in [("mix", "A mix of everything"), ("in", "In the key or not"), ("black", "Black keys"), ("degree", "Notes by number"), ("chord", "Chords by number")] {
            if glass::chip(ui, name, c.what == id).clicked() {
                c.what = id.into();
            }
        }
    });
    ui.label(RichText::new("What you miss or have to think about comes back within the minute. What you know waits days, then weeks.").color(glass::DIM));
    crate::ui::section(ui, "Time to answer");
    glass::segmented(ui, &mut c.pace, &[("relaxed", "Relaxed"), ("normal", "Normal"), ("quick", "Quick")]);
    let t = |i: Ask| Item { key: 2, minor: false, ask: i }.target() * c.pace_factor();
    ui.label(RichText::new(format!("After a moment to read the question, a note counts as known within {:.1} s and a chord within {:.1} s.", t(Ask::Degree(1)), t(Ask::Chord(0)))).color(glass::DIM));
    crate::ui::section(ui, "Keys");
    major_minor(ui, &mut c.minor);
    ui.add_space(4.0);
    toggle(ui, &mut c.all_keys, "Every key, mixed up");
    if !c.all_keys {
        ui.label(RichText::new("Click the key to practice.").color(glass::DIM));
    }
    if let Some(k) = key_map(ui, &known.solid[c.minor as usize], c.minor, (!c.all_keys).then_some(c.key)) {
        c.key = k;
        c.all_keys = false;
    }
}

fn flow_page(ui: &mut Ui, s: &mut Settings) {
    let c = &mut s.flow;
    crate::ui::section(ui, "Hands");
    glass::segmented(ui, &mut c.hands, &[("left", "Left (bass)"), ("both", "Both"), ("right", "Right (treble)")]);
    crate::ui::section(ui, "Notes vanish");
    let mut v = if c.vanish < 0.0 { "-1" } else if c.vanish < 0.5 { "0" } else if c.vanish < 1.5 { "1" } else { "2" }.to_string();
    glass::segmented(ui, &mut v, &[("-1", "Never"), ("0", "As you play"), ("1", "1 beat early"), ("2", "2 beats early")]);
    c.vanish = v.parse().unwrap_or(0.0);
    ui.label(RichText::new("Keeps your eyes ahead of your hands. Start with \"As you play\" and go earlier as it gets easy.").color(glass::DIM));
    level_picker(ui, &mut c.level);
    crate::ui::section(ui, "Tempo");
    toggle(ui, &mut c.adapt, "Follow how well I play");
    crate::ui::slider(ui, if c.adapt { "Now (BPM)" } else { "Tempo (BPM)" }, &mut c.bpm, 40.0..=140.0);
    if c.adapt {
        ui.label(RichText::new("Clean lines go faster, then up a level. Rough ones slow down.").color(glass::DIM));
    }
    toggle(ui, &mut c.clicks, "Click on every beat");
    crate::ui::section(ui, "Key");
    major_minor(ui, &mut c.minor);
    ui.add_space(4.0);
    let mut k = match c.key_every {
        0 => "0",
        1 => "1",
        _ => "4",
    }
    .to_string();
    glass::segmented(ui, &mut k, &[("0", "One key"), ("4", "New key every 4 lines"), ("1", "Every line")]);
    c.key_every = k.parse().unwrap_or(4);
    if c.key_every == 0 {
        let label = ascii(&drills::key_name(c.key, c.minor));
        let sig = crate::drills_ui::signature(drills::fifths_of(c.key, c.minor));
        key_wheel(ui, &mut c.key, c.minor, &sig, &label);
    } else {
        ui.label(RichText::new("Keys you know less well come up more often.").color(glass::DIM));
    }
}

fn shift_page(ui: &mut Ui, s: &mut Settings) {
    let c = &mut s.drills;
    level_picker(ui, &mut c.read_level);
    crate::ui::section(ui, "Hand");
    let mut h = if c.hands == "left" { "left" } else { "right" }.to_string();
    glass::segmented(ui, &mut h, &[("left", "Left (bass)"), ("right", "Right (treble)")]);
    if h != if c.hands == "left" { "left" } else { "right" } {
        c.hands = h;
    }
    crate::ui::section(ui, "Keys");
    major_minor(ui, &mut c.minor);
    ui.label(RichText::new("Think in steps of the scale, not in note names: it starts on the same step in every key. Keys you know less well come up more often.").color(glass::DIM));
}
