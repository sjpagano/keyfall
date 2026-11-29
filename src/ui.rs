//! In-app settings menu (egui). Every control edits `Settings` directly, so changes show up on the
//! next frame; the app auto-saves them to config.toml.

use crate::audio::AudioEngine;
use crate::settings::Settings;
use egui::{Color32, RichText, Ui};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::time::Instant;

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
    About,
}

const TABS: [(Tab, &str); 13] = [
    (Tab::Presets, "Presets"),
    (Tab::Notes, "Notes"),
    (Tab::Colors, "Colors"),
    (Tab::Keyboard, "Keyboard"),
    (Tab::Effects, "Effects"),
    (Tab::Background, "Background"),
    (Tab::Sound, "Sound"),
    (Tab::Devices, "Devices"),
    (Tab::Video, "Video"),
    (Tab::Playback, "Play & Record"),
    (Tab::Learn, "Learn"),
    (Tab::Clips, "Clips"),
    (Tab::About, "About"),
];

#[derive(Clone, Copy)]
enum Pick {
    Soundfont,
    Midi,
    Image,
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
}

/// What the Clips tab needs to draw a clip's timeline.
pub struct ClipView {
    /// (start, end, pitch, velocity) in seconds from the clip's start
    pub notes: std::sync::Arc<Vec<(f64, f64, u8, u8)>>,
    pub length: f64,
    pub sel: (f64, f64),
}

pub struct UiInfo {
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
    pub ffmpeg: Option<String>,
    pub ffmpeg_busy: bool,
}

pub struct SettingsPanel {
    pub open: bool,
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
}

impl SettingsPanel {
    pub fn new() -> Self {
        Self {
            open: false,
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
        }
    }

    /// Select a tab by (case-insensitive) name prefix; used by the --tab flag.
    pub fn set_tab(&mut self, name: &str) {
        let n = name.to_lowercase();
        if let Some((t, _)) = TABS.iter().find(|(_, l)| l.to_lowercase().starts_with(&n)) {
            self.tab = *t;
        }
    }

    pub fn mouse_moved(&mut self) {
        self.last_mouse_move = Instant::now();
    }

    pub fn style(ctx: &egui::Context) {
        let mut v = egui::Visuals::dark();
        v.panel_fill = Color32::from_rgba_unmultiplied(14, 16, 24, 238);
        v.window_fill = Color32::from_rgb(20, 22, 32);
        v.selection.bg_fill = Color32::from_rgb(40, 110, 200);
        ctx.set_visuals(v);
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
                Pick::Midi => d.add_filter("MIDI file", &["mid", "midi"]).set_title("Open a MIDI file"),
                Pick::Image => d
                    .add_filter("Picture or video", &["png", "jpg", "jpeg", "webp", "bmp", "mp4", "mov", "m4v", "webm", "mkv", "avi", "gif", "wmv"])
                    .set_title("Background picture or video"),
            };
            let _ = tx.send((what, d.pick_file()));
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

        // finished file dialogs
        if let Some(rx) = &self.pick_rx {
            if let Ok((what, path)) = rx.try_recv() {
                self.pick_rx = None;
                if let Some(p) = path {
                    let ps = p.to_string_lossy().into_owned();
                    match what {
                        Pick::Soundfont => set_soundfont(s, &ps),
                        Pick::Midi => acts.push(UiAction::OpenMidi(p)),
                        Pick::Image => s.background.image = ps,
                    }
                    self.scanned_fonts = false;
                }
            }
        }

        let ctx = root.ctx().clone();
        if let Some((p, msg)) = &info.export {
            if !self.open {
                egui::Area::new(egui::Id::unique("export-progress")).anchor(egui::Align2::CENTER_TOP, [0.0, 14.0]).show(&ctx, |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.set_width(360.0);
                        ui.label(RichText::new("Exporting video").strong());
                        ui.add(egui::ProgressBar::new(*p).show_percentage());
                        ui.weak(msg);
                    });
                });
            }
        }
        if !self.open {
            let recent = self.last_mouse_move.elapsed().as_secs_f32() < 2.5 || self.started.elapsed().as_secs_f32() < 6.0;
            if recent {
                egui::Area::new(egui::Id::unique("gear"))
                    .anchor(egui::Align2::RIGHT_TOP, [-14.0, 14.0])
                    .show(&ctx, |ui| {
                        if ui.button(RichText::new("Settings  (Tab)").size(15.0)).clicked() {
                            self.open = true;
                        }
                    });
            }
            return acts;
        }

        let frame = egui::Frame::side_top_panel(&ctx.global_style())
            .fill(Color32::from_rgba_unmultiplied(14, 16, 24, 238))
            .inner_margin(egui::Margin::same(12));
        egui::Panel::right("settings")
            .resizable(true)
            .default_size(400.0)
            .min_size(320.0)
            .frame(frame)
            .show(root, |ui| {
                ui.horizontal(|ui| {
                    ui.heading("Settings");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Close").on_hover_text("Tab / Esc").clicked() {
                            self.open = false;
                        }
                    });
                });
                ui.horizontal_wrapped(|ui| {
                    for (t, name) in TABS {
                        ui.selectable_value(&mut self.tab, t, name);
                    }
                });
                ui.separator();
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    ui.spacing_mut().slider_width = 170.0;
                    match self.tab {
                        Tab::Presets => self.tab_presets(ui, s, info, &mut acts),
                        Tab::Notes => tab_notes(ui, s),
                        Tab::Colors => tab_colors(ui, s),
                        Tab::Keyboard => tab_keyboard(ui, s),
                        Tab::Effects => tab_effects(ui, s),
                        Tab::Background => self.tab_background(ui, s),
                        Tab::Sound => self.tab_sound(ui, s, info),
                        Tab::Devices => self.tab_devices(ui, s, info, &mut acts),
                        Tab::Video => tab_video(ui, s, info),
                        Tab::Playback => self.tab_playback(ui, s, info, &mut acts),
                        Tab::Learn => self.tab_learn(ui, s, info, &mut acts),
                        Tab::Clips => self.tab_clips(ui, s, info, &mut acts),
                        Tab::About => tab_about(ui, info),
                    }
                    ui.add_space(20.0);
                });
            });
        acts
    }

    fn tab_presets(&mut self, ui: &mut Ui, s: &mut Settings, info: &UiInfo, acts: &mut Vec<UiAction>) {
        ui.label("Click a preset to apply its look. Your devices and sound settings stay as they are.");
        ui.add_space(6.0);
        for (i, name) in info.presets.iter().enumerate() {
            let active = info.active_preset == Some(i);
            let label = if i < 9 { format!("{}   ({})", name, i + 1) } else { name.clone() };
            if ui.add_sized([ui.available_width(), 28.0], egui::Button::selectable(active, label)).clicked() {
                acts.push(UiAction::ApplyPreset(i));
            }
        }
        ui.add_space(10.0);
        ui.separator();
        ui.label(RichText::new("Save the current look").strong());
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.preset_name).hint_text("preset name").desired_width(180.0));
            if ui.button("Save preset").clicked() {
                acts.push(UiAction::SavePreset(self.preset_name.clone()));
                self.preset_name.clear();
            }
        });
        ui.horizontal(|ui| {
            if ui.button("Open presets folder").clicked() {
                acts.push(UiAction::OpenFolder(info.base_dir.join("presets")));
            }
            if ui.button("Reset everything to defaults").clicked() {
                acts.push(UiAction::ResetDefaults);
            }
        });
        ui.add_space(6.0);
        ui.weak("Changes save automatically. Hotkeys: 1-9 presets, C colors, N/P/G/B toggle notes/particles/ripples/bloom.");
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
                ui.weak("Videos loop silently behind the notes (needs ffmpeg, see Play & Record).");
            }
            slider(ui, "Brightness", &mut b.image_brightness, 0.0..=1.5);
        }
        section(ui, "Starfield");
        ui.add(egui::Slider::new(&mut b.stars, 0..=2000).text("Stars"));
        slider(ui, "Star brightness", &mut b.star_brightness, 0.0..=3.0);
        slider(ui, "Twinkle speed", &mut b.star_twinkle, 0.0..=5.0);
        section(ui, "Guide lines");
        ui.checkbox(&mut s.layout.octave_lines, "Octave lines");
        if s.layout.octave_lines {
            color(ui, "Line color", &mut s.layout.octave_line_color);
            slider(ui, "Line opacity", &mut s.layout.octave_line_alpha, 0.0..=0.5);
        }
    }

    fn tab_sound(&mut self, ui: &mut Ui, s: &mut Settings, info: &UiInfo) {
        if !self.scanned_fonts {
            self.scan_soundfonts(s, &info.base_dir);
        }
        let a = &mut s.audio;
        ui.checkbox(&mut a.enabled, "Built-in piano sound");
        ui.checkbox(&mut a.play_live_input, "Play my keyboard through it")
            .on_hover_text("Turn off if your digital piano makes its own sound");
        ui.checkbox(&mut a.play_files, "Play MIDI files through it");
        let status = if info.audio_loading { "loading soundfont...".to_string() } else { info.audio_status.to_string() };
        ui.weak(status);

        section(ui, "SoundFont");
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
            if ui.button("Browse...").clicked() {
                self.pick(Pick::Soundfont);
            }
            if ui.button("Rescan").clicked() {
                self.scanned_fonts = false;
            }
        });
        ui.weak(format!("Tip: put .sf2 files in {}", info.base_dir.join("soundfonts").display()));

        section(ui, "Level & tone");
        if ui.button("Reset sound to SeeMusic match").on_hover_text("Level, tone and reverb back to the values measured against SeeMusic").clicked() {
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
        if ui
            .button("Tutorial-video sound")
            .on_hover_text("Same piano, mixed like popular YouTube piano videos: narrower stereo and louder (measured on 7 popular tutorial and cover videos)")
            .clicked()
        {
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
        ui.checkbox(&mut a.limiter, "Limiter (prevents distortion when boosted)");
        slider(ui, "Bass (dB)", &mut a.eq_low_db, -12.0..=12.0);
        slider(ui, "Treble (dB)", &mut a.eq_high_db, -12.0..=12.0);
        slider(ui, "Stereo width", &mut a.stereo_width, 0.0..=1.5)
            .on_hover_text("Spread of the piano itself. 1 = as recorded (very wide), 0 = mono");
        slider(ui, "Mono bass below (Hz)", &mut a.mono_bass_hz, 0.0..=500.0)
            .on_hover_text("Keeps the low notes centered, like most mixed piano videos. 0 = off");

        section(ui, "Touch");
        slider(ui, "Dynamics", &mut a.dynamics, 0.5..=2.0).on_hover_text(
            "How much quieter soft notes are than hard ones.\n1.0 matches SeeMusic: soft playing stays full and warm.\n2.0 is the SoundFont standard: you must play hard to be heard, which picks the brighter, harsher samples.",
        );
        slider(ui, "Release length", &mut a.release_scale, 0.25..=4.0)
            .on_hover_text("How long notes ring after you let go of a key. 2.0 matches SeeMusic, 1.0 is the SoundFont as written");
        slider(ui, "Re-strike fade (ms)", &mut a.retrigger_fade_ms, 0.0..=300.0)
            .on_hover_text("When a key is played again while it still rings, the old note fades out over this time instead of piling up");
        ui.horizontal(|ui| {
            ui.label("Sample interpolation");
            for (v, l) in [("cubic", "Cubic (clean)"), ("linear", "Linear")] {
                if ui.selectable_label(a.interpolation.eq_ignore_ascii_case(v), l).clicked() {
                    a.interpolation = v.into();
                }
            }
        });

        section(ui, "Reverb");
        let r = &mut a.reverb;
        ui.checkbox(&mut r.enabled, "Reverb");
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
        ui.add(egui::Slider::new(&mut a.max_polyphony, 16..=256).text("Max polyphony"));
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
        egui::ComboBox::from_id_salt("midi-in").width(260.0).selected_text(sel).show_ui(ui, |ui| {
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

        section(ui, "Computer keyboard");
        ui.checkbox(&mut s.midi.computer_keyboard, "Play notes with the computer keyboard (F2)");
        if s.midi.computer_keyboard {
            ui.weak("Z S X D C V G B H N J M play one octave, Q 2 W 3 E R 5 T 6 Y 7 U the next.\nHold Shift for the sustain pedal. Page Up / Page Down change the octave.\nLetter shortcuts are off while this is on.");
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut s.midi.keyboard_octave).range(0..=7));
                ui.label(format!("Octave (Z = C{}, Q = C{})", s.midi.keyboard_octave, s.midi.keyboard_octave + 1));
            });
            ui.add(egui::Slider::new(&mut s.midi.keyboard_velocity, 1..=127).text("How hard the keys play"));
        }

        section(ui, "MIDI output for file playback");
        let sel = if s.midi.playback_output.is_empty() { "None".to_string() } else { s.midi.playback_output.clone() };
        egui::ComboBox::from_id_salt("midi-out").width(260.0).selected_text(sel).show_ui(ui, |ui| {
            ui.selectable_value(&mut s.midi.playback_output, String::new(), "None");
            for n in &self.midi_outputs {
                ui.selectable_value(&mut s.midi.playback_output, n.clone(), n);
            }
        });
        ui.weak("Send loaded songs to your digital piano so it plays them itself.");

        section(ui, "Audio output");
        let sel = if s.audio.device.is_empty() { "System default".to_string() } else { s.audio.device.clone() };
        egui::ComboBox::from_id_salt("audio-out").width(260.0).selected_text(sel).show_ui(ui, |ui| {
            ui.selectable_value(&mut s.audio.device, String::new(), "System default");
            for n in &self.audio_outputs {
                ui.selectable_value(&mut s.audio.device, n.clone(), n);
            }
        });
        let bf = s.audio.buffer_frames;
        let label = |f: u32| if f == 0 { "Device default".to_string() } else { format!("{f} samples") };
        egui::ComboBox::from_label("Buffer").selected_text(label(bf)).show_ui(ui, |ui| {
            for f in [64u32, 128, 256, 512, 1024, 0] {
                ui.selectable_value(&mut s.audio.buffer_frames, f, label(f));
            }
        });
        if s.audio.buffer_frames > 0 && info.sample_rate > 0 {
            ui.weak(format!(
                "About {:.1} ms per buffer at {} Hz. Smaller = less delay; raise it if you hear crackles.",
                s.audio.buffer_frames as f32 * 1000.0 / info.sample_rate as f32,
                info.sample_rate
            ));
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
                ui.weak("Or put ffmpeg.exe next to piano-viz.exe.");
            }
            Some(_) => {}
        }
        let res = [(1280, 720, "720p"), (1920, 1080, "1080p"), (2560, 1440, "1440p"), (3840, 2160, "4K"), (1080, 1920, "Vertical 1080x1920 (Shorts)")];
        let cur = res.iter().find(|r| r.0 == e.width && r.1 == e.height).map_or(format!("{}x{}", e.width, e.height), |r| r.2.to_string());
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("exres").width(200.0).selected_text(cur).show_ui(ui, |ui| {
                for (w, h, n) in res {
                    if ui.selectable_label(e.width == w && e.height == h, n).clicked() {
                        e.width = w;
                        e.height = h;
                    }
                }
            });
            ui.label("Size");
        });
        ui.horizontal(|ui| {
            for f in [30, 60] {
                ui.radio_value(&mut e.fps, f, format!("{f} fps"));
            }
        });
        ui.add(egui::Slider::new(&mut e.quality, 12..=30).text("Quality (lower = sharper, bigger file)"));
        ui.add(egui::Slider::new(&mut e.lead_in, 0.0..=8.0).text("Seconds before the first note"));
        ui.add(egui::Slider::new(&mut e.tail, 0.0..=10.0).text("Seconds after the last note"));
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
        ui.checkbox(&mut c.enabled, "Always keep what I play, so I can clip it afterwards");
        if c.enabled {
            ui.add(egui::Slider::new(&mut c.keep_minutes, 1.0..=30.0).text("Minutes to keep").fixed_decimals(0));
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
            ui.weak("MP4 export needs ffmpeg (see Play & Record).");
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
        ui.horizontal(|ui| {
            if ui.button("Open MIDI file...").clicked() {
                self.pick(Pick::Midi);
            }
            if let Some((name, _, _, playing)) = &info.song {
                ui.label(RichText::new(name).strong());
                if ui.button(if *playing { "Pause" } else { "Play" }).clicked() {
                    acts.push(UiAction::PlayPause);
                }
                if ui.button("Restart").clicked() {
                    acts.push(UiAction::SeekTo(-s.playback.lead_in));
                }
            }
        });
        let l = &mut s.learn;
        section(ui, "Mode");
        ui.radio_value(&mut l.mode, "off".to_string(), "Off (just watch)");
        ui.radio_value(&mut l.mode, "play".to_string(), "Play along: notes keep falling, every note is scored on timing");
        ui.radio_value(&mut l.mode, "wait".to_string(), "Wait for me: the song stops until you press the right keys");
        section(ui, "Sheet music");
        ui.checkbox(&mut l.sheet_music, "Scrolling grand staff at the top")
            .on_hover_text("The song's notes on a treble and bass staff, sliding toward a playhead. Right hand on top.");
        if l.sheet_music {
            slider(ui, "Seconds shown ahead", &mut l.sheet_seconds, 1.0..=15.0);
        }
        section(ui, "Your part");
        ui.horizontal(|ui| {
            ui.radio_value(&mut l.hands, "both".to_string(), "Both hands");
            ui.radio_value(&mut l.hands, "right".to_string(), "Right hand");
            ui.radio_value(&mut l.hands, "left".to_string(), "Left hand");
        });
        ui.weak("The other hand plays by itself.");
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
        ui.checkbox(&mut l.hear_my_part, "Also hear my part from the file");
        ui.checkbox(&mut l.dim_other_hand, "Fade the other hand's notes");
        ui.checkbox(&mut l.hints, "Light up the keys to press (wait mode)");
        ui.checkbox(&mut l.show_score, "Show score and Perfect / Good / Miss on screen");
        section(ui, "Speed");
        ui.horizontal(|ui| {
            for (v, t) in [(0.5, "50%"), (0.75, "75%"), (1.0, "100%")] {
                if ui.selectable_label((s.playback.speed - v).abs() < 0.01, t).clicked() {
                    s.playback.speed = v;
                }
            }
        });
        ui.add(egui::Slider::new(&mut s.playback.speed, 0.1..=2.0).text("Speed").fixed_decimals(2));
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
            ui.checkbox(&mut l.loop_section, format!("Loop {} to {}", mmss(l.loop_a), mmss(l.loop_b)));
        } else {
            ui.weak("Pause where a section starts and press A, then where it ends and press B.");
        }
        ui.checkbox(&mut l.auto_speed, "Speed up a step after each good pass (up to 100%)");
        if l.auto_speed {
            ui.add(egui::Slider::new(&mut l.auto_speed_target, 0.5..=1.0).text("Good pass = accuracy at least").custom_formatter(|v, _| format!("{:.0}%", v * 100.0)));
            ui.add(egui::Slider::new(&mut l.auto_speed_step, 0.01..=0.2).text("Step").custom_formatter(|v, _| format!("+{:.0}%", v * 100.0)));
        }
        section(ui, "Timing");
        ui.add(egui::Slider::new(&mut l.perfect_ms, 20.0..=150.0).text("Perfect within (ms)"));
        ui.add(egui::Slider::new(&mut l.good_ms, 60.0..=400.0).text("Good within (ms)"));
        ui.add(egui::Slider::new(&mut l.offset_ms, -150.0..=150.0).text("Latency offset (ms)"))
            .on_hover_text("If you're always graded late even when on time, move this up by about that much.");
        if ui.button("Watch my last take").on_hover_text("Replays what you played over the song, with misses and wrong keys marked (Enter on the results card)").clicked() {
            acts.push(UiAction::ReviewTake);
        }
        ui.weak("Tip: turn on note names under Keyboard to see the letters while you learn.");
    }

    fn tab_playback(&mut self, ui: &mut Ui, s: &mut Settings, info: &UiInfo, acts: &mut Vec<UiAction>) {
        section(ui, "MIDI file");
        ui.horizontal(|ui| {
            if ui.button("Open MIDI file...").clicked() {
                self.pick(Pick::Midi);
            }
            ui.weak("or drag one onto the window");
        });
        if let Some((name, pos, dur, playing)) = &info.song {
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
            let shown = pos.clamp(0.0, dur.max(0.1));
            let mut p = self.seek_drag.unwrap_or(shown);
            let r = ui.horizontal(|ui| {
                let r = ui.add(
                    egui::Slider::new(&mut p, 0.0..=dur.max(0.1)).show_value(false).clamping(egui::SliderClamping::Never),
                );
                ui.label(format!("{} / {}", mmss(p), mmss(*dur)));
                r
            });
            let r = r.inner;
            if r.dragged() {
                self.seek_drag = Some(p);
            }
            let user = r.drag_stopped() || r.clicked() || (r.changed() && r.has_focus());
            if user && (p - shown).abs() > 0.05 {
                acts.push(UiAction::SeekTo(p));
            }
            if !r.dragged() {
                self.seek_drag = None;
            }
        }
        ui.add(egui::Slider::new(&mut s.playback.speed, 0.1..=3.0).text("Speed").fixed_decimals(2));
        ui.add(egui::Slider::new(&mut s.playback.lead_in, 0.0..=10.0).text("Lead-in (s)"));
        ui.checkbox(&mut s.playback.loop_playback, "Loop");
        ui.checkbox(&mut s.playback.rising_notes_from_file, "Also show rising notes for file playback");
        metronome_section(ui, s);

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
    ui.checkbox(&mut n.enabled, "Show note bars");
    section(ui, "Motion");
    slider(ui, "Speed (px/s)", &mut n.speed, 20.0..=1500.0);
    slider(ui, "Fade starts at", &mut n.fade_start, 0.0..=1.0);
    ui.checkbox(&mut n.sustain_extends, "Sustain pedal keeps bars growing");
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
        slider(ui, "Pattern size", &mut n.texture_scale, 0.3..=4.0);
        slider(ui, "Pattern motion", &mut n.texture_speed, 0.0..=4.0);
    }
    section(ui, "Material");
    slider(ui, "3D bevel", &mut n.bevel, 0.0..=1.5).on_hover_text("Rounded edges with a highlight and a glint.");
    slider(ui, "Inner glow", &mut n.inner_glow, 0.0..=2.0);
    slider(ui, "Heat up near the keys", &mut n.approach_glow, 0.0..=2.0);
    if n.approach_glow > 0.0 {
        slider(ui, "Heat range", &mut n.approach_range, 0.02..=1.0);
    }
    slider(ui, "White-hot contact", &mut n.contact_flash, 0.0..=2.0).on_hover_text("Where a sounding note touches the keys.");
    section(ui, "Shape");
    slider(ui, "Corner radius", &mut n.corner_radius, 0.0..=20.0);
    slider(ui, "Gap between bars", &mut n.gap, 0.0..=8.0);
    slider(ui, "Outline width", &mut n.outline, 0.0..=6.0);
    if n.outline > 0.0 {
        slider(ui, "Outline brightness", &mut n.outline_brightness, 0.0..=4.0);
        opt_color(ui, "Own outline color", &mut n.outline_color, "#fff0ff");
    }
    section(ui, "Light");
    slider(ui, "Brightness", &mut n.emissive, 0.2..=5.0);
    slider(ui, "Glow size", &mut n.glow_size, 0.0..=60.0);
    slider(ui, "Glow strength", &mut n.glow_strength, 0.0..=2.0);
    opt_color(ui, "Own glow color", &mut n.glow_color, "#4a10e0");
    slider(ui, "Flash on hit", &mut n.attack_flash, 0.0..=4.0);
    slider(ui, "Rim highlight", &mut n.edge_highlight, 0.0..=1.5);
    slider(ui, "Gradient", &mut n.gradient, 0.0..=1.0);
}

/// A color that can be left as "" (= follow the note color).
fn opt_color(ui: &mut Ui, label: &str, c: &mut String, default: &str) {
    let mut on = !c.trim().is_empty();
    if ui.checkbox(&mut on, label).changed() {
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
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut c.split_note).range(0..=127));
                ui.label(format!("Split point ({})", note_name(c.split_note)));
            });
        }
    }
    section(ui, "Shading");
    slider(ui, "Soft notes dimmer", &mut c.velocity_brightness, 0.0..=1.0);
    slider(ui, "Black-key notes shade", &mut c.black_key_shade, 0.3..=1.2);
}

fn tab_keyboard(ui: &mut Ui, s: &mut Settings) {
    section(ui, "Note names (for learning)");
    let lb = &mut s.labels;
    ui.checkbox(&mut lb.on_notes, "On the falling notes");
    combo_str(
        ui,
        "lbkeys",
        "On the keys",
        &mut lb.on_keys,
        &[("off", "Off"), ("pressed", "Keys being played"), ("c", "Every C"), ("white", "White keys"), ("all", "All keys")],
    );
    ui.checkbox(&mut lb.chords, "Chord names (C, Am7, F/A...) over the notes");
    ui.checkbox(&mut lb.pedal, "Sustain pedal lamp (lights while the pedal is down)");
    if lb.on_notes || lb.on_keys != "off" || lb.chords {
        combo_str(ui, "lbname", "Names", &mut lb.naming, &[("letters", "Letters (C D E)"), ("solfege", "Solfege (Do Re Mi)")]);
        combo_str(ui, "lbacc", "Black keys", &mut lb.accidentals, &[("sharps", "Sharps (C#)"), ("flats", "Flats (Db)")]);
        ui.checkbox(&mut lb.octave, "Octave number (C4 = middle C)");
        slider(ui, "Text size", &mut lb.size, 0.5..=2.0);
    }
    section(ui, "Keyboard");
    let l = &mut s.layout;
    ui.checkbox(&mut l.show_keyboard, "Show keyboard");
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
    ui.horizontal(|ui| {
        if ui.small_button("88 keys").clicked() {
            l.first_key = 21;
            l.last_key = 108;
        }
        if ui.small_button("76").clicked() {
            l.first_key = 28;
            l.last_key = 103;
        }
        if ui.small_button("61").clicked() {
            l.first_key = 36;
            l.last_key = 96;
        }
        if ui.small_button("49").clicked() {
            l.first_key = 36;
            l.last_key = 84;
        }
    });
    let k = &mut s.keys;
    section(ui, "Keys");
    color(ui, "White keys", &mut k.white_color);
    color(ui, "Black keys", &mut k.black_color);
    combo_str(ui, "keylook", "Look", &mut k.look, &[("realistic", "Realistic (glossy)"), ("flat", "Flat (studio light, matte)")]);
    ui.checkbox(&mut k.light_up, "Light up pressed keys");
    if k.light_up {
        slider(ui, "Light amount", &mut k.light_intensity, 0.0..=1.0);
        let mut own = !k.press_colors.is_empty();
        if ui.checkbox(&mut own, "Pressed keys use their own gradient").changed() {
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
    ui.checkbox(&mut k.shadows, "Shadows");
    ui.checkbox(&mut k.felt, "Felt strip");
    if k.felt {
        color(ui, "Felt color", &mut k.felt_color);
    }
    section(ui, "Hit line");
    ui.checkbox(&mut k.edge_line, "Colored line on top of keys");
    if k.edge_line {
        color(ui, "Line color", &mut k.edge_line_color);
        slider(ui, "Line glow", &mut k.edge_glow, 0.0..=2.0);
    }
    section(ui, "LED strip");
    ui.checkbox(&mut k.led_strip, "Colored light pools along the keyboard edge");
    if k.led_strip {
        slider(ui, "LED brightness", &mut k.led_intensity, 0.0..=4.0);
        slider(ui, "LED spread (keys)", &mut k.led_spread, 0.5..=20.0);
    }
    section(ui, "Horizon glow");
    slider(ui, "Glow rising from the hit line", &mut k.horizon_glow, 0.0..=3.0);
    if k.horizon_glow > 0.0 {
        color(ui, "Horizon color", &mut k.horizon_color);
    }
    slider(ui, "Light spilling into the keys", &mut k.light_spill, 0.0..=3.0);
    section(ui, "Flares");
    ui.checkbox(&mut k.flare, "Glow where notes meet the keys");
    if k.flare {
        slider(ui, "Flare intensity", &mut k.flare_intensity, 0.0..=4.0);
        slider(ui, "Flare size", &mut k.flare_size, 0.2..=4.0);
    }
    slider(ui, "Star flare on each hit", &mut k.hit_flare, 0.0..=2.0);
    if k.hit_flare > 0.0 {
        slider(ui, "Star flare size", &mut k.hit_flare_size, 0.2..=4.0);
    }
    section(ui, "Light beams");
    ui.checkbox(&mut k.beams, "Beams shining up from pressed keys");
    if k.beams {
        slider(ui, "Beam intensity", &mut k.beam_intensity, 0.0..=3.0);
        slider(ui, "Beam width", &mut k.beam_width, 0.5..=8.0);
        slider(ui, "Beam length", &mut k.beam_length, 0.05..=1.0);
    }
}

fn tab_effects(ui: &mut Ui, s: &mut Settings) {
    let sm = &mut s.smoke;
    section(ui, "Smoke");
    ui.checkbox(&mut sm.enabled, "Smoke rising from the keys (GPU fluid)");
    if sm.enabled {
        slider(ui, "Brightness", &mut sm.intensity, 0.0..=3.0);
        slider(ui, "Amount", &mut sm.amount, 0.0..=4.0);
        slider(ui, "Puff on each note", &mut sm.burst, 0.0..=4.0);
        slider(ui, "Rise speed", &mut sm.speed, 0.0..=1500.0);
        slider(ui, "Puff size (keys)", &mut sm.size, 0.3..=6.0);
        slider(ui, "Linger (s)", &mut sm.linger, 0.2..=8.0);
        slider(ui, "Swirl", &mut sm.swirl, 0.0..=80.0);
        combo_str(ui, "smoke-mode", "Kind", &mut sm.mode, &[("glow", "Glowing smoke"), ("ink", "Ink in water (light backgrounds)")]);
        slider(ui, "Volumetric lighting", &mut sm.shading, 0.0..=1.0).on_hover_text("Lit from the keyboard, with self-shadowing.");
        ui.checkbox(&mut sm.notes_stir, "Rising notes stir the smoke");
        ui.horizontal(|ui| {
            ui.radio_value(&mut sm.quality, 1, "Fast");
            ui.radio_value(&mut sm.quality, 2, "Sharp (more GPU)");
            ui.label("Detail");
        });
    }
    let p = &mut s.particles;
    section(ui, "Particles");
    ui.checkbox(&mut p.enabled, "Particles");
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
        slider(ui, "Curling flames", &mut p.curl, 0.0..=2.0).on_hover_text("Particles rise in twin streams that curl out and back in.");
        if p.style == "sparks" {
            slider(ui, "Streak length", &mut p.stretch, 0.0..=0.2);
        }
        slider(ui, "Twinkle", &mut p.twinkle, 0.0..=1.0);
        ui.add(egui::Slider::new(&mut p.burst, 0..=300).text("Burst per note"));
        slider(ui, "Stream while held (/s)", &mut p.emit_rate, 0.0..=400.0);
        slider(ui, "Speed", &mut p.speed, 0.0..=1500.0);
        slider(ui, "Speed variation", &mut p.speed_jitter, 0.0..=1.0);
        slider(ui, "Spread (degrees)", &mut p.spread_deg, 0.0..=180.0);
        slider(ui, "Gravity (negative floats up)", &mut p.gravity, -800.0..=1500.0);
        slider(ui, "Drag", &mut p.drag, 0.0..=6.0);
        slider(ui, "Turbulence", &mut p.turbulence, 0.0..=600.0);
        slider(ui, "Lifetime (s)", &mut p.lifetime, 0.1..=6.0);
        slider(ui, "Size", &mut p.size, 0.5..=20.0);
        slider(ui, "Size variation", &mut p.size_jitter, 0.0..=1.0);
        slider(ui, "Brightness", &mut p.brightness, 0.0..=6.0);
        slider(ui, "White-hot core", &mut p.white_core, 0.0..=1.0);
        ui.add(egui::Slider::new(&mut p.max, 1000..=200000).logarithmic(true).text("Max particles"));
    }
    let r = &mut s.ripples;
    section(ui, "Ripples");
    ui.checkbox(&mut r.enabled, "Rings from each note");
    if r.enabled {
        slider(ui, "Size", &mut r.max_radius, 20.0..=800.0);
        slider(ui, "Duration (s)", &mut r.duration, 0.1..=4.0);
        slider(ui, "Thickness", &mut r.thickness, 0.5..=20.0);
        slider(ui, "Intensity", &mut r.intensity, 0.0..=5.0);
    }
    let b = &mut s.bloom;
    section(ui, "Bloom");
    ui.checkbox(&mut b.enabled, "Bloom (glow around bright things)");
    if b.enabled {
        slider(ui, "Intensity", &mut b.intensity, 0.0..=4.0);
        slider(ui, "Threshold", &mut b.threshold, 0.0..=3.0);
        slider(ui, "Softness", &mut b.soft_knee, 0.0..=1.0);
        ui.add(egui::Slider::new(&mut b.radius, 1..=8).text("Size"));
        slider(ui, "Wide glow amount", &mut b.scatter, 0.0..=1.0);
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
    ui.add(egui::Slider::new(&mut pp.posterize, 0..=16).text("Color levels (0 = off)"));
    slider(ui, "Glitch on hits", &mut pp.glitch, 0.0..=2.0);
    slider(ui, "Duotone", &mut pp.duotone, 0.0..=1.0);
    if pp.duotone > 0.0 {
        color(ui, "Shadows", &mut pp.duotone_dark);
        color(ui, "Highlights", &mut pp.duotone_light);
    }
}

fn tab_video(ui: &mut Ui, s: &mut Settings, info: &UiInfo) {
    let d = &mut s.display;
    ui.label(format!("{:.0} fps, {}, input to GPU {:.2} ms", info.fps, info.present_mode, info.latency_ms));
    ui.weak(&info.gpu);
    section(ui, "Latency");
    combo_str(
        ui,
        "present",
        "Present mode",
        &mut d.present_mode,
        &[
            ("mailbox", "Mailbox (low latency, no tearing)"),
            ("immediate", "Immediate (lowest latency, tears)"),
            ("fifo", "VSync"),
            ("auto", "Auto"),
        ],
    );
    ui.add(egui::Slider::new(&mut d.max_fps, 0..=1000).text("FPS cap (0 = none)"));
    ui.add(egui::Slider::new(&mut d.frame_latency, 1..=3).text("Frames queued"));
    section(ui, "Window");
    ui.checkbox(&mut d.fullscreen, "Fullscreen (F11)");
    slider(ui, "Menu size", &mut d.ui_scale, 0.6..=2.0);
    ui.checkbox(&mut d.show_stats_in_title, "Show stats in window title");
    section(ui, "Graphics API");
    combo_str(
        ui,
        "backend",
        "Backend",
        &mut d.backend,
        &[("auto", "Auto (DirectX 12)"), ("dx12", "DirectX 12"), ("vulkan", "Vulkan"), ("gl", "OpenGL")],
    );
    ui.weak("Backend changes apply next time you start the app.");
}

fn tab_about(ui: &mut Ui, info: &UiInfo) {
    ui.label(RichText::new("Piano Visualizer").strong());
    ui.label("Low-latency piano visualizer with a built-in SoundFont piano.");
    ui.add_space(6.0);
    ui.label("Default piano: Yamaha C5 Grand SoundFont from SeeMusic, based on the Salamander Grand Piano by Alexander Holm, SoundFont by John Nebauer. CC-BY 3.0.");
    ui.add_space(6.0);
    ui.label(format!("Settings folder: {}", info.base_dir.display()));
    section(ui, "Recent log");
    let lines = crate::log::recent();
    for l in lines.iter().rev().take(40) {
        ui.label(RichText::new(l).monospace().size(11.0));
    }
}

// --- helpers -----------------------------------------------------------------------------------

fn section(ui: &mut Ui, title: &str) {
    ui.add_space(8.0);
    ui.label(RichText::new(title).strong().color(Color32::from_rgb(150, 190, 255)));
}

fn slider(ui: &mut Ui, label: &str, v: &mut f32, r: RangeInclusive<f32>) -> egui::Response {
    ui.add(egui::Slider::new(v, r).text(label))
}

fn color(ui: &mut Ui, label: &str, hex: &mut String) {
    ui.horizontal(|ui| {
        let mut rgb = parse_hex(hex);
        if egui::color_picker::color_edit_button_srgb(ui, &mut rgb).changed() {
            *hex = format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]);
        }
        ui.label(label);
    });
}

fn combo_str(ui: &mut Ui, id: &str, label: &str, v: &mut String, opts: &[(&str, &str)]) {
    let cur = opts.iter().find(|o| o.0 == v.as_str()).map(|o| o.1).unwrap_or(v.as_str()).to_string();
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt(id).width(200.0).selected_text(cur).show_ui(ui, |ui| {
            for (val, name) in opts {
                ui.selectable_value(v, val.to_string(), *name);
            }
        });
        ui.label(label);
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

fn note_name(n: u8) -> String {
    const N: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    format!("{}{}", N[(n % 12) as usize], n as i32 / 12 - 1)
}

fn mmss(t: f64) -> String {
    let t = t.max(0.0) as u64;
    format!("{}:{:02}", t / 60, t % 60)
}

fn metronome_section(ui: &mut Ui, s: &mut Settings) {
    section(ui, "Metronome");
    let m = &mut s.metronome;
    ui.horizontal(|ui| {
        ui.checkbox(&mut m.enabled, "Click on every beat");
        ui.checkbox(&mut m.count_in, "Count-in bar before the song");
    });
    ui.add(egui::Slider::new(&mut m.volume, 0.0..=1.0).text("Click volume"));
    ui.add(egui::Slider::new(&mut m.bpm, 30.0..=240.0).text("Tempo (BPM) without a song").fixed_decimals(0));
    ui.add(egui::Slider::new(&mut m.beats_per_bar, 1..=12).text("Beats per bar"));
    ui.checkbox(&mut m.visual, "Flash a beat light");
    ui.weak("With a MIDI file, the clicks follow the file's own tempo and time signature (and your speed).");
}
