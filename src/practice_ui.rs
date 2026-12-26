//! The chord wheel (circle of fifths with the keys you hold), the practice card over the scene and
//! the Scales and chords menu page.

use crate::glass::{self, toggle, Icon};
use crate::settings::Settings;
use crate::theory;
use egui::{Color32, Pos2, Rect, RichText, Sense, Stroke, Ui};

/// What the trainer is doing, for the practice card.
pub struct TrainerView {
    pub mode: String,
    pub title: String,
    pub labels: Vec<String>,
    pub idx: usize,
    pub done: bool,
    pub last: Option<theory::Lap>,
    pub best: Option<f64>,
    pub mistakes: u32,
    /// the last wrong key: (pitch, seconds ago)
    pub wrong: Option<(u8, f32)>,
    /// (first note, label) of each chord in a "chords of the key" run
    pub groups: Vec<(usize, String)>,
    pub root: u8,
    pub pcs: Vec<u8>,
    /// improvising: (notes in the scale, all notes)
    pub in_key: (u32, u32),
    pub chord_now: Option<theory::Chord>,
    pub chord_next: Option<theory::Chord>,
    /// every key of the run, in the octave it's being played
    pub notes: Vec<u8>,
    /// "guided", "falling", "memory" or "tour"
    pub style: String,
    /// circle tour: keys done clean
    pub tour_done: [bool; 12],
    pub key: u8,
    /// "2 sharps"
    pub signature: String,
}

/// What the wheel and the practice card show.
#[derive(Default)]
pub struct TheoryView {
    /// keys down (and held by the pedal)
    pub sounding: Vec<u8>,
    pub trainer: Option<TrainerView>,
    pub pedal: Option<crate::pedal_ui::PedalView>,
    pub half: Option<crate::half_ui::HalfView>,
}

const SHARPS: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
const FLATS: [&str; 12] = ["C", "Db", "D", "Eb", "E", "F", "Gb", "G", "Ab", "A", "Bb", "B"];
pub(crate) const GREEN: Color32 = Color32::from_rgb(120, 230, 170);
pub(crate) const GOLD: Color32 = Color32::from_rgb(255, 205, 110);
pub(crate) const RED: Color32 = Color32::from_rgb(255, 140, 140);

/// The UI fonts have no ♭ and ♯, so chord names use b and #.
pub fn ascii(s: &str) -> String {
    s.replace('\u{266d}', "b").replace('\u{266f}', "#")
}

fn pc_names(s: &Settings, tv: Option<&TrainerView>) -> [String; 12] {
    let mut flats = s.labels.accidentals.eq_ignore_ascii_case("flats");
    // the other notes follow the key: flats in flat keys, sharps in sharp keys
    if let Some(t) = tv {
        if t.labels.iter().any(|l| l.len() > 1 && l.ends_with('b')) {
            flats = true;
        } else if t.labels.iter().any(|l| l.contains('#')) {
            flats = false;
        }
    }
    let mut n: [String; 12] = std::array::from_fn(|i| if flats { FLATS[i] } else { SHARPS[i] }.to_string());
    // in a key, spell its notes the key's way
    if let Some(t) = tv {
        for l in &t.labels {
            if let Some(pc) = name_pc(l) {
                n[pc as usize] = l.clone();
            }
        }
    }
    n
}

/// "F#" -> 6, "Bb" -> 10, "Cb" -> 11, "Fx" -> 7
fn name_pc(l: &str) -> Option<u8> {
    let mut ch = l.chars();
    let base: i32 = match ch.next()? {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let acc: i32 = ch
        .map(|c| match c {
            '#' => 1,
            'x' => 2,
            'b' => -1,
            _ => 0,
        })
        .sum();
    Some((base + acc).rem_euclid(12) as u8)
}

pub(crate) fn is_black(p: u8) -> bool {
    matches!(p % 12, 1 | 3 | 6 | 8 | 10)
}

/// How one key of the mini keyboard looks.
#[derive(Clone, Default)]
pub(crate) struct KeyLook {
    pub fill: Option<Color32>,
    pub label: Option<String>,
    pub label_ink: Option<Color32>,
    pub glow: bool,
}

/// A little keyboard from `lo` to `hi` (whole octaves look best), each key styled by `look`.
pub(crate) fn mini_keys(p: &egui::Painter, rect: Rect, lo: u8, hi: u8, now: f32, look: impl Fn(u8) -> KeyLook) {
    let whites: Vec<u8> = (lo..=hi).filter(|&k| !is_black(k)).collect();
    if whites.is_empty() {
        return;
    }
    let ww = rect.width() / whites.len() as f32;
    let wx = |k: u8| -> f32 { rect.left() + whites.iter().position(|&w| w == k).unwrap_or(0) as f32 * ww };
    let pulse = 0.5 + 0.5 * (now * 5.0).sin();
    for &k in &whites {
        let r = Rect::from_min_size(egui::pos2(wx(k) + 1.0, rect.top()), egui::vec2(ww - 2.0, rect.height()));
        let l = look(k);
        if l.glow {
            p.rect_filled(r.expand(3.0 + 2.0 * pulse), 7.0, Color32::from_rgba_unmultiplied(139, 123, 255, (70.0 + 50.0 * pulse) as u8));
        }
        p.rect_filled(r, egui::CornerRadius { nw: 2, ne: 2, sw: 6, se: 6 }, l.fill.unwrap_or(Color32::from_rgb(232, 230, 245)));
        if let Some(t) = l.label {
            p.text(egui::pos2(r.center().x, r.bottom() - 11.0), egui::Align2::CENTER_CENTER, t, glass::semibold(11.5), l.label_ink.unwrap_or(Color32::from_rgb(40, 34, 80)));
        }
    }
    let bw = ww * 0.62;
    let bh = rect.height() * 0.6;
    for k in lo..=hi {
        if !is_black(k) || k == 0 {
            continue;
        }
        let x = wx(k - 1) + ww - bw / 2.0;
        let r = Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(bw, bh));
        let l = look(k);
        if l.glow {
            p.rect_filled(r.expand(3.0 + 2.0 * pulse), 6.0, Color32::from_rgba_unmultiplied(139, 123, 255, (90.0 + 60.0 * pulse) as u8));
        }
        p.rect_filled(r, egui::CornerRadius { nw: 1, ne: 1, sw: 4, se: 4 }, l.fill.unwrap_or(Color32::from_rgb(28, 24, 44)));
        if let Some(t) = l.label {
            p.text(egui::pos2(r.center().x, r.bottom() - 9.0), egui::Align2::CENTER_CENTER, t, glass::semibold(10.0), l.label_ink.unwrap_or(Color32::WHITE));
        }
    }
}

/// Stars for a finished run: 3 clean, 2 with a slip or two, 1 for getting through.
fn stars_for(l: &theory::Lap) -> usize {
    match l.mistakes {
        0 => 3,
        1..=2 => 2,
        _ => 1,
    }
}

impl crate::ui::SettingsPanel {
    /// The chord wheel and the practice card, over the scene.
    pub(crate) fn theory_overlay(&mut self, ctx: &egui::Context, s: &mut Settings, info: &crate::ui::UiInfo, panel: egui::Rect, acts: &mut Vec<crate::ui::UiAction>) {
        let scr = ctx.content_rect();
        let tv = info.theory.trainer.as_ref();
        // the part of the screen not under the menu or the keyboard
        let left = scr.left();
        let right = if self.open { panel.left() } else { scr.right() };
        let (mut top, mut bottom) = (info.free.0.max(scr.top()), info.free.1.min(scr.bottom()));
        if info.song.is_some() {
            bottom -= 84.0; // the song bar floats above the keys
        }
        if let Some(t) = tv {
            let r = self.practice_card(ctx, s, info, t, (left, right), top + 18.0);
            top = r.bottom();
        }
        if let Some(d) = &info.daily {
            top = self.daily_card(ctx, d, &info.known, s.reflex.minor, (left, right), top + 18.0, acts);
        }
        if let Some(d) = &info.reflex {
            top = self.reflex_card(ctx, d, &info.known, (left, right), top + 18.0, acts);
        }
        if let Some(d) = &info.flow {
            top = self.flow_card(ctx, s, d, (left, right), top + 18.0, bottom, acts);
        }
        if let Some(d) = &info.drill {
            top = self.drill_card(ctx, s, d, (left, right), top + 18.0, acts);
        }
        if let Some(v) = &info.theory.pedal {
            top = self.pedal_card(ctx, s, v, (left, right), top + 18.0).bottom();
        }
        if let Some(v) = &info.theory.half {
            top = self.half_card(ctx, s, v, (left, right), top + 18.0).bottom();
        }
        if s.theory.wheel {
            // the ring (300 across at size 1), its glowing notes and the chord's name above, fitted
            // into the free space and centered in it
            let avail = (bottom - top - 24.0).max(140.0);
            let k = s.theory.wheel_size.clamp(0.6, 1.8).min(avail / 410.0).max(0.35);
            let (ring, title_h) = (150.0 * k, 64.0 * k);
            let block = title_h + 2.0 * (ring + 23.0 * k);
            let cx = (left + right) / 2.0;
            let cy = top + 12.0 + (avail - block) / 2.0 + title_h + 23.0 * k + ring;
            let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Background, egui::Id::unique("chord-wheel")));
            wheel(&p, egui::pos2(cx, cy), ring, title_h, s, info, tv);
        }
    }

    /// The card at the top: what to play, a little keyboard with the scale's shape, progress.
    fn practice_card(&mut self, ctx: &egui::Context, s: &mut Settings, _info: &crate::ui::UiInfo, t: &TrainerView, room: (f32, f32), top: f32) -> Rect {
        let names = pc_names(s, Some(t));
        let w = (room.1 - room.0 - 72.0).clamp(320.0, 520.0);
        let x = (room.0 + room.1) / 2.0 - (w + 44.0) / 2.0;
        let now = ctx.input(|i| i.time) as f32;
        let shown = egui::Area::new(egui::Id::unique("practice-card")).order(egui::Order::Middle).fixed_pos(egui::pos2(x, top)).show(ctx, |ui| {
            egui::Frame::new()
                .fill(Color32::from_rgba_unmultiplied(22, 18, 48, 200))
                .stroke(Stroke::new(1.0, Color32::from_white_alpha(28)))
                .corner_radius(22)
                .inner_margin(egui::Margin::symmetric(22, 16))
                .show(ui, |ui| {
                    ui.set_width(w);
                    ui.set_max_width(w);
                    ui.spacing_mut().item_spacing.y = 8.0;
                    // header: the key big, what kind of run small
                    let mut parts = t.title.split(" \u{b7} ");
                    let mut head = parts.next().unwrap_or("").to_string();
                    let mut rest: Vec<&str> = parts.collect();
                    if t.mode == "improvise" {
                        head = head.trim_end_matches(" scale").to_string();
                        rest.clear();
                        if t.chord_now.is_some() {
                            rest.push("backing chords on");
                        }
                    }
                    let style_name = match (t.mode.as_str(), t.style.as_str()) {
                        ("improvise", _) => "Improvise",
                        (_, "falling") => "Falling notes",
                        (_, "memory") => "From memory",
                        (_, "tour") => "Circle tour",
                        _ => "Guided",
                    };
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.label(RichText::new(ascii(&head)).font(glass::semibold(21.0)).color(glass::INK));
                            let mut sub = vec![style_name.to_string()];
                            sub.extend(rest.iter().map(|x| x.to_string()));
                            sub.push(t.signature.clone());
                            ui.label(RichText::new(sub.join("  \u{b7}  ")).size(12.5).color(glass::FAINT));
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                            if glass::icon_button(ui, Icon::Close, 26.0, "Stop practicing").clicked() {
                                s.theory.mode = "off".into();
                            }
                            if glass::icon_button(ui, Icon::Gear, 26.0, "Practice settings").clicked() {
                                self.open = true;
                                self.set_tab("scales");
                            }
                        });
                    });
                    if t.mode == "improvise" {
                        improvise_body(ui, t, &names, now);
                    } else if t.style == "falling" {
                        falling_body(ui, s, t, now);
                    } else {
                        run_body(ui, t, &names, now);
                    }
                })
        });
        self.glass.push((shown.response.rect, 22.0));
        shown.response.rect
    }
}

/// The keyboard range that shows a run: whole octaves around it.
fn range_of(notes: &[u8]) -> (u8, u8) {
    let lo = notes.iter().copied().min().unwrap_or(60);
    let hi = notes.iter().copied().max().unwrap_or(72);
    let lo = lo - lo % 12;
    let hi = (hi + (11 - hi % 12)).max(lo + 11);
    (lo, hi.min(127))
}

fn run_body(ui: &mut Ui, t: &TrainerView, names: &[String; 12], now: f32) {
    let n = t.notes.len();
    let memory = t.style == "memory";
    let cur = if t.done { None } else { t.notes.get(t.idx).copied() };
    // the chord this part of a "chords of the key" run plays
    if !t.groups.is_empty() {
        let gi = if t.done { 0 } else { t.groups.iter().rposition(|g| g.0 <= t.idx).unwrap_or(0) };
        ui.horizontal(|ui| {
            ui.label(RichText::new(ascii(&t.groups[gi].1)).font(glass::semibold(18.0)).color(glass::ACCENT_LIGHT));
            ui.label(RichText::new(format!("chord {} of {}", gi + 1, t.groups.len())).size(12.5).color(glass::FAINT));
        });
    }
    // the little keyboard
    let (lo, hi) = range_of(&t.notes);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 74.0), Sense::hover());
    let done_keys: Vec<u8> = if t.done { vec![] } else { t.notes[..t.idx.min(n)].to_vec() };
    let wrong = t.wrong.filter(|w| w.1 < 0.6).map(|w| w.0);
    mini_keys(ui.painter(), rect, lo, hi, now, |k| {
        let in_scale = t.pcs.contains(&(k % 12));
        let in_run = t.notes.contains(&k);
        let mut l = KeyLook::default();
        if Some(k) == wrong {
            l.fill = Some(RED);
        } else if Some(k) == cur && !memory {
            l.fill = Some(glass::ACCENT);
            l.label_ink = Some(Color32::WHITE);
            l.glow = true;
        } else if done_keys.contains(&k) {
            l.fill = Some(if is_black(k) { Color32::from_rgb(60, 160, 115) } else { Color32::from_rgb(170, 235, 200) });
        } else if in_run && in_scale && !memory {
            l.fill = Some(if is_black(k) { Color32::from_rgb(92, 78, 170) } else { Color32::from_rgb(208, 200, 255) });
        }
        if !memory && in_run {
            l.label = Some(names[(k % 12) as usize].clone());
        } else if memory && done_keys.contains(&k) {
            l.label = Some(names[(k % 12) as usize].clone());
        }
        l
    });
    // progress
    let frac = if t.done { 1.0 } else { t.idx as f32 / n.max(1) as f32 };
    let (bar, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 5.0), Sense::hover());
    ui.painter().rect_filled(bar, 3.0, glass::tint(14));
    let fill = Rect::from_min_size(bar.min, egui::vec2(bar.width() * frac, bar.height()));
    ui.painter().rect_filled(fill, 3.0, if t.done { GREEN } else { glass::ACCENT });
    // what now
    ui.horizontal(|ui| {
        if t.done {
            let l = t.last.unwrap_or(theory::Lap { secs: 0.0, mistakes: 0 });
            let (sr, _) = ui.allocate_exact_size(egui::vec2(78.0, 22.0), Sense::hover());
            for i in 0..3 {
                glass::star(ui.painter(), egui::pos2(sr.left() + 11.0 + i as f32 * 26.0, sr.center().y), 10.0, i < stars_for(&l), GOLD);
            }
            let mut m = format!("{:.1} s", l.secs);
            m += &match l.mistakes {
                0 => ", clean!".to_string(),
                1 => ", 1 slip".to_string(),
                k => format!(", {k} slips"),
            };
            if let Some(b) = t.best {
                m += &format!("   best {b:.1} s");
            }
            ui.label(RichText::new(m).font(glass::semibold(14.0)).color(GREEN));
            let again = if t.style == "tour" && l.mistakes == 0 { "Next key coming up...".to_string() } else { format!("Play {} to go again", ascii(&t.labels[0])) };
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(RichText::new(again).size(12.5).color(glass::DIM)));
        } else if t.idx == 0 {
            let tip = if memory { "No hints this time. " } else { "" };
            ui.label(RichText::new(format!("{tip}Start on any {} on your keyboard.", ascii(&t.labels[0]))).color(glass::DIM));
        } else if let Some((p, _)) = t.wrong.filter(|w| w.1 < 1.5) {
            let next = if memory { "Try again".to_string() } else { format!("Next is {}", ascii(&t.labels[t.idx.min(n - 1)])) };
            ui.label(RichText::new(format!("That was {}. {next}.", SHARPS[(p % 12) as usize])).color(RED));
        } else {
            ui.label(RichText::new(format!("{} of {}", t.idx, n)).font(glass::semibold(14.0)).color(glass::INK));
            if t.mistakes > 0 {
                ui.label(RichText::new(format!("{} {}", t.mistakes, if t.mistakes == 1 { "slip" } else { "slips" })).color(RED));
            }
        }
    });
    if t.style == "tour" {
        tour_strip(ui, t);
    }
}

/// The twelve keys of the circle tour, done ones in gold.
fn tour_strip(ui: &mut Ui, t: &TrainerView) {
    let minor = t.labels.first().is_some_and(|_| t.title.contains("minor") || t.title.contains("dorian") || t.title.contains("phrygian") || t.title.contains("locrian") || t.title.contains("blues"));
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 30.0), Sense::hover());
    let p = ui.painter();
    let step = rect.width() / 12.0;
    for (i, &k) in theory::FIFTHS.iter().enumerate() {
        let c = egui::pos2(rect.left() + step * (i as f32 + 0.5), rect.center().y);
        let done = t.tour_done[k as usize];
        let here = k == t.key;
        if done {
            p.circle_filled(c, 12.0, GOLD);
        } else {
            p.circle_filled(c, 12.0, glass::tint(12));
        }
        if here {
            p.circle_stroke(c, 14.5, Stroke::new(1.5, glass::ACCENT_LIGHT));
        }
        let ink = if done { Color32::from_rgb(60, 40, 0) } else if here { glass::INK } else { glass::FAINT };
        p.text(c, egui::Align2::CENTER_CENTER, ascii(&theory::root_name(k, minor)), glass::semibold(10.5), ink);
    }
}

fn falling_body(ui: &mut Ui, s: &mut Settings, t: &TrainerView, now: f32) {
    let (lo, hi) = range_of(&t.notes);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 56.0), Sense::hover());
    let names = pc_names(s, Some(t));
    mini_keys(ui.painter(), rect, lo, hi, now, |k| {
        let mut l = KeyLook::default();
        if t.notes.contains(&k) {
            l.fill = Some(if is_black(k) { Color32::from_rgb(92, 78, 170) } else { Color32::from_rgb(208, 200, 255) });
            l.label = Some(names[(k % 12) as usize].clone());
        }
        l
    });
    ui.horizontal(|ui| {
        ui.label(RichText::new("Press Space to start.").font(glass::semibold(14.0)).color(glass::INK));
        ui.label(RichText::new(if s.theory.fall_wait { "The notes wait for you." } else { "Every note is scored on timing." }).color(glass::DIM));
    });
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.label(RichText::new("Tempo").color(glass::FAINT));
        for bpm in [60.0, 80.0, 100.0, 120.0, 140.0] {
            if glass::chip(ui, &format!("{bpm:.0}"), (s.theory.fall_bpm - bpm).abs() < 0.5).clicked() {
                s.theory.fall_bpm = bpm;
            }
        }
    });
}

fn improvise_body(ui: &mut Ui, t: &TrainerView, names: &[String; 12], now: f32) {
    let tones: Vec<u8> = t.chord_now.as_ref().map(|c| c.tones.iter().map(|x| (t.root + x) % 12).collect()).unwrap_or_default();
    // two octaves from the key's root
    let lo = 48 + t.root;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 70.0), Sense::hover());
    let wrong = t.wrong.filter(|w| w.1 < 0.6).map(|w| w.0 % 12);
    mini_keys(ui.painter(), rect, lo - lo % 12, lo - lo % 12 + 23, now, |k| {
        let pc = k % 12;
        let mut l = KeyLook::default();
        if Some(pc) == wrong {
            l.fill = Some(RED);
        } else if tones.contains(&pc) {
            l.fill = Some(glass::ACCENT);
            l.label_ink = Some(Color32::WHITE);
            l.label = Some(names[pc as usize].clone());
        } else if t.pcs.contains(&pc) {
            l.fill = Some(if is_black(k) { Color32::from_rgb(92, 78, 170) } else { Color32::from_rgb(208, 200, 255) });
            l.label = Some(names[pc as usize].clone());
        }
        l
    });
    if let Some(c) = &t.chord_now {
        ui.horizontal(|ui| {
            ui.label(RichText::new("NOW").size(11.0).color(glass::FAINT));
            ui.label(RichText::new(ascii(&c.name)).font(glass::semibold(22.0)).color(glass::ACCENT_LIGHT));
            ui.label(RichText::new(ascii(&c.roman)).size(13.0).color(glass::DIM));
            if let Some(n) = &t.chord_next {
                ui.add_space(16.0);
                ui.label(RichText::new("NEXT").size(11.0).color(glass::FAINT));
                ui.label(RichText::new(ascii(&n.name)).font(glass::semibold(16.0)).color(glass::DIM));
                ui.label(RichText::new(ascii(&n.roman)).size(12.0).color(glass::FAINT));
            }
            let (good, all) = t.in_key;
            if all > 0 {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(format!("{}% in key", good * 100 / all)).font(glass::semibold(14.0)).color(GREEN));
                });
            }
        });
    }
    let tip = if let Some((p, _)) = t.wrong.filter(|w| w.1 < 1.0) {
        RichText::new(format!("{} is outside the scale. Slide to a neighbor.", SHARPS[(p % 12) as usize])).color(RED)
    } else {
        RichText::new("Bright keys are in the chord playing now: land on them at the end of a phrase.").size(12.5).color(glass::DIM)
    };
    ui.label(tip);
}

/// The circle of fifths, floating: held keys light up and are joined into the chord's shape.
fn wheel(p: &egui::Painter, c: Pos2, rad: f32, title_h: f32, s: &Settings, info: &crate::ui::UiInfo, tv: Option<&TrainerView>) {
    let k = rad / 150.0;
    let held: Vec<u8> = info.theory.sounding.clone();
    let mut on = [false; 12];
    for &n in &held {
        on[(n % 12) as usize] = true;
    }
    let names = pc_names(s, tv);
    // the chord's name over the ring
    let flats = s.labels.accidentals.eq_ignore_ascii_case("flats");
    let ty = c.y - rad - 30.0 * k - title_h * 0.45;
    let shadow = |p: &egui::Painter, g: std::sync::Arc<egui::Galley>, at: Pos2| {
        for (dx, dy) in [(0.0, 2.0), (1.5, 1.5), (-1.5, 1.5)] {
            p.galley(at + egui::vec2(dx, dy), g.clone(), Color32::from_black_alpha(120));
        }
        p.galley(at, g, glass::INK);
    };
    if let Some(t) = crate::chords::name(&held, flats).map(|n| ascii(&n)) {
        let job = egui::text::LayoutJob::single_section(t, egui::TextFormat { font_id: egui::FontId::proportional(34.0 * k.max(0.7)), color: Color32::WHITE, italics: true, ..Default::default() });
        let g = p.layout_job(job);
        let at = egui::pos2(c.x - g.size().x / 2.0, ty - g.size().y / 2.0);
        let gl = g.clone();
        for (dx, dy) in [(0.0, 2.0), (1.5, 1.5), (-1.5, 1.5)] {
            p.galley_with_override_text_color(at + egui::vec2(dx, dy), gl.clone(), Color32::from_black_alpha(140));
        }
        p.galley(at, g, Color32::WHITE);
    } else if !held.is_empty() {
        let mut v: Vec<u8> = held.iter().map(|n| n % 12).collect();
        v.sort_by_key(|pc| held.iter().position(|h| h % 12 == *pc));
        v.dedup();
        let t: Vec<&str> = v.iter().map(|&pc| names[pc as usize].as_str()).collect();
        let g = p.layout_no_wrap(t.join("  "), egui::FontId::proportional(22.0 * k.max(0.7)), Color32::from_rgb(200, 198, 220));
        let at = egui::pos2(c.x - g.size().x / 2.0, ty - g.size().y / 2.0);
        shadow(p, g, at);
    }
    let pos = |i: usize| -> Pos2 {
        let a = std::f32::consts::TAU * i as f32 / 12.0 - std::f32::consts::FRAC_PI_2;
        egui::pos2(c.x + a.cos() * rad, c.y + a.sin() * rad)
    };
    let small = 17.0 * k;
    let big = 23.0 * k;
    // the chord's shape
    let lit: Vec<usize> = (0..12).filter(|&i| on[theory::FIFTHS[i] as usize]).collect();
    let line = Stroke::new(2.0 * k.max(0.6), Color32::from_white_alpha(210));
    if lit.len() == 2 {
        p.line_segment([pos(lit[0]), pos(lit[1])], line);
    } else if lit.len() > 2 {
        p.add(egui::Shape::closed_line(lit.iter().map(|&i| pos(i)).collect(), line));
    }
    let scale: Vec<u8> = tv.map(|t| t.pcs.clone()).unwrap_or_default();
    let root = tv.map(|t| t.root);
    for i in 0..12 {
        let pc = theory::FIFTHS[i];
        let q = pos(i);
        if on[pc as usize] {
            for (r, a) in [(big * 2.0, 8u8), (big * 1.55, 18), (big * 1.2, 40)] {
                p.circle_filled(q, r, Color32::from_white_alpha(a));
            }
            p.circle_filled(q, big, Color32::WHITE);
            p.text(q, egui::Align2::CENTER_CENTER, &names[pc as usize], glass::semibold(13.0 * k.max(0.7)), Color32::from_rgb(30, 28, 40));
        } else {
            let in_scale = scale.contains(&pc);
            let fill = if in_scale { Color32::from_rgba_unmultiplied(70, 58, 140, 225) } else { Color32::from_rgba_unmultiplied(42, 42, 48, 215) };
            p.circle_filled(q, small, fill);
            if root == Some(pc) {
                p.circle_stroke(q, small + 3.0 * k, Stroke::new(1.6 * k.max(0.7), glass::ACCENT_LIGHT));
            }
            let ink = if in_scale { Color32::from_rgb(220, 215, 255) } else { Color32::from_rgb(150, 150, 160) };
            p.text(q, egui::Align2::CENTER_CENTER, &names[pc as usize], egui::FontId::proportional(13.0 * k.max(0.7)), ink);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Menu page

/// A big selectable card: title and a line of explanation.
pub(crate) fn option_card(ui: &mut Ui, w: f32, title: &str, sub: &str, on: bool, draw_icon: impl FnOnce(&egui::Painter, Pos2, Color32)) -> egui::Response {
    let g = ui.painter().layout(sub.to_string(), egui::FontId::proportional(12.5), glass::DIM, w - 28.0);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 58.0 + g.size().y), Sense::click());
    let p = ui.painter();
    let fill = if on {
        Color32::from_rgba_unmultiplied(139, 123, 255, 60)
    } else if resp.hovered() {
        glass::tint(18)
    } else {
        glass::tint(9)
    };
    p.rect_filled(rect, 16.0, fill);
    p.rect_stroke(rect, 16.0, Stroke::new(if on { 1.5 } else { 1.0 }, if on { glass::ACCENT_LIGHT } else { glass::tint(16) }), egui::StrokeKind::Inside);
    let col = if on { glass::ACCENT_LIGHT } else { glass::DIM };
    draw_icon(p, egui::pos2(rect.left() + 26.0, rect.top() + 26.0), col);
    p.text(egui::pos2(rect.left() + 46.0, rect.top() + 26.0), egui::Align2::LEFT_CENTER, title, glass::semibold(15.0), glass::INK);
    p.galley(egui::pos2(rect.left() + 14.0, rect.top() + 46.0), g, glass::DIM);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Small line drawings for the cards.
pub(crate) fn card_icon(kind: &str) -> impl FnOnce(&egui::Painter, Pos2, Color32) + '_ {
    move |p: &egui::Painter, c: Pos2, col: Color32| {
        let st = Stroke::new(2.0, col);
        match kind {
            "scale" => {
                for i in 0..5 {
                    let x = c.x - 10.0 + i as f32 * 5.0;
                    let y = c.y + 7.0 - i as f32 * 3.5;
                    p.circle_filled(egui::pos2(x, y), 2.4, col);
                }
            }
            "arpeggio" => {
                p.add(egui::Shape::line(vec![egui::pos2(c.x - 10.0, c.y + 7.0), egui::pos2(c.x - 3.0, c.y - 1.0), egui::pos2(c.x + 3.0, c.y + 3.0), egui::pos2(c.x + 10.0, c.y - 7.0)], st));
            }
            "improvise" => {
                let pts: Vec<Pos2> = (0..=16).map(|i| egui::pos2(c.x - 11.0 + i as f32 * 1.4, c.y + (i as f32 * 0.8).sin() * 6.0)).collect();
                p.add(egui::Shape::line(pts, st));
            }
            "pedal" => {
                // down, a short lift, down again
                let y = c.y + 5.0;
                p.add(egui::Shape::line([(-11.0, 0.0), (-4.0, 0.0), (0.0, -10.0), (4.0, 0.0), (11.0, 0.0)].iter().map(|&(dx, dy)| egui::pos2(c.x + dx, y + dy)).collect(), st));
            }
            "guided" => {
                p.circle_stroke(c, 8.0, st);
                p.circle_filled(c, 3.5, col);
            }
            "falling" => {
                for (dx, h) in [(-7.0, 12.0), (0.0, 7.0), (7.0, 15.0)] {
                    p.rect_filled(Rect::from_center_size(egui::pos2(c.x + dx, c.y), egui::vec2(4.0, h)), 2.0, col);
                }
            }
            "memory" => {
                p.add(egui::Shape::line(vec![egui::pos2(c.x - 10.0, c.y), egui::pos2(c.x, c.y - 6.0), egui::pos2(c.x + 10.0, c.y), egui::pos2(c.x, c.y + 6.0), egui::pos2(c.x - 10.0, c.y)], st));
                p.line_segment([egui::pos2(c.x - 9.0, c.y + 8.0), egui::pos2(c.x + 9.0, c.y - 8.0)], st);
            }
            "keys" => {
                // three white keys and two black ones
                for i in 0..3 {
                    p.rect_stroke(Rect::from_min_size(egui::pos2(c.x - 10.5 + i as f32 * 7.0, c.y - 9.0), egui::vec2(7.0, 18.0)), 1.5, Stroke::new(1.4, col), egui::StrokeKind::Middle);
                }
                for dx in [-3.5, 3.5] {
                    p.rect_filled(Rect::from_min_size(egui::pos2(c.x + dx - 2.2, c.y - 9.0), egui::vec2(4.4, 10.0)), 1.0, col);
                }
            }
            "flow" => {
                // notes running off a line
                p.line_segment([egui::pos2(c.x - 11.0, c.y + 6.0), egui::pos2(c.x + 7.0, c.y + 6.0)], st);
                p.add(egui::Shape::line(vec![egui::pos2(c.x + 5.0, c.y + 1.5), egui::pos2(c.x + 10.0, c.y + 6.0), egui::pos2(c.x + 5.0, c.y + 10.5)], st));
                for (dx, a) in [(-8.0, 0.35), (-1.0, 0.7), (6.0, 1.0)] {
                    p.circle_filled(egui::pos2(c.x + dx, c.y - 4.0), 3.0, col.gamma_multiply(a));
                }
            }
            "shift" => {
                // the same shape, higher
                for (dy, a) in [(6.0, 0.45), (-5.0, 1.0)] {
                    p.add(egui::Shape::line([(-10.0, 3.0), (-3.0, -2.0), (4.0, 1.0), (10.0, -4.0)].iter().map(|&(x, y)| egui::pos2(c.x + x, c.y + y + dy)).collect(), Stroke::new(2.0, col.gamma_multiply(a))));
                }
            }
            "daily" => {
                p.circle_stroke(c, 9.0, st);
                p.add(egui::Shape::line(vec![egui::pos2(c.x, c.y - 5.5), c, egui::pos2(c.x + 4.5, c.y + 2.0)], st));
            }
            "read" | "bar" => crate::drills_ui::staff_icon(p, c, col),
            "ear" => {
                // sound waves from a point
                p.circle_filled(egui::pos2(c.x - 8.0, c.y), 3.0, col);
                for r in [7.0f32, 12.0, 17.0] {
                    let arc = (-6..=6).map(|i| i as f32 * 0.13).map(|a| egui::pos2(c.x - 8.0 + a.cos() * r, c.y + a.sin() * r)).collect();
                    p.add(egui::Shape::line(arc, st));
                }
            }
            "note" => {
                p.circle_filled(egui::pos2(c.x - 3.0, c.y + 6.0), 4.5, col);
                p.line_segment([egui::pos2(c.x + 0.7, c.y + 6.0), egui::pos2(c.x + 0.7, c.y - 10.0)], st);
            }
            "interval" => {
                p.circle_filled(egui::pos2(c.x - 7.0, c.y + 6.0), 3.6, col);
                p.circle_filled(egui::pos2(c.x + 7.0, c.y - 6.0), 3.6, col);
                p.line_segment([egui::pos2(c.x - 4.0, c.y + 3.4), egui::pos2(c.x + 4.0, c.y - 3.4)], Stroke::new(1.2, col));
            }
            "chord" => {
                for dy in [-7.0, 0.0, 7.0] {
                    p.circle_filled(egui::pos2(c.x, c.y + dy), 3.6, col);
                }
            }
            "melody" => {
                for (dx, dy) in [(-9.0, 5.0), (-3.0, -1.0), (3.0, 3.0), (9.0, -6.0)] {
                    p.circle_filled(egui::pos2(c.x + dx, c.y + dy), 2.8, col);
                }
            }
            _ => {
                p.circle_stroke(c, 9.0, st);
                for i in 0..12 {
                    let a = std::f32::consts::TAU * i as f32 / 12.0;
                    p.circle_filled(egui::pos2(c.x + a.cos() * 9.0, c.y + a.sin() * 9.0), 1.6, col);
                }
            }
        }
    }
}

/// Grouped chips: (group title, [(id, name)]).
fn chip_groups(ui: &mut Ui, v: &mut String, groups: &[(&str, &[(&str, &str)])]) {
    for (title, opts) in groups {
        ui.label(RichText::new(*title).size(12.0).color(glass::FAINT));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
            for (id, name) in *opts {
                if glass::chip(ui, name, v == id).clicked() {
                    *v = id.to_string();
                }
            }
        });
        ui.add_space(4.0);
    }
}

/// The key picker: the circle of fifths, click a key.
pub(crate) fn key_wheel(ui: &mut Ui, key: &mut u8, minor: bool, sig: &str, label: &str) {
    let d = 232.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), d), Sense::hover());
    let c = egui::pos2(rect.left() + d / 2.0, rect.center().y);
    let rad = d / 2.0 - 22.0;
    for (i, &k) in theory::FIFTHS.iter().enumerate() {
        let a = std::f32::consts::TAU * i as f32 / 12.0 - std::f32::consts::FRAC_PI_2;
        let q = egui::pos2(c.x + a.cos() * rad, c.y + a.sin() * rad);
        let r = Rect::from_center_size(q, egui::vec2(38.0, 38.0));
        let resp = ui.interact(r, ui.scope_id().with(("key", k)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        if resp.clicked() {
            *key = k;
        }
        let on = *key == k;
        let p = ui.painter();
        if on {
            p.circle_filled(q, 24.0, Color32::from_rgba_unmultiplied(139, 123, 255, 60));
        }
        p.circle_filled(q, 18.0, if on { glass::ACCENT } else if resp.hovered() { glass::tint(30) } else { glass::tint(14) });
        let name = ascii(&theory::root_name(k, minor));
        let name = if minor { format!("{name}m") } else { name };
        p.text(q, egui::Align2::CENTER_CENTER, name, glass::semibold(12.5), if on { Color32::from_rgb(16, 12, 40) } else { glass::INK });
    }
    let p = ui.painter();
    p.text(egui::pos2(c.x, c.y - 10.0), egui::Align2::CENTER_CENTER, label, glass::semibold(17.0), glass::INK);
    p.text(egui::pos2(c.x, c.y + 13.0), egui::Align2::CENTER_CENTER, sig, egui::FontId::proportional(12.0), glass::DIM);
    // what the wheel means, beside it
    let tx = rect.left() + d + 16.0;
    let g = p.layout(
        "Keys next to each other share all but one note. Going clockwise adds a sharp, counter-clockwise adds a flat. Learn them in this order and each new key is only one note away.".into(),
        egui::FontId::proportional(12.5),
        glass::DIM,
        (rect.right() - tx).max(80.0),
    );
    p.galley(egui::pos2(tx, rect.center().y - g.size().y / 2.0), g, glass::DIM);
}

/// Menu page: the practice modes and the chord wheel.
pub fn tab_scales(ui: &mut Ui, s: &mut Settings, info: &crate::ui::UiInfo, cal: &mut Option<crate::half::Calibration>, acts: &mut Vec<crate::ui::UiAction>) {
    let th = &mut s.theory;
    let w = ui.available_width();
    crate::ui::section(ui, "Practice");
    let cw = (w - 16.0) / 3.0;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        for (id, title, sub) in [
            ("scale", "Scales", "One note at a time, up and down the keyboard."),
            ("arpeggio", "Arpeggios", "Chord notes one by one, or every chord in the key."),
            ("improvise", "Improvise", "Make up melodies over soft backing chords."),
        ] {
            let on = th.mode == id;
            if option_card(ui, cw, title, sub, on, card_icon(id)).clicked() {
                th.mode = if on { "off".into() } else { id.into() };
            }
        }
    });
    let on = th.mode == "pedal";
    if option_card(ui, w, "Pedaling", "Learn to change the pedal with each chord, so old notes clear instead of blurring together, and to pedal halfway.", on, card_icon("pedal")).clicked() {
        th.mode = if on { "off".into() } else { "pedal".into() };
    }
    let th = &mut s.theory;
    if th.mode == "pedal" {
        crate::pedal_ui::settings(ui, s, info, cal, acts);
    } else if th.mode == "off" {
        ui.label(RichText::new("Pick one to start. Click it again to stop.").color(glass::FAINT));
    } else {
        // the key
        let minorish = matches!(th.scale.as_str(), "minor" | "harmonic" | "melodic" | "mpent" | "blues" | "dorian" | "phrygian" | "locrian");
        crate::ui::section(ui, "Key");
        let label = {
            let n = ascii(&theory::root_name(th.key, minorish));
            if th.mode == "arpeggio" && !th.arp.starts_with("key") {
                n
            } else {
                format!("{n} {}", theory::scale_name(&th.scale).to_lowercase().replace("natural ", ""))
            }
        };
        let sig = info.theory.trainer.as_ref().map(|t| t.signature.clone()).unwrap_or_default();
        key_wheel(ui, &mut th.key, minorish, &sig, &label);

        // what to play
        crate::ui::section(ui, if th.mode == "arpeggio" { "Arpeggio" } else { "Scale" });
        if th.mode == "arpeggio" {
            chip_groups(
                ui,
                &mut th.arp,
                &[
                    ("Through the key", &[("key", "Chords of the key"), ("key7", "Seventh chords of the key")]),
                    ("Triads", &[("maj", "Major"), ("min", "Minor"), ("dim", "Diminished"), ("aug", "Augmented"), ("sus4", "Sus 4")]),
                    ("Sevenths", &[("dom7", "Dominant 7"), ("maj7", "Major 7"), ("min7", "Minor 7"), ("m7b5", "Half diminished"), ("dim7", "Diminished 7")]),
                ],
            );
            if th.arp.starts_with("key") {
                chip_groups(ui, &mut th.scale, &[("In this scale", &[("major", "Major"), ("minor", "Natural minor"), ("harmonic", "Harmonic minor"), ("melodic", "Melodic minor")])]);
            }
        } else {
            chip_groups(
                ui,
                &mut th.scale,
                &[
                    ("Major and minor", &[("major", "Major"), ("minor", "Natural minor"), ("harmonic", "Harmonic minor"), ("melodic", "Melodic minor")]),
                    ("Pentatonic and blues", &[("pent", "Major pentatonic"), ("mpent", "Minor pentatonic"), ("blues", "Blues")]),
                    ("Modes", &[("dorian", "Dorian"), ("mixolydian", "Mixolydian"), ("lydian", "Lydian"), ("phrygian", "Phrygian"), ("locrian", "Locrian")]),
                ],
            );
        }

        if th.mode == "improvise" {
            crate::ui::section(ui, "Backing");
            toggle(ui, &mut th.backing, "Play backing chords");
            if th.backing {
                let progs: Vec<(&str, &str)> = theory::PROGRESSIONS.to_vec();
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                    for (id, name) in progs {
                        if glass::chip(ui, name, th.progression == id).clicked() {
                            th.progression = id.into();
                        }
                    }
                });
                crate::ui::slider(ui, "Tempo (BPM)", &mut th.bpm, 50.0..=160.0);
            }
            toggle(ui, &mut th.hints, "Light up the scale's keys");
        } else {
            crate::ui::section(ui, "How to learn it");
            let cw2 = (w - 8.0) / 2.0;
            for row in [
                [("guided", "Guided", "The next key glows and the card shows every note."), ("falling", "Falling notes", "Plays like a song. Wait for me, or get scored Perfect / Good.")],
                [("memory", "From memory", "No glowing keys, no note names. Earn three stars."), ("tour", "Circle tour", "A clean run moves you on to the next key around the circle.")],
            ] {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    for (id, title, sub) in row {
                        if option_card(ui, cw2, title, sub, th.style == id, card_icon(id)).clicked() {
                            th.style = id.into();
                        }
                    }
                });
            }
            if th.style == "falling" {
                let mut v = if th.fall_wait { "wait" } else { "play" }.to_string();
                crate::ui::row(ui, "Notes", |ui| glass::segmented(ui, &mut v, &[("wait", "Wait for me"), ("play", "Keep going")]));
                th.fall_wait = v == "wait";
                crate::ui::slider(ui, "Tempo (BPM)", &mut th.fall_bpm, 40.0..=200.0);
            }
            crate::ui::section(ui, "Run");
            if !(th.mode == "arpeggio" && th.arp.starts_with("key")) {
                crate::ui::row(ui, "Octaves", |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for o in 1..=3u8 {
                        if glass::chip(ui, &format!("  {o}  "), th.octaves == o).clicked() {
                            th.octaves = o;
                        }
                    }
                });
            }
            toggle(ui, &mut th.updown, "Come back down after going up");
            ui.add_space(6.0);
            if glass::pill_button(ui, None, "Start over", false).clicked() {
                acts.push(crate::ui::UiAction::PracticeRestart);
            }
        }
    }

    crate::ui::section(ui, "Chord wheel");
    toggle(ui, &mut s.theory.wheel, "Show the chord wheel");
    ui.label(RichText::new("Floats in the middle of the screen: the keys you hold light up on the circle of fifths, joined into the chord's shape, with the chord's name on top.").color(glass::DIM));
    if s.theory.wheel {
        crate::ui::slider(ui, "Size", &mut s.theory.wheel_size, 0.6..=1.8);
    }
}

