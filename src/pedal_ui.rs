//! Pedal practice on screen: the card with what to do now and the pedal timeline, and its part of
//! the Scales and chords menu page.

use crate::glass::{self, toggle, Icon};
use crate::pedal::{self, Cue, Grade};
use crate::practice_ui::{ascii, card_icon, option_card, GOLD, GREEN, RED};
use crate::settings::Settings;
use crate::theory;
use crate::ui::{UiAction, UiInfo};
use egui::{Color32, Rect, RichText, Sense, Stroke, Ui};

const AMBER: Color32 = Color32::from_rgb(255, 190, 110);

/// A step still to come (with the beat): when, and its name if the pedal changes there.
pub struct Ahead {
    pub t: f64,
    pub label: String,
    pub change: bool,
}

/// What the pedal card shows.
pub struct PedalView {
    pub now: f64,
    pub title: String,
    pub style: String,
    /// the app is playing an example: with the pedal changed (true) or held (false)
    pub demo: Option<bool>,
    pub cue: Cue,
    /// (steps done, all steps)
    pub progress: (usize, usize),
    pub next: String,
    pub blur: Vec<u8>,
    pub pedal: bool,
    pub seen_pedal: bool,
    /// pedal down from..to
    pub spans: Vec<(f64, f64)>,
    /// with a continuous pedal, how far down it was: (time, 0..127)
    pub depths: Option<Vec<(f64, u8)>>,
    pub marks: Vec<pedal::Mark>,
    pub ahead: Vec<Ahead>,
    pub window: f64,
    pub clean: u32,
    pub total: u32,
    pub streak: u32,
    pub average: Option<f64>,
    pub worst: Option<Grade>,
    pub last: Option<(Grade, f64)>,
    pub wrong: Option<(u8, f64)>,
    pub round: Option<pedal::Round>,
}

impl PedalView {
    pub fn new(c: &pedal::Coach, demo: Option<bool>, now: f64) -> Self {
        let style = c.plan.as_ref().map(|p| p.style.clone()).unwrap_or_default();
        let ahead = (c.idx..c.ex.steps.len())
            .filter_map(|i| c.due(i).map(|t| Ahead { t, label: c.ex.steps[i].label.clone(), change: c.ex.steps[i].change }))
            .take_while(|a| a.t < now + AFTER + 1.0)
            .collect();
        Self {
            now,
            title: c.ex.title.clone(),
            style,
            demo,
            cue: c.cue(),
            progress: (c.idx.min(c.ex.steps.len()), c.ex.steps.len()),
            next: c.next_step().map(|s| if s.label.is_empty() { key_name(s.notes[0]) } else { s.label.clone() }).unwrap_or_default(),
            blur: c.blur(),
            pedal: c.pedal,
            seen_pedal: c.seen_pedal,
            spans: c.pedal_spans(now),
            depths: c.half.then(|| c.depth_log.list()),
            marks: c.marks.iter().cloned().collect(),
            ahead,
            window: c.window(),
            clean: c.counts[Grade::Clean as usize],
            total: c.total(),
            streak: c.streak,
            average: c.average_clear(),
            worst: c.worst(),
            last: c.last,
            wrong: c.wrong,
            round: c.round,
        }
    }
}

fn key_name(p: u8) -> String {
    ["C", "C#", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B"][(p % 12) as usize].into()
}

fn grade_color(g: Grade) -> Color32 {
    match g {
        Grade::Clean => GREEN,
        Grade::Late => AMBER,
        _ => RED,
    }
}

/// Seconds of the timeline before and after now.
const BEFORE: f64 = 5.0;
const AFTER: f64 = 2.5;

/// The pedal over time: gold while it's down, a line for each new harmony with the stretch to lift
/// in after it, and red where old notes blurred on past that.
fn timeline(ui: &mut Ui, v: &PedalView) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 76.0), Sense::hover());
    let p = ui.painter().with_clip_rect(rect);
    p.rect_filled(rect, 10.0, glass::tint(9));
    let after = if v.ahead.is_empty() { 0.35 } else { AFTER };
    let k = rect.width() as f64 / (BEFORE + after);
    let x = |t: f64| (rect.left() as f64 + (t - v.now + BEFORE) * k).clamp(rect.left() as f64 - 20.0, rect.right() as f64 + 20.0) as f32;
    let (top, bot) = (rect.top() + 24.0, rect.bottom() - 10.0);
    let bar = |a: f64, b: f64, h0: f32, h1: f32, col: Color32| {
        if x(b) > rect.left() && x(a) < rect.right() {
            p.rect_filled(Rect::from_min_max(egui::pos2(x(a), h0), egui::pos2(x(b).max(x(a) + 1.0), h1)), 5.0, col);
        }
    };
    let starts = v.marks.iter().map(|m| (m.t, m.last)).chain(v.ahead.iter().filter(|a| a.change).map(|a| (a.t, a.t)));
    for (t, last) in starts {
        bar(t, last + v.window, top - 2.0, bot + 2.0, Color32::from_rgba_unmultiplied(120, 230, 170, 34));
    }
    let lane = bot - 20.0;
    if let Some(d) = &v.depths {
        crate::half_ui::depth_area(&p, d, v.now, x, lane, bot);
    } else {
        for &(a, b) in &v.spans {
            bar(a.max(v.now - BEFORE - 1.0), b, lane, bot, GOLD);
        }
    }
    for m in &v.marks {
        // old notes still ringing past the stretch to lift in
        let until = m.cleared.or_else(|| v.marks.iter().map(|n| n.t).find(|&n| n > m.t)).unwrap_or(v.now);
        if !v.blur.is_empty() || m.cleared.is_some() || m.grade.is_some() {
            let from = m.last + v.window;
            if until > from && m.grade != Some(Grade::Clean) {
                bar(from, until, lane - 9.0, lane - 4.0, RED);
            }
        }
        let col = m.grade.map_or(glass::INK, grade_color);
        p.line_segment([egui::pos2(x(m.t), top - 2.0), egui::pos2(x(m.t), bot + 2.0)], Stroke::new(1.5, col));
        p.text(egui::pos2(x(m.t), rect.top() + 12.0), egui::Align2::CENTER_CENTER, ascii(&m.label), glass::semibold(12.0), col);
    }
    for a in &v.ahead {
        let col = glass::FAINT;
        let y = if a.change { top - 2.0 } else { bot - 8.0 };
        p.line_segment([egui::pos2(x(a.t), y), egui::pos2(x(a.t), bot + 2.0)], Stroke::new(1.0, col));
        p.text(egui::pos2(x(a.t), rect.top() + 12.0), egui::Align2::CENTER_CENTER, ascii(&a.label), glass::semibold(12.0), col);
    }
    // now
    p.line_segment([egui::pos2(x(v.now), rect.top()), egui::pos2(x(v.now), rect.bottom())], Stroke::new(2.0, Color32::from_white_alpha(150)));
}

/// The one thing to do now, big.
fn cue_line(ui: &mut Ui, v: &PedalView) {
    let next = ascii(&v.next);
    let (text, col) = if let Some(clean) = v.demo {
        (if clean { "Listen: each chord starts fresh" } else { "Listen: the chords pile up" }.to_string(), glass::ACCENT_LIGHT)
    } else if let Some((p, _)) = v.wrong.filter(|w| v.now - w.1 < 1.5) {
        (format!("That was {}. Next is {next}", key_name(p)), RED)
    } else if v.style == "free" {
        match (v.blur.is_empty(), v.last) {
            (false, _) => ("Lift now: old notes are ringing".to_string(), AMBER),
            (true, Some((g, at))) if v.now - at < 2.5 => (g.name().to_string(), grade_color(g)),
            _ => ("Play with the pedal, I'm listening".to_string(), glass::INK),
        }
    } else if v.round.is_some() {
        (format!("Play {next} to go again"), glass::INK)
    } else {
        match v.cue {
            Cue::Press => ("Now press the pedal and keep it down".to_string(), GOLD),
            Cue::Lift => ("Lift the pedal".to_string(), AMBER),
            Cue::LetGo => ("Let go of the old keys".to_string(), AMBER),
            Cue::Again => ("Press it again, keep holding the keys".to_string(), GOLD),
            Cue::Play if v.progress.0 == 0 => (format!("Play {next}"), glass::INK),
            Cue::Play => (format!("Pedal stays down. Play {next}"), glass::INK),
        }
    };
    ui.horizontal(|ui| {
        // the pedal itself: gold while it's down
        let (r, _) = ui.allocate_exact_size(egui::vec2(20.0, 30.0), Sense::hover());
        let dy = if v.pedal { 4.0 } else { 0.0 };
        let foot = Rect::from_min_max(egui::pos2(r.left() + 3.0, r.top() + 3.0 + dy), egui::pos2(r.right() - 3.0, r.bottom() - 4.0 + dy));
        ui.painter().rect_filled(foot, egui::CornerRadius { nw: 3, ne: 3, sw: 7, se: 7 }, if v.pedal { GOLD } else { glass::tint(60) });
        ui.label(RichText::new(text).font(glass::semibold(19.0)).color(col));
    });
}

fn result_line(ui: &mut Ui, v: &PedalView) {
    ui.horizontal(|ui| {
        if v.demo.is_some() {
            ui.label(RichText::new("The gold bar is the pedal. Watch it against the chord lines.").size(12.5).color(glass::DIM));
            return;
        }
        if let Some(r) = v.round {
            let (sr, _) = ui.allocate_exact_size(egui::vec2(78.0, 22.0), Sense::hover());
            for i in 0..3 {
                glass::star(ui.painter(), egui::pos2(sr.left() + 11.0 + i as f32 * 26.0, sr.center().y), 10.0, i < r.stars(), GOLD);
            }
            ui.label(RichText::new(format!("{} of {} clean", r.clean, r.total)).font(glass::semibold(14.0)).color(GREEN));
            if let Some(g) = r.worst {
                ui.label(RichText::new(g.tip()).size(12.5).color(glass::DIM));
            }
            return;
        }
        if !v.seen_pedal {
            ui.label(RichText::new("No pedal seen yet. On a computer keyboard, Shift is the pedal.").size(12.5).color(glass::DIM));
            return;
        }
        if let Some((g, _)) = v.last.filter(|l| v.now - l.1 < 4.0) {
            ui.label(RichText::new(g.name()).font(glass::semibold(14.0)).color(grade_color(g)));
            ui.label(RichText::new(g.tip()).size(12.5).color(glass::DIM));
        } else if v.style == "free" && v.total >= 8 && v.clean * 10 < v.total * 9 {
            if let Some(g) = v.worst {
                ui.label(RichText::new(format!("Most often: {}. {}", g.name().to_lowercase(), g.tip())).size(12.5).color(glass::DIM));
            }
        } else {
            ui.label(RichText::new("Lift in the green stretch, just after the new notes sound.").size(12.5).color(glass::DIM));
        }
        if v.streak >= 3 {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(format!("{} in a row", v.streak)).font(glass::semibold(13.0)).color(GREEN));
            });
        }
    });
}

impl crate::ui::SettingsPanel {
    /// The pedal card at the top of the scene.
    pub(crate) fn pedal_card(&mut self, ctx: &egui::Context, s: &mut Settings, v: &PedalView, room: (f32, f32), top: f32) -> Rect {
        let w = (room.1 - room.0 - 72.0).clamp(320.0, 560.0);
        let x = (room.0 + room.1) / 2.0 - (w + 44.0) / 2.0;
        let shown = egui::Area::new(egui::Id::unique("pedal-card")).order(egui::Order::Middle).fixed_pos(egui::pos2(x, top)).show(ctx, |ui| {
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
                                Some(true) => "Pedal changed on every chord".to_string(),
                                Some(false) => "Pedal held down".to_string(),
                                None => ascii(&v.title),
                            };
                            ui.label(RichText::new(title).font(glass::semibold(21.0)).color(glass::INK));
                            let mut sub = vec!["Pedaling".to_string()];
                            if v.demo.is_none() {
                                sub.push(match v.style.as_str() {
                                    "guided" => "no tempo, take your time".into(),
                                    "beat" => format!("{:.0} BPM", s.pedal.bpm),
                                    _ => "coaching what you play".into(),
                                });
                                if v.total > 0 {
                                    sub.push(format!("{} of {} clean", v.clean, v.total));
                                }
                                if let Some(a) = v.average {
                                    sub.push(format!("old notes clear in {a:.2} s"));
                                }
                            }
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
                    cue_line(ui, v);
                    timeline(ui, v);
                    if v.progress.1 > 0 {
                        let (bar, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 5.0), Sense::hover());
                        ui.painter().rect_filled(bar, 3.0, glass::tint(14));
                        let frac = v.progress.0 as f32 / v.progress.1 as f32;
                        ui.painter().rect_filled(Rect::from_min_size(bar.min, egui::vec2(bar.width() * frac, 5.0)), 3.0, if v.round.is_some() { GREEN } else { glass::ACCENT });
                    }
                    result_line(ui, v);
                })
        });
        self.glass.push((shown.response.rect, 22.0));
        shown.response.rect
    }
}

/// Pedal practice's settings, on the Scales and chords page.
pub fn settings(ui: &mut Ui, s: &mut Settings, info: &UiInfo, cal: &mut Option<crate::half::Calibration>, acts: &mut Vec<UiAction>) {
    let w = ui.available_width();
    let demo = info.theory.pedal.as_ref().and_then(|v| v.demo);
    if s.pedal.style != "half" {
        ui.label(
            RichText::new("The trick is the order: play the new notes first, then lift the pedal and press it again while your fingers still hold them. The lift clears the old notes, and the new ones carry on.").color(glass::DIM),
        );
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            for (clean, name) in [(false, "Hear it held down"), (true, "Hear it changed")] {
                let on = demo == Some(clean);
                if glass::pill_button(ui, Some(if on { Icon::Stop } else { Icon::Play }), if on { "Stop" } else { name }, false).clicked() {
                    acts.push(UiAction::PedalDemo((!on).then_some(clean)));
                }
            }
        });
    }

    crate::ui::section(ui, "How to practice");
    for (id, title, sub) in [
        ("guided", "Step by step", "No tempo. The card tells you when to lift and when to press."),
        ("beat", "With the beat", "Change chords and pedal in time with a click."),
        ("free", "Play anything", "Play your own piece and get told when old notes blur."),
        ("half", "Half pedaling", "For a continuous pedal: hold it halfway, and clear chords without losing the bass."),
    ] {
        let icon = match id {
            "beat" => "falling",
            "free" => "improvise",
            "half" => "pedal",
            _ => "guided",
        };
        if option_card(ui, w, title, sub, s.pedal.style == id, card_icon(icon)).clicked() {
            s.pedal.style = id.into();
        }
    }
    if s.pedal.style == "half" {
        crate::half_ui::settings(ui, s, info, cal, acts);
        if !s.audio.half_pedal {
            return;
        }
    } else if s.pedal.style != "free" {
        crate::ui::section(ui, "What to play");
        for (id, title, sub) in [
            ("single", "One finger", "A scale with a single finger. Only the pedal can join the notes, so you hear every change."),
            ("chords", "Chords", "Your hand jumps from chord to chord and the pedal covers the jump."),
            ("broken", "Broken chords", "Keep the pedal through each chord's notes, and change it when the chord does."),
        ] {
            let icon = match id {
                "single" => "scale",
                "broken" => "arpeggio",
                _ => "falling",
            };
            if option_card(ui, w, title, sub, s.pedal.what == id, card_icon(icon)).clicked() {
                s.pedal.what = id.into();
            }
        }
        if s.pedal.what != "single" {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                for (id, name) in theory::PROGRESSIONS.iter().filter(|p| p.0 != "drone") {
                    if glass::chip(ui, name, s.pedal.progression == *id).clicked() {
                        s.pedal.progression = id.to_string();
                    }
                }
            });
        }
        crate::half_ui::key(ui, s);
        if s.pedal.style == "beat" {
            crate::ui::section(ui, "Tempo");
            crate::ui::slider(ui, "Tempo (BPM)", &mut s.pedal.bpm, 40.0..=140.0);
            toggle(ui, &mut s.pedal.speed_up, "Go 5 BPM faster after a three-star round");
        }
        toggle(ui, &mut s.theory.hints, "Light up the next keys");
    }
    ui.add_space(6.0);
    if glass::pill_button(ui, None, "Start over", false).clicked() {
        acts.push(UiAction::PracticeRestart);
    }
}
