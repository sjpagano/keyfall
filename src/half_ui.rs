//! Half pedaling on screen: setting up a continuous pedal, the drill card, and the drills' part of
//! the Pedaling settings.

use crate::glass::{self, toggle, Icon};
use crate::half::{self, Calibration, Coach, Cue, Grade, Step};
use crate::practice_ui::{ascii, card_icon, option_card, GOLD, GREEN, RED};
use crate::settings::Settings;
use crate::theory;
use crate::ui::{UiAction, UiInfo};
use egui::{Color32, Pos2, Rect, RichText, Sense, Stroke, Ui};

const AMBER: Color32 = Color32::from_rgb(255, 190, 110);
const BAND: Color32 = Color32::from_rgba_premultiplied(22, 41, 31, 46);

/// The pedal's depth over time as a gold area: `list` is (time, 0..127), `x` places a time.
pub fn depth_area(p: &egui::Painter, list: &[(f64, u8)], now: f64, x: impl Fn(f64) -> f32, top: f32, bot: f32) {
    let y = |d: u8| top + (bot - top) * d as f32 / 127.0;
    let mut mesh = egui::Mesh::default();
    let mut line: Vec<Pos2> = Vec::new();
    for (i, &(t, d)) in list.iter().enumerate() {
        let to = list.get(i + 1).map_or(now, |n| n.0);
        for t in [t, to] {
            let c = egui::pos2(x(t), y(d));
            let n = mesh.vertices.len() as u32;
            mesh.colored_vertex(egui::pos2(c.x, top), GOLD.gamma_multiply(0.5));
            mesh.colored_vertex(c, GOLD.gamma_multiply(0.85));
            if n >= 2 {
                mesh.add_triangle(n - 2, n - 1, n);
                mesh.add_triangle(n - 1, n, n + 1);
            }
            line.push(c);
        }
    }
    p.add(egui::Shape::mesh(mesh));
    p.add(egui::Shape::line(line, Stroke::new(2.0, GOLD)));
}

/// How far down the pedal is now, with the half pedal stretch marked.
fn meter(ui: &mut Ui, depth: Option<f32>) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 40.0), Sense::hover());
    let bar = Rect::from_min_max(r.min, egui::pos2(r.right(), r.top() + 18.0));
    let p = ui.painter();
    let at = |f: f32| bar.left() + bar.width() * f;
    p.rect_filled(bar, 9.0, glass::tint(14));
    let (a, b) = (half::LIFT as f32 / 127.0, half::CLEAR as f32 / 127.0);
    p.rect_filled(Rect::from_min_max(egui::pos2(at(a), bar.top()), egui::pos2(at(b), bar.bottom())), 0.0, BAND);
    if let Some(d) = depth.filter(|d| *d > 0.0) {
        let w = (bar.width() * d).max(6.0);
        p.rect_filled(Rect::from_min_size(bar.min, egui::vec2(w, bar.height())), 9.0, GOLD);
    }
    p.line_segment([egui::pos2(at(0.5), bar.top() - 2.0), egui::pos2(at(0.5), bar.bottom() + 2.0)], Stroke::new(1.5, glass::INK));
    for (f, al, text) in [(0.0, egui::Align2::LEFT_TOP, "Up"), (0.5, egui::Align2::CENTER_TOP, "Half"), (1.0, egui::Align2::RIGHT_TOP, "Down")] {
        p.text(egui::pos2(at(f), bar.bottom() + 5.0), al, text, egui::FontId::proportional(12.0), glass::DIM);
    }
}

/// Turning the continuous pedal on and fitting it to the player's own.
pub fn setup(ui: &mut Ui, s: &mut Settings, cal: &mut Option<Calibration>) {
    let was = s.audio.half_pedal;
    toggle(ui, &mut s.audio.half_pedal, "Continuous pedal (half pedaling)");
    if !s.audio.half_pedal {
        *cal = None;
        ui.weak("For pedals that sense how far down they are. Half down, held notes fade instead of ringing on.");
        return;
    }
    if !was && !s.midi.pedal_calibrated {
        *cal = Some(Calibration::new());
    }
    let mut stop = false;
    if let Some(c) = cal.as_mut() {
        c.update(ui.input(|i| i.time));
        ui.add_space(4.0);
        let (n, text) = match c.step {
            Step::Press => (1, "Press your pedal all the way down and hold it"),
            Step::LetGo => (2, "Now let it all the way up"),
            Step::Done(..) | Step::OnOff => (0, ""),
        };
        match c.step {
            Step::Done(up, down) => {
                s.midi.pedal_up = up;
                s.midi.pedal_down = down;
                s.midi.pedal_calibrated = true;
                stop = true;
            }
            Step::OnOff => {
                ui.label(RichText::new("This pedal only sent on and off").font(glass::semibold(17.0)).color(AMBER));
                ui.label(
                    RichText::new("Try again, pressing slowly. If it says this again, look for a half pedal or pedal type setting on your piano. Some pedals are only a switch.")
                        .color(glass::DIM),
                );
            }
            _ => {
                ui.label(RichText::new(text).font(glass::semibold(19.0)).color(GOLD));
                ui.label(RichText::new(format!("Step {n} of 2. It moves on by itself once the pedal is still.")).color(glass::DIM));
            }
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if c.step == Step::OnOff && glass::pill_button(ui, None, "Try again", true).clicked() {
                *c = Calibration::new();
            }
            stop |= glass::pill_button(ui, None, "Cancel", false).clicked();
        });
        if stop {
            *cal = None;
        }
        return;
    }
    ui.add_space(4.0);
    let m = &mut s.midi;
    let depth = half::raw().map(|r| half::fit(r.1, m.pedal_up, m.pedal_down, m.pedal_half) as f32 / 127.0);
    meter(ui, depth);
    if depth.is_none() {
        ui.weak("No pedal seen yet. Press it once. (Shift on a computer keyboard is only on or off.)");
    }
    crate::ui::row(ui, "Halfway is at", |ui| {
        let mut pc = m.pedal_half * 100.0;
        if glass::knob_slider(ui, &mut pc, 20.0..=80.0, 0, false).changed() {
            m.pedal_half = pc / 100.0;
        }
    });
    ui.weak("How far down, in %. Raise it if notes ring on too long at half pedal, lower it if they stop too soon.");
    ui.horizontal(|ui| {
        if glass::pill_button(ui, None, if m.pedal_calibrated { "Calibrate again" } else { "Calibrate" }, !m.pedal_calibrated).clicked() {
            *cal = Some(Calibration::new());
        }
    });
    toggle(ui, &mut s.labels.pedal, "Show how far down it is above the keys");
}

/// What the half pedaling card shows.
pub struct HalfView {
    now: f64,
    demo: Option<bool>,
    find: bool,
    cue: Cue,
    next: String,
    band: (f32, f32),
    held: f32,
    log: Vec<(f64, u8)>,
    results: Vec<Grade>,
    count: usize,
    over: bool,
    clean: usize,
    stars: usize,
    worst: Option<Grade>,
    last: Option<(Grade, f64)>,
    wrong: bool,
}

impl HalfView {
    pub fn new(c: &Coach, demo: Option<bool>, now: f64) -> Self {
        Self {
            now,
            demo,
            find: c.find(),
            cue: c.cue(),
            next: c.next().map(|n| ascii(&n.label)).unwrap_or_default(),
            band: c.band(),
            held: c.held(now),
            log: c.log.list(),
            results: c.results.clone(),
            count: c.count(),
            over: c.over(),
            clean: c.clean(),
            stars: c.stars(),
            worst: c.worst(),
            last: c.last,
            wrong: c.wrong.is_some_and(|w| now - w.1 < 1.5),
        }
    }
}

fn color(g: Grade) -> Color32 {
    match g {
        Grade::Clean => GREEN,
        Grade::Wobbly | Grade::Little => AMBER,
        _ => RED,
    }
}

fn cue_text(v: &HalfView) -> (String, Color32) {
    if let Some(half) = v.demo {
        let t = if half { "Listen: the chords clear, the bass rings on" } else { "Listen: the bass goes with the chord" };
        return (t.into(), glass::ACCENT_LIGHT);
    }
    if v.over {
        let t = if v.find { "Press all the way down to go again".to_string() } else { format!("Play {} with the low bass note to go again", v.next) };
        return (t, glass::INK);
    }
    if v.wrong {
        return (format!("Not in this chord. Next is {}", v.next), RED);
    }
    match (v.cue, v.find) {
        (Cue::Down, true) => ("Press all the way down".into(), GOLD),
        (Cue::Ease, true) => ("Ease up into the green".into(), AMBER),
        (Cue::Stay, _) => ("Stay there".into(), GREEN),
        (Cue::Start, _) => (format!("Play {} with the low bass note", v.next), glass::INK),
        (Cue::Down, false) => ("Press all the way down".into(), GOLD),
        (Cue::LetGo, _) => ("Let go of the keys, the pedal holds them".into(), AMBER),
        (Cue::Ease, false) => ("Ease up into the green".into(), AMBER),
        (Cue::Play, _) => (format!("Play {}", v.next), glass::INK),
    }
}

const BEFORE: f64 = 6.0;

/// The pedal's depth over the last seconds, deeper is lower, with the stretch to be in.
fn trace(ui: &mut Ui, v: &HalfView) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 104.0), Sense::hover());
    let p = ui.painter().with_clip_rect(rect);
    p.rect_filled(rect, 10.0, glass::tint(9));
    let (top, bot) = (rect.top() + 6.0, rect.bottom() - 6.0);
    let y = |f: f32| top + (bot - top) * f;
    let x = |t: f64| (rect.right() as f64 - 14.0 - (v.now - t) * (rect.width() as f64 - 14.0) / BEFORE).max(rect.left() as f64 - 20.0) as f32;
    depth_area(&p, &v.log, v.now, x, top, bot);
    p.rect_filled(Rect::from_min_max(egui::pos2(rect.left(), y(v.band.0)), egui::pos2(rect.right(), y(v.band.1))), 0.0, BAND);
    for f in [v.band.0, v.band.1] {
        p.line_segment([egui::pos2(rect.left(), y(f)), egui::pos2(rect.right(), y(f))], Stroke::new(1.0, GREEN.gamma_multiply(0.6)));
    }
    let d = v.log.last().map_or(0.0, |l| l.1 as f32 / 127.0);
    let c = egui::pos2(x(v.now), y(d));
    p.circle_filled(c, 6.0, glass::INK);
    if v.held > 0.0 {
        // the hold, closing into a ring around the pedal's dot
        let pts = (0..=(v.held * 40.0) as usize).map(|i| c + 11.0 * egui::Vec2::angled(i as f32 / 40.0 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2)).collect();
        p.add(egui::Shape::line(pts, Stroke::new(3.0, GREEN)));
    }
}

/// A dot for each thing in the round.
fn dots(ui: &mut Ui, v: &HalfView) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(v.count as f32 * 16.0, 16.0), Sense::hover());
    for i in 0..v.count {
        let c = egui::pos2(r.left() + 6.0 + i as f32 * 16.0, r.center().y);
        match v.results.get(i) {
            Some(g) => ui.painter().circle_filled(c, 5.0, color(*g)),
            None => ui.painter().circle_stroke(c, 4.5, Stroke::new(1.0, glass::tint(90))),
        };
    }
}

impl crate::ui::SettingsPanel {
    /// The half pedaling card at the top of the scene.
    pub(crate) fn half_card(&mut self, ctx: &egui::Context, s: &mut Settings, v: &HalfView, room: (f32, f32), top: f32) -> Rect {
        let w = (room.1 - room.0 - 72.0).clamp(320.0, 560.0);
        let x = (room.0 + room.1) / 2.0 - (w + 44.0) / 2.0;
        let shown = egui::Area::new(egui::Id::unique("half-card")).order(egui::Order::Middle).fixed_pos(egui::pos2(x, top)).show(ctx, |ui| {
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
                            let title = match v.demo {
                                Some(true) => "Cleared with half the pedal",
                                Some(false) => "Cleared with the whole pedal",
                                None if v.find => "Find halfway",
                                None => "Keep the bass",
                            };
                            ui.label(RichText::new(title).font(glass::semibold(21.0)).color(glass::INK));
                            let sub = if v.find { "Half pedaling  \u{b7}  hold the pedal in the green" } else { "Half pedaling  \u{b7}  clear each chord, not the bass" };
                            ui.label(RichText::new(sub).size(12.5).color(glass::FAINT));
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
                    let (text, col) = cue_text(v);
                    ui.label(RichText::new(text).font(glass::semibold(19.0)).color(col));
                    trace(ui, v);
                    ui.horizontal(|ui| {
                        if v.demo.is_some() {
                            ui.label(RichText::new("Gold is the pedal, deeper is lower.").size(12.5).color(glass::DIM));
                            return;
                        }
                        if v.over {
                            let (sr, _) = ui.allocate_exact_size(egui::vec2(78.0, 22.0), Sense::hover());
                            for i in 0..3 {
                                glass::star(ui.painter(), egui::pos2(sr.left() + 11.0 + i as f32 * 26.0, sr.center().y), 10.0, i < v.stars, GOLD);
                            }
                            ui.label(RichText::new(format!("{} of {} clean", v.clean, v.count)).font(glass::semibold(14.0)).color(GREEN));
                            if let Some(g) = v.worst {
                                ui.label(RichText::new(g.tip()).size(12.5).color(glass::DIM));
                            }
                            return;
                        }
                        dots(ui, v);
                        if let Some((g, _)) = v.last.filter(|l| v.now - l.1 < 4.0) {
                            ui.label(RichText::new(g.name()).font(glass::semibold(14.0)).color(color(g)));
                            ui.label(RichText::new(g.tip()).size(12.5).color(glass::DIM));
                        } else if v.find {
                            ui.label(RichText::new("Play a chord while you hold it, to hear it fade.").size(12.5).color(glass::DIM));
                        }
                    });
                })
        });
        self.glass.push((shown.response.rect, 22.0));
        shown.response.rect
    }
}

/// The half pedaling part of the Pedaling settings.
pub fn settings(ui: &mut Ui, s: &mut Settings, info: &UiInfo, cal: &mut Option<Calibration>, acts: &mut Vec<UiAction>) {
    crate::ui::section(ui, "Your pedal");
    setup(ui, s, cal);
    if !s.audio.half_pedal {
        return;
    }
    let w = ui.available_width();
    crate::ui::section(ui, "What to practice");
    for (id, title, sub, icon) in [
        ("find", "Find halfway", "Press all the way, ease up into the green and hold it there, at different depths.", "guided"),
        ("bass", "Keep the bass", "Chords change over one low note. Ease up halfway to clear the old chord while the bass rings on.", "falling"),
    ] {
        if option_card(ui, w, title, sub, s.pedal.half == id, card_icon(icon)).clicked() {
            s.pedal.half = id.into();
        }
    }
    if s.pedal.half == "bass" {
        let demo = info.theory.half.as_ref().and_then(|v| v.demo);
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            for (half, name) in [(true, "Hear half the pedal"), (false, "Hear all of it")] {
                let on = demo == Some(half);
                if glass::pill_button(ui, Some(if on { Icon::Stop } else { Icon::Play }), if on { "Stop" } else { name }, false).clicked() {
                    acts.push(UiAction::HalfDemo((!on).then_some(half)));
                }
            }
        });
        key(ui, s);
        toggle(ui, &mut s.theory.hints, "Light up the next keys");
    }
}

/// The key and major/minor, shared by the pedaling drills.
pub fn key(ui: &mut Ui, s: &mut Settings) {
    crate::ui::section(ui, "Key");
    let mut v = if s.pedal.minor { "minor" } else { "major" }.to_string();
    crate::ui::row(ui, "Scale", |ui| glass::segmented(ui, &mut v, &[("major", "Major"), ("minor", "Minor")]));
    s.pedal.minor = v == "minor";
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
        for k in theory::FIFTHS {
            if glass::chip(ui, &theory::root_name(k, s.pedal.minor), s.theory.key % 12 == k).clicked() {
                s.theory.key = k;
            }
        }
    });
}
