//! Learning from a tutorial video: the Videos page, the play bar with checkpoints, and lining up
//! the video's keyboard by hand.

use super::*;
use crate::settings::{Checkpoint, VideoKeys};

const SPEEDS: [(f64, &str); 6] = [(0.5, "50%"), (0.6, "60%"), (0.75, "75%"), (0.9, "90%"), (1.0, "100%"), (1.25, "125%")];

/// White keys from A0 to C8, for the key pickers.
fn white_keys() -> impl Iterator<Item = u8> {
    (21u8..=108).filter(|p| !crate::scene::is_black(*p))
}

fn key_combo(ui: &mut Ui, id: &str, v: &mut u8) -> bool {
    let mut changed = false;
    egui::ComboBox::from_id_salt(id).width(90.0).selected_text(note_name(*v)).show_ui(ui, |ui| {
        for k in white_keys() {
            if ui.selectable_label(*v == k, note_name(k)).clicked() {
                *v = k;
                changed = true;
            }
        }
    });
    changed
}

/// The piano key that pauses and rewinds, for songs and videos alike.
pub(super) fn piano_key_rows(ui: &mut Ui, s: &mut Settings) {
    toggle(ui, &mut s.tutorial.piano_key_on, "Pause and rewind with a piano key");
    if !s.tutorial.piano_key_on {
        return;
    }
    row(ui, "Piano key", |ui| {
        key_combo(ui, "piano-key", &mut s.tutorial.piano_key);
    });
    ui.weak(format!(
        "With a song or video open, press {} once to pause or play, twice quickly to go back 5 seconds. It makes no sound then. If a song plays that key itself, {} does it instead. On a smaller keyboard, pick its lowest key.",
        note_name(s.tutorial.piano_key),
        note_name(s.layout.last_key)
    ));
}

const DEFAULT_KEYS: VideoKeys = VideoKeys { left: 0.0, right: 1.0, top: 0.8, lo: 21, hi: 108 };

impl SettingsPanel {
    pub(super) fn tab_videos(&mut self, ui: &mut Ui, s: &mut Settings, info: &UiInfo, acts: &mut Vec<UiAction>) {
        section(ui, "Learn from a video");
        ui.label(
            RichText::new("Play a piano tutorial behind your keyboard: its falling notes land right on your keys. Slow it down, jump around and set checkpoints to practice a part again and again.")
                .color(glass::DIM),
        );
        ui.add_space(4.0);
        let fetching = info.fetch.is_some();
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 120.0).max(120.0);
            let r = ui.add_enabled(!fetching, egui::TextEdit::singleline(&mut s.tutorial.last_url).hint_text("Paste a YouTube link").desired_width(w));
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if (ui.add_enabled(!fetching && info.ffmpeg.is_some(), egui::Button::new(RichText::new("Get video").strong())).clicked() || enter) && !fetching {
                acts.push(UiAction::TutorialFetch(s.tutorial.last_url.clone()));
            }
        });
        if let Some((status, p)) = &info.fetch {
            match p {
                Some(p) => {
                    ui.add(egui::ProgressBar::new(*p).show_percentage().fill(glass::ACCENT));
                }
                None => {
                    ui.add(egui::Spinner::new());
                }
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new(status).color(glass::DIM));
                if ui.button("Stop").clicked() {
                    acts.push(UiAction::TutorialCancelFetch);
                }
            });
        }
        ui.horizontal(|ui| {
            if ui.add_enabled(info.ffmpeg.is_some(), egui::Button::new("Open a video file...")).clicked() {
                self.pick(Pick::Video);
            }
            if ui.button("Open videos folder").clicked() {
                let f = std::path::Path::new(&s.tutorial.folder);
                acts.push(UiAction::OpenFolder(if f.is_absolute() { f.to_path_buf() } else { info.base_dir.join(f) }));
            }
        });
        if !info.fetch_msg.is_empty() {
            ui.label(RichText::new(&info.fetch_msg).color(glass::ACCENT_LIGHT));
        }
        if info.ffmpeg.is_none() {
            if info.ffmpeg_busy {
                ui.weak("Getting ffmpeg ready...");
            } else {
                ui.label("Videos play through ffmpeg (free). It isn't on this PC yet.");
                ui.horizontal(|ui| {
                    if ui.button("Download ffmpeg (about 90 MB)").clicked() {
                        acts.push(UiAction::DownloadFfmpeg);
                    }
                    if ui.button("Look again").clicked() {
                        acts.push(UiAction::FindFfmpeg);
                    }
                });
            }
        }
        ui.weak("Links are fetched with yt-dlp, which is downloaded the first time (with Deno, which it needs for YouTube). Only fetch videos you're allowed to keep a copy of.");

        if let Some(t) = &info.tutorial {
            self.tutorial_controls(ui, s, t, acts);
        }

        // videos opened before
        let others: Vec<String> = s.tutorial.recent.iter().filter(|p| info.tutorial.as_ref().is_none_or(|t| &t.path != *p)).cloned().collect();
        if !others.is_empty() {
            section(ui, "Recent videos");
            let mut remove = None;
            for p in others {
                let title = s.tutorial.videos.get(&p).map(|v| v.title.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| crate::tutorial::title_of(&p));
                let n = s.tutorial.videos.get(&p).map_or(0, |v| v.checkpoints.len());
                let exists = std::path::Path::new(&p).is_file();
                ui.horizontal(|ui| {
                    let w = (ui.available_width() - 110.0).max(80.0);
                    ui.allocate_ui_with_layout(egui::vec2(w, 26.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.set_min_width(w);
                        let mut text = RichText::new(&title).color(if exists { glass::INK } else { glass::FAINT });
                        if !exists {
                            text = text.strikethrough();
                        }
                        ui.add(egui::Label::new(text).truncate()).on_hover_text(&p);
                        if n > 0 {
                            ui.label(RichText::new(format!("{n} checkpoint{}", if n == 1 { "" } else { "s" })).size(12.0).color(glass::FAINT));
                        }
                    });
                    if ui.add_enabled(exists && info.ffmpeg.is_some(), egui::Button::new("Open")).clicked() {
                        acts.push(UiAction::TutorialOpen(PathBuf::from(&p)));
                    }
                    if glass::icon_button(ui, Icon::Close, 26.0, "Remove from the list").clicked() {
                        remove = Some(p.clone());
                    }
                });
            }
            if let Some(p) = remove {
                s.tutorial.recent.retain(|x| x != &p);
            }
        }
    }

    fn tutorial_controls(&mut self, ui: &mut Ui, s: &mut Settings, t: &TutorialView, acts: &mut Vec<UiAction>) {
        section(ui, "Now open");
        ui.add(egui::Label::new(RichText::new(&t.title).font(glass::semibold(14.5)).color(glass::INK)).truncate());
        ui.horizontal(|ui| {
            if ui.button(if t.playing { "Pause" } else { "Play" }).clicked() {
                acts.push(UiAction::TutorialPlayPause);
            }
            if ui.button("Close video").clicked() {
                acts.push(UiAction::TutorialClose);
            }
        });
        if t.loading_sound {
            ui.weak("Loading the sound...");
        } else if t.no_sound {
            ui.weak("No sound: the video has none, or the piano's sound output is off (Menu > Sound).");
        }

        let vc = &mut s.tutorial;
        let prefs = vc.videos.entry(t.path.clone()).or_default();
        section(ui, "Line up the keyboard");
        if t.detecting {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new());
                ui.label(RichText::new("Finding the keyboard in the video...").color(glass::DIM));
            });
        } else if let Some(k) = &prefs.keys {
            ui.label(RichText::new(format!("The video shows {} to {}. Its notes land on those keys of yours.", note_name(k.lo), note_name(k.hi))).color(glass::DIM));
        } else {
            ui.label(RichText::new("Drag the lines onto the video's keyboard.").color(glass::DIM));
        }
        ui.horizontal(|ui| {
            if ui.add_enabled(!t.detecting, egui::Button::new("Find it again")).clicked() {
                acts.push(UiAction::TutorialDetect);
            }
            let mut by_hand = t.calibrating;
            if toggle(ui, &mut by_hand, "Line up by hand").changed() {
                if by_hand && prefs.keys.is_none() {
                    prefs.keys = Some(DEFAULT_KEYS);
                }
                acts.push(UiAction::TutorialCalibrate(by_hand));
            }
        });
        if let Some(k) = prefs.keys.as_mut() {
            row(ui, "Lowest key", |ui| {
                key_combo(ui, "tut-lo", &mut k.lo);
                ui.label("Highest");
                key_combo(ui, "tut-hi", &mut k.hi);
            });
            if k.hi <= k.lo {
                k.hi = crate::tutorial::white_at_or_above(k.lo + 2);
            }
            let frac = |ui: &mut Ui, label: &str, v: &mut f32| {
                row(ui, label, |ui| {
                    ui.add(egui::DragValue::new(v).range(-0.5..=1.5).speed(0.0005).custom_formatter(|x, _| format!("{:.2}%", x * 100.0)).custom_parser(|t| {
                        t.trim().trim_end_matches('%').trim().parse::<f64>().ok().map(|x| x / 100.0)
                    }));
                });
            };
            frac(ui, "Left edge", &mut k.left);
            frac(ui, "Right edge", &mut k.right);
            frac(ui, "Top of the keys", &mut k.top);
        }

        section(ui, "Video");
        ui.label(RichText::new("Speed").color(Color32::from_rgb(206, 203, 230)));
        ui.horizontal_wrapped(|ui| {
            for (v, label) in SPEEDS {
                if glass::chip(ui, label, (prefs.speed - v).abs() < 0.001).clicked() {
                    prefs.speed = v;
                }
            }
        });
        ui.weak("Slowed down, the sound keeps its pitch. Up and Down change the speed too.");
        nslider(ui, "Sound", &mut s.tutorial.volume, 0.0..=2.0);
        nslider(ui, "Brightness", &mut s.tutorial.brightness, 0.0..=1.5);
        nslider(ui, "Your keys solid", &mut s.tutorial.key_opacity, 0.0..=1.0);
        ui.weak("Lower it to see the video's own keyboard through yours.");
        toggle(ui, &mut s.tutorial.light_keys, "Light up my keys when the video's keys light up (Experimental)");
        piano_key_rows(ui, s);
        let prefs = s.tutorial.videos.entry(t.path.clone()).or_default();

        section(ui, "Checkpoints");
        if prefs.checkpoints.is_empty() {
            ui.label(RichText::new("Press M (or + Mark on the bar) at the start of each part you want to come back to.").color(glass::DIM));
        }
        let mut go = None;
        let mut del = None;
        for (i, c) in prefs.checkpoints.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                let here = t.pos >= c.t - 0.05 && t.pos < c.t + 0.5;
                ui.label(RichText::new(format!("{}", i + 1)).font(glass::semibold(13.5)).color(if here { glass::ACCENT_LIGHT } else { glass::DIM }));
                ui.label(RichText::new(mmss_tenths(c.t)).monospace().color(glass::INK));
                ui.add(egui::TextEdit::singleline(&mut c.name).hint_text(format!("Checkpoint {}", i + 1)).desired_width((ui.available_width() - 110.0).max(60.0)));
                if ui.button("Go").on_hover_text(if i < 9 { format!("Key {}", i + 1) } else { String::new() }).clicked() {
                    go = Some(c.t);
                }
                if glass::icon_button(ui, Icon::Close, 26.0, "Remove").clicked() {
                    del = Some(i);
                }
            });
        }
        if let Some(t) = go {
            acts.push(UiAction::TutorialSeek(t, true));
        }
        if let Some(i) = del {
            prefs.checkpoints.remove(i);
        }
        ui.horizontal(|ui| {
            if ui.button("Add a checkpoint here (M)").clicked() {
                acts.push(UiAction::TutorialAddCheckpoint);
            }
            let label = if t.loop_range.is_some() { "Stop looping (L)" } else { "Loop this part (L)" };
            if ui.button(label).on_hover_text("Plays the stretch between the checkpoints around the play position again and again").clicked() {
                acts.push(UiAction::TutorialLoop);
            }
        });
        section(ui, "Keys");
        for (k, what) in [
            ("Space", "Play or pause"),
            ("Left / Right", "Back or forward 5 seconds (Shift: 1 s, Ctrl: 0.2 s)"),
            (", and .", "One frame back or forward"),
            ("M", "Add a checkpoint here"),
            ("1 to 9", "Jump to that checkpoint"),
            ("Page Up / Down", "Previous or next checkpoint ([ and ] too)"),
            ("L", "Loop between the checkpoints around here"),
            ("Up / Down", "Faster or slower"),
            ("Home", "Back to the start (of the loop)"),
        ] {
            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(egui::vec2(120.0, 22.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.set_min_width(120.0);
                    ui.label(RichText::new(k).font(glass::semibold(13.0)).color(glass::INK));
                });
                ui.label(RichText::new(what).size(13.0).color(glass::DIM));
            });
        }
        ui.weak("With the computer keyboard playing notes (F2), letter and number keys play notes instead.");
    }

    /// The play bar for the video, and the lines for lining up its keyboard.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn tutorial_overlay(&mut self, ctx: &egui::Context, scr: egui::Rect, panel: egui::Rect, s: &mut Settings, info: &UiInfo, acts: &mut Vec<UiAction>, recent: bool) {
        let Some(t) = &info.tutorial else { return };
        if t.calibrating {
            self.line_up(ctx, s, t, acts);
        }
        if recent || self.song_bar_hover || !t.playing || self.open || t.calibrating {
            self.tutorial_dock(ctx, scr, panel, s, info, t, acts);
        } else {
            self.song_bar_hover = false;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn tutorial_dock(&mut self, ctx: &egui::Context, scr: egui::Rect, panel: egui::Rect, s: &mut Settings, info: &UiInfo, t: &TutorialView, acts: &mut Vec<UiAction>) {
        // at the top of the screen, out of the way of the falling notes (while lining up, at the
        // bottom, under the fitted video); clear of the Menu button
        let top = !t.calibrating;
        let right = if self.open { panel.left() - 16.0 } else if top { scr.right() - 130.0 } else { scr.right() };
        let avail = right - scr.left();
        if avail < 480.0 {
            return;
        }
        let w = (avail - 40.0).min(900.0);
        let (ft, fb) = info.free;
        let bottom = if fb - ft > 200.0 { fb - 16.0 } else { scr.bottom() - 16.0 };
        let h = 64.0;
        let min = egui::pos2(scr.left() + (avail - w) / 2.0, if top { scr.top() + 14.0 } else { bottom - h });
        let prefs = s.tutorial.videos.entry(t.path.clone()).or_default();
        let r = egui::Area::new(egui::Id::unique("tutorial-dock")).fixed_pos(min).constrain(false).show(ctx, |ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::click_and_drag());
            self.glass.push((r, 32.0));
            glass::paint_glass(ui.painter(), r, 32.0);
            let cy = r.center().y;
            // play / pause
            let pc = egui::pos2(r.left() + 34.0, cy);
            let pr = egui::Rect::from_center_size(pc, egui::vec2(44.0, 44.0));
            let pb = ui.interact(pr, egui::Id::unique("tut-play"), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Space");
            let p = ui.painter();
            p.circle_filled(pc, if pb.hovered() { 23.0 } else { 22.0 }, Color32::WHITE);
            glass::icon(p, if t.playing { Icon::Pause } else { Icon::Play }, pc + egui::vec2(if t.playing { 0.0 } else { 1.5 }, 0.0), 22.0, Color32::from_rgb(20, 16, 44));
            if pb.clicked() {
                acts.push(UiAction::TutorialPlayPause);
            }
            // back / forward 5 s
            let mut x = r.left() + 64.0;
            for (label, d, tip) in [("-5", -5.0, "Back 5 s (Left)"), ("+5", 5.0, "Forward 5 s (Right)")] {
                let br = egui::Rect::from_min_size(egui::pos2(x, cy - 15.0), egui::vec2(38.0, 30.0));
                if ui.put(br, |ui: &mut Ui| glass::chip(ui, label, false)).on_hover_text(tip).clicked() {
                    acts.push(UiAction::TutorialSeek(t.pos + d, true));
                }
                x = br.right() + 4.0;
            }
            // right side, from the right: close, line up, loop, mark, speed
            let mut rx = r.right() - 14.0;
            let close = egui::Rect::from_center_size(egui::pos2(rx - 17.0, cy), egui::vec2(34.0, 34.0));
            rx = close.left() - 6.0;
            if ui.put(close, |ui: &mut Ui| glass::icon_button(ui, Icon::Close, 34.0, "Close the video")).clicked() {
                acts.push(UiAction::TutorialClose);
            }
            let chip = |ui: &mut Ui, rx: &mut f32, label: &str, on: bool, tip: &str| -> egui::Response {
                let cw = ui.painter().layout_no_wrap(label.to_string(), glass::semibold(13.5), Color32::WHITE).size().x + 22.0;
                let cr = egui::Rect::from_min_size(egui::pos2(*rx - cw, cy - 15.0), egui::vec2(cw, 30.0));
                *rx = cr.left() - 6.0;
                ui.put(cr, |ui: &mut Ui| glass::chip(ui, label, on)).on_hover_text(tip)
            };
            if chip(ui, &mut rx, "Line up", t.calibrating, "Line up the video's keyboard with yours by hand").clicked() {
                if !t.calibrating && prefs.keys.is_none() {
                    prefs.keys = Some(DEFAULT_KEYS);
                }
                acts.push(UiAction::TutorialCalibrate(!t.calibrating));
            }
            if chip(ui, &mut rx, "Loop", t.loop_range.is_some(), "Loop between the checkpoints around here (L)").clicked() {
                acts.push(UiAction::TutorialLoop);
            }
            if chip(ui, &mut rx, "+ Mark", false, "Add a checkpoint here (M)").clicked() {
                acts.push(UiAction::TutorialAddCheckpoint);
            }
            let sp = prefs.speed;
            let sb = chip(ui, &mut rx, &format!("{:.0}%", sp * 100.0), false, "Speed: click for faster, right-click for slower (Up / Down)");
            if sb.clicked() {
                prefs.speed = SPEEDS.iter().map(|x| x.0).find(|v| *v > sp + 0.001).unwrap_or(SPEEDS[SPEEDS.len() - 1].0);
            }
            if sb.secondary_clicked() {
                prefs.speed = SPEEDS.iter().rev().map(|x| x.0).find(|v| *v < sp - 0.001).unwrap_or(SPEEDS[0].0);
            }
            // title and time
            let tx = x + 6.0;
            let title_w = ((rx - tx) * 0.3).clamp(80.0, 200.0);
            let mut job = egui::text::LayoutJob::single_section(t.title.clone(), egui::TextFormat::simple(glass::semibold(14.0), glass::INK));
            job.wrap = egui::text::TextWrapping { max_width: title_w, max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
            let g = ui.fonts_mut(|f| f.layout_job(job));
            let shown = self.bar_seek_drag.unwrap_or(t.pos);
            ui.painter().galley(egui::pos2(tx, cy - 18.0), g, glass::INK);
            let status = if t.busy && !t.playing { " ·" } else { "" };
            ui.painter().text(egui::pos2(tx, cy + 10.0), egui::Align2::LEFT_CENTER, format!("{} / {}{status}", mmss_tenths(shown), mmss(t.duration)), egui::FontId::proportional(12.5), glass::DIM);
            // the bar, with checkpoints and the loop
            let bar = egui::Rect::from_min_max(egui::pos2(tx + title_w + 12.0, cy - 16.0), egui::pos2(rx - 4.0, cy + 16.0));
            if bar.width() > 60.0 {
                self.timeline(ui, bar, t, &prefs.checkpoints, acts);
            }
        });
        self.song_bar_hover = r.response.contains_pointer() || r.response.hovered();
    }

    /// The video's timeline: drag to scrub, checkpoints as marks to click.
    fn timeline(&mut self, ui: &mut Ui, bar: egui::Rect, t: &TutorialView, cps: &[Checkpoint], acts: &mut Vec<UiAction>) {
        let dur = t.duration.max(0.1);
        let resp = ui.interact(bar, egui::Id::unique("tut-timeline"), egui::Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let inner = bar.shrink2(egui::vec2(8.0, 0.0));
        let x_of = |s: f64| inner.left() + inner.width() * (s / dur).clamp(0.0, 1.0) as f32;
        let t_of = |x: f32| ((x - inner.left()) / inner.width()).clamp(0.0, 1.0) as f64 * dur;
        let p = ui.painter();
        let y = bar.center().y + 3.0;
        let track = egui::Rect::from_min_max(egui::pos2(inner.left(), y - 2.5), egui::pos2(inner.right(), y + 2.5));
        p.rect_filled(track, 2.5, glass::tint(36));
        if let Some((a, b)) = t.loop_range {
            p.rect_filled(egui::Rect::from_min_max(egui::pos2(x_of(a), y - 6.0), egui::pos2(x_of(b), y + 6.0)), 3.0, Color32::from_rgba_unmultiplied(139, 123, 255, 70));
        }
        let shown = self.bar_seek_drag.unwrap_or(t.pos);
        let xp = x_of(shown);
        p.rect_filled(egui::Rect::from_min_max(track.min, egui::pos2(xp.max(track.left() + 5.0), track.max.y)), 2.5, glass::ACCENT_LIGHT);
        // checkpoint marks above the bar
        let hover = resp.hover_pos();
        let mut near: Option<(usize, f32)> = None;
        for (i, c) in cps.iter().enumerate() {
            let x = x_of(c.t);
            let d = hover.map_or(f32::MAX, |h| (h.x - x).abs());
            if d < 7.0 && near.is_none_or(|n| d < n.1) {
                near = Some((i, d));
            }
        }
        for (i, c) in cps.iter().enumerate() {
            let x = x_of(c.t);
            let hot = near.is_some_and(|n| n.0 == i);
            let col = if hot { Color32::WHITE } else { Color32::from_rgb(255, 214, 102) };
            let top = bar.top() + 1.0;
            p.add(egui::Shape::convex_polygon(vec![egui::pos2(x - 5.0, top), egui::pos2(x + 5.0, top), egui::pos2(x, top + 7.0)], col, egui::Stroke::NONE));
            p.vline(x, egui::Rangef::new(top + 6.0, y + 4.0), egui::Stroke::new(1.5, col.gamma_multiply(0.8)));
            if cps.len() <= 20 {
                p.text(egui::pos2(x, bar.bottom() - 1.0), egui::Align2::CENTER_BOTTOM, format!("{}", i + 1), egui::FontId::proportional(9.5), col.gamma_multiply(0.85));
            }
        }
        if resp.hovered() || resp.dragged() {
            p.circle_filled(egui::pos2(xp, y), 7.0, Color32::WHITE);
        }
        if let (Some((i, _)), true) = (near, self.bar_seek_drag.is_none()) {
            let c = &cps[i];
            let name = if c.name.is_empty() { format!("Checkpoint {}", i + 1) } else { c.name.clone() };
            resp.clone().on_hover_text(format!("{name} · {} (click to jump)", mmss_tenths(c.t)));
        } else if let Some(h) = hover {
            resp.clone().on_hover_text(mmss_tenths(t_of(h.x)));
        }
        // a click on a mark jumps to it exactly; elsewhere, to that point
        if resp.clicked() {
            let target = match near {
                Some((i, _)) => cps[i].t,
                None => resp.interact_pointer_pos().map_or(t.pos, |p| t_of(p.x)),
            };
            acts.push(UiAction::TutorialSeek(target, true));
        }
        if resp.dragged() {
            if let Some(pp) = resp.interact_pointer_pos() {
                let tt = t_of(pp.x);
                if self.bar_seek_drag.is_none_or(|old| (old - tt).abs() > 0.03) {
                    acts.push(UiAction::TutorialSeek(tt, false));
                }
                self.bar_seek_drag = Some(tt);
            }
        }
        if resp.drag_stopped() {
            if let Some(tt) = self.bar_seek_drag.take() {
                acts.push(UiAction::TutorialSeek(tt, true));
            }
        }
        if !resp.dragged() && !resp.drag_stopped() {
            self.bar_seek_drag = None;
        }
    }

    /// Lining up by hand: the whole video above the keys, with three lines to drag onto its keyboard.
    fn line_up(&mut self, ctx: &egui::Context, s: &mut Settings, t: &TutorialView, acts: &mut Vec<UiAction>) {
        let prefs = s.tutorial.videos.entry(t.path.clone()).or_default();
        let vr = t.video_rect;
        let k = prefs.keys.get_or_insert(DEFAULT_KEYS);
        egui::Area::new(egui::Id::unique("tut-lineup")).fixed_pos(vr.min).order(egui::Order::Middle).constrain(false).show(ctx, |ui| {
            let (_, _) = ui.allocate_exact_size(vr.size(), egui::Sense::hover());
            let px = |f: f32| vr.left() + f * vr.width();
            let py = |f: f32| vr.top() + f * vr.height();
            let accent = Color32::from_rgb(255, 214, 102);
            ui.painter().rect_stroke(vr, 4.0, egui::Stroke::new(1.0, glass::tint(60)), egui::StrokeKind::Outside);
            // shade what isn't the keyboard
            let kb = egui::Rect::from_min_max(egui::pos2(px(k.left), py(k.top)), egui::pos2(px(k.right), vr.bottom()));
            ui.painter().rect_stroke(kb, 0.0, egui::Stroke::new(1.0, accent.gamma_multiply(0.5)), egui::StrokeKind::Middle);
            let ktop = k.top;
            let drag_line = |ui: &mut Ui, id: &str, vertical: bool, v: &mut f32, label: &str| {
                let (rect, cur) = if vertical {
                    (egui::Rect::from_center_size(egui::pos2(px(*v), (py(ktop) + vr.bottom()) / 2.0), egui::vec2(14.0, vr.bottom() - py(ktop) + 30.0)), egui::CursorIcon::ResizeHorizontal)
                } else {
                    (egui::Rect::from_center_size(egui::pos2(vr.center().x, py(*v)), egui::vec2(vr.width() + 20.0, 14.0)), egui::CursorIcon::ResizeVertical)
                };
                let r = ui.interact(rect, egui::Id::unique(("tut-line", id)), egui::Sense::drag()).on_hover_cursor(cur);
                if r.dragged() {
                    if let Some(pp) = r.interact_pointer_pos() {
                        *v = if vertical { (pp.x - vr.left()) / vr.width() } else { (pp.y - vr.top()) / vr.height() };
                        *v = v.clamp(-0.2, 1.2);
                    }
                }
                let col = if r.hovered() || r.dragged() { Color32::WHITE } else { accent };
                let p = ui.painter();
                // labels on a dark pill, readable over any video
                let tag = |pos: egui::Pos2, align: egui::Align2| {
                    let g = p.layout_no_wrap(label.to_string(), glass::semibold(12.5), col);
                    let r = align.anchor_size(pos, g.size()).expand2(egui::vec2(7.0, 3.0));
                    p.rect_filled(r, 8.0, Color32::from_black_alpha(190));
                    p.galley(r.min + egui::vec2(7.0, 3.0), g, col);
                };
                if vertical {
                    let x = px(*v);
                    let hy = py(ktop) - 24.0;
                    p.vline(x, egui::Rangef::new(hy, vr.bottom()), egui::Stroke::new(2.0, col));
                    p.circle_filled(egui::pos2(x, hy), 6.0, col);
                    if id == "left" {
                        tag(egui::pos2(x + 10.0, hy), egui::Align2::LEFT_CENTER);
                    } else {
                        tag(egui::pos2(x - 10.0, hy), egui::Align2::RIGHT_CENTER);
                    }
                } else {
                    let y = py(*v);
                    p.hline(egui::Rangef::new(vr.left() - 10.0, vr.right() + 10.0), y, egui::Stroke::new(2.0, col));
                    p.circle_filled(egui::pos2(vr.left() - 10.0, y), 6.0, col);
                    tag(egui::pos2(vr.center().x, y - 8.0), egui::Align2::CENTER_BOTTOM);
                }
            };
            let (lo, hi) = (note_name(k.lo), note_name(k.hi));
            drag_line(ui, "top", false, &mut k.top, "Top of the keys (where the notes land)");
            drag_line(ui, "left", true, &mut k.left, &format!("left edge of {lo}"));
            drag_line(ui, "right", true, &mut k.right, &format!("right edge of {hi}"));
            if k.right < k.left + 0.02 {
                k.right = k.left + 0.02;
            }
        });
        // instructions and key pickers above the video
        let r = egui::Area::new(egui::Id::unique("tut-lineup-card")).anchor(egui::Align2::CENTER_TOP, [vr.center().x - ctx.content_rect().center().x, (vr.top() - 4.0).max(8.0)]).pivot(egui::Align2::CENTER_BOTTOM).order(egui::Order::Foreground).show(ctx, |ui| {
            glass::glass_frame(16).inner_margin(egui::Margin::symmetric(16, 10)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Drag the lines onto the video's keyboard.").color(glass::INK));
                    ui.label(RichText::new("Lowest key").color(glass::DIM));
                    key_combo(ui, "tut-lo-card", &mut k.lo);
                    ui.label(RichText::new("highest").color(glass::DIM));
                    key_combo(ui, "tut-hi-card", &mut k.hi);
                    if k.hi <= k.lo {
                        k.hi = crate::tutorial::white_at_or_above(k.lo + 2);
                    }
                    if ui.add_enabled(!t.detecting, egui::Button::new(if t.detecting { "Finding..." } else { "Find it for me" })).clicked() {
                        acts.push(UiAction::TutorialDetect);
                    }
                    if glass::primary(ui, "Done").clicked() {
                        acts.push(UiAction::TutorialCalibrate(false));
                    }
                });
            })
        });
        self.glass.push((r.response.rect, 16.0));
    }
}

/// 83.4 -> "1:23.4"
pub(crate) fn mmss_tenths(t: f64) -> String {
    let t = t.max(0.0);
    let m = (t / 60.0).floor();
    format!("{}:{:04.1}", m as u64, t - m * 60.0)
}

#[cfg(test)]
mod tests {
    #[test]
    fn tenths() {
        assert_eq!(super::mmss_tenths(83.44), "1:23.4");
        assert_eq!(super::mmss_tenths(5.0), "0:05.0");
    }
}
