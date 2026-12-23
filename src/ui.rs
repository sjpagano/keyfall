//! In-app settings menu (egui). Every control edits `Settings` directly, so changes show up on the
//! next frame; the app auto-saves them to config.toml.

use crate::audio::AudioEngine;
use crate::glass::{self, toggle, Icon};
use crate::settings::Settings;
use egui::{Color32, RichText, Ui};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::time::Instant;

mod tutorial_ui;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Presets,
    Notes,
    Colors,
    Keyboard,
    Effects,
    Background,
    Sound,
    Devices,
    Video,
    Playback,
    Learn,
    Clips,
    Together,
    About,
    Scales,
    Videos,
    Drills,
}

const TABS: [(Tab, &str); 17] = [
    (Tab::Presets, "Looks"),
    (Tab::Notes, "Notes"),
    (Tab::Colors, "Colors"),
    (Tab::Keyboard, "Keyboard"),
    (Tab::Effects, "Effects"),
    (Tab::Background, "Background"),
    (Tab::Playback, "Songs"),
    (Tab::Learn, "Learn"),
    (Tab::Scales, "Scales and chords"),
    (Tab::Drills, "Ear and reading"),
    (Tab::Videos, "Videos"),
    (Tab::Clips, "Clips"),
    (Tab::Together, "Play together"),
    (Tab::Sound, "Sound"),
    (Tab::Devices, "Devices"),
    (Tab::Video, "Display"),
    (Tab::About, "About"),
];

/// The menu's rail: (name, icon, its pages). Pages after the first show as tabs under the title.
const GROUPS: [(&str, Icon, &[Tab]); 7] = [
    ("Looks", Icon::Look, &[Tab::Presets, Tab::Notes, Tab::Colors, Tab::Keyboard, Tab::Effects, Tab::Background]),
    ("Songs", Icon::Song, &[Tab::Playback]),
    ("Learn", Icon::Learn, &[Tab::Learn, Tab::Videos, Tab::Scales, Tab::Drills]),
    ("Clips", Icon::Clip, &[Tab::Clips]),
    ("Together", Icon::People, &[Tab::Together]),
    ("Sound", Icon::Sound, &[Tab::Sound, Tab::Devices]),
    ("Settings", Icon::Gear, &[Tab::Video, Tab::About]),
];
const PANEL_W: f32 = 560.0;
const RAIL_W: f32 = 80.0;

fn chip_name(t: Tab) -> &'static str {
    match t {
        Tab::Presets => "Gallery",
        Tab::Keyboard => "Keys",
        Tab::Learn => "Songs",
        _ => tab_name(t),
    }
}

/// 1.0 -> "1", 0.75 -> "0.75"
fn trim_num(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

const PANEL_BG: Color32 = Color32::from_rgb(13, 12, 22);

fn tab_name(t: Tab) -> &'static str {
    TABS.iter().find(|x| x.0 == t).map_or("", |x| x.1)
}

#[derive(Clone, Copy)]
enum Pick {
    Pack,
    LearnFile,
    Soundfont,
    Midi,
    Image,
    Folder,
    Video,
}

pub enum UiAction {
    ApplyPreset(usize),
    SavePreset(String),
    ResetDefaults,
    OpenMidi(PathBuf),
    PlayPause,
    StopSong,
    SeekTo(f64),
    ToggleRecord,
    RescanMidi,
    OpenFolder(PathBuf),
    /// Practice loop from A to B seconds (B <= A clears it).
    SetLoop(f64, f64),
    StartExport,
    /// a vertical video with hands, of the open song
    MakeShort,
    MakeShorts(Vec<PathBuf>),
    CancelExport,
    FindFfmpeg,
    DownloadFfmpeg,
    TakeClip,
    ReviewTake,
    ClipSelect(f64, f64),
    ClipSave,
    ClipPlay,
    ClipLearn,
    ClipExport,
    ClipDiscard,
    CheckUpdates,
    InstallUpdate,
    SkipUpdate,
    DownloadSound,
    DismissWelcome,
    OpenUrl(String),
    /// open a song for learning: loaded and paused, ready to start
    LearnSong(PathBuf),
    /// open a song to listen to (learning off)
    ListenSong(PathBuf),
    TogetherHost,
    TogetherJoin,
    TogetherLeave,
    /// start the scale / arpeggio run over
    PracticeRestart,
    /// a button on the drill card
    Drill(crate::drills_ui::DrillAct),
    /// play the pedaling example: changed (true), held down (false) or stop
    PedalDemo(Option<bool>),
    /// play the half pedaling example: with half the pedal (true), all of it (false) or stop
    HalfDemo(Option<bool>),
    /// learn from a tutorial video file
    TutorialOpen(PathBuf),
    /// fetch a tutorial video from a link, then open it
    TutorialFetch(String),
    TutorialCancelFetch,
    TutorialClose,
    TutorialPlayPause,
    /// jump in the video (seconds; false while still dragging along the bar)
    TutorialSeek(f64, bool),
    TutorialAddCheckpoint,
    TutorialLoop,
    /// look for the keyboard in the video again
    TutorialDetect,
    /// line up the keyboard by hand on/off
    TutorialCalibrate(bool),
}

/// The open tutorial video, for the menu and its play bar.
pub struct TutorialView {
    pub path: String,
    pub title: String,
    pub pos: f64,
    pub duration: f64,
    pub playing: bool,
    pub loading_sound: bool,
    pub no_sound: bool,
    pub detecting: bool,
    /// the whole video is shown (fitted above the keys) to line the keyboard up by hand
    pub calibrating: bool,
    /// where the fitted video is (points)
    pub video_rect: egui::Rect,
    pub loop_range: Option<(f64, f64)>,
    /// a jump is waiting for its first picture
    pub busy: bool,
}

/// Update / download state for the menu.
#[derive(Default)]
pub struct UpdateView {
    /// a newer version: (version, release notes)
    pub available: Option<(String, String)>,
    pub checking: bool,
    /// download/install progress 0..1
    pub progress: Option<f32>,
    pub msg: String,
}

/// What the Clips tab needs to draw a clip's timeline.
pub struct ClipView {
    /// (start, end, pitch, velocity) in seconds from the clip's start
    pub notes: std::sync::Arc<Vec<(f64, f64, u8, u8)>>,
    pub length: f64,
    pub sel: (f64, f64),
}

pub struct UiInfo {
    /// top and bottom of the window area that the keyboard leaves free, in points
    pub free: (f32, f32),
    /// preview pictures of the looks
    pub thumbs: std::collections::HashMap<PathBuf, egui::TextureId>,
    pub presets: Vec<String>,
    pub active_preset: Option<usize>,
    pub midi_connected: Vec<String>,
    pub audio_status: String,
    pub audio_loading: bool,
    pub sample_rate: u32,
    pub gpu: String,
    pub present_mode: String,
    pub fps: f64,
    pub latency_ms: f64,
    pub song: Option<(String, f64, f64, bool)>,
    /// name of the last MIDI file opened, even after it finished
    pub last_song: Option<String>,
    pub clip: Option<ClipView>,
    pub clip_msg: String,
    pub recording: bool,
    pub base_dir: PathBuf,
    /// video export in progress: (0..1, status)
    pub export: Option<(f32, String)>,
    pub export_msg: String,
    /// songs still waiting to be made into Shorts
    pub shorts_waiting: usize,
    pub ffmpeg: Option<String>,
    pub ffmpeg_busy: bool,
    pub preset_paths: Vec<PathBuf>,
    pub update: UpdateView,
    /// a piano sound is set up
    pub have_sound: bool,
    /// piano sound download progress 0..1
    pub sound_progress: Option<f32>,
    pub sound_msg: String,
    /// short message to show on screen (text, seconds since)
    pub toast: Option<(String, f32)>,
    pub show_welcome: bool,
    /// the Play together room
    pub together: crate::net::View,
    /// name tags over keys friends just pressed: (name, color, x, y of the keyboard edge, age s)
    pub tags: Vec<(String, [u8; 3], f32, f32, f32)>,
    /// the keyboard is at the bottom (tags rise up from it)
    pub keys_bottom: bool,
    /// two players struck keys together: (x1, y1, color1, x2, y2, color2, age s)
    pub harmony: Vec<(f32, f32, [u8; 3], f32, f32, [u8; 3], f32)>,
    /// a friend's note landing: (x, y of their keyboard edge, color, age s, one-way delay ms)
    pub ripples: Vec<(f32, f32, [u8; 3], f32, f32)>,
    /// stacked pianos: (player, color, top of their band in points)
    pub band_labels: Vec<(String, [u8; 3], f32)>,
    /// the chord wheel and scale practice
    pub theory: crate::practice_ui::TheoryView,
    /// the ear or sight-reading drill that's on
    pub drill: Option<crate::drills_ui::DrillView>,
    pub tutorial: Option<TutorialView>,
    /// fetching a video from a link: (status, progress)
    pub fetch: Option<(String, Option<f32>)>,
    pub fetch_msg: String,
}

pub struct SettingsPanel {
    pub open: bool,
    /// where the frosted-glass areas are this frame (rect, corner radius), for the renderer to blur
    pub glass: Vec<(egui::Rect, f32)>,
    /// the look gallery is on screen (so its previews should be made)
    pub want_thumbs: bool,
    /// fitting a continuous pedal
    pub pedal_cal: Option<crate::half::Calibration>,
    /// the drill that's on: "ear", "read" or "" (never saved, so it doesn't start by itself)
    pub drill: String,
    /// the keyboard shortcuts card is open
    pub show_keys: bool,
    song_bar_hover: bool,
    library: Option<Vec<crate::library::Entry>>,
    lib_query: String,
    bar_seek_drag: Option<f64>,
    clip_drag: Option<f64>,
    tab: Tab,
    midi_inputs: Vec<String>,
    midi_outputs: Vec<String>,
    audio_outputs: Vec<String>,
    soundfonts: Vec<String>,
    scanned_devices: bool,
    scanned_fonts: bool,
    preset_name: String,
    pick_rx: Option<Receiver<(Pick, Option<PathBuf>)>>,
    last_mouse_move: Instant,
    started: Instant,
    seek_drag: Option<f64>,
    /// preset file -> colors for its card
    swatches: std::collections::HashMap<PathBuf, Vec<Color32>>,
}

impl SettingsPanel {
    pub fn new() -> Self {
        Self {
            open: false,
            glass: Vec::new(),
            want_thumbs: false,
            show_keys: false,
            song_bar_hover: false,
            library: None,
            lib_query: String::new(),
            bar_seek_drag: None,
            tab: Tab::Presets,
            clip_drag: None,
            midi_inputs: vec![],
            midi_outputs: vec![],
            audio_outputs: vec![],
            soundfonts: vec![],
            scanned_devices: false,
            scanned_fonts: false,
            preset_name: String::new(),
            pick_rx: None,
            last_mouse_move: Instant::now(),
            started: Instant::now(),
            seek_drag: None,
            swatches: Default::default(),
            drill: String::new(),
            pedal_cal: None,
        }
    }

    /// Select a tab by (case-insensitive) name prefix; used by the --tab flag.
    pub fn set_tab(&mut self, name: &str) {
        let n = name.to_lowercase();
        if let Some((t, _)) = TABS.iter().find(|(_, l)| l.to_lowercase().starts_with(&n)) {
            self.tab = *t;
        }
    }

    /// Read the song folders again (after a pack was added).
    pub fn rescan_library(&mut self) {
        self.library = None;
    }

    pub fn mouse_moved(&mut self) {
        self.last_mouse_move = Instant::now();
    }

    pub fn style(ctx: &egui::Context) {
        glass::install_fonts(ctx);
        let mut v = egui::Visuals::dark();
        v.panel_fill = PANEL_BG;
        v.window_fill = Color32::from_rgb(28, 24, 58);
        v.window_stroke = glass::glass_stroke();
        v.window_corner_radius = egui::CornerRadius::same(14);
        v.window_shadow = egui::Shadow { offset: [0, 10], blur: 30, spread: 0, color: Color32::from_black_alpha(110) };
        v.popup_shadow = v.window_shadow;
        v.menu_corner_radius = egui::CornerRadius::same(12);
        v.extreme_bg_color = Color32::from_rgba_unmultiplied(6, 4, 20, 150);
        v.faint_bg_color = glass::tint(8);
        v.selection.bg_fill = Color32::from_rgb(98, 80, 220);
        v.selection.stroke = egui::Stroke::new(1.0, glass::ACCENT_LIGHT);
        v.hyperlink_color = glass::ACCENT_LIGHT;
        v.slider_trailing_fill = true;
        v.text_cursor.stroke = egui::Stroke::new(2.0, glass::ACCENT_LIGHT);
        let r = egui::CornerRadius::same(10);
        let w = &mut v.widgets;
        let none = egui::Stroke::NONE;
        w.noninteractive.bg_fill = glass::tint(8);
        w.noninteractive.weak_bg_fill = glass::tint(8);
        w.noninteractive.bg_stroke = egui::Stroke::new(1.0, glass::tint(16));
        w.noninteractive.fg_stroke = egui::Stroke::new(1.0, Color32::from_rgb(206, 203, 230));
        w.inactive.bg_fill = glass::tint(26);
        w.inactive.weak_bg_fill = glass::tint(18);
        w.inactive.fg_stroke = egui::Stroke::new(1.0, Color32::from_rgb(232, 230, 250));
        w.inactive.bg_stroke = none;
        w.hovered.bg_fill = glass::tint(40);
        w.hovered.weak_bg_fill = glass::tint(30);
        w.hovered.bg_stroke = egui::Stroke::new(1.0, glass::tint(40));
        w.hovered.fg_stroke = egui::Stroke::new(1.5, Color32::WHITE);
        w.active.bg_fill = Color32::from_rgba_unmultiplied(139, 123, 255, 120);
        w.active.weak_bg_fill = Color32::from_rgba_unmultiplied(139, 123, 255, 90);
        w.active.bg_stroke = egui::Stroke::new(1.0, glass::ACCENT);
        w.open.weak_bg_fill = glass::tint(30);
        w.open.bg_stroke = egui::Stroke::new(1.0, glass::tint(40));
        for x in [&mut w.noninteractive, &mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
            x.corner_radius = r;
            x.expansion = 0.0;
        }
        ctx.set_visuals(v);
        ctx.global_style_mut(|st| {
            st.spacing.item_spacing = egui::vec2(8.0, 8.0);
            st.spacing.button_padding = egui::vec2(14.0, 7.0);
            st.spacing.interact_size.y = 30.0;
            st.spacing.slider_width = 190.0;
            st.spacing.combo_height = 320.0;
            st.spacing.scroll = egui::style::ScrollStyle { bar_width: 6.0, floating: true, ..egui::style::ScrollStyle::floating() };
            use egui::{FontId, TextStyle};
            st.text_styles.insert(TextStyle::Body, FontId::proportional(14.5));
            st.text_styles.insert(TextStyle::Button, FontId::proportional(14.5));
            st.text_styles.insert(TextStyle::Heading, glass::semibold(22.0));
            st.text_styles.insert(TextStyle::Small, FontId::proportional(12.0));
            st.text_styles.insert(TextStyle::Monospace, FontId::monospace(12.5));
        });
    }

    fn pick(&mut self, what: Pick) {
        if self.pick_rx.is_some() {
            return;
        }
        let (tx, rx) = channel();
        self.pick_rx = Some(rx);
        std::thread::spawn(move || {
            let d = rfd::FileDialog::new();
            let d = match what {
                Pick::Soundfont => d.add_filter("SoundFont", &["sf2"]).set_title("Choose a SoundFont"),
                Pick::Midi | Pick::LearnFile => d.add_filter("Song (MIDI or MusicXML)", &["mid", "midi", "kar", "musicxml", "mxl", "xml"]).set_title("Open a song"),
                Pick::Image => d
                    .add_filter("Picture or video", &["png", "jpg", "jpeg", "webp", "bmp", "mp4", "mov", "m4v", "webm", "mkv", "avi", "gif", "wmv"])
                    .set_title("Background picture or video"),
                Pick::Folder => d.set_title("Add a folder of songs"),
                Pick::Pack => d.add_filter("Song pack", &["zip"]).set_title("Add a song pack"),
                Pick::Video => d.add_filter("Video", &["mp4", "mkv", "webm", "mov", "m4v", "avi", "wmv", "flv"]).set_title("Open a tutorial video"),
            };
            let picked = if matches!(what, Pick::Folder) { d.pick_folder() } else { d.pick_file() };
            let _ = tx.send((what, picked));
        });
    }

    fn scan_devices(&mut self) {
        self.midi_inputs = midir::MidiInput::new("piano-viz-list")
            .map(|m| m.ports().iter().filter_map(|p| m.port_name(p).ok()).collect())
            .unwrap_or_default();
        self.midi_outputs = midir::MidiOutput::new("piano-viz-list")
            .map(|m| m.ports().iter().filter_map(|p| m.port_name(p).ok()).collect())
            .unwrap_or_default();
        self.audio_outputs = AudioEngine::list_outputs();
        self.scanned_devices = true;
    }

    fn scan_soundfonts(&mut self, s: &Settings, base: &Path) {
        let mut dirs: Vec<PathBuf> = vec![
            base.join("soundfonts"),
            PathBuf::from(r"C:\Program Files\SeeMusic\SeeMusic_Data\StreamingAssets\sample soundfonts"),
        ];
        if let Some(p) = Path::new(&s.audio.soundfont).parent() {
            dirs.push(p.to_path_buf());
        }
        let mut found: Vec<String> = vec![];
        for d in dirs {
            if let Ok(rd) = std::fs::read_dir(&d) {
                for e in rd.flatten() {
                    let p = e.path();
                    if p.extension().map(|x| x.eq_ignore_ascii_case("sf2")).unwrap_or(false) {
                        found.push(p.to_string_lossy().into_owned());
                    }
                }
            }
        }
        for r in &s.audio.recent_soundfonts {
            found.push(r.clone());
        }
        if !s.audio.soundfont.is_empty() {
            found.push(s.audio.soundfont.clone());
        }
        let mut seen = std::collections::HashSet::new();
        found.retain(|f| seen.insert(f.to_lowercase()));
        found.sort_by_key(|f| file_name(f).to_lowercase());
        self.soundfonts = found;
        self.scanned_fonts = true;
    }

    /// Draw the menu (or the small corner button when closed). Returns actions for the app.
    pub fn draw(&mut self, root: &mut Ui, s: &mut Settings, info: &UiInfo) -> Vec<UiAction> {
        let _ = &info.base_dir;
        let mut acts = Vec::new();
        glass::set_clarity(s.display.glass_clarity);
        self.glass.clear();
        self.want_thumbs = false;

        // finished file dialogs
        if let Some(rx) = &self.pick_rx {
            if let Ok((what, path)) = rx.try_recv() {
                self.pick_rx = None;
                if let Some(p) = path {
                    let ps = p.to_string_lossy().into_owned();
                    match what {
                        Pick::Soundfont => set_soundfont(s, &ps),
                        Pick::Midi => acts.push(UiAction::ListenSong(p)),
                        Pick::Pack => acts.push(UiAction::OpenMidi(p)),
                        Pick::LearnFile => acts.push(UiAction::LearnSong(p)),
                        Pick::Image => s.background.image = ps,
                        Pick::Video => acts.push(UiAction::TutorialOpen(p)),
                        Pick::Folder => {
                            if !s.library.folders.contains(&ps) {
                                s.library.folders.push(ps);
                            }
                            self.library = None;
                        }
                    }
                    self.scanned_fonts = false;
                }
            }
        }

        let ctx = root.ctx().clone();
        let _ = root;
        let scr = ctx.content_rect();
        let panel = self.panel_rect(scr, info);
        // on-screen notes: export progress, update offer, short messages
        let shift = if self.open { -(scr.right() - panel.left()) / 2.0 } else { 0.0 };
        egui::Area::new(egui::Id::unique("top-center")).anchor(egui::Align2::CENTER_TOP, [shift, if info.tutorial.is_some() { 90.0 } else { 18.0 }]).interactable(false).show(&ctx, |ui| {
            ui.vertical_centered(|ui| {
                if let (Some((p, msg)), false) = (&info.export, self.open) {
                    let r = glass::glass_frame(16).inner_margin(egui::Margin::same(16)).show(ui, |ui| {
                        ui.set_width(360.0);
                        ui.label(RichText::new(if info.shorts_waiting > 0 { format!("Making videos ({} more to go)", info.shorts_waiting) } else { "Making a video".into() }).font(glass::semibold(15.0)).color(glass::INK));
                        ui.add(egui::ProgressBar::new(*p).show_percentage().fill(glass::ACCENT));
                        ui.label(RichText::new(msg).color(glass::DIM));
                    });
                    self.glass.push((r.response.rect, 16.0));
                }
                if let Some((text, age)) = &info.toast {
                    let a = (1.0 - (age - 2.2).max(0.0) / 0.4).clamp(0.0, 1.0);
                    if a > 0.0 {
                        let r = egui::Frame::new()
                            .fill(Color32::from_rgba_unmultiplied(20, 17, 46, (235.0 * a) as u8))
                            .stroke(egui::Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, (30.0 * a) as u8)))
                            .corner_radius(egui::CornerRadius::same(20))
                            .inner_margin(egui::Margin::symmetric(18, 9))
                            .show(ui, |ui| {
                                ui.add(
                                    egui::Label::new(RichText::new(text).size(15.0).color(Color32::from_rgba_unmultiplied(236, 235, 255, (255.0 * a) as u8)))
                                        .wrap_mode(egui::TextWrapMode::Extend),
                                );
                            });
                        if a > 0.5 {
                            self.glass.push((r.response.rect, 20.0));
                        }
                    }
                }
            });
        });
        together_overlay(&ctx, info, shift);
        self.theory_overlay(&ctx, s, info, panel, &mut acts);
        if info.show_welcome && !self.open {
            self.welcome(&ctx, s, info, &mut acts);
        }
        if self.show_keys {
            self.keys_card(&ctx, shift);
        }
        let recent = self.last_mouse_move.elapsed().as_secs_f32() < 2.5 || self.started.elapsed().as_secs_f32() < 6.0;
        let welcome = (info.show_welcome && !self.open) || self.show_keys;
        if info.tutorial.is_some() && !welcome {
            self.tutorial_overlay(&ctx, scr, panel, s, info, &mut acts, recent);
        } else if let (Some(song), false) = (&info.song, welcome) {
            if recent || self.song_bar_hover || !song.3 || self.open {
                self.play_dock(&ctx, scr, panel, s, info, &mut acts);
            } else {
                self.song_bar_hover = false;
            }
        } else {
            self.song_bar_hover = false;
        }
        if !self.open {
            let update = info.update.available.is_some();
            if recent || update {
                egui::Area::new(egui::Id::unique("menu-button")).anchor(egui::Align2::RIGHT_TOP, [-18.0, 18.0]).show(&ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        if let Some((v, _)) = &info.update.available {
                            let b = glass::pill_button(ui, None, &format!("Update to {v}"), true);
                            if b.clone().on_hover_text("A new version is ready to download").clicked() {
                                self.open = true;
                                self.tab = Tab::About;
                            }
                        }
                        if recent {
                            let b = glass::pill_button(ui, Some(Icon::Menu), "Menu", false);
                            self.glass.push((b.rect, 20.0));
                            if b.on_hover_text("Tab").clicked() {
                                self.open = true;
                            }
                        }
                    });
                });
            }
            return acts;
        }

        egui::Area::new(egui::Id::unique("glass-panel")).fixed_pos(panel.min).constrain(false).show(&ctx, |ui| {
            let (r, _) = ui.allocate_exact_size(panel.size(), egui::Sense::click_and_drag());
            self.glass.push((r, 20.0));
            let p = ui.painter();
            glass::paint_glass(p, r, 20.0);
            // icon rail
            let rail = egui::Rect::from_min_size(r.min, egui::vec2(RAIL_W, r.height()));
            p.rect_filled(rail, egui::CornerRadius { nw: 20, sw: 20, ne: 0, se: 0 }, Color32::from_black_alpha(28));
            p.vline(rail.right(), rail.y_range(), egui::Stroke::new(1.0, glass::tint(14)));
            p.text(egui::pos2(rail.center().x, rail.bottom() - 16.0), egui::Align2::CENTER_CENTER, format!("v{}", crate::appinfo::VERSION), egui::FontId::proportional(11.0), glass::FAINT);
            {
                let kr = egui::Rect::from_center_size(egui::pos2(rail.center().x, rail.bottom() - 50.0), egui::vec2(34.0, 34.0));
                let kb = ui.interact(kr, ui.scope_id().with("keys-help"), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Keyboard shortcuts (?)");
                let p = ui.painter();
                p.circle_stroke(kr.center(), 13.0, egui::Stroke::new(1.5, if kb.hovered() { glass::INK } else { glass::DIM }));
                p.text(kr.center(), egui::Align2::CENTER_CENTER, "?", glass::semibold(15.0), if kb.hovered() { glass::INK } else { glass::DIM });
                if kb.clicked() {
                    self.show_keys = !self.show_keys;
                }
            }
            let mut y = rail.top() + 14.0;
            for (name, ic, tabs) in GROUPS {
                let ir = egui::Rect::from_min_size(egui::pos2(rail.left() + 8.0, y), egui::vec2(RAIL_W - 16.0, 60.0));
                let resp = ui.interact(ir, egui::Id::unique(("rail", name)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                let on = tabs.contains(&self.tab);
                if resp.clicked() && !on {
                    self.tab = tabs[0];
                }
                let p = ui.painter();
                if on {
                    p.rect_filled(ir, 14.0, Color32::from_rgba_unmultiplied(139, 123, 255, 46));
                } else if resp.hovered() {
                    p.rect_filled(ir, 14.0, glass::tint(12));
                }
                let col = if on { glass::ACCENT_LIGHT } else if resp.hovered() { glass::INK } else { glass::DIM };
                glass::icon(p, ic, egui::pos2(ir.center().x, ir.top() + 22.0), 22.0, col);
                let tcol = if on { glass::INK } else { col };
                p.text(egui::pos2(ir.center().x, ir.top() + 46.0), egui::Align2::CENTER_CENTER, name, if on { glass::semibold(11.5) } else { egui::FontId::proportional(11.5) }, tcol);
                y += 66.0;
            }
            // content
            let content = egui::Rect::from_min_max(egui::pos2(rail.right() + 20.0, r.top() + 16.0), egui::pos2(r.right() - 8.0, r.bottom() - 6.0));
            let mut cui = ui.new_child(egui::UiBuilder::new().max_rect(content).layout(egui::Layout::top_down(egui::Align::Min)));
            let ui = &mut cui;
            let group = GROUPS.iter().find(|g| g.2.contains(&self.tab)).copied().unwrap_or(GROUPS[0]);
            ui.horizontal(|ui| {
                ui.set_min_height(34.0);
                ui.label(RichText::new(group.0).font(glass::semibold(22.0)).color(glass::INK));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(6.0);
                    if glass::icon_button(ui, Icon::Close, 34.0, "Close (Tab or Esc)").clicked() {
                        self.open = false;
                    }
                });
            });
            if group.2.len() > 1 {
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                    for &t in group.2 {
                        if glass::chip(ui, chip_name(t), self.tab == t).clicked() {
                            self.tab = t;
                        }
                    }
                });
            }
            ui.add_space(4.0);
            egui::ScrollArea::vertical().id_salt(("panel-scroll", tab_name(self.tab))).auto_shrink([false, false]).show(ui, |ui| {
                egui::Frame::new().inner_margin(egui::Margin { left: 0, right: 16, top: 0, bottom: 24 }).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    match self.tab {
                        Tab::Presets => self.tab_presets(ui, s, info, &mut acts),
                        Tab::Notes => tab_notes(ui, s),
                        Tab::Colors => tab_colors(ui, s),
                        Tab::Keyboard => tab_keyboard(ui, s),
                        Tab::Effects => tab_effects(ui, s),
                        Tab::Background => self.tab_background(ui, s),
                        Tab::Sound => self.tab_sound(ui, s, info, &mut acts),
                        Tab::Devices => self.tab_devices(ui, s, info, &mut acts),
                        Tab::Video => tab_video(ui, s, info),
                        Tab::Playback => self.tab_playback(ui, s, info, &mut acts),
                        Tab::Learn => self.tab_learn(ui, s, info, &mut acts),
                        Tab::Clips => self.tab_clips(ui, s, info, &mut acts),
                        Tab::Together => tab_together(ui, s, info, &mut acts),
                        Tab::Scales => crate::practice_ui::tab_scales(ui, s, info, &mut self.pedal_cal, &mut acts),
                        Tab::Drills => self.tab_drills(ui, s),
                        Tab::Videos => self.tab_videos(ui, s, info, &mut acts),
                        Tab::About => tab_about(ui, info, s, &mut acts),
                    }
                });
            });
        });
        acts
    }

    /// Where the menu floats: top right, ending above the keyboard when there is room.
    fn panel_rect(&self, scr: egui::Rect, info: &UiInfo) -> egui::Rect {
        let (ft, fb) = info.free;
        let (mut top, mut bottom) = (ft.max(scr.top()) + 16.0, fb.min(scr.bottom()) - 14.0);
        if bottom - top < 420.0 {
            top = scr.top() + 16.0;
            bottom = scr.bottom() - 16.0;
        }
        let w = PANEL_W.min(scr.width() - 32.0);
        egui::Rect::from_min_max(egui::pos2(scr.right() - 16.0 - w, top), egui::pos2(scr.right() - 16.0, bottom))
    }

    /// The song controls: a glass bar floating just above the keys.
    fn play_dock(&mut self, ctx: &egui::Context, scr: egui::Rect, panel: egui::Rect, s: &mut Settings, info: &UiInfo, acts: &mut Vec<UiAction>) {
        let Some((name, pos, dur, playing)) = &info.song else { return };
        let right = if self.open { panel.left() - 16.0 } else { scr.right() };
        let avail = right - scr.left();
        if avail < 380.0 {
            return;
        }
        let w = (avail - 40.0).min(640.0);
        let (ft, fb) = info.free;
        let bottom = if fb - ft > 200.0 { fb - 16.0 } else { scr.bottom() - 16.0 };
        let h = 64.0;
        let min = egui::pos2(scr.left() + (avail - w) / 2.0, bottom - h);
        let r = egui::Area::new(egui::Id::unique("play-dock")).fixed_pos(min).constrain(false).show(ctx, |ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::click_and_drag());
            self.glass.push((r, 32.0));
            let p = ui.painter();
            glass::paint_glass(p, r, 32.0);
            // play / pause
            let pc = egui::pos2(r.left() + 34.0, r.center().y);
            let pr = egui::Rect::from_center_size(pc, egui::vec2(44.0, 44.0));
            let pb = ui.interact(pr, egui::Id::unique("dock-play"), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Space");
            let p = ui.painter();
            p.circle_filled(pc, if pb.hovered() { 23.0 } else { 22.0 }, Color32::WHITE);
            glass::icon(p, if *playing { Icon::Pause } else { Icon::Play }, pc + egui::vec2(if *playing { 0.0 } else { 1.5 }, 0.0), 22.0, Color32::from_rgb(20, 16, 44));
            if pb.clicked() {
                acts.push(UiAction::PlayPause);
            }
            // right side: speed, learn, stop
            let mut x = r.right() - 14.0;
            let stop = egui::Rect::from_center_size(egui::pos2(x - 17.0, r.center().y), egui::vec2(34.0, 34.0));
            x = stop.left() - 6.0;
            if ui.put(stop, |ui: &mut Ui| glass::icon_button(ui, Icon::Stop, 34.0, "Stop")).clicked() {
                acts.push(UiAction::StopSong);
            }
            let learn_on = s.learn.mode != "off";
            let lw = 68.0;
            let lr = egui::Rect::from_min_size(egui::pos2(x - lw, r.center().y - 15.0), egui::vec2(lw, 30.0));
            x = lr.left() - 6.0;
            let lb = ui.put(lr, |ui: &mut Ui| glass::chip(ui, "Learn", learn_on && self.open && self.tab == Tab::Learn)).on_hover_text("Practice this song");
            if lb.clicked() {
                self.open = !(self.open && self.tab == Tab::Learn);
                self.tab = Tab::Learn;
            }
            let sp = s.playback.speed;
            let sw = 58.0;
            let sr = egui::Rect::from_min_size(egui::pos2(x - sw, r.center().y - 15.0), egui::vec2(sw, 30.0));
            x = sr.left() - 10.0;
            let label = format!("{}×", trim_num(sp));
            let sb = ui.put(sr, |ui: &mut Ui| glass::chip(ui, &label, false)).on_hover_text("Speed: click for faster, right-click for slower");
            const STEPS: [f64; 7] = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 2.0];
            if sb.clicked() {
                s.playback.speed = STEPS.iter().copied().find(|v| *v > sp + 0.001).unwrap_or(STEPS[STEPS.len() - 1]);
            }
            if sb.secondary_clicked() {
                s.playback.speed = STEPS.iter().rev().copied().find(|v| *v < sp - 0.001).unwrap_or(STEPS[0]);
            }
            // title, time and progress
            let tx = r.left() + 68.0;
            let title_w = ((x - tx) * 0.36).clamp(90.0, 190.0);
            let mut job = egui::text::LayoutJob::single_section(name.clone(), egui::TextFormat::simple(glass::semibold(14.5), glass::INK));
            job.wrap = egui::text::TextWrapping { max_width: title_w, max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
            let g = ui.fonts_mut(|f| f.layout_job(job));
            let shown = self.bar_seek_drag.unwrap_or(pos.clamp(0.0, dur.max(0.1)));
            ui.painter().galley(egui::pos2(tx, r.center().y - 18.0), g, glass::INK);
            ui.painter().text(egui::pos2(tx, r.center().y + 10.0), egui::Align2::LEFT_CENTER, format!("{} / {}", mmss(shown), mmss(*dur)), egui::FontId::proportional(12.5), glass::DIM);
            let bar_x = tx + title_w + 10.0;
            let bar = egui::Rect::from_min_max(egui::pos2(bar_x, r.center().y - 14.0), egui::pos2(x, r.center().y + 14.0));
            if bar.width() > 40.0 {
                let t = (pos.max(0.0) / dur.max(0.1)) as f32;
                let mut bui = ui.new_child(egui::UiBuilder::new().max_rect(bar));
                let (resp, held) = glass::progress(&mut bui, bar.width(), t);
                if let Some(h) = held {
                    self.bar_seek_drag = Some(h as f64 * dur);
                }
                if resp.drag_stopped() || resp.clicked() {
                    if let Some(h) = held {
                        acts.push(UiAction::SeekTo(h as f64 * dur));
                    }
                }
                if !resp.dragged() {
                    self.bar_seek_drag = None;
                }
            }
        });
        self.song_bar_hover = r.response.contains_pointer() || r.response.hovered();
    }

    /// Every keyboard shortcut on one card (the ? key).
    fn keys_card(&mut self, ctx: &egui::Context, shift: f32) {
        const KEYS: [(&str, &str); 13] = [
            ("Space", "Play or pause the song"),
            ("Left / Right", "Back or forward 5 seconds"),
            ("Home", "Back to the start of the song"),
            ("Up / Down", "Faster or slower falling notes"),
            ("Tab or F1", "Open or close the menu"),
            ("Esc", "Close the menu, this card, or fullscreen"),
            ("F11 or Alt+Enter", "Fullscreen"),
            ("F8", "Save the last stretch of your playing as a clip"),
            ("Enter", "Watch your last Learn take (on the results card)"),
            ("F2", "Computer keyboard plays notes on or off"),
            ("Z S X D C ...", "Lower octave of notes (computer keyboard on)"),
            ("Q 2 W 3 E ...", "Upper octave; Shift is the sustain pedal"),
            ("Page Up / Down", "Move the computer keyboard an octave"),
        ];
        let shown = egui::Window::new("keys")
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .anchor(egui::Align2::CENTER_TOP, [shift, 40.0])
            .fixed_size([540.0, 0.0])
            .frame(glass::glass_frame(22).fill(Color32::from_rgba_unmultiplied(24, 20, 54, 238)).inner_margin(egui::Margin::same(24)))
            .show(ctx, |ui| {
                ui.set_width(540.0);
                ui.spacing_mut().item_spacing.y = 5.0;
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Keyboard shortcuts").font(glass::semibold(22.0)).color(glass::INK));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if glass::icon_button(ui, Icon::Close, 32.0, "Close (Esc)").clicked() {
                            self.show_keys = false;
                        }
                    });
                });
                ui.add_space(10.0);
                for (k, what) in KEYS {
                    ui.horizontal(|ui| {
                        ui.allocate_ui_with_layout(egui::vec2(150.0, 26.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.set_min_width(150.0);
                            egui::Frame::new().fill(glass::tint(18)).corner_radius(7).inner_margin(egui::Margin::symmetric(8, 2)).show(ui, |ui| {
                                ui.label(RichText::new(k).font(glass::semibold(13.0)).color(glass::INK));
                            });
                        });
                        ui.label(RichText::new(what).color(glass::DIM));
                    });
                }
                ui.add_space(4.0);
                ui.label(RichText::new("Press ? to show or hide this card.").size(12.5).color(glass::FAINT));
            });
        if let Some(r) = shown {
            self.glass.push((r.response.rect, 22.0));
        }
    }

    /// First start: what the app does and how to begin.
    fn welcome(&mut self, ctx: &egui::Context, s: &mut Settings, info: &UiInfo, acts: &mut Vec<UiAction>) {
        let shown = egui::Window::new("welcome")
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, -30.0])
            .fixed_size([480.0, 0.0])
            .frame(glass::glass_frame(22).inner_margin(egui::Margin::same(30)))
            .show(ctx, |ui| {
                ui.label(RichText::new(format!("Welcome to {}", crate::appinfo::NAME)).font(glass::semibold(28.0)).color(glass::INK));
                ui.add_space(2.0);
                ui.label(RichText::new("Your playing, lit up.").size(15.5).color(glass::ACCENT_LIGHT));
                ui.add_space(18.0);
                let step = |ui: &mut Ui, n: &str, title: &str, body: &str| {
                    ui.horizontal_top(|ui| {
                        let (r, _) = ui.allocate_exact_size(egui::vec2(30.0, 30.0), egui::Sense::hover());
                        ui.painter().circle_filled(r.center(), 15.0, Color32::from_rgba_unmultiplied(139, 123, 255, 50));
                        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, n, glass::semibold(14.0), glass::ACCENT_LIGHT);
                        ui.add_space(6.0);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 3.0;
                            ui.add_space(4.0);
                            ui.label(RichText::new(title).font(glass::semibold(15.0)).color(glass::INK));
                            ui.label(RichText::new(body).size(13.5).color(glass::DIM));
                        });
                    });
                    ui.add_space(10.0);
                };
                step(ui, "1", "Plug in your MIDI keyboard", "It's picked up automatically. No keyboard? Play with your computer keys: Z S X D C... and Q 2 W 3 E...");
                step(ui, "2", "Pick a look", "Open the menu (Tab) and choose one under Looks. Everything can be tweaked.");
                step(ui, "3", "Watch or learn a song", "Drop a song file on the window. The Learn page scores you or waits for the right notes.");
                if !info.have_sound {
                    card_frame().fill(Color32::from_rgba_unmultiplied(139, 123, 255, 28)).stroke(egui::Stroke::new(1.0, Color32::from_rgba_unmultiplied(139, 123, 255, 70))).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new("Get the piano sound").font(glass::semibold(15.0)).color(glass::INK));
                        ui.label(RichText::new("A free concert grand (about 240 MB, downloaded once).").size(13.5).color(glass::DIM));
                        ui.add_space(2.0);
                        sound_download(ui, info, acts);
                    });
                    ui.add_space(12.0);
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if glass::primary(ui, "  Start playing  ").clicked() {
                        acts.push(UiAction::DismissWelcome);
                    }
                    if ui.add(egui::Button::new("Choose a look").min_size(egui::vec2(0.0, 38.0)).corner_radius(12)).clicked() {
                        self.open = true;
                        self.tab = Tab::Presets;
                        acts.push(UiAction::DismissWelcome);
                    }
                    if ui.add(egui::Button::new("Open a song").min_size(egui::vec2(0.0, 38.0)).corner_radius(12)).clicked() {
                        self.pick(Pick::Midi);
                        acts.push(UiAction::DismissWelcome);
                    }
                });
                let _ = s;
            });
        if let Some(r) = shown {
            self.glass.push((r.response.rect, 22.0));
        }
    }

    fn tab_presets(&mut self, ui: &mut Ui, s: &mut Settings, info: &UiInfo, acts: &mut Vec<UiAction>) {
        ui.label(RichText::new("Pick a look. Your keyboard, sound and learning settings stay as they are.").color(glass::DIM));
        ui.add_space(8.0);
        self.want_thumbs = true;
        let cols = ((ui.available_width() + 12.0) / 200.0).floor().clamp(1.0, 3.0) as usize;
        let w = (ui.available_width() - 12.0 * (cols as f32 - 1.0)) / cols as f32;
        egui::Grid::new("preset-cards").spacing([12.0, 12.0]).show(ui, |ui| {
            for (i, name) in info.presets.iter().enumerate() {
                let path = info.preset_paths.get(i).cloned().unwrap_or_default();
                let sw = self.swatches.entry(path.clone()).or_insert_with(|| preset_swatch(&path)).clone();
                let thumb = info.thumbs.get(&path).copied();
                if preset_card(ui, w, &pretty_preset(name), &sw, thumb, info.active_preset == Some(i)).clicked() {
                    acts.push(UiAction::ApplyPreset(i));
                }
                if (i + 1) % cols == 0 {
                    ui.end_row();
                }
            }
        });
        section(ui, "Your own looks");
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.preset_name).hint_text("Name this look").desired_width(200.0));
            if ui.button("Save current look").clicked() {
                acts.push(UiAction::SavePreset(self.preset_name.clone()));
                self.preset_name.clear();
                self.swatches.clear();
            }
        });
        ui.horizontal(|ui| {
            if ui.button("Open looks folder").clicked() {
                acts.push(UiAction::OpenFolder(info.base_dir.join("presets")));
            }
            if ui.button("Reset everything to defaults").clicked() {
                acts.push(UiAction::ResetDefaults);
            }
        });
        ui.add_space(4.0);
        ui.weak("Changes save automatically.");
        let _ = s;
    }

    fn tab_background(&mut self, ui: &mut Ui, s: &mut Settings) {
        let b = &mut s.background;
        section(ui, "Animated sky");
        combo_str(
            ui,
            "sky",
            "Style",
            &mut b.style,
            &[
                ("gradient", "None (plain gradient)"),
                ("nebula", "Nebula clouds"),
                ("aurora", "Aurora curtains"),
                ("grid", "Retro grid and sun"),
                ("paper", "Paper (use light colors)"),
                ("warp", "Hyperspace warp"),
                ("caustics", "Underwater light"),
            ],
        );
        if b.style != "gradient" {
            color(ui, "Color 1", &mut b.accent);
            color(ui, "Color 2", &mut b.accent2);
            slider(ui, "Brightness", &mut b.intensity, 0.0..=2.0);
            slider(ui, "Motion speed", &mut b.motion, 0.0..=5.0);
            slider(ui, "Reacts to playing", &mut b.react, 0.0..=2.0);
        }
        section(ui, "Gradient");
        color(ui, "Top", &mut b.top);
        color(ui, "Bottom", &mut b.bottom);
        section(ui, "Picture or video");
        ui.horizontal(|ui| {
            if ui.button("Choose picture or video...").clicked() {
                self.pick(Pick::Image);
            }
            if !b.image.is_empty() && ui.button("Remove").clicked() {
                b.image.clear();
            }
        });
        if !b.image.is_empty() {
            ui.weak(file_name(&b.image));
            if crate::bgvideo::is_video(&b.image) {
                ui.weak("Videos loop silently behind the notes (needs ffmpeg, see Songs > Export video).");
            }
            slider(ui, "Brightness", &mut b.image_brightness, 0.0..=1.5);
        }
        section(ui, "Starfield");
        nslider(ui, "Stars", &mut b.stars, 0..=2000);
        slider(ui, "Star brightness", &mut b.star_brightness, 0.0..=3.0);
        slider(ui, "Twinkle speed", &mut b.star_twinkle, 0.0..=5.0);
        section(ui, "Guide lines");
        toggle(ui, &mut s.layout.octave_lines, "Octave lines");
        if s.layout.octave_lines {
            color(ui, "Line color", &mut s.layout.octave_line_color);
            slider(ui, "Line opacity", &mut s.layout.octave_line_alpha, 0.0..=0.5);
        }
    }

    fn tab_sound(&mut self, ui: &mut Ui, s: &mut Settings, info: &UiInfo, acts: &mut Vec<UiAction>) {
        if !self.scanned_fonts {
            self.scan_soundfonts(s, &info.base_dir);
        }
        let a = &mut s.audio;
        toggle(ui, &mut a.enabled, "Built-in piano sound");
        toggle(ui, &mut a.play_live_input, "Play my keyboard through it")
            .on_hover_text("Turn off if your digital piano makes its own sound");
        toggle(ui, &mut a.play_files, "Play MIDI files through it");
        if info.audio_loading {
            ui.weak("Loading the piano...");
        } else if info.have_sound {
            ui.weak(&info.audio_status);
        }
        if !info.have_sound {
            card_frame().fill(Color32::from_rgb(34, 28, 58)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("No piano sound yet").strong());
                ui.weak("Download the free concert grand (about 240 MB, once), or choose your own .sf2 file below.");
                sound_download(ui, info, acts);
            });
        }

        section(ui, "Instrument (SoundFont)");
        let cur = file_name(&a.soundfont);
        let mut chosen: Option<String> = None;
        egui::ComboBox::from_id_salt("sf2")
            .width(ui.available_width() - 10.0)
            .selected_text(if cur.is_empty() { "(none)".into() } else { cur })
            .show_ui(ui, |ui| {
                for f in &self.soundfonts {
                    if ui.selectable_label(f.eq_ignore_ascii_case(&a.soundfont), file_name(f)).on_hover_text(f).clicked() {
                        chosen = Some(f.clone());
                    }
                }
            });
        if let Some(f) = chosen {
            set_soundfont(s, &f);
        }
        let a = &mut s.audio;
        ui.horizontal(|ui| {
            if ui.button("Choose a file...").clicked() {
                self.pick(Pick::Soundfont);
            }
            if ui.button("Rescan").clicked() {
                self.scanned_fonts = false;
            }
        });
        ui.weak("Tip: drop an .sf2 file on the window, or put it in the soundfonts folder.");

        section(ui, "Level & tone");
        let (reset, video) = ui
            .horizontal(|ui| {
                (
                    ui.button("Reset sound").on_hover_text("Level, tone and reverb back to the defaults").clicked(),
                    ui.button("Video-style mix")
                        .on_hover_text("Same piano, mixed like popular YouTube piano videos: narrower stereo and louder")
                        .clicked(),
                )
            })
            .inner;
        if reset {
            let d = crate::settings::AudioCfg::default();
            a.volume = d.volume;
            a.gain_db = d.gain_db;
            a.limiter = d.limiter;
            a.eq_low_db = d.eq_low_db;
            a.eq_high_db = d.eq_high_db;
            a.dynamics = d.dynamics;
            a.stereo_width = d.stereo_width;
            a.mono_bass_hz = d.mono_bass_hz;
            a.interpolation = d.interpolation.clone();
            a.retrigger_fade_ms = d.retrigger_fade_ms;
            a.release_scale = d.release_scale;
            a.reverb = d.reverb;
        }
        if video {
            let d = crate::settings::AudioCfg::default();
            a.volume = d.volume;
            a.gain_db = d.gain_db + 5.5;
            a.limiter = true;
            a.eq_low_db = d.eq_low_db;
            a.eq_high_db = d.eq_high_db;
            a.dynamics = d.dynamics;
            a.release_scale = d.release_scale;
            a.stereo_width = 0.75;
            a.mono_bass_hz = 250.0;
            a.reverb = d.reverb;
            a.reverb.width = 0.7;
        }
        slider(ui, "Volume", &mut a.volume, 0.0..=1.5);
        slider(ui, "Boost (dB)", &mut a.gain_db, -12.0..=24.0);
        toggle(ui, &mut a.limiter, "Limiter (prevents distortion when boosted)");
        slider(ui, "Bass (dB)", &mut a.eq_low_db, -12.0..=12.0);
        slider(ui, "Treble (dB)", &mut a.eq_high_db, -12.0..=12.0);
        slider(ui, "Stereo width", &mut a.stereo_width, 0.0..=1.5)
            .on_hover_text("Spread of the piano itself. 1 = as recorded (very wide), 0 = mono");
        slider(ui, "Mono bass below (Hz)", &mut a.mono_bass_hz, 0.0..=500.0)
            .on_hover_text("Keeps the low notes centered, like most mixed piano videos. 0 = off");

        egui::CollapsingHeader::new("Advanced: touch, reverb and voices").show(ui, |ui| {
        section(ui, "Touch");
        slider(ui, "Dynamics", &mut a.dynamics, 0.5..=2.0).on_hover_text(
            "How much quieter soft notes are than hard ones.\n1.0: soft playing stays full and warm.\n2.0 is the SoundFont standard: you must play hard to be heard, which picks the brighter, harsher samples.",
        );
        slider(ui, "Release length", &mut a.release_scale, 0.25..=4.0)
            .on_hover_text("How long notes ring after you let go of a key. 1.0 is the SoundFont as written");
        slider(ui, "Re-strike fade (ms)", &mut a.retrigger_fade_ms, 0.0..=300.0)
            .on_hover_text("When a key is played again while it still rings, the old note fades out over this time instead of piling up");
        row(ui, "Interpolation", |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for (v, l) in [("cubic", "Cubic (clean)"), ("linear", "Linear")] {
                if glass::chip(ui, l, a.interpolation.eq_ignore_ascii_case(v)).clicked() {
                    a.interpolation = v.into();
                }
            }
        });

        section(ui, "Reverb");
        let r = &mut a.reverb;
        toggle(ui, &mut r.enabled, "Reverb");
        if r.enabled {
            slider(ui, "Decay (s)", &mut r.decay, 0.3..=8.0);
            slider(ui, "Wet", &mut r.wet, 0.0..=1.5);
            slider(ui, "Dry", &mut r.dry, 0.0..=1.5);
            slider(ui, "Pre-delay (ms)", &mut r.predelay_ms, 0.0..=120.0);
            slider(ui, "Low cut (Hz)", &mut r.low_cut_hz, 20.0..=1000.0)
                .on_hover_text("Keeps bass out of the reverb so it stays clear");
            slider(ui, "Damping", &mut r.damping, 0.0..=0.95);
            slider(ui, "Width", &mut r.width, 0.0..=1.0);
        }
        section(ui, "Voices");
        nslider(ui, "Max polyphony", &mut a.max_polyphony, 16..=256);
        });
    }

    fn tab_devices(&mut self, ui: &mut Ui, s: &mut Settings, info: &UiInfo, acts: &mut Vec<UiAction>) {
        if !self.scanned_devices {
            self.scan_devices();
        }
        if ui.button("Refresh device lists").clicked() {
            self.scan_devices();
            acts.push(UiAction::RescanMidi);
        }
        section(ui, "MIDI input");
        let sel = if s.midi.input_filter.is_empty() { "All devices".to_string() } else { s.midi.input_filter.clone() };
        egui::ComboBox::from_id_salt("midi-in").width(ui.available_width() - 10.0).selected_text(sel).show_ui(ui, |ui| {
            ui.selectable_value(&mut s.midi.input_filter, String::new(), "All devices");
            for n in &self.midi_inputs {
                ui.selectable_value(&mut s.midi.input_filter, n.clone(), n);
            }
        });
        if info.midi_connected.is_empty() {
            ui.colored_label(Color32::from_rgb(230, 160, 60), "No keyboard connected. Plug it in; it is picked up automatically.");
        } else {
            for n in &info.midi_connected {
                ui.label(format!("Connected: {n}"));
            }
        }
        ui.weak("Windows lets only one app use a MIDI device at a time. Close other music apps if it shows (busy).");
        ui.weak("Bluetooth keyboard? Pair it in Windows Settings > Bluetooth & devices first; it then shows up here by itself.");

        section(ui, "Sustain pedal");
        crate::half_ui::setup(ui, s, &mut self.pedal_cal);

        section(ui, "Computer keyboard");
        toggle(ui, &mut s.midi.computer_keyboard, "Play notes with the computer keyboard (F2)");
        if s.midi.computer_keyboard {
            ui.weak("Z S X D C V G B H N J M play one octave, Q 2 W 3 E R 5 T 6 Y 7 U the next.\nHold Shift for the sustain pedal. Page Up / Page Down change the octave.");
            let o = s.midi.keyboard_octave;
            row(ui, "Octave", |ui| {
                ui.add(egui::DragValue::new(&mut s.midi.keyboard_octave).range(0..=7));
                ui.weak(format!("Z key = C{o}"));
            });
            nslider(ui, "How hard the keys play", &mut s.midi.keyboard_velocity, 1..=127);
        }

        section(ui, "MIDI output for file playback");
        let sel = if s.midi.playback_output.is_empty() { "None".to_string() } else { s.midi.playback_output.clone() };
        egui::ComboBox::from_id_salt("midi-out").width(ui.available_width() - 10.0).selected_text(sel).show_ui(ui, |ui| {
            ui.selectable_value(&mut s.midi.playback_output, String::new(), "None");
            for n in &self.midi_outputs {
                ui.selectable_value(&mut s.midi.playback_output, n.clone(), n);
            }
        });
        ui.weak("Send loaded songs to your digital piano so it plays them itself.");

        section(ui, "Audio output");
        let sel = if s.audio.device.is_empty() { "System default".to_string() } else { s.audio.device.clone() };
        egui::ComboBox::from_id_salt("audio-out").width(ui.available_width() - 10.0).selected_text(sel).show_ui(ui, |ui| {
            ui.selectable_value(&mut s.audio.device, String::new(), "System default");
            for n in &self.audio_outputs {
                ui.selectable_value(&mut s.audio.device, n.clone(), n);
            }
        });
        let bf = s.audio.buffer_frames;
        let label = |f: u32| if f == 0 { "Device default".to_string() } else { format!("{f} samples") };
        row(ui, "Buffer", |ui| {
            egui::ComboBox::from_id_salt("buffer").width(ui.available_width() - 8.0).selected_text(label(bf)).show_ui(ui, |ui| {
                for f in [64u32, 128, 256, 512, 1024, 0] {
                    ui.selectable_value(&mut s.audio.buffer_frames, f, label(f));
                }
            });
        });
        if s.audio.buffer_frames > 0 && info.sample_rate > 0 {
            ui.weak(format!(
                "About {:.1} ms per buffer at {} Hz. Smaller = less delay; raise it if you hear crackles.",
                s.audio.buffer_frames as f32 * 1000.0 / info.sample_rate as f32,
                info.sample_rate
            ));
        }
    }

    fn short_section(&mut self, ui: &mut Ui, s: &mut Settings, info: &UiInfo, acts: &mut Vec<UiAction>) {
        section(ui, "Make a YouTube Short");
        ui.label(RichText::new("A vertical video of the song played with expression by a pair of hands, in the current look.").color(glass::DIM));
        if info.export.is_some() {
            return; // progress and Cancel show under Export video, just below
        }
        let c = &mut s.short;
        nslider(ui, "Longest (seconds)", &mut c.seconds, 15.0..=59.0);
        row(ui, "Part of the song", |ui| {
            for (v, n) in [("best", "Best part"), ("beginning", "Beginning"), ("here", "From here")] {
                if ui.radio(c.start == v, n).clicked() {
                    c.start = v.into();
                }
            }
        });
        nslider(ui, "Expression", &mut c.expression, 0.0..=1.5);
        row(ui, "Hands", |ui| {
            for (v, n) in [("natural", "Natural"), ("clear", "See-through"), ("off", "Off")] {
                if ui.radio(c.hands == v, n).clicked() {
                    c.hands = v.into();
                }
            }
        });
        if c.hands == "natural" {
            row(ui, "Skin", |ui| {
                for (n, v) in crate::short::SKINS {
                    let col = Color32::from_hex(v).unwrap_or(Color32::GRAY);
                    let on = c.skin == v;
                    let b = egui::Button::new("").fill(col).min_size(egui::vec2(26.0, 22.0)).stroke(egui::Stroke::new(if on { 2.0 } else { 0.0 }, Color32::WHITE));
                    if ui.add(b).on_hover_text(n).clicked() {
                        c.skin = v.into();
                    }
                }
            });
        }
        toggle(ui, &mut c.title, "Show the song's name at the start");
        toggle(ui, &mut c.finger_numbers, "Finger numbers on the notes");
        ui.horizontal(|ui| {
            let ready = info.ffmpeg.is_some();
            let label = match &info.last_song {
                Some(n) => format!("Make a Short of {n}"),
                None => "Make a Short".into(),
            };
            if ui.add_enabled(ready && info.last_song.is_some(), egui::Button::new(RichText::new(label).strong())).clicked() {
                acts.push(UiAction::MakeShort);
            }
            if ui.add_enabled(ready, egui::Button::new("From several files...")).clicked() {
                if let Some(v) = rfd::FileDialog::new().add_filter("Songs", &["mid", "midi", "musicxml", "mxl", "xml"]).pick_files() {
                    acts.push(UiAction::MakeShorts(v));
                }
            }
        });
        if info.ffmpeg.is_none() {
            ui.weak("Needs ffmpeg: get it under Export video, just below.");
        } else if info.last_song.is_none() {
            ui.weak("Play a song first, or pick several files.");
        }
    }

    fn export_section(&mut self, ui: &mut Ui, s: &mut Settings, info: &UiInfo, acts: &mut Vec<UiAction>) {
        section(ui, "Export video (MP4)");
        if let Some((p, msg)) = &info.export {
            ui.add(egui::ProgressBar::new(*p).show_percentage());
            ui.label(msg);
            if ui.button("Cancel export").clicked() {
                acts.push(UiAction::CancelExport);
            }
            return;
        }
        let e = &mut s.export;
        match &info.ffmpeg {
            None if info.ffmpeg_busy => {
                ui.weak("Getting ffmpeg ready...");
            }
            None => {
                ui.label("Video export uses ffmpeg (free). It isn't on this PC yet.");
                ui.horizontal(|ui| {
                    if ui.button("Download ffmpeg (about 90 MB)").clicked() {
                        acts.push(UiAction::DownloadFfmpeg);
                    }
                    if ui.button("Look again").clicked() {
                        acts.push(UiAction::FindFfmpeg);
                    }
                });
                ui.weak("Or put ffmpeg.exe in the app's folder.");
            }
            Some(_) => {}
        }
        let res = [(1280, 720, "720p"), (1920, 1080, "1080p"), (2560, 1440, "1440p"), (3840, 2160, "4K"), (1080, 1920, "Vertical 1080x1920 (Shorts)")];
        let cur = res.iter().find(|r| r.0 == e.width && r.1 == e.height).map_or(format!("{}x{}", e.width, e.height), |r| r.2.to_string());
        row(ui, "Size", |ui| {
            egui::ComboBox::from_id_salt("exres").width(ui.available_width() - 8.0).selected_text(cur).show_ui(ui, |ui| {
                for (w, h, n) in res {
                    if ui.selectable_label(e.width == w && e.height == h, n).clicked() {
                        e.width = w;
                        e.height = h;
                    }
                }
            });
        });
        row(ui, "Frame rate", |ui| {
            for f in [30, 60] {
                ui.radio_value(&mut e.fps, f, format!("{f} fps"));
            }
        });
        nslider(ui, "Quality (lower is sharper)", &mut e.quality, 12..=30);
        nslider(ui, "Seconds before the first note", &mut e.lead_in, 0.0..=8.0);
        nslider(ui, "Seconds after the last note", &mut e.tail, 0.0..=10.0);
        ui.weak(format!(
            "Uses the current look, sound and speed ({:.0}%). Your screen keeps working while it renders.",
            s.playback.speed * 100.0
        ));
        let can = info.last_song.is_some() && info.ffmpeg.is_some();
        ui.horizontal(|ui| {
            let label = match &info.last_song {
                Some(n) => format!("Export {n} to MP4"),
                None => "Export song to MP4".into(),
            };
            if ui.add_enabled(can, egui::Button::new(RichText::new(label).strong())).clicked() {
                acts.push(UiAction::StartExport);
            }
            if ui.button("Open videos folder").clicked() {
                let f = std::path::Path::new(&s.export.folder);
                acts.push(UiAction::OpenFolder(if f.is_absolute() { f.to_path_buf() } else { info.base_dir.join(f) }));
            }
        });
        if info.last_song.is_none() {
            ui.weak("Open a MIDI file first.");
        }
        if !info.export_msg.is_empty() {
            ui.label(&info.export_msg);
        }
    }

    fn tab_clips(&mut self, ui: &mut Ui, s: &mut Settings, info: &UiInfo, acts: &mut Vec<UiAction>) {
        section(ui, "Instant replay");
        let c = &mut s.clips;
        toggle(ui, &mut c.enabled, "Always keep what I play, so I can clip it afterwards");
        if c.enabled {
            row(ui, "Minutes to keep", |ui| glass::knob_slider(ui, &mut c.keep_minutes, 1.0..=10.0, 0, false));
        }
        let label = format!("Clip the last {:.0} minutes  (F8)", c.keep_minutes);
        if ui.add_enabled(c.enabled, egui::Button::new(RichText::new(label).strong())).clicked() {
            acts.push(UiAction::TakeClip);
        }
        let Some(clip) = &info.clip else {
            ui.weak("Play something, then press F8. Nothing is saved until you choose to.");
            return;
        };
        section(ui, "Trim");
        ui.weak("Drag across the timeline to choose the part to keep.");
        let (len, (mut a, mut b)) = (clip.length.max(0.1), clip.sel);
        let w = ui.available_width().max(200.0);
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 110.0), egui::Sense::click_and_drag());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 6.0, Color32::from_rgb(10, 12, 20));
        let x_of = |t: f64| rect.left() + (t / len) as f32 * rect.width();
        let t_of = |x: f32| ((x - rect.left()) / rect.width()).clamp(0.0, 1.0) as f64 * len;
        for &(s0, s1, pitch, _) in clip.notes.iter() {
            let y = rect.bottom() - 6.0 - (pitch.clamp(21, 108) - 21) as f32 / 87.0 * (rect.height() - 12.0);
            let inside = s1 >= a && s0 <= b;
            let col = if inside { Color32::from_rgb(110, 170, 255) } else { Color32::from_rgb(60, 70, 90) };
            let x0 = x_of(s0);
            p.rect_filled(egui::Rect::from_min_max(egui::pos2(x0, y - 1.5), egui::pos2(x_of(s1).max(x0 + 1.5), y + 1.5)), 1.0, col);
        }
        let shade = Color32::from_black_alpha(140);
        p.rect_filled(egui::Rect::from_min_max(rect.min, egui::pos2(x_of(a), rect.bottom())), 0.0, shade);
        p.rect_filled(egui::Rect::from_min_max(egui::pos2(x_of(b), rect.top()), rect.max), 0.0, shade);
        for t in [a, b] {
            p.line_segment([egui::pos2(x_of(t), rect.top()), egui::pos2(x_of(t), rect.bottom())], egui::Stroke::new(2.0, Color32::from_rgb(255, 210, 120)));
        }
        if resp.drag_started() {
            if let Some(pos) = resp.interact_pointer_pos() {
                self.clip_drag = Some(t_of(pos.x));
            }
        }
        if let (Some(t0), Some(pos)) = (self.clip_drag, resp.interact_pointer_pos()) {
            if resp.dragged() {
                let t1 = t_of(pos.x);
                (a, b) = (t0.min(t1), t0.max(t1));
                if b - a > 0.2 {
                    acts.push(UiAction::ClipSelect(a, b));
                }
            }
        }
        if resp.drag_stopped() {
            self.clip_drag = None;
        }
        ui.horizontal(|ui| {
            ui.label(format!("Keeping {} to {} ({:.0} s)", mmss(a), mmss(b), b - a));
        });
        ui.horizontal(|ui| {
            let last_note = clip.notes.iter().map(|n| n.1).fold(0.0, f64::max);
            for (secs, name) in [(30.0, "Last 30 s"), (60.0, "Last minute"), (120.0, "Last 2 min")] {
                if ui.small_button(name).clicked() {
                    let end = (last_note + 0.5).min(len);
                    acts.push(UiAction::ClipSelect((end - secs).max(0.0), end));
                }
            }
            if ui.small_button("Everything").clicked() {
                let first = clip.notes.first().map_or(0.0, |n| n.0);
                acts.push(UiAction::ClipSelect((first - 0.25).max(0.0), (last_note + 0.5).min(len)));
            }
        });
        ui.horizontal(|ui| {
            let mut aa = a;
            let mut bb = b;
            let r1 = ui.add(egui::DragValue::new(&mut aa).range(0.0..=len).speed(0.05).prefix("start ").suffix(" s").fixed_decimals(1));
            let r2 = ui.add(egui::DragValue::new(&mut bb).range(0.0..=len).speed(0.05).prefix("end ").suffix(" s").fixed_decimals(1));
            if (r1.changed() || r2.changed()) && bb > aa {
                acts.push(UiAction::ClipSelect(aa, bb));
            }
        });
        section(ui, "Use it");
        ui.horizontal_wrapped(|ui| {
            if ui.button("Play it").clicked() {
                acts.push(UiAction::ClipPlay);
            }
            if ui.button("Save as MIDI").clicked() {
                acts.push(UiAction::ClipSave);
            }
            if ui.button("Learn it").clicked() {
                acts.push(UiAction::ClipLearn);
            }
            if ui.add_enabled(info.ffmpeg.is_some() && info.export.is_none(), egui::Button::new("Export to MP4")).clicked() {
                acts.push(UiAction::ClipExport);
            }
            if ui.button("Discard").clicked() {
                acts.push(UiAction::ClipDiscard);
            }
        });
        if info.ffmpeg.is_none() {
            ui.weak("MP4 export needs ffmpeg (Menu > Songs > Export video).");
        }
        if !info.clip_msg.is_empty() {
            ui.label(&info.clip_msg);
        }
        if ui.button("Open clips folder").clicked() {
            let f = std::path::Path::new(&s.clips.folder);
            acts.push(UiAction::OpenFolder(if f.is_absolute() { f.to_path_buf() } else { info.base_dir.join(f) }));
        }
    }

    fn tab_learn(&mut self, ui: &mut Ui, s: &mut Settings, info: &UiInfo, acts: &mut Vec<UiAction>) {
        section(ui, "Song");
        if let Some((name, _, _, _)) = &info.song {
            ui.add(egui::Label::new(RichText::new(name).font(glass::semibold(14.5)).color(glass::INK)).truncate());
        }
        ui.horizontal(|ui| {
            if let Some((_, _, _, playing)) = &info.song {
                if ui.button(if *playing { "Pause" } else { "Play" }).clicked() {
                    acts.push(UiAction::PlayPause);
                }
                if ui.button("Restart").clicked() {
                    acts.push(UiAction::SeekTo(-s.playback.lead_in));
                }
            }
            if ui.button("Open a file...").clicked() {
                self.pick(Pick::LearnFile);
            }
        });
        // pick a song to practice
        let list_h = if info.song.is_some() { 220.0 } else { 320.0 };
        egui::Frame::new().fill(Color32::from_black_alpha(40)).corner_radius(14).inner_margin(egui::Margin::same(8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::ScrollArea::vertical().id_salt("learn-songs").max_height(list_h).auto_shrink([false, true]).show(ui, |ui| {
                ui.set_width(ui.available_width() - 10.0);
                self.song_library(ui, s, info, acts, true);
            });
        });
        let l = &mut s.learn;
        section(ui, "Mode");
        if glass::segmented(ui, &mut l.mode, &[("off", "Watch"), ("play", "Play along"), ("wait", "Wait for me")]).changed() && l.mode != "off" {
            l.last_mode = l.mode.clone();
        }
        ui.label(RichText::new(match l.mode.as_str() {
            "play" => "Notes keep falling and every note is scored on timing.",
            "wait" => "The song stops until you press the right keys.",
            _ => "Just watch and listen. Nothing is scored.",
        }).color(glass::DIM));
        section(ui, "Sheet music");
        sheet_music_rows(ui, l);
        section(ui, "Your part");
        glass::segmented(ui, &mut l.hands, &[("left", "Left hand"), ("both", "Both hands"), ("right", "Right hand")]);
        ui.label(RichText::new("The other hand plays by itself.").color(glass::DIM));
        combo_str(
            ui,
            "handsplit",
            "Tell hands apart by",
            &mut l.hand_split,
            &[("auto", "Automatic"), ("tracks", "MIDI tracks"), ("channels", "MIDI channels"), ("pitch", "Split point")],
        );
        if l.hand_split == "pitch" {
            ui.horizontal(|ui| {
                ui.label("Split at");
                ui.add(egui::DragValue::new(&mut l.split_note).range(21..=108));
                ui.label(note_name(l.split_note));
            });
        }
        toggle(ui, &mut l.hear_my_part, "Also hear my part from the file");
        toggle(ui, &mut l.dim_other_hand, "Fade the other hand's notes");
        toggle(ui, &mut l.hints, "Light up the keys to press (wait mode)");
        toggle(ui, &mut l.show_score, "Show score and Perfect / Good / Miss on screen");
        section(ui, "Speed");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for (v, t) in [(0.5, "50%"), (0.75, "75%"), (1.0, "100%")] {
                if glass::chip(ui, t, (s.playback.speed - v).abs() < 0.01).clicked() {
                    s.playback.speed = v;
                }
            }
        });
        nslider(ui, "Speed", &mut s.playback.speed, 0.1..=2.0);
        transpose_row(ui, s);
        metronome_section(ui, s);
        let l = &mut s.learn;
        section(ui, "Practice a section");
        let pos = info.song.as_ref().map(|x| x.1.max(0.0));
        ui.horizontal(|ui| {
            if ui.add_enabled(pos.is_some(), egui::Button::new("Set start (A) here")).clicked() {
                let a = pos.unwrap_or(0.0);
                acts.push(UiAction::SetLoop(a, if l.loop_b > a { l.loop_b } else { a + 8.0 }));
            }
            if ui.add_enabled(pos.is_some(), egui::Button::new("Set end (B) here")).clicked() {
                let b = pos.unwrap_or(0.0);
                acts.push(UiAction::SetLoop(l.loop_a.min(b - 0.5).max(0.0), b));
            }
            if ui.button("Clear").clicked() {
                acts.push(UiAction::SetLoop(0.0, 0.0));
            }
        });
        if l.loop_b > l.loop_a {
            toggle(ui, &mut l.loop_section, format!("Loop {} to {}", mmss(l.loop_a), mmss(l.loop_b)));
        } else {
            ui.weak("Pause where a section starts and press A, then where it ends and press B.");
        }
        toggle(ui, &mut l.auto_speed, "Speed up a step after each good pass (up to 100%)");
        if l.auto_speed {
            row(ui, "Good pass = accuracy of", |ui| pct_slider(ui, &mut l.auto_speed_target, 0.5..=1.0, ""));
            row(ui, "Speed step", |ui| pct_slider(ui, &mut l.auto_speed_step, 0.01..=0.2, "+"));
        }
        section(ui, "Timing");
        nslider(ui, "Perfect within (ms)", &mut l.perfect_ms, 20.0..=150.0);
        nslider(ui, "Good within (ms)", &mut l.good_ms, 60.0..=400.0);
        nslider(ui, "Latency offset (ms)", &mut l.offset_ms, -150.0..=150.0)
            .on_hover_text("If you're always graded late even when on time, move this up by about that much.");
        if ui.button("Watch my last take").on_hover_text("Replays what you played over the song, with misses and wrong keys marked (Enter on the results card)").clicked() {
            acts.push(UiAction::ReviewTake);
        }
        ui.weak("Tip: turn on note names under Looks > Keys to see the letters while you learn.");
    }

    /// The song list. In Songs a click plays the song to listen to; in Learn (`learn`) it opens it
    /// for practice. Sections fold up; starred songs are listed first.
    fn song_library(&mut self, ui: &mut Ui, s: &mut Settings, info: &UiInfo, acts: &mut Vec<UiAction>, learn: bool) {
        if self.library.is_none() {
            self.library = Some(crate::library::scan(&info.base_dir, &s.library.folders));
        }
        ui.add(egui::TextEdit::singleline(&mut self.lib_query).hint_text("Search songs").desired_width(ui.available_width()));
        ui.add_space(4.0);
        let q = self.lib_query.trim().to_lowercase();
        let mut open: Option<(PathBuf, bool)> = None;
        let mut star: Option<String> = None;
        let lib = self.library.clone().unwrap_or_default();
        let title_of = |p: &Path| lib.iter().find(|e| e.path == p).map(|e| e.title.clone()).unwrap_or_else(|| crate::library::title(p));
        // (heading, songs) in order: favorites, recent, then each folder
        let mut groups: Vec<(String, Vec<(PathBuf, String)>)> = Vec::new();
        if q.is_empty() {
            s.library.favorites.retain(|f| Path::new(f).is_file());
            s.library.recent.retain(|r| Path::new(r).is_file());
            let favs: Vec<(PathBuf, String)> = s.library.favorites.iter().map(|f| (PathBuf::from(f), title_of(Path::new(f)))).collect();
            if !favs.is_empty() {
                groups.push(("Favorites".into(), favs));
            }
            let rec: Vec<(PathBuf, String)> = s.library.recent.iter().take(6).map(|r| (PathBuf::from(r), title_of(Path::new(r)))).collect();
            if !rec.is_empty() {
                groups.push(("Recent".into(), rec));
            }
        }
        let mut shown = 0;
        for e in lib.iter().filter(|e| q.is_empty() || e.matches(&q)) {
            if shown >= 400 {
                break;
            }
            match groups.last_mut() {
                Some(g) if g.0 == e.group && !(g.0 == "Favorites" || g.0 == "Recent") => g.1.push((e.path.clone(), e.title.clone())),
                _ => groups.push((e.group.clone(), vec![(e.path.clone(), e.title.clone())])),
            }
            shown += 1;
        }
        for (name, songs) in &groups {
            let folded = q.is_empty() && s.library.collapsed.contains(name);
            if group_header(ui, name, songs.len(), folded) && q.is_empty() {
                if folded {
                    s.library.collapsed.retain(|c| c != name);
                } else {
                    s.library.collapsed.push(name.clone());
                }
            }
            if folded {
                continue;
            }
            for (path, title) in songs {
                let ps = path.to_string_lossy().into_owned();
                let fav = s.library.favorites.contains(&ps);
                match song_row(ui, title, fav, learn, (name.as_str(), ps.as_str())) {
                    Some(RowAct::Open) => open = Some((path.clone(), learn)),
                    Some(RowAct::Learn) => open = Some((path.clone(), true)),
                    Some(RowAct::Star) => star = Some(ps),
                    None => {}
                }
            }
            ui.add_space(4.0);
        }
        if shown == 0 && !q.is_empty() {
            ui.label(RichText::new("No songs match.").color(glass::DIM));
        }
        if let Some(f) = star {
            if s.library.favorites.contains(&f) {
                s.library.favorites.retain(|x| x != &f);
            } else {
                s.library.favorites.push(f);
            }
        }
        if let Some((p, learn_it)) = open {
            acts.push(if learn_it { UiAction::LearnSong(p) } else { UiAction::ListenSong(p) });
            if learn_it {
                self.tab = Tab::Learn;
            }
        }
    }

    /// Adding songs: files, folders, packs.
    fn song_sources(&mut self, ui: &mut Ui, s: &mut Settings, info: &UiInfo, acts: &mut Vec<UiAction>) {
        let lib = self.library.as_deref().unwrap_or_default();
        if lib.iter().all(|e| e.group == crate::library::FREE_FOLDER) {
            ui.label(RichText::new("Put your own MIDI or MusicXML files in the songs folder, or add a folder you keep them in.").color(glass::DIM));
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("Open a file...").clicked() {
                self.pick(Pick::Midi);
            }
            if ui.button("Open songs folder").clicked() {
                acts.push(UiAction::OpenFolder(crate::library::songs_dir(&info.base_dir)));
            }
            if ui.button("Add a folder...").clicked() {
                self.pick(Pick::Folder);
            }
            if ui.button("Add a song pack (.zip)...").on_hover_text("Its songs get their own section here. You can also drop the .zip on the window.").clicked() {
                self.pick(Pick::Pack);
            }
            if ui.button("Rescan").clicked() {
                self.library = None;
            }
        });
        if !s.library.folders.is_empty() {
            let mut remove = None;
            for (i, f) in s.library.folders.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(f).color(glass::DIM));
                    if ui.small_button("Remove").clicked() {
                        remove = Some(i);
                    }
                });
            }
            if let Some(i) = remove {
                s.library.folders.remove(i);
                self.library = None;
            }
        }
        ui.label(RichText::new("You can also drag a MIDI or MusicXML file onto the window.").color(glass::DIM));
    }

    fn tab_playback(&mut self, ui: &mut Ui, s: &mut Settings, info: &UiInfo, acts: &mut Vec<UiAction>) {
        if let Some((name, pos, dur, playing)) = &info.song {
            section(ui, "Now playing");
            ui.label(RichText::new(name).strong());
            ui.horizontal(|ui| {
                if ui.button(if *playing { "Pause" } else { "Play" }).clicked() {
                    acts.push(UiAction::PlayPause);
                }
                if ui.button("Restart").clicked() {
                    acts.push(UiAction::SeekTo(-s.playback.lead_in));
                }
                if ui.button("Stop").clicked() {
                    acts.push(UiAction::StopSong);
                }
            });
            // Seek only on a real user action. (The slider must not round or clamp the live position:
            // a rounded value reads as "changed" every frame, which used to seek back to the start
            // and re-strike the first notes about 100 times a second.)
            ui.horizontal(|ui| {
                let p = seek_bar(ui, *pos, *dur, &mut self.seek_drag, acts);
                ui.label(format!("{} / {}", mmss(p), mmss(*dur)));
            });
            ui.add_space(4.0);
            ui.label(RichText::new("Sheet music").strong());
            sheet_music_rows(ui, &mut s.learn);
        }
        section(ui, "Song library");
        ui.label(RichText::new("Click a song to listen to it, or Learn to practice it. Click a heading to fold it up.").color(glass::DIM));
        self.song_library(ui, s, info, acts, false);
        self.song_sources(ui, s, info, acts);
        section(ui, "Playback");
        nslider(ui, "Speed", &mut s.playback.speed, 0.1..=3.0);
        transpose_row(ui, s);
        nslider(ui, "Lead-in (s)", &mut s.playback.lead_in, 0.0..=10.0);
        toggle(ui, &mut s.playback.loop_playback, "Loop");
        toggle(ui, &mut s.playback.rising_notes_from_file, "Also show rising notes for file playback");
        metronome_section(ui, s);

        self.short_section(ui, s, info, acts);
        self.export_section(ui, s, info, acts);

        section(ui, "Recording");
        let label = if info.recording { "Stop and save recording" } else { "Start recording" };
        let btn = egui::Button::new(RichText::new(label).color(if info.recording { Color32::from_rgb(255, 90, 90) } else { Color32::WHITE }));
        if ui.add(btn).clicked() {
            acts.push(UiAction::ToggleRecord);
        }
        ui.horizontal(|ui| {
            ui.label("Folder");
            ui.text_edit_singleline(&mut s.recording.folder);
        });
        if ui.button("Open recordings folder").clicked() {
            let f = Path::new(&s.recording.folder);
            let f = if f.is_absolute() { f.to_path_buf() } else { info.base_dir.join(f) };
            let _ = std::fs::create_dir_all(&f);
            acts.push(UiAction::OpenFolder(f));
        }
    }
}

fn set_soundfont(s: &mut Settings, path: &str) {
    s.audio.soundfont = path.to_string();
    let r = &mut s.audio.recent_soundfonts;
    r.retain(|x| !x.eq_ignore_ascii_case(path));
    r.insert(0, path.to_string());
    r.truncate(10);
}

fn tab_notes(ui: &mut Ui, s: &mut Settings) {
    let n = &mut s.notes;
    toggle(ui, &mut n.enabled, "Show note bars");
    section(ui, "Motion");
    slider(ui, "Speed (px/s)", &mut n.speed, 20.0..=1500.0);
    toggle(ui, &mut n.sustain_extends, "Sustain pedal keeps bars growing");
    more(ui, "notes-motion", |ui| {
        slider(ui, "Fade starts at", &mut n.fade_start, 0.0..=1.0);
    });
    section(ui, "Style");
    combo_str(
        ui,
        "note-style",
        "Look",
        &mut n.style,
        &[
            ("solid", "Solid glow"),
            ("neon", "Neon tube (white-hot core)"),
            ("glass", "Glass (see-through, bright edges)"),
            ("gem", "Gem (beveled, sparkling)"),
            ("hollow", "Hollow (outline only)"),
            ("comet", "Comet (glowing head, tapering tail)"),
            ("bubble", "Bubble (see-through, iridescent rim)"),
        ],
    );
    if n.style != "solid" {
        slider(ui, "Highlight strength", &mut n.style_amount, 0.0..=2.0);
    }
    section(ui, "Texture");
    combo_str(
        ui,
        "note-texture",
        "Pattern",
        &mut n.texture,
        &[
            ("none", "None"),
            ("facets", "Crystal facets"),
            ("plasma", "Flowing plasma"),
            ("marble", "Marble veins"),
            ("frost", "Frost and ice"),
            ("silk", "Silk sheen"),
            ("stardust", "Stardust"),
            ("caustics", "Water caustics"),
        ],
    );
    if n.texture != "none" {
        slider(ui, "Pattern strength", &mut n.texture_amount, 0.0..=1.5);
        more(ui, "notes-texture", |ui| {
            slider(ui, "Pattern size", &mut n.texture_scale, 0.3..=4.0);
            slider(ui, "Pattern motion", &mut n.texture_speed, 0.0..=4.0);
        });
    }
    section(ui, "Light");
    slider(ui, "Brightness", &mut n.emissive, 0.2..=5.0);
    slider(ui, "Glow size", &mut n.glow_size, 0.0..=60.0);
    slider(ui, "Glow strength", &mut n.glow_strength, 0.0..=2.0);
    more(ui, "notes-light", |ui| {
        opt_color(ui, "Own glow color", &mut n.glow_color, "#4a10e0");
        slider(ui, "Flash on hit", &mut n.attack_flash, 0.0..=4.0);
        slider(ui, "Rim highlight", &mut n.edge_highlight, 0.0..=1.5);
        slider(ui, "Gradient", &mut n.gradient, 0.0..=1.0);
    });
    section(ui, "Shape");
    slider(ui, "Corner radius", &mut n.corner_radius, 0.0..=20.0);
    slider(ui, "Gap between bars", &mut n.gap, 0.0..=8.0);
    more(ui, "notes-shape", |ui| {
        slider(ui, "Outline width", &mut n.outline, 0.0..=6.0);
        if n.outline > 0.0 {
            slider(ui, "Outline brightness", &mut n.outline_brightness, 0.0..=4.0);
            opt_color(ui, "Own outline color", &mut n.outline_color, "#fff0ff");
        }
    });
    ui.add_space(6.0);
    egui::CollapsingHeader::new(RichText::new("Material: bevel, inner glow, heat").color(Color32::from_rgb(160, 150, 200)))
        .id_salt("notes-material")
        .show(ui, |ui| material(ui, n));
}

fn material(ui: &mut Ui, n: &mut crate::settings::NotesCfg) {
    slider(ui, "3D bevel", &mut n.bevel, 0.0..=1.5).on_hover_text("Rounded edges with a highlight and a glint.");
    slider(ui, "Inner glow", &mut n.inner_glow, 0.0..=2.0);
    slider(ui, "Heat up near the keys", &mut n.approach_glow, 0.0..=2.0);
    if n.approach_glow > 0.0 {
        slider(ui, "Heat range", &mut n.approach_range, 0.02..=1.0);
    }
    slider(ui, "White-hot contact", &mut n.contact_flash, 0.0..=2.0).on_hover_text("Where a sounding note touches the keys.");
}

/// Fine-tuning tucked away under a fold, so each section starts with the few settings most people want.
fn more(ui: &mut Ui, id: &str, add: impl FnOnce(&mut Ui)) {
    egui::CollapsingHeader::new(RichText::new("More options").color(Color32::from_rgb(160, 150, 200)))
        .id_salt(id)
        .show(ui, add);
}

/// A color that can be left as "" (= follow the note color).
fn opt_color(ui: &mut Ui, label: &str, c: &mut String, default: &str) {
    let mut on = !c.trim().is_empty();
    if toggle(ui, &mut on, label).changed() {
        *c = if on { default.to_string() } else { String::new() };
    }
    if on {
        color(ui, "Color", c);
    }
}

fn tab_colors(ui: &mut Ui, s: &mut Settings) {
    let c = &mut s.colors;
    let schemes = [
        ("hands", "Left / right hand"),
        ("single", "Single color"),
        ("velocity", "By velocity"),
        ("palette", "Palette across keyboard"),
        ("rainbow", "Rainbow across keyboard"),
        ("chromatic", "By note name"),
        ("fifths", "Circle of fifths"),
        ("channel", "By MIDI channel"),
        ("screen", "By height on screen"),
    ];
    combo_str(ui, "scheme", "Color scheme", &mut c.scheme, &schemes);
    ui.add_space(6.0);
    match c.scheme.as_str() {
        "single" => color(ui, "Color", &mut c.single),
        "screen" => {
            ui.weak("Notes change color as they fall");
            color(ui, "Top of the screen", &mut c.screen_top);
            color(ui, "At the keys", &mut c.screen_bottom);
        }
        "velocity" => {
            color(ui, "Soft notes", &mut c.velocity_low);
            color(ui, "Loud notes", &mut c.velocity_high);
        }
        "palette" => {
            ui.weak("Colors blend from the lowest key (first) to the highest (last)");
            for (i, col) in c.palette.iter_mut().enumerate() {
                color(ui, &format!("Color {}", i + 1), col);
            }
            ui.horizontal(|ui| {
                if c.palette.len() < 8 && ui.small_button("+ color").clicked() {
                    c.palette.push(c.palette.last().cloned().unwrap_or_else(|| "#ffffff".into()));
                }
                if c.palette.len() > 1 && ui.small_button("- color").clicked() {
                    c.palette.pop();
                }
            });
        }
        "rainbow" | "chromatic" | "fifths" => {
            slider(ui, "Saturation", &mut c.saturation, 0.0..=1.0);
            slider(ui, "Hue shift", &mut c.hue_offset, 0.0..=1.0);
        }
        "channel" => {
            for (i, col) in c.channel_palette.iter_mut().enumerate() {
                color(ui, &format!("Channel {}", i + 1), col);
            }
            ui.horizontal(|ui| {
                if ui.small_button("+ color").clicked() {
                    c.channel_palette.push("#ffffff".into());
                }
                if c.channel_palette.len() > 1 && ui.small_button("- color").clicked() {
                    c.channel_palette.pop();
                }
            });
        }
        _ => {
            color(ui, "Left hand", &mut c.left_hand);
            color(ui, "Right hand", &mut c.right_hand);
            let n = note_name(c.split_note);
            row(ui, "Split point", |ui| {
                ui.add(egui::DragValue::new(&mut c.split_note).range(0..=127));
                ui.weak(n);
            });
        }
    }
    more(ui, "colors-shade", |ui| {
        slider(ui, "Soft notes dimmer", &mut c.velocity_brightness, 0.0..=1.0);
        slider(ui, "Black-key notes shade", &mut c.black_key_shade, 0.3..=1.2);
    });
}

/// Sheet music: off, the printed page or the scrolling staff, with its options.
fn sheet_music_rows(ui: &mut Ui, l: &mut crate::settings::LearnCfg) {
    let mut view = if !l.sheet_music { "off".to_string() } else if l.sheet_view == "staff" { "staff".into() } else { "page".into() };
    glass::segmented(ui, &mut view, &[("off", "Off"), ("page", "Printed page"), ("staff", "Scrolling staff")]);
    l.sheet_music = view != "off";
    if l.sheet_music {
        l.sheet_view = view.clone();
    }
    match view.as_str() {
        "page" => {
            ui.weak("The song as printed music, a few lines at a time, with a cursor where it's playing.");
            row(ui, "Page height", |ui| pct_slider(ui, &mut l.page_height, 0.3..=1.0, ""));
        }
        "staff" => {
            ui.weak("The notes on a treble and bass staff, sliding toward a playhead.");
            slider(ui, "Seconds shown ahead", &mut l.sheet_seconds, 1.0..=15.0);
        }
        _ => {}
    }
    if l.sheet_music {
        toggle(ui, &mut l.fingers, "Finger numbers (1 is the thumb)")
            .on_hover_text("From the file when it has them; otherwise Keyfall works out a comfortable fingering.");
    }
}

fn tab_keyboard(ui: &mut Ui, s: &mut Settings) {
    section(ui, "Note names (for learning)");
    let lb = &mut s.labels;
    toggle(ui, &mut lb.on_notes, "On the falling notes");
    toggle(ui, &mut lb.fingers, "Finger numbers on a song's falling notes (1 is the thumb)");
    combo_str(
        ui,
        "lbkeys",
        "On the keys",
        &mut lb.on_keys,
        &[("off", "Off"), ("pressed", "Keys being played"), ("c", "Every C"), ("white", "White keys"), ("all", "All keys")],
    );
    toggle(ui, &mut lb.chords, "Chord names (C, Am7, F/A...) over the notes");
    toggle(ui, &mut lb.pedal, "Sustain pedal lamp (lights while the pedal is down, or fills as far as a continuous pedal is)");
    if lb.on_notes || lb.on_keys != "off" || lb.chords {
        combo_str(ui, "lbname", "Names", &mut lb.naming, &[("letters", "Letters (C D E)"), ("solfege", "Solfege (Do Re Mi)")]);
        combo_str(ui, "lbacc", "Black keys", &mut lb.accidentals, &[("sharps", "Sharps (C#)"), ("flats", "Flats (Db)")]);
        toggle(ui, &mut lb.octave, "Octave number (C4 = middle C)");
        slider(ui, "Text size", &mut lb.size, 0.5..=2.0);
    }
    section(ui, "Keyboard");
    let l = &mut s.layout;
    toggle(ui, &mut l.show_keyboard, "Show keyboard");
    row(ui, "Number of keys", |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        for (name, a, b) in [("88", 21, 108), ("76", 28, 103), ("61", 36, 96), ("49", 36, 84)] {
            let on = l.first_key == a && l.last_key == b;
            if glass::chip(ui, name, on).clicked() {
                l.first_key = a;
                l.last_key = b;
            }
        }
    });
    more(ui, "kb-size", |ui| keyboard_size(ui, l));
    let k = &mut s.keys;
    section(ui, "Keys");
    color(ui, "White keys", &mut k.white_color);
    color(ui, "Black keys", &mut k.black_color);
    combo_str(ui, "keylook", "Look", &mut k.look, &[("realistic", "Realistic (glossy)"), ("flat", "Flat (studio light, matte)")]);
    toggle(ui, &mut k.light_up, "Light up pressed keys");
    if k.light_up {
        slider(ui, "Light amount", &mut k.light_intensity, 0.0..=1.0);
    }
    more(ui, "kb-keys", |ui| keys_more(ui, k));
    keyboard_effects(ui, k);
}

fn keyboard_size(ui: &mut Ui, l: &mut crate::settings::LayoutCfg) {
    combo_str(ui, "kbpos", "Position", &mut l.keyboard_position, &[("bottom", "Bottom"), ("top", "Top")]);
    slider(ui, "Key length", &mut l.key_length, 0.0..=9.0)
        .on_hover_text("White key length as a multiple of its width (a real piano is about 6.4). 0 = set the height directly.");
    if l.key_length <= 0.0 {
        slider(ui, "Height", &mut l.keyboard_height, 0.03..=0.4);
    }
    ui.horizontal(|ui| {
        ui.label("Range");
        ui.add(egui::DragValue::new(&mut l.first_key).range(0..=120));
        ui.label(note_name(l.first_key));
        ui.label("to");
        ui.add(egui::DragValue::new(&mut l.last_key).range(1..=127));
        ui.label(note_name(l.last_key));
    });
}

fn keys_more(ui: &mut Ui, k: &mut crate::settings::KeysCfg) {
    if k.light_up {
        let mut own = !k.press_colors.is_empty();
        if toggle(ui, &mut own, "Pressed keys use their own gradient").changed() {
            k.press_colors = if own {
                vec!["#fdc0ff".into(), "#d669f0".into(), "#8b55f4".into(), "#4540ec".into()]
            } else {
                Vec::new()
            };
        }
        if own {
            ui.weak("From the back of the key to the front");
            for (i, col) in k.press_colors.iter_mut().enumerate() {
                color(ui, &format!("Color {}", i + 1), col);
            }
            ui.horizontal(|ui| {
                if k.press_colors.len() < 4 && ui.small_button("+ color").clicked() {
                    k.press_colors.push(k.press_colors.last().cloned().unwrap_or_else(|| "#ffffff".into()));
                }
                if k.press_colors.len() > 1 && ui.small_button("- color").clicked() {
                    k.press_colors.pop();
                }
            });
        }
    }
    slider(ui, "Press depth (px)", &mut k.press_depth, 0.0..=12.0);
    slider(ui, "Pressed key glow", &mut k.key_glow, 0.0..=3.0);
    toggle(ui, &mut k.shadows, "Shadows");
    toggle(ui, &mut k.felt, "Felt strip");
    if k.felt {
        color(ui, "Felt color", &mut k.felt_color);
    }
}

fn keyboard_effects(ui: &mut Ui, k: &mut crate::settings::KeysCfg) {
    section(ui, "Glow at the keys");
    toggle(ui, &mut k.flare, "Glow where notes meet the keys");
    slider(ui, "Star flare on each hit", &mut k.hit_flare, 0.0..=2.0);
    toggle(ui, &mut k.beams, "Beams shining up from pressed keys");
    toggle(ui, &mut k.led_strip, "Colored light pools along the keyboard edge");
    toggle(ui, &mut k.edge_line, "Colored line on top of the keys");
    slider(ui, "Horizon glow", &mut k.horizon_glow, 0.0..=3.0).on_hover_text("Haze rising from the hit line");
    more(ui, "kb-fx", |ui| {
        if k.flare {
            slider(ui, "Flare intensity", &mut k.flare_intensity, 0.0..=4.0);
            slider(ui, "Flare size", &mut k.flare_size, 0.2..=4.0);
        }
        if k.hit_flare > 0.0 {
            slider(ui, "Star flare size", &mut k.hit_flare_size, 0.2..=4.0);
        }
        if k.beams {
            slider(ui, "Beam intensity", &mut k.beam_intensity, 0.0..=3.0);
            slider(ui, "Beam width", &mut k.beam_width, 0.5..=8.0);
            slider(ui, "Beam length", &mut k.beam_length, 0.05..=1.0);
        }
        if k.led_strip {
            slider(ui, "LED brightness", &mut k.led_intensity, 0.0..=4.0);
            slider(ui, "LED spread (keys)", &mut k.led_spread, 0.5..=20.0);
        }
        if k.edge_line {
            color(ui, "Line color", &mut k.edge_line_color);
            slider(ui, "Line glow", &mut k.edge_glow, 0.0..=2.0);
        }
        if k.horizon_glow > 0.0 {
            color(ui, "Horizon color", &mut k.horizon_color);
        }
        slider(ui, "Light spilling into the keys", &mut k.light_spill, 0.0..=3.0);
    });
}

fn tab_effects(ui: &mut Ui, s: &mut Settings) {
    let sm = &mut s.smoke;
    section(ui, "Smoke");
    toggle(ui, &mut sm.enabled, "Smoke rising from the keys (GPU fluid)");
    if sm.enabled {
        slider(ui, "Brightness", &mut sm.intensity, 0.0..=3.0);
        slider(ui, "Amount", &mut sm.amount, 0.0..=4.0);
        more(ui, "fx-smoke", |ui| smoke_more(ui, sm));
    }
    particles(ui, s);
}

fn smoke_more(ui: &mut Ui, sm: &mut crate::settings::SmokeCfg) {
    {
        slider(ui, "Puff on each note", &mut sm.burst, 0.0..=4.0);
        slider(ui, "Rise speed", &mut sm.speed, 0.0..=1500.0);
        slider(ui, "Puff size (keys)", &mut sm.size, 0.3..=6.0);
        slider(ui, "Linger (s)", &mut sm.linger, 0.2..=8.0);
        slider(ui, "Swirl", &mut sm.swirl, 0.0..=80.0);
        combo_str(ui, "smoke-mode", "Kind", &mut sm.mode, &[("glow", "Glowing smoke"), ("ink", "Ink in water (light backgrounds)")]);
        slider(ui, "Volumetric lighting", &mut sm.shading, 0.0..=1.0).on_hover_text("Lit from the keyboard, with self-shadowing.");
        toggle(ui, &mut sm.notes_stir, "Rising notes stir the smoke");
        ui.horizontal(|ui| {
            ui.radio_value(&mut sm.quality, 1, "Fast");
            ui.radio_value(&mut sm.quality, 2, "Sharp (more GPU)");
            ui.label("Detail");
        });
    }
}

fn particles(ui: &mut Ui, s: &mut Settings) {
    let p = &mut s.particles;
    section(ui, "Particles");
    toggle(ui, &mut p.enabled, "Particles");
    if p.enabled {
        combo_str(
            ui,
            "pstyle",
            "Look",
            &mut p.style,
            &[
                ("dots", "Glowing dots"),
                ("sparks", "Sparks (streak with speed)"),
                ("embers", "Embers (flicker)"),
                ("streaklets", "Streaklets (light threads)"),
                ("dust", "Glitter dust"),
                ("stars", "Star glints"),
                ("bubbles", "Bubbles"),
                ("confetti", "Confetti"),
                ("pixels", "Pixels"),
                ("ink", "Ink drops (light backgrounds)"),
            ],
        );
        combo_str(
            ui,
            "pcolor",
            "Color",
            &mut p.color_mode,
            &[
                ("note", "Note color"),
                ("fire", "Fire (white, orange, red)"),
                ("fade", "Fade between two colors"),
                ("white", "White"),
                ("rainbow", "Random rainbow"),
                ("palette", "Random from palette"),
            ],
        );
        if p.color_mode == "fade" {
            color(ui, "When born", &mut p.start_color);
            color(ui, "When fading out", &mut p.end_color);
        }
        nslider(ui, "Burst per note", &mut p.burst, 0..=300);
        slider(ui, "Size", &mut p.size, 0.5..=20.0);
        slider(ui, "Brightness", &mut p.brightness, 0.0..=6.0);
        more(ui, "fx-particles", |ui| particles_more(ui, p));
    }
    finish_effects(ui, s);
}

fn particles_more(ui: &mut Ui, p: &mut crate::settings::ParticlesCfg) {
    {
        slider(ui, "Curling flames", &mut p.curl, 0.0..=2.0).on_hover_text("Particles rise in twin streams that curl out and back in.");
        slider(ui, "Swirling current", &mut p.flow, 0.0..=2.0).on_hover_text("A smooth current that carries particles into wisps.");
        if p.flow > 0.0 {
            slider(ui, "Swirl size", &mut p.flow_scale, 40.0..=600.0);
        }
        if p.style == "sparks" || p.style == "streaklets" {
            slider(ui, "Streak length", &mut p.stretch, 0.0..=0.2);
        }
        slider(ui, "Twinkle", &mut p.twinkle, 0.0..=1.0);
        slider(ui, "Stream while held (/s)", &mut p.emit_rate, 0.0..=400.0);
        slider(ui, "Speed", &mut p.speed, 0.0..=1500.0);
        slider(ui, "Speed variation", &mut p.speed_jitter, 0.0..=1.0);
        slider(ui, "Spread (degrees)", &mut p.spread_deg, 0.0..=180.0);
        slider(ui, "Gravity (negative floats up)", &mut p.gravity, -800.0..=1500.0);
        slider(ui, "Drag", &mut p.drag, 0.0..=6.0);
        slider(ui, "Turbulence", &mut p.turbulence, 0.0..=600.0);
        slider(ui, "Lifetime (s)", &mut p.lifetime, 0.1..=6.0);
        slider(ui, "Size variation", &mut p.size_jitter, 0.0..=1.0);
        slider(ui, "White-hot core", &mut p.white_core, 0.0..=1.0);
        row(ui, "Max particles", |ui| glass::knob_slider(ui, &mut p.max, 1000..=200000, 0, true));
    }
}

fn finish_effects(ui: &mut Ui, s: &mut Settings) {
    let r = &mut s.ripples;
    section(ui, "Ripples");
    toggle(ui, &mut r.enabled, "Rings from each note");
    if r.enabled {
        slider(ui, "Size", &mut r.max_radius, 20.0..=800.0);
        slider(ui, "Intensity", &mut r.intensity, 0.0..=5.0);
        more(ui, "fx-ripples", |ui| {
            slider(ui, "Duration (s)", &mut r.duration, 0.1..=4.0);
            slider(ui, "Thickness", &mut r.thickness, 0.5..=20.0);
        });
    }
    let b = &mut s.bloom;
    section(ui, "Bloom");
    toggle(ui, &mut b.enabled, "Bloom (glow around bright things)");
    if b.enabled {
        slider(ui, "Intensity", &mut b.intensity, 0.0..=4.0);
        more(ui, "fx-bloom", |ui| {
            slider(ui, "Threshold", &mut b.threshold, 0.0..=3.0);
            slider(ui, "Softness", &mut b.soft_knee, 0.0..=1.0);
            nslider(ui, "Size", &mut b.radius, 1..=8);
            slider(ui, "Wide glow amount", &mut b.scatter, 0.0..=1.0);
        });
    }
    let pp = &mut s.post;
    section(ui, "Final image");
    combo_str(
        ui,
        "tonemap",
        "Tone mapping",
        &mut pp.tonemap,
        &[("aces", "Filmic (ACES)"), ("reinhard", "Soft (Reinhard)"), ("none", "None")],
    );
    slider(ui, "Exposure", &mut pp.exposure, 0.2..=3.0);
    slider(ui, "Vignette", &mut pp.vignette, 0.0..=1.0);
    slider(ui, "Saturation", &mut pp.saturation, 0.0..=2.0);
    slider(ui, "Contrast", &mut pp.contrast, 0.5..=2.0);
    egui::CollapsingHeader::new(RichText::new("Lens and retro effects").color(Color32::from_rgb(160, 150, 200))).id_salt("fx-lens").show(ui, |ui| lens(ui, pp));
}

fn lens(ui: &mut Ui, pp: &mut crate::settings::PostCfg) {
    section(ui, "Lens");
    slider(ui, "Lens streaks", &mut pp.streaks, 0.0..=2.0).on_hover_text("Horizontal flares from bright lights. Needs bloom.");
    if pp.streaks > 0.0 {
        color(ui, "Streak tint", &mut pp.streak_tint);
    }
    slider(ui, "Light shafts (god rays)", &mut pp.light_shafts, 0.0..=2.0).on_hover_text("Rays streaming from the keyboard. Needs bloom.");
    if pp.light_shafts > 0.0 {
        slider(ui, "Ray length", &mut pp.shaft_length, 0.05..=1.0);
    }
    slider(ui, "Lens dirt", &mut pp.lens_dirt, 0.0..=2.0).on_hover_text("Bokeh smudges that light up in the glow. Needs bloom.");
    slider(ui, "Chromatic aberration", &mut pp.chromatic, 0.0..=2.0);
    slider(ui, "Film grain", &mut pp.grain, 0.0..=1.0);
    section(ui, "Stylize");
    slider(ui, "CRT scanlines", &mut pp.scanlines, 0.0..=1.5);
    slider(ui, "Pixel size", &mut pp.pixelate, 0.0..=16.0).on_hover_text("Chunky retro pixels. 0 = off.");
    nslider(ui, "Color levels (0 = off)", &mut pp.posterize, 0..=16);
    slider(ui, "Glitch on hits", &mut pp.glitch, 0.0..=2.0);
    slider(ui, "Duotone", &mut pp.duotone, 0.0..=1.0);
    if pp.duotone > 0.0 {
        color(ui, "Shadows", &mut pp.duotone_dark);
        color(ui, "Highlights", &mut pp.duotone_light);
    }
}

fn tab_video(ui: &mut Ui, s: &mut Settings, info: &UiInfo) {
    let d = &mut s.display;
    section(ui, "Window");
    toggle(ui, &mut d.fullscreen, "Fullscreen (F11)");
    slider(ui, "Menu size", &mut d.ui_scale, 0.6..=2.0);
    slider(ui, "Menu see-through", &mut d.glass_clarity, 0.0..=1.0).on_hover_text("How much of the notes and background shows through the frosted menus");
    toggle(ui, &mut d.show_stats_in_title, "Show performance stats in the window title");
    egui::CollapsingHeader::new("Advanced").show(ui, |ui| {
        ui.weak(format!("{:.0} fps, {}, input to GPU {:.2} ms", info.fps, info.present_mode, info.latency_ms));
        ui.weak(&info.gpu);
        ui.add_space(4.0);
        combo_str(
            ui,
            "present",
            "Frame timing",
            &mut d.present_mode,
            &[
                ("mailbox", "Low latency (recommended)"),
                ("immediate", "Lowest latency (may tear)"),
                ("fifo", "VSync (smoothest, a bit more delay)"),
                ("auto", "Automatic"),
            ],
        );
        nslider(ui, "FPS cap (0 = none)", &mut d.max_fps, 0..=1000);
        nslider(ui, "Frames queued", &mut d.frame_latency, 1..=3);
        combo_str(
            ui,
            "backend",
            "Graphics",
            &mut d.backend,
            &[("auto", "Automatic"), ("dx12", "DirectX 12"), ("vulkan", "Vulkan"), ("gl", "OpenGL")],
        );
        ui.weak("Graphics changes apply next time you start the app.");
    });
}

fn tab_about(ui: &mut Ui, info: &UiInfo, s: &mut Settings, acts: &mut Vec<UiAction>) {
    ui.label(RichText::new(format!("{} {}", crate::appinfo::NAME, crate::appinfo::VERSION)).size(18.0).strong());
    ui.weak("A low-latency piano visualizer with a built-in grand piano.");
    ui.add_space(4.0);
    if ui.link(crate::appinfo::repo_url()).clicked() {
        acts.push(UiAction::OpenUrl(crate::appinfo::repo_url()));
    }
    section(ui, "Updates");
    let u = &info.update;
    if let Some((v, notes)) = &u.available {
        card_frame().fill(Color32::from_rgb(34, 28, 58)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(format!("Version {v} is available")).strong().color(Color32::WHITE));
            if !notes.trim().is_empty() {
                ui.add_space(2.0);
                for l in notes.lines().take(12) {
                    ui.weak(l);
                }
            }
            ui.add_space(6.0);
            if let Some(p) = u.progress {
                ui.add(egui::ProgressBar::new(p).show_percentage());
            } else {
                ui.horizontal(|ui| {
                    if ui.add(egui::Button::new(RichText::new("Update and restart").strong().color(Color32::WHITE)).fill(Color32::from_rgb(92, 70, 200))).clicked() {
                        acts.push(UiAction::InstallUpdate);
                    }
                    if ui.button("Skip this version").clicked() {
                        acts.push(UiAction::SkipUpdate);
                    }
                });
                ui.weak("Your settings, looks, recordings and clips are kept.");
            }
        });
    } else if u.checking {
        ui.weak("Checking for updates...");
    } else if ui.button("Check for updates").clicked() {
        acts.push(UiAction::CheckUpdates);
    }
    if !u.msg.is_empty() {
        ui.weak(&u.msg);
    }
    toggle(ui, &mut s.updates.check_automatically, "Check for updates when the app starts");
    section(ui, "Credits");
    ui.weak("Piano sound: Yamaha C5 Grand SoundFont, based on the Salamander Grand Piano samples by Alexander Holm, SoundFont by John Nebauer (CC-BY 3.0).");
    ui.weak("Text: Onest and Inter (OFL), DejaVu Sans, GNU FreeSerif clefs. Full list in CREDITS.md.");
    section(ui, "Files");
    ui.weak(format!("Settings folder: {}", info.base_dir.display()));
    if ui.button("Open settings folder").clicked() {
        acts.push(UiAction::OpenFolder(info.base_dir.clone()));
    }
    egui::CollapsingHeader::new("Recent log (for troubleshooting)").show(ui, |ui| {
        let lines = crate::log::recent();
        for l in lines.iter().rev().take(40) {
            ui.label(RichText::new(l).monospace().size(11.0));
        }
    });
}

// --- helpers -----------------------------------------------------------------------------------

fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

fn ping_text(p: &crate::net::PlayerView) -> String {
    match p.ping_ms {
        _ if p.me => "you".into(),
        // one way is about half the round trip
        Some(ms) => format!("{:.0} ms{}", ms / 2.0, if p.relayed { " · relay" } else if !p.direct { " · via host" } else { "" }),
        None => "…".into(),
    }
}

/// The room on screen: a card per player along the top, and name tags over friends' keys.
fn together_overlay(ctx: &egui::Context, info: &UiInfo, shift: f32) {
    use crate::net::Role;
    let v = &info.together;
    if !matches!(v.role, Role::Hosting | Role::Joined) || v.players.len() < 2 {
        return;
    }
    let now = std::time::Instant::now();
    egui::Area::new(egui::Id::unique("together-strip")).order(egui::Order::Background).anchor(egui::Align2::LEFT_TOP, [18.0, 18.0]).interactable(false).show(ctx, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            for p in &v.players {
                let font = glass::semibold(13.5);
                let name = ui.painter().layout_no_wrap(p.name.clone(), font, Color32::WHITE);
                let sub = ui.painter().layout_no_wrap(ping_text(p), egui::FontId::proportional(11.5), Color32::WHITE);
                let w = 34.0 + name.size().x.max(sub.size().x) + 14.0;
                let (r, _) = ui.allocate_exact_size(egui::vec2(w, 44.0), egui::Sense::hover());
                let pnt = ui.painter();
                let col = rgb(p.color);
                // glows while they play
                let hot = p.last_note.map_or(0.0, |t| (1.0 - now.duration_since(t).as_secs_f32() / 0.6).max(0.0));
                if hot > 0.0 {
                    pnt.add(egui::Shadow { offset: [0, 0], blur: 22, spread: 2, color: col.gamma_multiply(0.7 * hot) }.as_shape(r, egui::CornerRadius::same(22)));
                }
                pnt.rect_filled(r, 22.0, Color32::from_rgba_unmultiplied(16, 14, 34, 215));
                pnt.rect_stroke(r, 22.0, egui::Stroke::new(1.0 + hot, glass::lerp_color(glass::tint(30), col, 0.35 + 0.65 * hot)), egui::StrokeKind::Inside);
                let dot = egui::pos2(r.left() + 20.0, r.center().y);
                pnt.circle_filled(dot, 7.0 + 2.0 * hot, col);
                let ping_col = match p.ping_ms {
                    Some(ms) if ms / 2.0 > 40.0 => Color32::from_rgb(255, 170, 110),
                    _ => glass::DIM,
                };
                pnt.galley(egui::pos2(r.left() + 34.0, r.top() + 6.0), name, glass::INK);
                pnt.galley_with_override_text_color(egui::pos2(r.left() + 34.0, r.top() + 24.0), sub, if p.me || p.host { glass::DIM } else { ping_col });
            }
        });
    });
    let _ = shift;
    let layer = egui::LayerId::new(egui::Order::Background, egui::Id::unique("together-tags"));
    let pnt = ctx.layer_painter(layer);
    let dir = if info.keys_bottom { -1.0 } else { 1.0 };
    // stacked pianos: whose piano each band is
    for (name, c, top) in &info.band_labels {
        let g = pnt.layout_no_wrap(name.clone(), glass::semibold(13.0), Color32::WHITE);
        let y = (top + 14.0).max(76.0);
        let r = egui::Rect::from_min_size(egui::pos2(18.0, y), g.size() + egui::vec2(26.0, 10.0));
        pnt.rect_filled(r, r.height() / 2.0, Color32::from_rgba_unmultiplied(16, 14, 34, 190));
        pnt.circle_filled(egui::pos2(r.left() + 11.0, r.center().y), 4.5, rgb(*c));
        pnt.galley(egui::pos2(r.left() + 20.0, r.top() + 5.0), g, glass::INK);
        if *top > 1.0 {
            pnt.line_segment([egui::pos2(0.0, *top), egui::pos2(ctx.content_rect().width(), *top)], egui::Stroke::new(1.0, rgb(*c).gamma_multiply(0.35)));
        }
    }
    // arrival rings: a remote note lands with a ring whose size hints at how far it came
    for &(x, edge, c, age, owd) in &info.ripples {
        let t = (age / 0.7).clamp(0.0, 1.0);
        let max = (18.0 + owd * 1.6).min(90.0);
        let r = 6.0 + max * (1.0 - (1.0 - t).powi(3));
        let a = (1.0 - t).powf(1.5);
        pnt.circle_stroke(egui::pos2(x, edge + dir * 4.0), r, egui::Stroke::new(1.5 + 1.5 * (1.0 - t), rgb(c).gamma_multiply(0.8 * a)));
    }
    // harmony arcs: two players together light a bridge between their keys
    for &(x1, y1, c1, x2, y2, c2, age) in &info.harmony {
        let a = (1.0 - (age - 0.15).max(0.0) / 0.75).clamp(0.0, 1.0);
        if a <= 0.0 || ((x1 - x2).abs() < 4.0 && (y1 - y2).abs() < 4.0) {
            continue;
        }
        let grow = (age / 0.18).min(1.0);
        let h = ((x2 - x1).abs() * 0.35).clamp(40.0, 220.0) * (0.6 + 0.4 * grow);
        let n = 40;
        let pts: Vec<egui::Pos2> = (0..=n)
            .map(|i| {
                let t = i as f32 / n as f32;
                let x = x1 + (x2 - x1) * t;
                let y = y1 + (y2 - y1) * t + dir * (6.0 + h * 4.0 * t * (1.0 - t));
                egui::pos2(x, y)
            })
            .collect();
        for w in [10.0, 3.0] {
            for i in 0..n {
                let t = i as f32 / n as f32;
                let col = glass::lerp_color(rgb(c1), rgb(c2), t);
                let al = if w > 5.0 { 0.25 } else { 0.95 } * a;
                pnt.line_segment([pts[i], pts[i + 1]], egui::Stroke::new(w, col.gamma_multiply(al)));
            }
        }
    }
    if info.tags.is_empty() {
        return;
    }
    for (name, c, x, y, age) in &info.tags {
        let a = (1.0 - (age - 0.6).max(0.0) / 0.9).clamp(0.0, 1.0);
        if a <= 0.0 {
            continue;
        }
        // pops up, then drifts away from the keys as it fades
        let pop = (age / 0.12).min(1.0);
        let cy = y + dir * (26.0 + age * 30.0);
        let g = pnt.layout_no_wrap(name.clone(), glass::semibold(12.5 * (0.8 + 0.2 * pop)), Color32::WHITE);
        let r = egui::Rect::from_center_size(egui::pos2(*x, cy), g.size() + egui::vec2(16.0, 8.0));
        let col = rgb(*c);
        pnt.rect_filled(r, r.height() / 2.0, col.gamma_multiply(0.85 * a));
        let ink = if (c[0] as u32 * 299 + c[1] as u32 * 587 + c[2] as u32 * 114) / 1000 > 150 { Color32::from_rgb(16, 12, 30) } else { Color32::WHITE };
        pnt.galley_with_override_text_color(r.center() - g.size() / 2.0, g, ink.gamma_multiply(a));
    }
}

fn tab_together(ui: &mut Ui, s: &mut Settings, info: &UiInfo, acts: &mut Vec<UiAction>) {
    use crate::net::Role;
    let v = &info.together;
    ui.label(RichText::new("Play with friends on other computers. Everyone hears and sees everyone's notes, each in their own color, played on each computer's own piano sound so there is no audio delay.").color(glass::DIM));
    section(ui, "You");
    let t = &mut s.together;
    row(ui, "Your name", |ui| {
        let r = ui.add(egui::TextEdit::singleline(&mut t.name).char_limit(20).desired_width(220.0));
        r.on_hover_text("What the others see on your notes")
    });
    row(ui, "Your color", |ui| {
        let mut c = crate::net::parse_color(&t.color);
        if ui.color_edit_button_srgb(&mut c).changed() {
            t.color = format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]);
        }
        ui.weak("your notes on their screens");
    });
    match v.role {
        Role::Off => {
            section(ui, "Host a room");
            let mut mode = if t.shared { "shared".to_string() } else { "jam".to_string() };
            if glass::segmented(ui, &mut mode, &[("jam", "Each on their own piano"), ("shared", "One shared piano")]).changed() {
                t.shared = mode == "shared";
            }
            ui.weak(if t.shared {
                "Everyone plays the same piano, like four hands on one bench."
            } else {
                "Each player's piano sits in its own spot, left to right, so you hear who is who."
            });
            ui.add_space(6.0);
            if glass::primary(ui, "Host a room").clicked() {
                acts.push(UiAction::TogetherHost);
            }
            section(ui, "Join a room");
            ui.horizontal(|ui| {
                let r = ui.add(egui::TextEdit::singleline(&mut t.last_address).hint_text("invite link, or an address like 192.168.1.20").desired_width(300.0));
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if (ui.add_enabled(!t.last_address.trim().is_empty(), egui::Button::new(RichText::new("Join").strong())).clicked() || enter) && !t.last_address.trim().is_empty() {
                    acts.push(UiAction::TogetherJoin);
                }
            });
            ui.weak("Paste the link the host sends you. Works from anywhere, no router setup needed.");
        }
        Role::Connecting => {
            section(ui, "Joining…");
            ui.label(if crate::net::parse_invite(&t.last_address).is_some() { "Finding the host's room. Over the internet this can take a few seconds.".to_string() } else { format!("Looking for the host at {}", t.last_address.trim()) });
            if ui.button("Cancel").clicked() {
                acts.push(UiAction::TogetherLeave);
            }
        }
        Role::Hosting | Role::Joined => {
            if v.role == Role::Hosting {
                if let Some(link) = &v.link {
                    section(ui, "Invite link");
                    ui.horizontal(|ui| {
                        // the key is long: show its ends so it reads as a link, copy it whole
                        let short = if link.len() > 34 { format!("{}…{}", &link[..24], &link[link.len() - 6..]) } else { link.clone() };
                        ui.label(RichText::new(short).font(glass::semibold(17.0)).color(glass::INK)).on_hover_text(link);
                        if glass::primary(ui, "Copy link").clicked() {
                            ui.ctx().copy_text(link.clone());
                        }
                    });
                    ui.weak("Send it to friends anywhere. They paste it under Together > Join a room.");
                }
                section(ui, "On this network");
                for a in &v.invite {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(a.trim_end_matches(&format!(":{}", crate::net::PORT))).font(glass::semibold(22.0)).color(glass::INK));
                        if ui.small_button("Copy").clicked() {
                            ui.ctx().copy_text(a.trim_end_matches(&format!(":{}", crate::net::PORT)).to_string());
                        }
                    });
                }
                if v.invite.is_empty() {
                    ui.weak("Couldn't find this computer's network address. Check that it's connected.");
                }
                ui.weak("People on the same Wi-Fi can type this instead. The first time, Windows may ask to let Keyfall through the firewall: allow it.");
            }
            section(ui, if v.shared { "In the room · one shared piano" } else { "In the room · each on their own piano" });
            if !v.shared {
                toggle(ui, &mut t.stack, "A keyboard for each player, stacked (yours at the bottom)");
            }
            card_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                for p in &v.players {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
                        ui.painter().circle_filled(r.center(), 6.0, rgb(p.color));
                        let mut name = p.name.clone();
                        if p.host {
                            name.push_str("  (host)");
                        }
                        match p.hand {
                            1 => name.push_str(" · left hand"),
                            2 => name.push_str(" · right hand"),
                            3 => name.push_str(" · both hands"),
                            _ => {}
                        }
                        ui.label(RichText::new(name).color(glass::INK));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new(ping_text(p)).color(glass::DIM));
                        });
                    });
                }
            });
            section(ui, "Play a song together");
            if v.role == Role::Hosting {
                match &info.song {
                    Some((name, ..)) => ui.label(format!("Everyone has {name}. Play, pause and seek here, and every screen follows.")),
                    None => ui.label("Open a song from Songs and everyone gets it, in sync with you."),
                };
            } else if let Some((name, f)) = &v.song_progress {
                ui.label(format!("Getting {} from the host…", name.trim_end_matches(".mid")));
                ui.add(egui::ProgressBar::new(*f).desired_width(260.0));
            } else if v.song.is_some() {
                ui.label("You're following the host's song. They play, pause and seek for everyone.");
            } else {
                ui.label("When the host opens a song, it shows up here too.");
            }
            ui.weak("To split a duet, each person turns on Learn and picks a hand. The song leaves each part to whoever is playing it.");
            if v.players.len() < 2 {
                ui.weak("Waiting for someone to join…");
            } else {
                ui.weak("Delay shown is one way. Under about 30 ms feels like playing in the same room; a wired connection helps.");
            }
            ui.add_space(8.0);
            if ui.button(if v.role == Role::Hosting { "End the room" } else { "Leave the room" }).clicked() {
                acts.push(UiAction::TogetherLeave);
            }
        }
    }
    if !v.status.is_empty() {
        ui.add_space(8.0);
        ui.label(RichText::new(&v.status).color(Color32::from_rgb(255, 180, 120)));
    }
}

pub(crate) fn section(ui: &mut Ui, title: &str) {
    ui.add_space(20.0);
    ui.label(RichText::new(title).font(glass::semibold(15.5)).color(glass::INK));
    ui.add_space(4.0);
}

fn card_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(glass::tint(8))
        .stroke(egui::Stroke::new(1.0, glass::tint(16)))
        .corner_radius(egui::CornerRadius::same(14))
        .inner_margin(egui::Margin::same(14))
}

/// The piano-sound download button / progress.
fn sound_download(ui: &mut Ui, info: &UiInfo, acts: &mut Vec<UiAction>) {
    if let Some(p) = info.sound_progress {
        ui.add(egui::ProgressBar::new(p).show_percentage().desired_width(ui.available_width().min(380.0)));
    } else if glass::primary(ui, "Download piano sound").clicked() {
        acts.push(UiAction::DownloadSound);
    }
    if !info.sound_msg.is_empty() {
        ui.weak(&info.sound_msg);
    }
}

const LABEL_W: f32 = 165.0;

/// One settings row: the label in a fixed column on the left, the control filling the rest.
pub(crate) fn row<R>(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        let h = ui.spacing().interact_size.y;
        ui.allocate_ui_with_layout(egui::vec2(LABEL_W, h), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.set_min_width(LABEL_W);
            ui.add(egui::Label::new(RichText::new(label).color(Color32::from_rgb(206, 203, 230))).truncate());
        });
        ui.spacing_mut().slider_width = (ui.available_width() - 78.0).max(80.0);
        add(ui)
    })
    .inner
}

/// Decimals that suit a slider's range, so values read the same everywhere.
fn decimals(lo: f64, hi: f64) -> usize {
    let span = (hi - lo).abs();
    if span >= 40.0 {
        0
    } else if span >= 4.0 {
        1
    } else {
        2
    }
}

pub(crate) fn slider(ui: &mut Ui, label: &str, v: &mut f32, r: RangeInclusive<f32>) -> egui::Response {
    let d = decimals(*r.start() as f64, *r.end() as f64);
    row(ui, label, |ui| glass::knob_slider(ui, v, r, d, false))
}

/// A slider for whole numbers or f64 values.
fn nslider<N: egui::emath::Numeric>(ui: &mut Ui, label: &str, v: &mut N, r: RangeInclusive<N>) -> egui::Response {
    let d = if N::INTEGRAL { 0 } else { decimals(r.start().to_f64(), r.end().to_f64()) };
    row(ui, label, |ui| glass::knob_slider(ui, v, r, d, false))
}

/// A slider for a fraction shown as a percentage.
fn pct_slider<N: egui::emath::Numeric>(ui: &mut Ui, v: &mut N, r: RangeInclusive<N>, prefix: &'static str) -> egui::Response {
    let w = (ui.available_width() - 66.0).max(60.0);
    let a = glass::knob_rail(ui, v, r.clone(), 2, false, w);
    let b = ui.add_sized(
        [56.0, 26.0],
        egui::DragValue::new(v).range(r).speed(0.005).custom_formatter(move |x, _| format!("{prefix}{:.0}%", x * 100.0)).custom_parser(|t| {
            t.trim().trim_start_matches('+').trim_end_matches('%').trim().parse::<f64>().ok().map(|x| x / 100.0)
        }),
    );
    let mut out = a | b.clone();
    if b.changed() {
        out.mark_changed();
    }
    out
}

fn color(ui: &mut Ui, label: &str, hex: &mut String) {
    row(ui, label, |ui| {
        let mut rgb = parse_hex(hex);
        ui.spacing_mut().interact_size.x = 56.0;
        if egui::color_picker::color_edit_button_srgb(ui, &mut rgb).changed() {
            *hex = format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]);
        }
    });
}

pub(crate) fn combo_str(ui: &mut Ui, id: &str, label: &str, v: &mut String, opts: &[(&str, &str)]) {
    let cur = opts.iter().find(|o| o.0 == v.as_str()).map(|o| o.1).unwrap_or(v.as_str()).to_string();
    row(ui, label, |ui| {
        egui::ComboBox::from_id_salt(id).width(ui.available_width() - 8.0).selected_text(cur).show_ui(ui, |ui| {
            for (val, name) in opts {
                ui.selectable_value(v, val.to_string(), *name);
            }
        });
    });
}

fn parse_hex(s: &str) -> [u8; 3] {
    let h = s.trim().trim_start_matches('#');
    let v = u32::from_str_radix(h, 16).unwrap_or(0xffffff);
    if h.len() == 3 {
        [(((v >> 8) & 0xF) * 17) as u8, (((v >> 4) & 0xF) * 17) as u8, ((v & 0xF) * 17) as u8]
    } else {
        [(v >> 16) as u8, (v >> 8) as u8, v as u8]
    }
}

fn file_name(p: &str) -> String {
    Path::new(p).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| p.to_string())
}

pub(crate) fn note_name(n: u8) -> String {
    const N: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    format!("{}{}", N[(n % 12) as usize], n as i32 / 12 - 1)
}

enum RowAct {
    Open,
    Learn,
    Star,
}

/// A library section's heading; click to fold or unfold. Returns true when clicked.
fn group_header(ui: &mut Ui, name: &str, n: usize, folded: bool) -> bool {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 30.0), egui::Sense::click());
    let p = ui.painter();
    let col = if resp.hovered() { glass::INK } else { Color32::from_rgb(176, 168, 220) };
    let c = egui::pos2(rect.left() + 9.0, rect.center().y);
    let pts = if folded {
        vec![c + egui::vec2(-2.5, -4.5), c + egui::vec2(2.5, 0.0), c + egui::vec2(-2.5, 4.5)]
    } else {
        vec![c + egui::vec2(-4.5, -2.0), c + egui::vec2(0.0, 2.5), c + egui::vec2(4.5, -2.0)]
    };
    p.add(egui::Shape::line(pts, egui::Stroke::new(1.8, col)));
    p.text(egui::pos2(rect.left() + 22.0, rect.center().y), egui::Align2::LEFT_CENTER, name, glass::semibold(13.5), col);
    p.text(egui::pos2(rect.right() - 8.0, rect.center().y), egui::Align2::RIGHT_CENTER, n.to_string(), egui::FontId::proportional(12.5), glass::FAINT);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// One song in the library: a star, its title (click to open) and, in Songs, a Learn button.
fn song_row(ui: &mut Ui, title: &str, fav: bool, learn_tab: bool, salt: (&str, &str)) -> Option<RowAct> {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 38.0), egui::Sense::click());
    let learn_rect = egui::Rect::from_min_size(egui::pos2(rect.right() - 70.0, rect.top() + 4.0), egui::vec2(64.0, 30.0));
    let star_rect = egui::Rect::from_center_size(egui::pos2(rect.left() + 18.0, rect.center().y), egui::vec2(30.0, 30.0));
    let hot = resp.hovered() || (!learn_tab && ui.rect_contains_pointer(learn_rect));
    if hot {
        ui.painter().rect_filled(rect, 10.0, glass::tint(12));
    }
    let sb = ui.interact(star_rect, ui.scope_id().with(("star", salt)), egui::Sense::click());
    let sb = sb.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(if fav { "Remove from favorites" } else { "Add to favorites" });
    let col = if fav {
        Color32::from_rgb(255, 205, 90)
    } else if sb.hovered() {
        glass::INK
    } else if hot {
        glass::DIM
    } else {
        Color32::from_rgba_unmultiplied(255, 255, 255, 46)
    };
    glass::star(ui.painter(), star_rect.center(), 7.5, fav, col);
    let learn = if learn_tab { None } else { Some(ui.put(learn_rect, |ui: &mut Ui| glass::chip(ui, "Learn", false)).on_hover_text("Practice it in Learn")) };
    let right = if learn_tab { rect.right() - 10.0 } else { learn_rect.left() - 10.0 };
    let tp = ui.painter_at(egui::Rect::from_min_max(rect.min, egui::pos2(right, rect.bottom())));
    tp.text(egui::pos2(rect.left() + 38.0, rect.center().y), egui::Align2::LEFT_CENTER, title, egui::FontId::proportional(14.5), glass::INK);
    if sb.clicked() {
        Some(RowAct::Star)
    } else if learn.is_some_and(|l| l.clicked()) {
        Some(RowAct::Learn)
    } else if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        Some(RowAct::Open)
    } else {
        None
    }
}

/// A song position slider that seeks only on a real user action. (It must not round or clamp the
/// live position: a rounded value reads as "changed" every frame, which used to seek back to the
/// start and re-strike the first notes about 100 times a second.) Returns the position shown.
fn seek_bar(ui: &mut Ui, pos: f64, dur: f64, drag: &mut Option<f64>, acts: &mut Vec<UiAction>) -> f64 {
    let shown = drag.unwrap_or(pos.clamp(0.0, dur.max(0.1)));
    let w = (ui.available_width() - 100.0).max(60.0);
    let (resp, held) = glass::progress(ui, w, (pos.max(0.0) / dur.max(0.1)) as f32);
    if let Some(h) = held {
        *drag = Some(h as f64 * dur);
        if resp.drag_stopped() || resp.clicked() {
            acts.push(UiAction::SeekTo(h as f64 * dur));
        }
    }
    if !resp.dragged() {
        *drag = None;
    }
    shown
}

pub(crate) fn mmss(t: f64) -> String {
    let t = t.max(0.0) as u64;
    format!("{}:{:02}", t / 60, t % 60)
}

/// Move the song up or down by semitones.
fn transpose_row(ui: &mut Ui, s: &mut Settings) {
    let t = &mut s.playback.transpose;
    row(ui, "Transpose", |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if glass::chip(ui, "  −  ", false).on_hover_text("Down a semitone").clicked() {
            *t = (*t - 1).max(-12);
        }
        let label = match *t {
            0 => "Original key".to_string(),
            k if k > 0 => format!("+{k} semitone{}", if k == 1 { "" } else { "s" }),
            k => format!("{k} semitone{}", if k == -1 { "" } else { "s" }),
        };
        ui.add_sized([118.0, 30.0], egui::Label::new(RichText::new(label).color(glass::INK)));
        if glass::chip(ui, "  +  ", false).on_hover_text("Up a semitone").clicked() {
            *t = (*t + 1).min(12);
        }
        if *t != 0 && glass::chip(ui, "Reset", false).clicked() {
            *t = 0;
        }
    });
}

fn metronome_section(ui: &mut Ui, s: &mut Settings) {
    section(ui, "Metronome");
    let m = &mut s.metronome;
    toggle(ui, &mut m.enabled, "Click on every beat");
    toggle(ui, &mut m.count_in, "Count-in bar before the song");
    nslider(ui, "Click volume", &mut m.volume, 0.0..=1.0);
    nslider(ui, "Tempo (BPM) without a song", &mut m.bpm, 30.0..=240.0);
    nslider(ui, "Beats per bar", &mut m.beats_per_bar, 1..=12);
    toggle(ui, &mut m.visual, "Flash a beat light");
    ui.weak("With a MIDI file, the clicks follow the file's own tempo and time signature (and your speed).");
}

/// "3-aurora-glass" -> "Aurora Glass"
pub fn pretty_preset(name: &str) -> String {
    let n = name.trim_start_matches(|c: char| c.is_ascii_digit()).trim_start_matches(['-', '_', ' ']);
    let n = if n.is_empty() { name } else { n };
    n.split(['-', '_'])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The colors a preset is made of, for its card.
fn preset_swatch(path: &Path) -> Vec<Color32> {
    let src = std::fs::read_to_string(path).unwrap_or_default();
    let t: toml::Table = toml::from_str(&src).unwrap_or_default();
    let get = |sec: &str, k: &str| t.get(sec).and_then(|x| x.get(k)).and_then(|v| v.as_str()).map(|s| s.to_string());
    let arr = |sec: &str, k: &str| -> Vec<String> {
        t.get(sec).and_then(|x| x.get(k)).and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default()
    };
    let scheme = get("colors", "scheme").unwrap_or_else(|| "hands".into());
    let mut cols: Vec<String> = match scheme.as_str() {
        "screen" => [get("colors", "screen_top"), get("colors", "screen_bottom")].into_iter().flatten().collect(),
        "palette" => arr("colors", "palette"),
        "single" => get("colors", "single").into_iter().collect(),
        _ => [get("colors", "left_hand"), get("colors", "right_hand")].into_iter().flatten().collect(),
    };
    if cols.is_empty() {
        cols = vec!["#ff4f8b".into(), "#3fb8ff".into()];
    }
    let bg = get("background", "bottom").unwrap_or_else(|| "#05060c".into());
    let mut out = vec![hex32(&bg)];
    out.extend(cols.iter().map(|c| hex32(c)));
    out
}

fn hex32(s: &str) -> Color32 {
    let [r, g, b] = parse_hex(s);
    Color32::from_rgb(r, g, b)
}

/// A clickable card: the look's preview picture (drawn by the app itself) and its name.
fn preset_card(ui: &mut Ui, w: f32, name: &str, sw: &[Color32], thumb: Option<egui::TextureId>, active: bool) -> egui::Response {
    let pw = w - 12.0;
    let ph = (pw * crate::thumbs::H as f32 / crate::thumbs::W as f32).round();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, ph + 12.0 + 34.0), egui::Sense::click());
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let hot = resp.hovered();
    let p = ui.painter();
    p.rect_filled(rect, 16.0, if hot { glass::tint(18) } else { glass::tint(8) });
    let pv = egui::Rect::from_min_size(rect.min + egui::vec2(6.0, 6.0), egui::vec2(pw, ph));
    match thumb {
        Some(id) => {
            egui::Image::new((id, pv.size())).corner_radius(10).paint_at(ui, pv);
        }
        None => {
            // still being drawn: the look's colors, gently pulsing
            let bg = sw.first().copied().unwrap_or(Color32::BLACK);
            let c = sw.get(1).copied().unwrap_or(glass::ACCENT);
            let t = (ui.input(|i| i.time) * 2.0).sin() as f32 * 0.5 + 0.5;
            let top = Color32::from_rgb(bg.r() / 2, bg.g() / 2, bg.b() / 2);
            let bot = glass::lerp_color(bg, c, 0.10 + 0.10 * t);
            p.add(egui::Shape::mesh(glass::rounded_gradient(pv, 10.0, top, bot, false)));
        }
    }
    p.rect_stroke(pv, 10.0, egui::Stroke::new(1.0, glass::tint(18)), egui::StrokeKind::Inside);
    let ny = rect.bottom() - 18.0;
    p.text(egui::pos2(rect.left() + 14.0, ny), egui::Align2::LEFT_CENTER, name, glass::semibold(14.0), glass::INK);
    if active {
        let pill = egui::Rect::from_center_size(egui::pos2(rect.right() - 30.0, ny), egui::vec2(36.0, 20.0));
        p.rect_filled(pill, 10.0, glass::ACCENT);
        p.text(pill.center(), egui::Align2::CENTER_CENTER, "On", glass::semibold(12.0), Color32::from_rgb(16, 12, 40));
    }
    let stroke = if active {
        egui::Stroke::new(2.0, glass::ACCENT_LIGHT)
    } else if hot {
        egui::Stroke::new(1.0, glass::tint(60))
    } else {
        egui::Stroke::new(1.0, glass::tint(16))
    };
    p.rect_stroke(rect, 16.0, stroke, egui::StrokeKind::Inside);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}
