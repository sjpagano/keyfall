//! The chord wheel (circle of fifths with the keys you hold) and the scale practice card and menu
//! page.

use crate::glass::{self, toggle, Icon};
use crate::settings::Settings;
use crate::theory;
use egui::{Color32, Pos2, RichText, Stroke, Ui};

/// What the trainer is doing, for the practice card.
pub struct TrainerView {
    pub mode: String,
    pub title: String,
    pub labels: Vec<String>,
    pub idx: usize,
    pub done: bool,
    pub last: Option<theory::Lap>,
    pub best: Option<f64>,
    pub laps: u32,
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
}

/// What the wheel and the practice card show.
#[derive(Default)]
pub struct TheoryView {
    /// keys down (and held by the pedal)
    pub sounding: Vec<u8>,
    pub trainer: Option<TrainerView>,
}

const SHARPS: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
const FLATS: [&str; 12] = ["C", "Db", "D", "Eb", "E", "F", "Gb", "G", "Ab", "A", "Bb", "B"];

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
    let acc: i32 = ch.map(|c| match c {
        '#' => 1,
        'x' => 2,
        'b' => -1,
        _ => 0,
    }).sum();
    Some((base + acc).rem_euclid(12) as u8)
}

impl crate::ui::SettingsPanel {
    /// The chord wheel and the practice card, over the scene.
    pub(crate) fn theory_overlay(&mut self, ctx: &egui::Context, s: &mut Settings, info: &crate::ui::UiInfo, panel: egui::Rect) {
        let scr = ctx.content_rect();
        let tv = info.theory.trainer.as_ref();
        // room for the practice card: between the wheel and the menu
        let (mut left, mut right) = (scr.left(), if self.open { panel.left() } else { scr.right() });
        if s.theory.wheel {
            let k = s.theory.wheel_size.clamp(0.6, 1.8);
            let w = 230.0 * k;
            let h = w + 50.0 * k;
            let mut top = info.free.0.max(scr.top()) + 18.0;
            let in_room = matches!(info.together.role, crate::net::Role::Hosting | crate::net::Role::Joined) && info.together.players.len() > 1;
            let on_right = right_side(s);
            if in_room && !on_right {
                top += 44.0;
            }
            if on_right && !self.open {
                top += 52.0; // under the menu button
            }
            let x = if on_right { (if self.open { panel.left() } else { scr.right() }) - 18.0 - w } else { scr.left() + 18.0 };
            let rect = egui::Rect::from_min_size(egui::pos2(x, top), egui::vec2(w, h));
            let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Background, egui::Id::unique("chord-wheel")));
            glass::paint_glass(&p, rect, 22.0);
            self.glass.push((rect, 22.0));
            wheel(&p, rect, k, s, info, tv);
            if right_side(s) {
                right = right.min(rect.left());
            } else {
                left = rect.right();
            }
        }
        if let Some(t) = tv {
            self.practice_card(ctx, s, info, t, (left, right));
        }
    }

    fn practice_card(&mut self, ctx: &egui::Context, s: &mut Settings, info: &crate::ui::UiInfo, t: &TrainerView, room: (f32, f32)) {
        let top = info.free.0.max(ctx.content_rect().top()) + 18.0;
        let names = pc_names(s, Some(t));
        let w = (room.1 - room.0 - 36.0 - 36.0).clamp(300.0, 500.0);
        let x = ((room.0 + room.1) / 2.0 - (w + 36.0) / 2.0).max(room.0 + 12.0);
        let shown = egui::Area::new(egui::Id::unique("practice-card"))
            .order(egui::Order::Middle)
            .fixed_pos(egui::pos2(x, top))
            .show(ctx, |ui| {
                glass::glass_frame(20).inner_margin(egui::Margin::symmetric(18, 14)).show(ui, |ui| {
                    ui.set_width(w);
                    ui.set_max_width(w);
                    ui.spacing_mut().item_spacing.y = 6.0;
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&t.title).font(glass::semibold(15.5)).color(glass::INK));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if glass::icon_button(ui, Icon::Close, 26.0, "Stop practicing").clicked() {
                                s.theory.mode = "off".into();
                            }
                            if ui.small_button("Settings").clicked() {
                                self.open = true;
                                self.set_tab("scales");
                            }
                        });
                    });
                    if t.mode == "improvise" {
                        improvise_body(ui, t, &names);
                    } else {
                        run_body(ui, t);
                    }
                })
            });
        self.glass.push((shown.response.rect, 20.0));
    }
}

fn note_chip(ui: &mut Ui, text: &str, fill: Color32, ink: Color32, stroke: Color32) {
    egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, stroke))
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(7, 3))
        .show(ui, |ui| {
            ui.add(egui::Label::new(RichText::new(text).font(glass::semibold(14.0)).color(ink)).wrap_mode(egui::TextWrapMode::Extend));
        });
}

/// Note chips in rows that fit the card (each item: text, fill, ink, outline).
fn chip_rows(ui: &mut Ui, chips: Vec<(String, Color32, Color32, Color32)>) {
    let w = ui.available_width();
    let mut rows: Vec<Vec<(String, Color32, Color32, Color32)>> = vec![vec![]];
    let mut x = 0.0;
    for c in chips {
        let cw = ui.fonts_mut(|f| f.layout_no_wrap(c.0.clone(), glass::semibold(14.0), Color32::WHITE).size().x) + 18.0;
        if x + cw > w && !rows.last().unwrap().is_empty() {
            rows.push(vec![]);
            x = 0.0;
        }
        x += cw;
        rows.last_mut().unwrap().push(c);
    }
    for r in rows {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (t, fill, ink, stroke) in r {
                note_chip(ui, &t, fill, ink, stroke);
            }
        });
    }
}

fn run_body(ui: &mut Ui, t: &TrainerView) {
    let n = t.labels.len();
    // a "chords of the key" run shows one chord at a time
    let (from, to) = if t.groups.is_empty() {
        (0, n)
    } else {
        let gi = if t.done { 0 } else { t.groups.iter().rposition(|g| g.0 <= t.idx).unwrap_or(0) };
        let end = t.groups.get(gi + 1).map_or(n, |g| g.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(&t.groups[gi].1).font(glass::semibold(20.0)).color(glass::ACCENT_LIGHT));
            ui.label(RichText::new(format!("chord {} of {}", gi + 1, t.groups.len())).color(glass::FAINT));
        });
        (t.groups[gi].0, end)
    };
    let chips = (from..to)
        .map(|i| {
            let cur = !t.done && i == t.idx;
            let past = !t.done && i < t.idx;
            let (fill, ink, stroke) = if cur {
                (glass::ACCENT, Color32::WHITE, glass::ACCENT_LIGHT)
            } else if past {
                (Color32::from_rgba_unmultiplied(120, 220, 160, 30), Color32::from_rgb(150, 225, 180), Color32::TRANSPARENT)
            } else {
                (glass::tint(10), glass::INK, glass::tint(14))
            };
            (ascii(&t.labels[i]), fill, ink, stroke)
        })
        .collect();
    chip_rows(ui, chips);
    let wrong = t.wrong.filter(|w| w.1 < 1.5);
    let line = if t.done {
        let l = t.last.unwrap_or(theory::Lap { secs: 0.0, mistakes: 0 });
        let mut m = format!("Done in {:.1} s with {} ", l.secs, l.mistakes);
        m += if l.mistakes == 1 { "mistake" } else { "mistakes" };
        if let Some(b) = t.best {
            m += &format!("  \u{b7}  best clean run {b:.1} s");
        }
        m += &format!(".  Play {} to go again.", ascii(&t.labels[0]));
        RichText::new(m).color(Color32::from_rgb(150, 225, 180))
    } else if t.idx == 0 {
        RichText::new(format!("Start on any {} (any octave). The glowing key shows what comes next.", ascii(&t.labels[0]))).color(glass::DIM)
    } else if let Some((p, _)) = wrong {
        RichText::new(format!("That was {}. Next is {}.", SHARPS[(p % 12) as usize], ascii(&t.labels[t.idx.min(n - 1)]))).color(Color32::from_rgb(255, 150, 150))
    } else {
        let mut m = format!("Note {} of {}", t.idx + 1, n);
        if t.mistakes > 0 {
            m += &format!("  \u{b7}  {} {}", t.mistakes, if t.mistakes == 1 { "mistake" } else { "mistakes" });
        }
        if t.laps > 0 {
            m += &format!("  \u{b7}  run {}", t.laps + 1);
        }
        RichText::new(m).color(glass::DIM)
    };
    ui.label(line);
}

fn improvise_body(ui: &mut Ui, t: &TrainerView, names: &[String; 12]) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
        let tones: Vec<u8> = t.chord_now.as_ref().map(|c| c.tones.iter().map(|x| (t.root + x) % 12).collect()).unwrap_or_default();
        for &pc in &t.pcs {
            let (fill, ink, stroke) = if tones.contains(&pc) {
                (glass::ACCENT, Color32::WHITE, glass::ACCENT_LIGHT)
            } else if pc == t.root {
                (glass::tint(22), glass::INK, glass::ACCENT_LIGHT)
            } else {
                (glass::tint(10), glass::INK, glass::tint(14))
            };
            note_chip(ui, &names[pc as usize], fill, ink, stroke);
        }
    });
    if let Some(c) = &t.chord_now {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Now").color(glass::FAINT));
            ui.label(RichText::new(format!("{}  {}", ascii(&c.roman), ascii(&c.name))).font(glass::semibold(20.0)).color(glass::ACCENT_LIGHT));
            if let Some(n) = &t.chord_next {
                ui.add_space(14.0);
                ui.label(RichText::new("next").color(glass::FAINT));
                ui.label(RichText::new(format!("{}  {}", ascii(&n.roman), ascii(&n.name))).font(glass::semibold(15.0)).color(glass::DIM));
            }
        });
    }
    let (good, all) = t.in_key;
    let wrong = t.wrong.filter(|w| w.1 < 1.0);
    let text = if let Some((p, _)) = wrong {
        RichText::new(format!("{} is outside the scale. Slide to a neighbor.", SHARPS[(p % 12) as usize])).color(Color32::from_rgb(255, 170, 150))
    } else if all > 0 {
        RichText::new(format!("{}% of your {} notes were in the scale. The brighter keys are in the chord playing now: land on them.", good * 100 / all, all)).color(glass::DIM)
    } else {
        RichText::new("Play anything using the lit keys. Brighter keys are in the chord playing now: they always sound good to land on.").color(glass::DIM)
    };
    ui.label(text);
}

fn right_side(s: &Settings) -> bool {
    s.theory.wheel_side == "right"
}

/// The circle of fifths: held keys light up and are joined into the chord's shape.
fn wheel(p: &egui::Painter, rect: egui::Rect, k: f32, s: &Settings, info: &crate::ui::UiInfo, tv: Option<&TrainerView>) {
    let held: Vec<u8> = info.theory.sounding.clone();
    let mut on = [false; 12];
    for &n in &held {
        on[(n % 12) as usize] = true;
    }
    let names = pc_names(s, tv);
    // the name on top
    let flats = s.labels.accidentals.eq_ignore_ascii_case("flats");
    let title = crate::chords::name(&held, flats).map(|n| ascii(&n));
    let ty = rect.top() + 30.0 * k;
    match title {
        Some(t) => {
            let font = egui::FontId::proportional(27.0 * k);
            let job = egui::text::LayoutJob::single_section(t, egui::TextFormat { font_id: font, color: glass::INK, italics: true, ..Default::default() });
            let g = p.layout_job(job);
            p.galley(egui::pos2(rect.center().x - g.size().x / 2.0, ty - g.size().y / 2.0), g, glass::INK);
        }
        None if !held.is_empty() => {
            let mut v: Vec<u8> = held.iter().map(|n| n % 12).collect();
            v.dedup();
            let t: Vec<&str> = v.iter().map(|&pc| names[pc as usize].as_str()).collect();
            p.text(egui::pos2(rect.center().x, ty), egui::Align2::CENTER_CENTER, t.join("  "), egui::FontId::proportional(19.0 * k), glass::DIM);
        }
        None => {
            let t = tv.map(|t| t.title.split(" \u{b7}").next().unwrap_or("").to_string()).unwrap_or_else(|| "Play a chord".into());
            p.text(egui::pos2(rect.center().x, ty), egui::Align2::CENTER_CENTER, ascii(&t), egui::FontId::proportional(15.0 * k), glass::FAINT);
        }
    }
    let c = egui::pos2(rect.center().x, rect.top() + 50.0 * k + (rect.width()) / 2.0);
    let rad = rect.width() * 0.37;
    let pos = |i: usize| -> Pos2 {
        let a = std::f32::consts::TAU * i as f32 / 12.0 - std::f32::consts::FRAC_PI_2;
        egui::pos2(c.x + a.cos() * rad, c.y + a.sin() * rad)
    };
    let small = 13.0 * k;
    let big = 17.0 * k;
    // the chord's shape: lit keys joined around the circle
    let lit: Vec<usize> = (0..12).filter(|&i| on[theory::FIFTHS[i] as usize]).collect();
    let line = Stroke::new(1.6 * k, Color32::from_white_alpha(190));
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
            for (r, a) in [(big * 1.9, 10u8), (big * 1.45, 22), (big * 1.15, 50)] {
                p.circle_filled(q, r, Color32::from_white_alpha(a));
            }
            p.circle_filled(q, big, Color32::from_rgb(250, 250, 255));
            p.text(q, egui::Align2::CENTER_CENTER, &names[pc as usize], glass::semibold(12.0 * k), Color32::from_rgb(40, 34, 80));
        } else {
            let in_scale = scale.contains(&pc);
            let fill = if in_scale { Color32::from_rgba_unmultiplied(139, 123, 255, 70) } else { Color32::from_white_alpha(14) };
            p.circle_filled(q, small, fill);
            if root == Some(pc) {
                p.circle_stroke(q, small + 2.5 * k, Stroke::new(1.5 * k, glass::ACCENT_LIGHT));
            } else {
                p.circle_stroke(q, small, Stroke::new(1.0, Color32::from_white_alpha(if in_scale { 40 } else { 22 })));
            }
            let ink = if in_scale || scale.is_empty() { Color32::from_rgb(196, 192, 230) } else { Color32::from_rgb(110, 106, 145) };
            p.text(q, egui::Align2::CENTER_CENTER, &names[pc as usize], egui::FontId::proportional(11.5 * k), ink);
        }
    }
}

/// Menu page: the chord wheel and the practice modes.
pub fn tab_scales(ui: &mut Ui, s: &mut Settings, acts: &mut Vec<crate::ui::UiAction>) {
    let th = &mut s.theory;
    crate::ui::section(ui, "Chord wheel");
    toggle(ui, &mut th.wheel, "Show the chord wheel");
    ui.label(RichText::new("The circle of fifths, with the keys you hold lit up and joined into the chord's shape, and the chord's name on top. Keys next to each other on the wheel sound close together.").color(glass::DIM));
    if th.wheel {
        crate::ui::slider(ui, "Size", &mut th.wheel_size, 0.6..=1.8);
        crate::ui::row(ui, "Corner", |ui| glass::segmented(ui, &mut th.wheel_side, &[("left", "Top left"), ("right", "Top right")]));
    }
    crate::ui::section(ui, "Practice");
    glass::segmented(ui, &mut th.mode, &[("off", "Off"), ("scale", "Scales"), ("arpeggio", "Arpeggios"), ("improvise", "Improvise")]);
    ui.label(RichText::new(match th.mode.as_str() {
        "scale" => "Play the scale one note at a time. The next key glows and mistakes are counted. Start on the key's note anywhere on the keyboard.",
        "arpeggio" => "Play a chord's notes one at a time, up the keyboard. \"Chords of the key\" walks through every chord in the key, which is the map for improvising.",
        "improvise" => "Every key in the scale glows, and soft chords play underneath. Make up melodies with the lit keys; the brightest ones are in the chord playing now.",
        _ => "Learn your keys and scales: pick Scales, Arpeggios or Improvise.",
    }).color(glass::DIM));
    if th.mode == "off" {
        return;
    }
    let minorish = matches!(th.scale.as_str(), "minor" | "harmonic" | "melodic" | "mpent" | "blues" | "dorian" | "phrygian" | "locrian");
    crate::ui::section(ui, "Key");
    for row in theory::FIFTHS.chunks(6) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for &pc in row {
                let name = ascii(&theory::root_name(pc, minorish));
                let label = if minorish { format!("{name}m") } else { name };
                if glass::chip(ui, &format!("{label:^4}"), th.key == pc).clicked() {
                    th.key = pc;
                }
            }
        });
    }
    ui.label(RichText::new("Laid out around the circle of fifths: each key has one more sharp (or one fewer flat) than the one before.").size(12.5).color(glass::FAINT));
    crate::ui::section(ui, "What to play");
    let scales: Vec<(&str, &str)> = theory::SCALES.iter().map(|x| (x.0, x.1)).collect();
    if th.mode == "arpeggio" {
        let arps: Vec<(&str, &str)> = theory::ARPS.iter().map(|x| (x.0, x.1)).collect();
        crate::ui::combo_str(ui, "arp", "Arpeggio", &mut th.arp, &arps);
        if th.arp.starts_with("key") {
            crate::ui::combo_str(ui, "arp-scale", "Key's scale", &mut th.scale, &scales[..4]);
        }
    } else {
        crate::ui::combo_str(ui, "scale", "Scale", &mut th.scale, &scales);
    }
    if th.mode != "improvise" {
        if !(th.mode == "arpeggio" && th.arp.starts_with("key")) {
            crate::ui::row(ui, "Octaves", |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for o in 1..=3u8 {
                    if glass::chip(ui, &format!(" {o} "), th.octaves == o).clicked() {
                        th.octaves = o;
                    }
                }
            });
        }
        toggle(ui, &mut th.updown, "Come back down after going up");
        toggle(ui, &mut th.hints, "Light up the next key");
    } else {
        toggle(ui, &mut th.hints, "Light up the scale's keys");
        toggle(ui, &mut th.backing, "Play backing chords");
        if th.backing {
            let progs: Vec<(&str, &str)> = theory::PROGRESSIONS.to_vec();
            crate::ui::combo_str(ui, "prog", "Chords", &mut th.progression, &progs);
            crate::ui::slider(ui, "Tempo (BPM)", &mut th.bpm, 50.0..=160.0);
        }
    }
    ui.add_space(8.0);
    if glass::pill_button(ui, None, "Start over", false).clicked() {
        acts.push(crate::ui::UiAction::PracticeRestart);
    }
    if th.mode == "improvise" {
        crate::ui::section(ui, "Tips");
        for tip in [
            "Start with the major or minor pentatonic: five notes that almost never clash.",
            "Repeat a short idea, then change one note of it. That's most of improvising.",
            "End phrases on a bright key (a note of the chord playing now) for a resolved sound.",
            "Dorian, Mixolydian and the other modes get their own two-chord vamp that shows off their color.",
        ] {
            ui.label(RichText::new(format!("\u{2022}  {tip}")).color(glass::DIM));
        }
    }
}
