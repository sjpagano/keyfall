//! Keyfall: low-latency MIDI piano visualizer with a built-in SF2 piano.
//!
//! Frame order is chosen for minimum input-to-photon latency:
//!   1. optional frame-cap wait, settings menu (egui) and housekeeping
//!   2. acquire swapchain image (where vsync/back-pressure blocks)
//!   3. drain MIDI that arrived up to *this instant*
//!   4. simulate + build + submit + present
//! so every frame shows input that is at most a few hundred microseconds old when GPU work starts.

// Release builds are a normal windowed app with no console; logs go to keyfall.log.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[macro_use]
mod log;
mod appinfo;
mod glass;
mod thumbs;
mod audio;
mod gfx;
mod learn;
mod export;
mod bgvideo;
mod tutorial;
mod ytdl;
mod updater;
mod library;
mod midi_ble;
mod clips;
mod chords;
mod theory;
mod half;
mod half_ui;
mod pedal;
mod pedal_ui;
mod piano_key;
mod practice_ui;
mod drills;
mod drills_ui;
mod reflex;
mod flow;
mod daily;
mod coach_ui;
mod progress;
mod midi;
mod net;
mod scene;
mod settings;
mod song;
mod score;
mod musicxml;
mod fingering;
mod page;
mod ui;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

use winit::application::ApplicationHandler;
use winit::event::{ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{Fullscreen, Window, WindowId};

use audio::{AudioEngine, AudioTx};
use gfx::{DrawList, Gfx, UiPaint};
use midi::MidiHub;
use scene::{Layout, Scene};
use settings::{AudioCfg, DisplayCfg, MidiCfg, Settings, SettingsManager};
use song::{Player, Recorder, Song};
use ui::{SettingsPanel, UiAction, UiInfo};

type BgImage = (String, Option<(u32, u32, Vec<u8>)>);

struct App {
    mgr: SettingsManager,
    s: Settings,
    saved: Settings,
    dirty_since: Option<Instant>,
    applied_audio: AudioCfg,
    applied_midi: MidiCfg,
    applied_display: DisplayCfg,
    bg_requested: String,
    bg_rx: Option<Receiver<BgImage>>,
    t0: Instant,
    window: Option<Arc<Window>>,
    gfx: Option<Gfx>,
    ui_ctx: egui::Context,
    ui_state: Option<egui_winit::State>,
    panel: SettingsPanel,
    thumbs: thumbs::Thumbs,
    scene: Scene,
    list: DrawList,
    audio: AudioEngine,
    audio_tx: AudioTx,
    play_live: Arc<AtomicBool>,
    hub: MidiHub,
    midi_out: Option<midi::MidiOut>,
    player: Option<Player>,
    learn: Option<learn::Learn>,
    /// `--learn-sim`: plays your part with human-ish timing, to try the learning mode without a keyboard
    /// test hook: PV_TEST_DRILL_PLAY=seconds answers each drill question after that long
    drill_sim: Option<f64>,
    drill_sim_at: f64,
    learn_sim: bool,
    /// computer keys held as piano keys: (key, pitch)
    pc_keys: Vec<(winit::keyboard::KeyCode, u8)>,
    sim_cursor: usize,
    sim_wait: Option<f64>,
    sim_offs: Vec<(f64, u8)>,
    recorder: Option<Recorder>,
    mods: ModifiersState,
    last_frame: Instant,
    frames: u32,
    stat_t: Instant,
    lat_sum: f64,
    lat_n: u32,
    lat_max: f64,
    fps_last: f64,
    work_sum: f64,
    lat_last: f64,
    title_extra: String,
    pending_file: Option<PathBuf>,
    demo: Option<Demo>,
    /// scale / arpeggio / improvising practice
    trainer: theory::Trainer,
    /// ear and sight-reading drills
    drill: drills::Drill,
    reflex: reflex::Reflex,
    flow: flow::Flow,
    daily: Option<daily::Daily>,
    /// what you know of each key, and how much of it is solid (major, minor)
    progress: progress::Progress,
    progress_saved: f64,
    solid: [[f32; 12]; 2],
    known_rev: Option<u32>,
    /// pedal practice, and the example it can play
    pedal: pedal::Coach,
    pedal_demo: Option<pedal::Demo>,
    pedal_rounds: u32,
    /// half pedaling drills, and their example
    half: half::Coach,
    half_demo: Option<half::Demo>,
    /// test hook: MIDI to play as if from a keyboard, (seconds, message), latest first
    test_midi: Vec<(f64, [u8; 3])>,
    /// soft chords to improvise over
    backing: Option<theory::Backing>,
    /// the run loaded as falling notes: (plan, tempo bits, wait mode)
    practice_song: Option<(theory::Plan, u32, bool)>,
    /// circle tour: keys played clean this session
    tour_done: [bool; 12],
    export: Option<export::ExportJob>,
    export_msg: String,
    ffmpeg: Option<PathBuf>,
    bg_video: Option<bgvideo::VideoBg>,
    ffmpeg_rx: Option<Receiver<Option<PathBuf>>>,
    ffmpeg_dl: Option<Receiver<Result<PathBuf, String>>>,
    /// `--export`: export the file given on the command line, then quit
    auto_export: bool,
    /// the last MIDI file opened (kept after it finishes, for export)
    last_song: Option<Song>,
    /// the open song as loaded (before transposing), its file, and the transpose it is shown at
    song_base: Option<Song>,
    song_path: Option<String>,
    applied_transpose: i32,
    clip_buf: clips::ClipBuffer,
    clip: Option<clips::Clip>,
    clip_msg: String,
    metro_prev: f64,
    metro_target: Option<f64>,
    metro_free: Option<(Instant, i64)>,
    /// no config.toml existed when the app started: a new install
    fresh_install: bool,
    /// on-screen message and when it was shown
    toast: Option<(String, Instant)>,
    update_rx: Option<Receiver<Result<Option<updater::Release>, String>>>,
    /// the check was started from the menu (show "up to date")
    update_manual: bool,
    update_rel: Option<updater::Release>,
    update_dl: Option<updater::Download>,
    update_msg: String,
    sound_dl: Option<updater::Download>,
    sound_msg: String,
    net: net::Net,
    /// the room as of this frame
    tv: net::View,
    /// hosting: the song file sent to the room
    together_sent: Option<String>,
    /// playing along: the shared song loaded here
    together_song: Option<u32>,
    /// my own recent key presses while in a room (pitch, when), for harmony arcs
    my_presses: Vec<(u8, Instant)>,
    /// stacked pianos: each friend's own scene (slot, scene, its draw list)
    bands: Vec<(u8, Scene, DrawList)>,
    /// my band's draw list while stacked
    band_list: DrawList,
    /// learning from a tutorial video
    tutorial: Option<tutorial::Tutorial>,
    /// the stretch the tutorial loops over (between two checkpoints)
    tutorial_loop: Option<(f64, f64)>,
    /// presses of the piano key that pauses and rewinds the song or video
    piano_taps: piano_key::Taps,
    /// the song and its pause key that were last looked at, to say once when it isn't the usual one
    piano_key_said: Option<(String, Option<u8>)>,
    /// fetching a tutorial video from a link
    fetch: Option<ytdl::Fetch>,
    fetch_msg: String,
    /// a video asked for while ffmpeg is still being looked for (opened at start)
    pending_tutorial: Option<String>,
    /// the video's keys that are lit up (shown on your keys), and how colorful each usually is
    tutorial_lit: [bool; 128],
    tutorial_base: tutorial::LitState,
}

/// `--demo`: plays a looping chord pattern as if from a keyboard, to preview effects without one.
struct Demo {
    next: f64,
    step: usize,
    offs: Vec<(f64, u8)>,
}

impl Demo {
    fn tick(&mut self, now: f64, out: &mut Vec<[u8; 3]>) {
        const PROG: [[u8; 4]; 4] = [[48, 60, 64, 67], [45, 57, 60, 64], [41, 53, 57, 60], [43, 55, 59, 62]];
        self.offs.retain(|&(t, p)| {
            if t <= now {
                out.push([0x80, p, 0]);
                false
            } else {
                true
            }
        });
        while self.next <= now {
            let bar = (self.step / 8) % 4;
            let i = self.step % 8;
            let chord = PROG[bar];
            if i == 0 {
                out.push([0x90, chord[0], 100]);
                out.push([0x90, chord[0] - 12, 90]);
                self.offs.push((now + 1.7, chord[0]));
                self.offs.push((now + 1.7, chord[0] - 12));
            }
            let pat = [1usize, 2, 3, 2, 1, 2, 3, 2];
            let octave = if (self.step / 32) % 2 == 0 { 12 } else { 24 };
            let p = chord[pat[i]] + octave;
            let vel = 70 + ((self.step * 37) % 50) as u8;
            out.push([0x90, p, vel]);
            self.offs.push((now + 0.18, p));
            if i == 4 {
                out.push([0x90, chord[3] + 24, 110]);
                self.offs.push((now + 0.6, chord[3] + 24));
            }
            self.step += 1;
            self.next += 0.21;
        }
    }
}

/// Test hook: PV_TEST_MIDI=file plays "seconds status data1 data2" lines as if from a keyboard.
fn test_midi() -> Vec<(f64, [u8; 3])> {
    let Some(text) = std::env::var("PV_TEST_MIDI").ok().and_then(|p| std::fs::read_to_string(p).ok()) else { return vec![] };
    let mut v: Vec<(f64, [u8; 3])> = text
        .lines()
        .filter_map(|l| {
            let n: Vec<f64> = l.split_whitespace().filter_map(|x| x.parse().ok()).collect();
            (n.len() == 4).then(|| (n[0], [n[1] as u8, n[2] as u8, n[3] as u8]))
        })
        .collect();
    v.sort_by(|a, b| b.0.total_cmp(&a.0));
    v
}

impl App {
    fn new(pending_file: Option<PathBuf>) -> Self {
        let mut mgr = SettingsManager::new();
        let fresh_install = mgr.created_config;
        library::install_free_songs(&mgr.base_dir);
        log::init(&mgr.base_dir.join("keyfall.log"));
        let s = match mgr.load() {
            Ok(s) => s,
            Err(e) => {
                log!("Settings error, using defaults: {e}");
                Settings::default()
            }
        };
        log!("Config: {}", mgr.config_path.display());
        // normalise the file (adds new options, applies migrations)
        if let Err(e) = mgr.save_config(&s) {
            log!("Could not write config: {e}");
        }
        // show the look picked last time as picked (its settings are already in config.toml)
        if !s.display.look.is_empty() {
            mgr.active_preset = mgr.preset_files.iter().position(|p| p.file_name().is_some_and(|f| f.to_string_lossy() == s.display.look));
        }
        let mut audio = AudioEngine::new();
        let audio_tx = audio.sender();
        audio.apply(&s.audio);
        let play_live = Arc::new(AtomicBool::new(s.audio.enabled && s.audio.play_live_input));
        let hub = MidiHub::start(&s.midi.input_filter, audio_tx.clone(), play_live.clone());
        let midi_out = midi::open_output(&s.midi.playback_output);
        let net = net::Net::start(audio_tx.clone(), hub.inject.clone());
        // test hooks: PV_TEST_HOST hosts a room at start, PV_TEST_JOIN=address joins one
        if std::env::var("PV_TEST_HOST").is_ok() {
            net.host(&s.together.name, net::parse_color(&s.together.color), s.together.shared);
        }
        if let Ok(a) = std::env::var("PV_TEST_JOIN") {
            net.join(&a, &s.together.name, net::parse_color(&s.together.color));
        }
        half::configure(&s);
        let progress = progress::Progress::load(&mgr.base_dir.join("progress.json"));
        let ui_ctx = egui::Context::default();
        SettingsPanel::style(&ui_ctx);
        ui_ctx.set_zoom_factor(s.display.ui_scale.clamp(0.5, 3.0));
        Self {
            saved: s.clone(),
            dirty_since: None,
            applied_audio: s.audio.clone(),
            applied_midi: s.midi.clone(),
            applied_display: s.display.clone(),
            bg_requested: String::new(),
            bg_rx: None,
            mgr,
            s,
            t0: Instant::now(),
            window: None,
            gfx: None,
            ui_ctx,
            ui_state: None,
            panel: SettingsPanel::new(),
            thumbs: thumbs::Thumbs::default(),
            scene: Scene::new(),
            list: DrawList::default(),
            audio,
            audio_tx,
            play_live,
            hub,
            midi_out,
            player: None,
            learn: None,
            drill_sim: std::env::var("PV_TEST_DRILL_PLAY").ok().and_then(|v| v.parse().ok()),
            drill_sim_at: 0.0,
            learn_sim: std::env::args().any(|a| a == "--learn-sim"),
            pc_keys: Vec::new(),
            sim_cursor: 0,
            sim_wait: None,
            sim_offs: Vec::new(),
            recorder: None,
            mods: ModifiersState::empty(),
            last_frame: Instant::now(),
            frames: 0,
            stat_t: Instant::now(),
            lat_sum: 0.0,
            lat_n: 0,
            lat_max: 0.0,
            fps_last: 0.0,
            work_sum: 0.0,
            lat_last: 0.0,
            title_extra: String::new(),
            pending_file,
            demo: None,
            trainer: theory::Trainer::default(),
            drill: drills::Drill::default(),
            reflex: reflex::Reflex::default(),
            flow: flow::Flow::default(),
            daily: None,
            progress,
            progress_saved: 0.0,
            solid: [[0.0; 12]; 2],
            known_rev: None,
            pedal: pedal::Coach::default(),
            pedal_demo: None,
            pedal_rounds: 0,
            half: half::Coach::default(),
            half_demo: None,
            test_midi: test_midi(),
            backing: None,
            practice_song: None,
            tour_done: [false; 12],
            export: None,
            export_msg: String::new(),
            ffmpeg: None,
            bg_video: None,
            ffmpeg_rx: None,
            ffmpeg_dl: None,
            auto_export: std::env::args().any(|a| a == "--export"),
            last_song: None,
            song_base: None,
            song_path: None,
            applied_transpose: 0,
            clip_buf: clips::ClipBuffer::default(),
            clip: None,
            clip_msg: String::new(),
            metro_prev: f64::NEG_INFINITY,
            metro_target: None,
            metro_free: None,
            fresh_install,
            toast: None,
            update_rx: None,
            update_manual: false,
            update_rel: None,
            update_dl: None,
            update_msg: String::new(),
            sound_dl: None,
            sound_msg: String::new(),
            net,
            tv: net::View::default(),
            together_sent: None,
            together_song: None,
            my_presses: Vec::new(),
            bands: Vec::new(),
            band_list: DrawList::default(),
            tutorial: None,
            tutorial_loop: None,
            piano_taps: Default::default(),
            piano_key_said: None,
            fetch: None,
            fetch_msg: String::new(),
            pending_tutorial: None,
            tutorial_lit: [false; 128],
            tutorial_base: tutorial::LitState::new(30.0),
        }
    }

    fn now(&self) -> f64 {
        self.t0.elapsed().as_secs_f64()
    }

    /// Push any changed settings to the subsystems that need them, and auto-save.
    fn sync_settings(&mut self) {
        // transpose changed: rebuild the song in place, keeping the position
        if self.s.playback.transpose != self.applied_transpose {
            self.applied_transpose = self.s.playback.transpose;
            if let (Some(base), Some(pos), Some(playing)) = (self.song_base.clone(), self.player.as_ref().map(|p| p.pos), self.player.as_ref().map(|p| p.playing)) {
                self.stop_song_sound();
                let song = base.transposed(self.s.playback.transpose);
                self.learn = Some(learn::Learn::new(&song, &self.s.learn));
                self.last_song = Some(song.clone());
                self.player = Some(Player::new(song, 0.0));
                self.seek_to(pos);
                if let Some(p) = self.player.as_mut() {
                    p.playing = playing;
                }
            }
        }
        // remember this song's own settings
        if let Some(path) = &self.song_path {
            let now = settings::SongPrefs {
                speed: self.s.playback.speed,
                loop_a: self.s.learn.loop_a,
                loop_b: self.s.learn.loop_b,
                loop_section: self.s.learn.loop_section,
                hands: self.s.learn.hands.clone(),
                transpose: self.s.playback.transpose,
            };
            if self.s.library.songs.get(path) != Some(&now) {
                self.s.library.songs.insert(path.clone(), now);
            }
        }
        if self.s.audio != self.applied_audio {
            if let Some(found) = find_soundfont(&self.s.audio.soundfont, &self.mgr.base_dir) {
                self.s.audio.soundfont = found;
            }
            self.audio.apply(&self.s.audio);
            self.play_live.store(self.s.audio.enabled && self.s.audio.play_live_input, Ordering::Relaxed);
            self.applied_audio = self.s.audio.clone();
        }
        half::configure(&self.s);
        if self.s.midi != self.applied_midi {
            self.hub.set_filter(&self.s.midi.input_filter);
            if self.s.midi.playback_output != self.applied_midi.playback_output {
                self.midi_out = midi::open_output(&self.s.midi.playback_output);
            }
            self.applied_midi = self.s.midi.clone();
        }
        if self.s.display != self.applied_display {
            if let Some(g) = self.gfx.as_mut() {
                g.reconfigure(&self.s);
            }
            if let Some(w) = &self.window {
                if w.fullscreen().is_some() != self.s.display.fullscreen {
                    w.set_fullscreen(if self.s.display.fullscreen { Some(Fullscreen::Borderless(None)) } else { None });
                }
            }
            self.ui_ctx.set_zoom_factor(self.s.display.ui_scale.clamp(0.5, 3.0));
            self.applied_display = self.s.display.clone();
        }
        if self.s.background.image != self.bg_requested && self.gfx.is_some() && self.tutorial.is_none() {
            self.bg_requested = self.s.background.image.clone();
            let path = self.bg_requested.clone();
            self.bg_video = None;
            if !path.is_empty() && bgvideo::is_video(&path) {
                if let Some(g) = self.gfx.as_mut() {
                    g.set_background(None);
                }
                match &self.ffmpeg {
                    Some(ff) => match bgvideo::VideoBg::start(ff, &path) {
                        Ok(v) => self.bg_video = Some(v),
                        Err(e) => log!("Background video '{path}': {e}"),
                    },
                    None if self.ffmpeg_rx.is_none() => {
                        self.flash("video backgrounds need ffmpeg: Menu > Songs > Export video".into())
                    }
                    None => {}
                }
            } else if path.is_empty() {
                if let Some(g) = self.gfx.as_mut() {
                    g.set_background(None);
                }
            } else {
                let max = self.gfx.as_ref().map(|g| g.max_texture_side()).unwrap_or(4096).min(8192) as u32;
                let (tx, rx) = channel();
                self.bg_rx = Some(rx);
                std::thread::spawn(move || {
                    let img = image::open(&path).map(|i| {
                        let i = if i.width() > max || i.height() > max { i.thumbnail(max, max) } else { i };
                        let rgba = i.to_rgba8();
                        (rgba.width(), rgba.height(), rgba.into_raw())
                    });
                    if let Err(e) = &img {
                        log!("Background image '{path}': {e}");
                    }
                    let _ = tx.send((path, img.ok()));
                });
            }
        }
        if let (Some(v), Some(g), None) = (&self.bg_video, self.gfx.as_mut(), &self.tutorial) {
            if let Some(frame) = v.latest() {
                g.update_background(bgvideo::W, bgvideo::H, &frame);
            }
        }
        if let Some(rx) = &self.bg_rx {
            if let Ok((path, img)) = rx.try_recv() {
                self.bg_rx = None;
                if path == self.s.background.image {
                    if let Some(g) = self.gfx.as_mut() {
                        g.set_background(img);
                    }
                }
            }
        }
        // auto-save shortly after the last change
        if self.s != self.saved {
            match self.dirty_since {
                None => self.dirty_since = Some(Instant::now()),
                Some(t) if t.elapsed() > Duration::from_millis(800) => {
                    if let Err(e) = self.mgr.save_config(&self.s) {
                        log!("Could not save settings: {e}");
                    }
                    self.saved = self.s.clone();
                    self.dirty_since = None;
                }
                _ => {}
            }
        }
    }

    /// Reload config.toml (after an outside edit).
    fn reload(&mut self) {
        // config.toml already holds the picked look plus your changes, so don't lay the look over it again
        let keep = self.mgr.active_preset.take();
        let r = self.mgr.load();
        self.mgr.active_preset = keep;
        match r {
            Ok(s) => {
                self.s = s;
                self.saved = self.s.clone();
                self.flash("Settings file reloaded".into());
            }
            Err(e) => {
                log!("{e}");
                self.flash("config error (see About > log)".into());
            }
        }
    }

    /// Apply a preset's look, keeping devices, sound and playback settings.
    fn apply_preset(&mut self, i: Option<usize>) {
        self.mgr.scan_presets();
        if let Some(i) = i {
            if i >= self.mgr.preset_files.len() {
                self.flash(format!("no preset {}", i + 1));
                return;
            }
        }
        self.mgr.active_preset = i;
        match self.mgr.load() {
            Ok(mut n) => {
                n.audio = self.s.audio.clone();
                n.midi = self.s.midi.clone();
                n.display = self.s.display.clone();
                n.display.look = i
                    .and_then(|i| self.mgr.preset_files.get(i))
                    .and_then(|p| p.file_name())
                    .map(|f| f.to_string_lossy().into_owned())
                    .unwrap_or_default();
                n.playback = self.s.playback.clone();
                n.recording = self.s.recording.clone();
                n.layout = self.s.layout.clone();
                self.s = n;
                if let Some(g) = self.gfx.as_mut() {
                    g.reset_effects();
                }
                self.flash(ui::pretty_preset(&self.mgr.preset_name()));
            }
            Err(e) => {
                log!("{e}");
                self.flash("preset error (see About > log)".into());
            }
        }
    }

    fn flash(&mut self, msg: String) {
        log!("{msg}");
        self.toast = Some((msg.clone(), Instant::now()));
        self.title_extra = msg;
    }

    /// Ask GitHub for a newer version: from the menu, each time the app opens, and every few
    /// hours while it stays open (when checking automatically is on).
    fn check_updates(&mut self, manual: bool, at_start: bool) {
        if self.update_rx.is_some() || self.update_dl.is_some() {
            return;
        }
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let gap = if at_start { 0 } else { 6 * 3600 };
        if !manual && (!self.s.updates.check_automatically || now.saturating_sub(self.s.updates.last_check) < gap) {
            return;
        }
        self.s.updates.last_check = now;
        self.update_manual = manual;
        if manual {
            self.update_msg = "Checking for updates...".into();
        }
        self.update_rx = Some(updater::check());
    }

    /// Background work for updates and the piano sound download.
    fn poll_downloads(&mut self) {
        // (only once a check has run: the test and preview modes never start one)
        if self.update_rel.is_none() && self.s.updates.last_check != 0 {
            self.check_updates(false, false);
        }
        if let Some(rx) = &self.update_rx {
            if let Ok(r) = rx.try_recv() {
                self.update_rx = None;
                match r {
                    Ok(Some(rel)) => {
                        if self.update_manual || rel.version != self.s.updates.skip_version {
                            log!("Update available: {}", rel.version);
                            self.update_msg.clear();
                            self.update_rel = Some(rel);
                        }
                    }
                    Ok(None) => {
                        if self.update_manual {
                            self.update_msg = format!("You have the newest version ({}).", appinfo::VERSION);
                        }
                    }
                    Err(e) => {
                        log!("Update check: {e}");
                        if self.update_manual {
                            self.update_msg = format!("Couldn't check for updates: {e}");
                        }
                    }
                }
            }
        }
        if let Some(dl) = &self.update_dl {
            if let Ok(r) = dl.done.try_recv() {
                self.update_dl = None;
                let done = r.and_then(|zip| updater::install(&zip));
                match done {
                    Ok(exe) => {
                        log!("Updated, restarting");
                        let _ = self.mgr.save_config(&self.s);
                        if updater::relaunch(&exe) {
                            std::process::exit(0);
                        }
                        self.update_msg = "Updated. Close and reopen the app to finish.".into();
                        self.update_rel = None;
                    }
                    Err(e) => {
                        log!("Update failed: {e}");
                        self.update_msg = format!("Update failed: {e}");
                    }
                }
            }
        }
        if let Some(dl) = &self.sound_dl {
            if let Ok(r) = dl.done.try_recv() {
                self.sound_dl = None;
                match r {
                    Ok(p) => {
                        self.sound_msg.clear();
                        let p = p.to_string_lossy().into_owned();
                        self.s.audio.soundfont = p.clone();
                        self.s.audio.recent_soundfonts.retain(|x| !x.eq_ignore_ascii_case(&p));
                        self.s.audio.recent_soundfonts.insert(0, p);
                        self.flash("Piano sound installed".into());
                    }
                    Err(e) => self.sound_msg = format!("Couldn't download the piano sound: {e}"),
                }
            }
        }
    }

    fn open_file(&mut self, path: PathBuf) {
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        match ext.as_str() {
            "sf2" => {
                let p = path.to_string_lossy().into_owned();
                self.s.audio.soundfont = p.clone();
                self.s.audio.recent_soundfonts.retain(|x| !x.eq_ignore_ascii_case(&p));
                self.s.audio.recent_soundfonts.insert(0, p);
                self.flash("loading soundfont".into());
            }
            "png" | "jpg" | "jpeg" | "webp" | "bmp" => {
                self.s.background.image = path.to_string_lossy().into_owned();
            }
            _ if tutorial::is_video(&path) => self.open_tutorial(&path.to_string_lossy()),
            "zip" => match library::install_pack(&self.mgr.base_dir, &path) {
                Ok((name, n)) => {
                    self.panel.rescan_library();
                    self.flash(format!("Added {n} songs: Songs > {name}"));
                }
                Err(e) => self.flash(format!("Couldn't add that song pack: {e}")),
            },
            _ => self.load_song(path),
        }
    }

    fn load_song(&mut self, path: PathBuf) {
        match Song::load(&path) {
            Ok(mut song) => {
                // a MusicXML file names its own piece
                if !musicxml::is_musicxml(&path) || song.name.is_empty() || library::free_title(&path).is_some() {
                    song.name = library::title(&path);
                }
                let p = path.to_string_lossy().into_owned();
                let r = &mut self.s.library.recent;
                r.retain(|x| x != &p);
                r.insert(0, p.clone());
                r.truncate(10);
                // the song's own speed, loop, hand and transpose from last time
                let prefs = self.s.library.songs.get(&p).cloned().unwrap_or_else(|| settings::SongPrefs { hands: self.s.learn.hands.clone(), ..Default::default() });
                self.s.playback.speed = prefs.speed;
                self.s.playback.transpose = prefs.transpose.clamp(-12, 12);
                self.s.learn.loop_a = prefs.loop_a;
                self.s.learn.loop_b = prefs.loop_b;
                self.s.learn.loop_section = prefs.loop_section;
                self.s.learn.hands = prefs.hands;
                self.set_song(song);
                self.song_path = Some(p);
            }
            Err(e) => self.flash(format!("can't load {}: {e}", path.display())),
        }
    }

    fn set_song(&mut self, song: Song) {
        if self.tutorial.is_some() {
            self.close_tutorial();
        }
        self.song_path = None;
        self.song_base = Some(song.clone());
        self.applied_transpose = self.s.playback.transpose;
        let song = song.transposed(self.s.playback.transpose);
        {
            {
                self.stop_song_sound();
                let mut chans: Vec<u8> = song.notes.iter().map(|n| n.ch + 1).collect();
                chans.sort();
                chans.dedup();
                log!(
                    "Loaded {} ({} notes, {} events, {:.0}s, channels {:?}, MIDI out: {})",
                    song.name,
                    song.notes.len(),
                    song.events.len(),
                    song.duration,
                    chans,
                    if self.midi_out.is_some() { self.s.midi.playback_output.as_str() } else { "off" }
                );
                self.flash(format!("playing {}", song.name));
                self.learn = Some(learn::Learn::new(&song, &self.s.learn));
                self.last_song = Some(song.clone());
                self.metro_target = song.notes.first().map(|n| n.start);
                self.metro_prev = -self.s.playback.lead_in;
                self.player = Some(Player::new(song, self.s.playback.lead_in));
            }
        }
    }

    /// Stacked pianos: a scene for each friend while in a Jam room (each on their own piano).
    fn sync_bands(&mut self) {
        let on = self.s.together.stack && matches!(self.tv.role, net::Role::Hosting | net::Role::Joined) && !self.tv.shared;
        let want: Vec<u8> = if on { self.tv.players.iter().filter(|p| !p.me).map(|p| p.slot).take(3).collect() } else { Vec::new() };
        if self.bands.iter().map(|b| b.0).eq(want.iter().copied()) {
            return;
        }
        let mut old = std::mem::take(&mut self.bands);
        for slot in want {
            match old.iter().position(|b| b.0 == slot) {
                Some(i) => self.bands.push(old.remove(i)),
                None => self.bands.push((slot, Scene::new(), DrawList::default())),
            }
        }
    }

    /// Where a player's keyboard edge is (y in px) and the layout their notes use.
    fn player_band(&self, slot: Option<u8>, w: f32, h: f32) -> (Layout, f32) {
        if self.bands.is_empty() {
            return (Layout::new(&self.s, w, h), 0.0);
        }
        let bh = (h / (self.bands.len() + 1) as f32).floor().max(1.0);
        let i = slot.and_then(|s| self.bands.iter().position(|b| b.0 == s)).map_or(0, |i| i + 1);
        (Layout::new(&self.s, w, bh), h - bh * (i + 1) as f32)
    }

    /// In a room with a song everyone shares (hosting one, or following the host's).
    fn together_shared_song(&self) -> bool {
        match self.tv.role {
            net::Role::Hosting => self.together_sent.is_some() && self.together_sent == self.song_path,
            net::Role::Joined => self.together_song.is_some() && self.together_song == self.tv.song.as_ref().map(|s| s.id),
            _ => false,
        }
    }

    /// Play a song together: the host shares its song and where it is; players load it and follow.
    fn together_song_sync(&mut self) {
        // the part I play, so the others' copies leave it to me
        let hand = match (&self.learn, &self.player) {
            (Some(l), Some(_)) if l.active() => match self.s.learn.hands.to_lowercase().as_str() {
                "left" => 1,
                "right" => 2,
                _ => 3,
            },
            _ => 0,
        };
        self.net.set_my_hand(hand);
        match self.tv.role {
            net::Role::Hosting => {
                self.together_song = None;
                if self.song_path.is_some() && self.together_sent != self.song_path {
                    let path = self.song_path.clone().unwrap_or_default();
                    match std::fs::read(&path) {
                        Ok(data) => {
                            let name = Path::new(&path).file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_else(|| "song.mid".into());
                            self.net.share_song(&name, data);
                        }
                        Err(e) => log!("Play together: can't share {path}: {e}"),
                    }
                    self.together_sent = self.song_path.clone();
                }
                let st = self.player.as_ref().filter(|_| self.together_shared_song()).map(|p| net::SongState {
                    playing: p.playing,
                    pos: p.pos,
                    speed: self.s.playback.speed as f32,
                    transpose: self.s.playback.transpose.clamp(-12, 12) as i8,
                });
                self.net.set_song_state(st);
            }
            net::Role::Joined => {
                self.together_sent = None;
                let Some(song) = self.tv.song.clone() else { return };
                if self.together_song != Some(song.id) {
                    let dir = self.mgr.base_dir.join("together");
                    let _ = std::fs::create_dir_all(&dir);
                    let path = dir.join(&song.name);
                    match std::fs::write(&path, song.data.as_slice()) {
                        Ok(()) => {
                            self.load_song(path);
                            if let Some(p) = self.player.as_mut() {
                                p.playing = false;
                            }
                            self.flash(format!("{} shared {}", self.tv.players.iter().find(|p| p.host).map_or("The host", |p| p.name.as_str()), song.name.trim_end_matches(".mid")));
                        }
                        Err(e) => log!("Play together: can't save the shared song: {e}"),
                    }
                    self.together_song = Some(song.id);
                }
                let Some((id, st)) = self.tv.song_now() else { return };
                if id != song.id {
                    return;
                }
                self.s.playback.speed = st.speed as f64;
                self.s.playback.transpose = st.transpose as i32;
                let Some(p) = self.player.as_mut() else { return };
                if p.playing != st.playing {
                    p.playing = st.playing;
                    if !st.playing {
                        self.stop_song_sound();
                    }
                }
                let off = self.player.as_ref().map_or(0.0, |p| p.pos - st.pos);
                // drift is eased out so the music never stutters; a real jump follows the host
                if off.abs() > 0.08 {
                    self.seek_to(st.pos);
                } else if off.abs() > 0.01 {
                    if let Some(p) = self.player.as_mut() {
                        p.pos -= off * 0.05;
                    }
                }
            }
            _ => {
                self.together_sent = None;
                self.together_song = None;
                self.net.set_song_state(None);
            }
        }
    }

    /// Watch the last learning run back.
    fn review_take(&mut self) {
        let ok = self.learn.as_mut().is_some_and(|l| l.start_review());
        if !ok {
            self.flash("no take to watch yet".into());
            return;
        }
        self.seek_to(-self.s.playback.lead_in);
        if let Some(p) = self.player.as_mut() {
            p.playing = true;
        }
    }

    fn take_clip(&mut self) {
        if !self.s.clips.enabled {
            self.flash("instant replay is off (Clips tab)".into());
            return;
        }
        if self.clip_buf.is_empty() {
            self.clip = None;
            self.flash("nothing played to clip yet".into());
        } else {
            self.clip = self.clip_buf.snapshot(Instant::now());
            self.flash("clip taken - trim it in the Clips tab".into());
        }
        self.panel.open = true;
        self.panel.set_tab("clips");
    }

    fn stop_song_sound(&mut self) {
        let t = self.now();
        self.scene.release_all(t, true);
        if self.s.audio.play_files {
            for ch in 0..16u8 {
                self.audio_tx.midi([0xB0 | ch, 64, 0]);
                self.audio_tx.midi([0xB0 | ch, 123, 0]);
            }
        }
        if let Some(out) = self.midi_out.as_mut() {
            for ch in 0..16u8 {
                let _ = out.send(&[0xB0 | ch, 64, 0]);
                let _ = out.send(&[0xB0 | ch, 123, 0]);
            }
        }
    }

    fn seek_to(&mut self, t: f64) {
        self.stop_song_sound();
        if let Some(p) = self.player.as_mut() {
            p.seek(t);
            self.sim_cursor = p.song.notes.partition_point(|n| n.start < p.pos);
            self.metro_prev = p.pos;
            self.metro_target = p.song.notes.iter().find(|n| n.start >= p.pos - 1e-6).map(|n| n.start);
            if let Some(l) = self.learn.as_mut() {
                l.on_seek(&p.song, p.pos);
            }
            let ctl = p.controller_state();
            if self.s.audio.play_files {
                for b in ctl {
                    self.audio_tx.midi(b);
                }
            }
        }
    }

    fn seek(&mut self, delta: f64) {
        if let Some(p) = &self.player {
            let t = p.pos + delta;
            self.seek_to(t);
        }
    }

    fn play_pause(&mut self) {
        if self.learn.as_ref().is_some_and(|l| l.results) {
            if let Some(l) = self.learn.as_mut() {
                l.review = false;
            }
            self.seek_to(-self.s.playback.lead_in);
            if let Some(p) = self.player.as_mut() {
                p.playing = true;
            }
            return;
        }
        let mut stop = false;
        if let Some(p) = self.player.as_mut() {
            p.playing = !p.playing;
            stop = !p.playing;
        }
        if stop {
            self.stop_song_sound();
        }
    }

    fn toggle_record(&mut self) {
        if let Some(rec) = self.recorder.take() {
            let n = rec.len();
            let f = Path::new(&self.s.recording.folder);
            let folder = if f.is_absolute() { f.to_path_buf() } else { self.mgr.base_dir.join(f) };
            match rec.save(&folder) {
                Ok(p) => self.flash(format!("saved {n} events to {}", p.display())),
                Err(e) => self.flash(format!("recording failed: {e}")),
            }
        } else {
            self.recorder = Some(Recorder::start());
            self.flash("recording...".into());
        }
    }

    /// Metronome and count-in clicks. Follows the song's own beat grid while a song plays,
    /// otherwise the tempo set in the menu.
    fn metronome(&mut self, now: f64) {
        let m = self.s.metronome.clone();
        let vol = m.volume;
        let mut clicks: Vec<bool> = Vec::new();
        match self.player.as_ref() {
            Some(p) if p.playing => {
                self.metro_free = None;
                let (prev, pos) = (self.metro_prev, p.pos);
                self.metro_prev = pos;
                if pos <= prev || (!m.enabled && !m.count_in) {
                    return;
                }
                let song = &p.song;
                // the grid: the file's beats (extended back into the lead-in), or the menu tempo
                let bpb = m.beats_per_bar.clamp(1, 16) as i64;
                let (grid, bar_len): (Vec<(f64, bool)>, f64) = if song.beats.len() >= 2 {
                    let len0 = song.beats[1].0 - song.beats[0].0;
                    let per_bar = song.beats.iter().skip(1).position(|b| b.1).map_or(bpb, |i| i as i64 + 1);
                    let mut g: Vec<(f64, bool)> = Vec::new();
                    let lo = song.beats.partition_point(|b| b.0 <= prev);
                    if prev < song.beats[0].0 {
                        let mut k = ((song.beats[0].0 - prev) / len0).ceil() as i64;
                        while k > 0 {
                            g.push((song.beats[0].0 - k as f64 * len0, k % per_bar == 0));
                            k -= 1;
                        }
                    }
                    for b in song.beats[lo..].iter().take_while(|b| b.0 <= pos) {
                        g.push(*b);
                    }
                    (g, len0 * per_bar as f64)
                } else {
                    let len = 60.0 / m.bpm.clamp(20.0, 400.0);
                    let anchor = song.notes.first().map_or(0.0, |n| n.start);
                    let k0 = ((prev - anchor) / len).floor() as i64 + 1;
                    let k1 = ((pos - anchor) / len).floor() as i64;
                    ((k0..=k1).map(|k| (anchor + k as f64 * len, k.rem_euclid(bpb) == 0)).collect(), len * bpb as f64)
                };
                for (b, down) in grid {
                    if b <= prev || b > pos {
                        continue;
                    }
                    let count = m.count_in && self.metro_target.is_some_and(|t| b < t - 1e-3 && b >= t - bar_len - 0.02);
                    if m.enabled || count {
                        clicks.push(down);
                    }
                }
            }
            _ if m.enabled => {
                let t = Instant::now();
                let (start, last) = *self.metro_free.get_or_insert((t, -1));
                let n = (t.saturating_duration_since(start).as_secs_f64() * m.bpm.clamp(20.0, 400.0) / 60.0).floor() as i64;
                if n > last {
                    self.metro_free = Some((start, n));
                    clicks.push(n.rem_euclid(m.beats_per_bar.clamp(1, 16) as i64) == 0);
                }
            }
            _ => self.metro_free = None,
        }
        // a long frame can cross more than one beat: click once, on the latest
        if clicks.len() > 1 {
            clicks.drain(..clicks.len() - 1);
        }
        for down in clicks {
            if std::env::var("PV_LOG_CLICKS").is_ok() {
                log!("click {} at song {:.3}", if down { "DOWN" } else { "beat" }, self.player.as_ref().map_or(-99.0, |p| p.pos));
            }
            if self.s.audio.enabled {
                self.audio_tx.click(down, vol);
            }
            self.scene.beat = Some((now, down));
        }
    }

    /// A video background asked for before ffmpeg was found: try again now.
    fn retry_video_background(&mut self) {
        if self.ffmpeg.is_some() && self.bg_video.is_none() && bgvideo::is_video(&self.s.background.image) {
            self.bg_requested.clear();
        }
    }

    fn look_for_ffmpeg(&mut self) {
        let (tx, rx) = std::sync::mpsc::channel();
        let (cfg, base) = (self.s.export.ffmpeg.clone(), self.mgr.base_dir.clone());
        std::thread::spawn(move || {
            let _ = tx.send(export::find_ffmpeg(&cfg, &base));
        });
        self.ffmpeg_rx = Some(rx);
    }

    fn start_export(&mut self) {
        if self.export.is_some() {
            return;
        }
        let Some(song) = self.player.as_ref().map(|p| p.song.clone()).or_else(|| self.last_song.clone()) else {
            self.export_msg = "Open a MIDI file first".into();
            return;
        };
        let Some(ff) = self.ffmpeg.clone() else {
            self.export_msg = "ffmpeg is needed for video export".into();
            return;
        };
        let font = self.audio.font();
        if font.is_none() && self.audio.is_loading() {
            self.export_msg = "The piano sound is still loading, try again in a moment".into();
            return;
        }
        let Some(gfx) = self.gfx.as_ref() else { return };
        match export::ExportJob::start(gfx, &self.s, song, font, &self.mgr.base_dir, ff) {
            Ok(j) => {
                log!("Exporting to {}", j.out.display());
                self.export_msg.clear();
                self.export = Some(j);
            }
            Err(e) => self.export_msg = format!("Export failed: {e}"),
        }
    }

    /// Background work for export and the ffmpeg search/download.
    fn poll_export(&mut self) {
        if let Some(rx) = &self.ffmpeg_rx {
            if let Ok(p) = rx.try_recv() {
                self.ffmpeg = p;
                self.ffmpeg_rx = None;
                self.retry_video_background();
            }
        }
        if let Some(rx) = &self.ffmpeg_dl {
            if let Ok(r) = rx.try_recv() {
                self.ffmpeg_dl = None;
                match r {
                    Ok(p) => {
                        self.export_msg = format!("ffmpeg ready ({})", p.display());
                        self.ffmpeg = Some(p);
                        self.retry_video_background();
                    }
                    Err(e) => self.export_msg = format!("Couldn't get ffmpeg: {e}"),
                }
            }
        }
        if self.auto_export && self.export.is_none() && self.ffmpeg_rx.is_none() {
            if self.last_song.is_some() && self.ffmpeg.is_some() && !self.audio.is_loading() {
                self.start_export();
                if self.export.is_none() {
                    log!("{}", self.export_msg);
                    std::process::exit(1);
                }
            } else if self.ffmpeg.is_none() {
                log!("--export: ffmpeg not found");
                std::process::exit(1);
            }
        }
        let (Some(job), Some(gfx)) = (self.export.as_mut(), self.gfx.as_mut()) else { return };
        match job.step(gfx, &self.s, 40.0) {
            export::Step::Working => {}
            export::Step::Done(p) => {
                log!("Export finished: {}", p.display());
                self.export_msg = format!("Saved {}", p.display());
                self.export = None;
                if self.auto_export {
                    std::process::exit(0);
                }
            }
            export::Step::Failed(e) => {
                log!("Export failed: {e}");
                self.export_msg = format!("Export failed: {e}");
                self.export = None;
                if self.auto_export {
                    std::process::exit(1);
                }
            }
        }
    }

    /// `--learn-sim`: stands in for a player at a keyboard (for testing and screenshots).
    fn simulate_player(&mut self, now: f64) {
        let (Some(l), Some(p)) = (self.learn.as_mut(), self.player.as_ref()) else { return };
        if !l.active() || !p.playing || l.results || l.review {
            return;
        }
        let hash = |i: usize| ((i as u64).wrapping_mul(0x9E3779B97F4A7C15) >> 40) as f64 / (1u64 << 24) as f64;
        let mut press: Vec<u8> = Vec::new();
        if l.mode == learn::Mode::Wait {
            if l.waiting {
                let wait = self.sim_wait.get_or_insert(now);
                if now - *wait > 0.35 {
                    press.extend((0..128u8).filter(|&k| l.hint(k)));
                    if hash((now * 3.0) as usize) < 0.08 {
                        press.push(press.first().map_or(60, |k| k + 2));
                    }
                    self.sim_wait = None;
                }
            }
        } else {
            let speed = self.s.playback.speed;
            for (i, n) in p.song.notes.iter().enumerate().skip(self.sim_cursor) {
                let jitter = (hash(i) - 0.45) * 0.2 * speed;
                if n.start + jitter > p.pos {
                    break;
                }
                self.sim_cursor = i + 1;
                if !l.target[i] || hash(i + 7) < 0.04 {
                    continue;
                }
                press.push(n.pitch);
            }
        }
        for k in press {
            let b = [0x90, k, 80];
            l.on_press(&p.song, &self.s.learn, k, p.pos, self.s.playback.speed, now);
            self.scene.midi(b, now, false, &self.s);
            self.sim_offs.push((now + 0.25, k));
            if self.play_live.load(Ordering::Relaxed) {
                self.audio_tx.midi(b);
            }
        }
        let offs: Vec<u8> = self.sim_offs.iter().filter(|o| o.0 <= now).map(|o| o.1).collect();
        self.sim_offs.retain(|o| o.0 > now);
        for k in offs {
            if let (Some(l), Some(p)) = (self.learn.as_mut(), self.player.as_ref()) {
                l.on_release(k, p.pos);
            }
            self.scene.midi([0x80, k, 0], now, false, &self.s);
            if self.play_live.load(Ordering::Relaxed) {
                self.audio_tx.midi([0x80, k, 0]);
            }
        }
    }

    fn handle_action(&mut self, a: UiAction) {
        match a {
            UiAction::TogetherHost => {
                let t = &self.s.together;
                self.net.host(&t.name, net::parse_color(&t.color), t.shared);
            }
            UiAction::TogetherJoin => {
                let t = &self.s.together;
                self.net.join(&t.last_address, &t.name, net::parse_color(&t.color));
            }
            UiAction::TogetherLeave => self.net.leave(),
            UiAction::Drill(a) => self.drill_act(a),
            UiAction::PracticeRestart => {
                self.trainer.restart();
                self.pedal.restart(self.now());
                self.half.restart();
            }
            UiAction::PedalDemo(v) => {
                self.stop_pedal_demo();
                self.pedal_demo = v.map(|clean| pedal::Demo::new(self.s.theory.key, self.s.pedal.minor, clean, self.now()));
            }
            UiAction::HalfDemo(v) => {
                self.stop_pedal_demo();
                self.half_demo = v.map(|half| half::Demo::new(self.s.theory.key, self.s.pedal.minor, half, self.now()));
            }
            UiAction::TutorialOpen(p) => self.open_tutorial(&p.to_string_lossy()),
            UiAction::TutorialFetch(url) => self.fetch_tutorial(url),
            UiAction::TutorialCancelFetch => {
                self.fetch = None;
                self.fetch_msg = "Download stopped".into();
            }
            UiAction::TutorialClose => self.close_tutorial(),
            UiAction::TutorialPlayPause => self.tutorial_play_pause(),
            UiAction::TutorialSeek(t, done) => {
                if let Some(tu) = self.tutorial.as_mut() {
                    tu.seek(t, done);
                }
            }
            UiAction::TutorialAddCheckpoint => self.add_checkpoint(),
            UiAction::TutorialLoop => self.toggle_tutorial_loop(),
            UiAction::TutorialDetect => {
                if let Some(tu) = self.tutorial.as_mut() {
                    tu.detect();
                }
            }
            UiAction::TutorialCalibrate(on) => {
                if let Some(tu) = self.tutorial.as_mut() {
                    tu.calibrating = on;
                }
            }
            UiAction::ApplyPreset(i) => self.apply_preset(Some(i)),
            UiAction::SavePreset(name) => match self.mgr.save_preset(&self.s, &name) {
                Ok(p) => self.flash(format!("saved preset {}", p.display())),
                Err(e) => self.flash(format!("save failed: {e}")),
            },
            UiAction::ResetDefaults => {
                let mut d = Settings::default();
                d.audio = self.s.audio.clone();
                d.midi = self.s.midi.clone();
                self.s = d;
                self.mgr.active_preset = None;
                self.s.display.look.clear();
                self.flash("reset to defaults".into());
            }
            UiAction::OpenMidi(p) => self.open_file(p),
            UiAction::ListenSong(p) => {
                self.s.learn.mode = "off".into();
                self.open_file(p);
            }
            UiAction::LearnSong(p) => {
                if self.s.learn.mode == "off" {
                    self.s.learn.mode = if self.s.learn.last_mode == "play" { "play".into() } else { "wait".into() };
                }
                self.open_file(p);
                if let Some(pl) = self.player.as_mut() {
                    pl.playing = false;
                    self.flash("Press Space (or Play) when you're ready".into());
                }
            }
            UiAction::PlayPause => self.play_pause(),
            UiAction::StopSong => {
                self.stop_song_sound();
                self.player = None;
                self.learn = None;
            }
            UiAction::ReviewTake => self.review_take(),
            UiAction::TakeClip => self.take_clip(),
            UiAction::ClipSelect(a, b) => {
                if let Some(c) = self.clip.as_mut() {
                    c.sel = (a.clamp(0.0, c.length), b.clamp(0.0, c.length));
                }
            }
            UiAction::ClipDiscard => self.clip = None,
            UiAction::ClipSave => {
                if let Some(c) = &self.clip {
                    let f = Path::new(&self.s.clips.folder);
                    let folder = if f.is_absolute() { f.to_path_buf() } else { self.mgr.base_dir.join(f) };
                    match c.save(&folder) {
                        Ok(p) => {
                            self.clip_msg = format!("Saved {}", p.display());
                            self.flash(self.clip_msg.clone());
                        }
                        Err(e) => self.clip_msg = format!("Couldn't save: {e}"),
                    }
                }
            }
            UiAction::ClipPlay | UiAction::ClipLearn | UiAction::ClipExport => {
                if let Some(song) = self.clip.as_ref().map(|c| c.to_song()) {
                    self.s.playback.transpose = 0;
                    self.set_song(song);
                    match a {
                        UiAction::ClipLearn => {
                            if self.s.learn.mode == "off" {
                                self.s.learn.mode = "wait".into();
                            }
                            self.panel.set_tab("learn");
                        }
                        UiAction::ClipExport => {
                            self.start_export();
                            self.panel.set_tab("play");
                        }
                        _ => {}
                    }
                }
            }
            UiAction::StartExport => self.start_export(),
            UiAction::CancelExport => {
                if let Some(mut e) = self.export.take() {
                    e.cancel();
                    self.export_msg = "Export cancelled".into();
                }
            }
            UiAction::FindFfmpeg => self.look_for_ffmpeg(),
            UiAction::DownloadFfmpeg => {
                if self.ffmpeg_dl.is_none() {
                    self.export_msg = "Downloading ffmpeg...".into();
                    self.ffmpeg_dl = Some(export::download_ffmpeg(self.mgr.base_dir.clone()));
                }
            }
            UiAction::SetLoop(a, b) => {
                self.s.learn.loop_a = a;
                self.s.learn.loop_b = b;
                self.s.learn.loop_section = b > a;
            }
            UiAction::SeekTo(t) => self.seek_to(t),
            UiAction::ToggleRecord => self.toggle_record(),
            UiAction::RescanMidi => self.hub.force_rescan(),
            UiAction::CheckUpdates => self.check_updates(true, false),
            UiAction::InstallUpdate => {
                if let (Some(rel), None) = (&self.update_rel, &self.update_dl) {
                    let dir = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.to_path_buf())).unwrap_or_else(|| self.mgr.base_dir.clone());
                    self.update_msg = format!("Downloading version {}...", rel.version);
                    self.update_dl = Some(updater::download(rel.zip_url.clone(), dir.join("update.zip"), rel.size));
                }
            }
            UiAction::SkipUpdate => {
                if let Some(rel) = self.update_rel.take() {
                    self.s.updates.skip_version = rel.version;
                }
            }
            UiAction::DownloadSound => {
                if self.sound_dl.is_none() {
                    self.sound_msg.clear();
                    let dest = self.mgr.base_dir.join("soundfonts").join(appinfo::SOUND_FILE);
                    self.sound_dl = Some(updater::download_sound(dest));
                }
            }
            UiAction::DismissWelcome => self.s.display.welcome_done = true,
            UiAction::OpenUrl(u) => {
                if u.starts_with("https://") {
                    #[cfg(windows)]
                    let _ = std::process::Command::new("explorer").arg(&u).spawn();
                    #[cfg(not(windows))]
                    let _ = std::process::Command::new("xdg-open").arg(&u).spawn();
                }
            }
            UiAction::OpenFolder(p) => {
                let _ = std::fs::create_dir_all(&p);
                #[cfg(windows)]
                let _ = std::process::Command::new("explorer").arg(&p).spawn();
                #[cfg(not(windows))]
                let _ = std::process::Command::new("xdg-open").arg(&p).spawn();
            }
        }
    }

    /// Computer keyboard as a piano. Returns true when the key was used as a piano key.
    fn computer_key(&mut self, ev: &winit::event::KeyEvent) -> bool {
        use winit::keyboard::{KeyCode, PhysicalKey};
        let PhysicalKey::Code(code) = ev.physical_key else { return false };
        let down = ev.state == ElementState::Pressed;
        if code == KeyCode::F2 {
            if down && !ev.repeat {
                self.s.midi.computer_keyboard = !self.s.midi.computer_keyboard;
                if !self.s.midi.computer_keyboard {
                    self.release_computer_keys();
                }
                self.flash(if self.s.midi.computer_keyboard {
                    "computer keyboard plays notes (F2 to stop)".into()
                } else {
                    "computer keyboard: shortcuts".into()
                });
            }
            return true;
        }
        if !self.s.midi.computer_keyboard || self.mods.control_key() || self.mods.alt_key() {
            return false;
        }
        let send = |app: &mut Self, b: [u8; 3]| {
            if app.play_live.load(Ordering::Relaxed) {
                app.audio_tx.midi(b); // sound first, like a MIDI keyboard
            }
            net::tap(b);
            let _ = app.hub.inject.send(midi::RawMidi { t: Instant::now(), bytes: b, len: 3, remote: false });
        };
        match code {
            KeyCode::ShiftLeft | KeyCode::ShiftRight => {
                if !ev.repeat {
                    send(self, [0xB0, 64, if down { 127 } else { 0 }]);
                }
                return true;
            }
            KeyCode::PageUp | KeyCode::PageDown => {
                if down {
                    self.release_computer_keys();
                    let d = if code == KeyCode::PageUp { 1 } else { -1 };
                    self.s.midi.keyboard_octave = (self.s.midi.keyboard_octave + d).clamp(0, 7);
                    self.flash(format!("Z key = C{}", self.s.midi.keyboard_octave));
                }
                return true;
            }
            _ => {}
        }
        let Some(off) = computer_key_offset(code) else { return false };
        let pitch = ((self.s.midi.keyboard_octave + 1) * 12 + off).clamp(0, 127) as u8;
        if down {
            if ev.repeat || self.pc_keys.iter().any(|k| k.0 == code) {
                return true;
            }
            self.pc_keys.push((code, pitch));
            send(self, [0x90, pitch, self.s.midi.keyboard_velocity.clamp(1, 127)]);
        } else if let Some(i) = self.pc_keys.iter().position(|k| k.0 == code) {
            let (_, p) = self.pc_keys.remove(i);
            send(self, [0x80, p, 0]);
        }
        true
    }

    fn release_computer_keys(&mut self) {
        for (_, p) in std::mem::take(&mut self.pc_keys) {
            if self.play_live.load(Ordering::Relaxed) {
                self.audio_tx.midi([0x80, p, 0]);
            }
            net::tap([0x80, p, 0]);
            let _ = self.hub.inject.send(midi::RawMidi { t: Instant::now(), bytes: [0x80, p, 0], len: 3, remote: false });
        }
    }

    /// What the chord wheel and the practice card show.
    fn theory_view(&self) -> practice_ui::TheoryView {
        let now = self.now();
        let t = &self.trainer;
        let trainer = t.active().then(|| practice_ui::TrainerView {
            mode: self.s.theory.mode.clone(),
            title: t.ex.title.clone(),
            labels: t.ex.labels.clone(),
            idx: t.idx,
            done: t.done_at.is_some(),
            last: t.last,
            best: t.best,
            mistakes: t.mistakes,
            wrong: t.wrong.map(|(p, at)| (p, (now - at) as f32)),
            groups: t.ex.groups.clone(),
            root: t.ex.root,
            pcs: t.ex.pcs.clone(),
            in_key: (t.in_key, t.played),
            notes: t.ahead_all(),
            style: self.s.theory.style.clone(),
            tour_done: self.tour_done,
            key: self.s.theory.key % 12,
            signature: theory::signature(&t.ex),
            chord_now: self.backing.as_ref().and_then(|b| b.current().cloned()),
            chord_next: self.backing.as_ref().and_then(|b| b.upcoming().cloned()).filter(|_| self.backing.as_ref().is_some_and(|b| b.chords.len() > 1)),
        });
        practice_ui::TheoryView { sounding: if self.s.theory.wheel { self.scene.sounding() } else { vec![] }, trainer, pedal: self.pedal.active().then(|| match &self.pedal_demo {
            Some(d) => pedal_ui::PedalView::new(&d.coach, Some(d.clean), now),
            None => pedal_ui::PedalView::new(&self.pedal, None, now),
        }), half: self.half.active().then(|| match &self.half_demo {
            Some(d) => half_ui::HalfView::new(&d.coach, Some(d.half), now),
            None => half_ui::HalfView::new(&self.half, None, now),
        }) }
    }

    fn stop_pedal_demo(&mut self) {
        if let Some(d) = self.pedal_demo.take() {
            let mut out = Vec::new();
            d.stop(&mut out);
            self.play_example(&out);
        }
        if let Some(d) = self.half_demo.take() {
            let mut out = Vec::new();
            d.stop(&mut out);
            self.play_example(&out);
        }
    }

    /// Notes the app plays by itself: heard, and shown like a song's.
    fn play_example(&mut self, out: &[[u8; 3]]) {
        let now = self.now();
        for &b in out {
            self.scene.midi(b, now, true, &self.s);
            if self.s.audio.enabled {
                self.audio_tx.midi(b);
            }
        }
    }

    /// Pedal practice for this frame: the click, the example, a faster next round. Returns the
    /// keys to light.
    fn pedal_practice(&mut self, now: f64) -> [u8; 128] {
        let mut g = [0u8; 128];
        let pc = self.s.pedal.clone();
        let on = self.s.theory.mode == "pedal";
        let halfway = on && pc.style == "half";
        // half pedaling needs the continuous pedal; until it's on, its settings ask for it
        let plan = (halfway && self.s.audio.half_pedal).then(|| half::Plan { what: pc.half.clone(), key: self.s.theory.key % 12, minor: pc.minor });
        if plan != self.half.plan && self.half_demo.is_some() {
            self.stop_pedal_demo();
        }
        self.half.set_plan(plan);
        self.pedal.half = self.s.audio.half_pedal;
        let plan = (on && !halfway).then(|| pedal::Plan {
            what: pc.what,
            key: self.s.theory.key % 12,
            minor: pc.minor,
            progression: pc.progression,
            style: pc.style,
        });
        self.pedal.set_plan(plan, now);
        if self.half.active() {
            let mut out = Vec::new();
            if self.pedal_demo.is_some() {
                self.stop_pedal_demo();
            }
            if let Some(d) = self.half_demo.as_mut() {
                d.tick(now, &mut out);
            }
            self.play_example(&out);
            if self.half_demo.as_ref().is_some_and(|d| d.done()) {
                self.half_demo = None;
            }
            self.half.tick(now);
            if self.s.theory.hints && self.half_demo.is_none() {
                for p in self.half.next_keys() {
                    g[p as usize] = 3;
                }
            }
            return g;
        }
        if !self.pedal.active() {
            self.stop_pedal_demo();
            return g;
        }
        let mut out = Vec::new();
        if let Some(d) = self.pedal_demo.as_mut() {
            d.tick(now, &mut out);
        }
        self.play_example(&out);
        if self.pedal_demo.as_ref().is_some_and(|d| d.done()) {
            self.pedal_demo = None;
        }
        if self.pedal_demo.is_some() {
            return g;
        }
        if let Some(down) = self.pedal.tick(now, pc.bpm) {
            if self.s.audio.enabled {
                self.audio_tx.click(down, self.s.metronome.volume);
            }
            self.scene.beat = Some((now, down));
        }
        if self.pedal.rounds != self.pedal_rounds {
            self.pedal_rounds = self.pedal.rounds;
            let stars = self.pedal.round.map_or(0, |r| r.stars());
            if self.pedal.rounds > 0 && stars == 3 && self.s.pedal.style == "beat" && pc.speed_up && pc.bpm < 140.0 {
                self.s.pedal.bpm = (pc.bpm + 5.0).min(140.0);
                self.flash(format!("Three stars! Next round at {:.0} BPM", self.s.pedal.bpm));
            }
        }
        // step by step, the next keys light up once the pedal is back down
        if self.s.theory.hints && (self.s.pedal.style == "beat" || self.pedal.cue() == pedal::Cue::Play) {
            for p in self.pedal.next_keys() {
                g[p as usize] = 3;
            }
        }
        g
    }

    /// Scale practice for this frame: follow the settings, play the backing chords and light the
    /// keys to press.
    fn practice(&mut self, now: f64) {
        let pedal_keys = self.pedal_practice(now);
        let th = &self.s.theory;
        let plan = (th.mode != "off" && th.mode != "pedal").then(|| theory::Plan {
            mode: th.mode.clone(),
            key: th.key % 12,
            scale: th.scale.clone(),
            arp: th.arp.clone(),
            octaves: th.octaves.clamp(1, 3),
            updown: th.updown,
        });
        self.trainer.set_plan(plan.clone());
        let style = th.style.clone();
        let run = plan.as_ref().filter(|p| p.mode != "improvise");
        // falling notes: the run loaded as a song for Learn to wait for or score
        let want_song = run.filter(|_| style == "falling").map(|p| (p.clone(), th.fall_bpm.to_bits(), th.fall_wait));
        if want_song != self.practice_song {
            if self.practice_song.is_some() {
                self.stop_song_sound();
                self.player = None;
                self.learn = None;
            }
            if let Some((_, bpm, wait)) = &want_song {
                let song = theory::exercise_song(&self.trainer.ex, f32::from_bits(*bpm));
                self.s.learn.mode = if *wait { "wait".into() } else { "play".into() };
                self.s.learn.hands = "both".into();
                self.s.playback.transpose = 0;
                self.s.playback.speed = 1.0;
                self.s.learn.loop_section = false;
                self.set_song(song);
                if let Some(pl) = self.player.as_mut() {
                    pl.playing = false;
                }
                self.flash("Press Space when you're ready".into());
            }
            self.practice_song = want_song;
        }
        // circle tour: a clean run moves on to the next key around the circle
        let th = &self.s.theory;
        if style == "tour" && run.is_some() {
            if let (Some(done), Some(lap)) = (self.trainer.done_at, self.trainer.last) {
                if lap.mistakes == 0 && now - done > 1.6 {
                    let k = th.key % 12;
                    self.tour_done[k as usize] = true;
                    let i = theory::FIFTHS.iter().position(|&x| x == k).unwrap_or(0);
                    self.s.theory.key = theory::FIFTHS[(i + 1) % 12];
                    if self.tour_done.iter().all(|d| *d) {
                        self.flash("All 12 keys, clean. Amazing!".into());
                        self.tour_done = [false; 12];
                    }
                    return;
                }
            }
        }
        let th = &self.s.theory;
        // backing chords while improvising
        let mut out = Vec::new();
        let want = (th.mode == "improvise" && th.backing).then(|| (th.key % 12, th.scale.clone(), th.progression.clone(), th.bpm.to_bits()));
        if self.backing.as_ref().map(|b| &b.id) != want.as_ref() {
            if let Some(mut b) = self.backing.take() {
                b.stop(&mut out);
            }
            if want.is_some() {
                self.backing = Some(theory::Backing::new(th.key, &th.scale, &th.progression, th.bpm, now));
            }
        }
        if let Some(b) = self.backing.as_mut() {
            b.tick(now, th.bpm, &mut out);
        }
        for m in out {
            self.audio_tx.midi(m);
        }
        // key lights
        let mut g = pedal_keys;
        if th.hints && self.trainer.active() {
            if self.trainer.improvising() {
                let tones: Vec<u8> = self.backing.as_ref().and_then(|b| b.current()).map(|c| c.tones.iter().map(|t| (th.key + t) % 12).collect()).unwrap_or_else(|| vec![th.key % 12]);
                for p in 0..128u8 {
                    if self.trainer.ex.pcs.contains(&(p % 12)) {
                        g[p as usize] = if tones.contains(&(p % 12)) { 2 } else { 1 };
                    }
                }
            } else if style == "guided" || style == "tour" {
                for p in self.trainer.ahead() {
                    g[p as usize] = 1;
                }
                if let Some(p) = self.trainer.next() {
                    g[p as usize] = 3;
                }
            }
        }
        // from memory: a wrong key shows the right one for a moment
        if style == "memory" && self.trainer.active() && !self.trainer.improvising() {
            if let (Some((_, at)), Some(p)) = (self.trainer.wrong, self.trainer.next()) {
                if now - at < 0.9 && self.trainer.idx > 0 {
                    g[p as usize] = 3;
                }
            }
        }
        self.scene.guide = g;
    }

    /// Which drill is on: the menu's, or the daily session's part.
    fn drill_mode(&self) -> &str {
        match &self.daily {
            Some(d) => d.drill().unwrap_or(""),
            None => &self.panel.drill,
        }
    }

    fn drilling(&self) -> bool {
        self.drill.active() || self.reflex.active() || self.flow.active()
    }

    /// The drill for this frame: follow the menu, play its sounds and clicks, light its keys, and
    /// keep the best rounds and what's known.
    fn drill_step(&mut self, now: f64) {
        if self.s.theory.mode != "off" {
            self.panel.drill.clear(); // Scales took over
        }
        let unix = progress::unix_now();
        self.daily_step(now, unix);
        let mode = self.drill_mode().to_string();
        let in_daily = self.daily.is_some();
        if !mode.is_empty() && !self.drilling() && self.player.as_ref().is_some_and(|p| p.playing) {
            self.play_pause(); // a drill needs quiet
        }
        if self.known_rev != Some(self.progress.rev) {
            self.known_rev = Some(self.progress.rev);
            self.solid = [false, true].map(|m| reflex::solid_map(&self.progress, m));
        }
        // keys that aren't known yet come up more often
        let weights = |minor: bool| self.solid[minor as usize].map(|x| 1.15 - x);
        self.drill.weights = weights(self.s.drills.minor);
        self.flow.weights = weights(self.s.flow.minor);
        self.drill.endless = in_daily;
        self.reflex.endless = in_daily;
        self.reflex.pace = self.s.reflex.pace_factor();
        self.drill.set_plan(drills::Plan::new(&mode, &self.s.drills), now);
        self.reflex.set_plan((mode == "keys").then(|| reflex::Plan::new(&self.s.reflex)), &self.progress, now, unix);
        self.reflex.tick(now, &self.progress, unix);
        self.flow.set_cfg((mode == "flow").then(|| self.s.flow.clone()));
        self.drill_play(now, unix);
        let mut out = Vec::new();
        self.drill.tick(now, &mut out);
        if let Some((level, bpm)) = self.flow.tick(now, &mut out) {
            (self.s.flow.level, self.s.flow.bpm) = (level, bpm);
        }
        for o in out {
            match o {
                drills::Out::Midi(b) => {
                    if self.s.audio.enabled {
                        self.audio_tx.midi(b);
                    }
                    if let Some(m) = self.midi_out.as_mut() {
                        let _ = m.send(&b);
                    }
                }
                drills::Out::Click(down) => {
                    if self.s.audio.enabled {
                        self.audio_tx.click(down, self.s.metronome.volume);
                    }
                    self.scene.beat = Some((now, down));
                }
            }
        }
        if let Some((id, right)) = self.drill.take_finished() {
            let best = self.s.drills.best.entry(id).or_insert(0);
            *best = right.max(*best);
        }
        if self.drill.active() {
            self.drill.lights(&mut self.scene.guide);
        }
        self.reflex.lights(&mut self.scene.guide);
        // write what's known every few seconds, and at once when practice stops
        if now - self.progress_saved > 5.0 || mode.is_empty() {
            self.progress_saved = now;
            self.progress.save();
        }
    }

    /// Test hook: stands in for a player (every sixth answer is wrong).
    fn drill_play(&mut self, now: f64, unix: u64) {
        let Some(wait) = self.drill_sim else { return };
        if self.flow.active() {
            if self.flow.phase == flow::Phase::Ready && now > 3.0 {
                self.flow.space(now);
            }
            for p in self.flow.due(now) {
                self.flow.on_press(p, now, 0.0);
            }
        }
        if self.reflex.active() && self.reflex.phase == reflex::Phase::Asking && self.reflex.waiting(now) > wait && now - self.drill_sim_at > wait {
            self.drill_sim_at = now;
            let mut keys = self.reflex.answer_keys();
            if self.reflex.results.len() % 6 == 5 && !self.reflex.shown {
                keys = vec![keys[0] + 3];
            }
            for k in &keys {
                self.reflex.on_press(*k, now, &mut self.progress, unix);
            }
            keys.iter().for_each(|k| self.reflex.on_release(*k));
        }
        if self.drill.active() && self.drill.phase == drills::Phase::Asking && now - self.drill_sim_at > wait {
            self.drill_sim_at = now;
            for k in self.drill.answer_keys() {
                self.drill.on_press(k, now, 0.0);
                self.drill.on_release(k);
            }
        }
    }

    /// The daily session: one drill after the other, on its clock.
    fn daily_step(&mut self, now: f64, unix: u64) {
        if self.panel.drill != "daily" {
            self.daily = None;
            return;
        }
        let minutes = self.s.daily.minutes.clamp(3, 120);
        if self.daily.as_ref().is_none_or(|d| d.minutes != minutes && d.drill().is_some()) {
            self.daily = Some(daily::Daily::new(minutes, now));
        }
        // the clock waits while you're away; a step ends between questions, not in one
        let (busy, between) = match self.drill_mode() {
            "keys" => (self.reflex.active() && self.reflex.waiting(now) < 20.0, self.reflex.phase != reflex::Phase::Asking || self.reflex.waiting(now) > 20.0),
            "shift" => (self.drill.active() && self.drill.waiting(now) < 60.0, self.drill.phase != drills::Phase::Asking || self.drill.waiting(now) > 60.0),
            _ => (self.flow.phase == flow::Phase::Playing, true),
        };
        if self.daily.as_mut().is_some_and(|d| d.tick(now, busy, between)) {
            self.progress.finish_daily(unix);
        }
    }

    /// A button on a drill's card, or its key.
    fn drill_act(&mut self, a: drills_ui::DrillAct) {
        use drills_ui::DrillAct::*;
        let (now, unix) = (self.now(), progress::unix_now());
        if a == NextStep {
            // skipping the last part doesn't count as a finished session
            if let Some(d) = self.daily.as_mut() {
                d.next();
            }
        } else if self.reflex.active() {
            match a {
                Skip => self.reflex.skip(now, &mut self.progress, unix),
                _ => self.reflex.space(now, &mut self.progress, unix),
            }
        } else if self.flow.active() {
            if a == Space {
                self.flow.space(now);
            }
        } else {
            match a {
                Space => self.drill.space(now),
                Hear => self.drill.hear(now),
                Show => self.drill.show(),
                _ => self.drill.skip(now),
            }
        }
    }

    fn reflex_view(&self) -> Option<coach_ui::ReflexView> {
        let r = &self.reflex;
        let now = self.now();
        r.active().then(|| coach_ui::ReflexView {
            item: r.item,
            phase: r.phase,
            results: r.results.clone(),
            shown: r.shown,
            wrong: r.wrong.map(|(p, at)| (p, (now - at) as f32)),
            lit: r.lit,
            found: r.found.clone(),
            answer_keys: r.answer_keys(),
            endless: r.endless,
        })
    }

    fn flow_view(&self) -> Option<coach_ui::FlowView> {
        let f = &self.flow;
        let c = f.cfg.as_ref()?;
        let now = self.now();
        Some(coach_ui::FlowView {
            phase: f.phase,
            lines: f.lines.clone(),
            cur: f.cur,
            stale: f.stale,
            tally: f.tally,
            pos: f.pos(now),
            cover: [f.cover(0, now), f.cover(1, now)],
            level: c.level,
            bpm: c.bpm,
            vanish: c.vanish >= 0.0,
        })
    }

    fn known_view(&self) -> coach_ui::Known {
        let now = progress::unix_now();
        coach_ui::Known { solid: self.solid, streak: self.progress.streak_now(now), today: now.saturating_sub(self.progress.last_daily) < 12 * 3600 }
    }

    /// What the drill card shows.
    fn drill_view(&self) -> Option<drills_ui::DrillView> {
        let d = &self.drill;
        let plan = d.plan.clone()?;
        let now = self.now();
        Some(drills_ui::DrillView {
            q: d.q.clone(),
            phase: d.phase,
            n: d.n,
            results: d.results.clone(),
            wrong: d.wrong.map(|(p, at)| (p, (now - at) as f32)),
            shown: d.shown,
            right: d.right(),
            pace: d.pace(),
            answer_keys: d.answer_keys(),
            current: d.current(),
            beat: (now - d.downbeat) / d.beat(),
            best: self.s.drills.best.get(&plan.best_id()).copied(),
            silent: self.midi_out.is_none() && (!self.s.audio.enabled || self.audio.font().is_none()),
            plan,
        })
    }

    fn key(&mut self, _el: &ActiveEventLoop, key: Key) {
        if self.tutorial.is_some() && self.tutorial_key(&key) {
            return;
        }
        match key {
            // Esc only ever backs out (of fullscreen); closing the app is the window's X
            Key::Named(NamedKey::Escape) if self.panel.show_keys => self.panel.show_keys = false,
            Key::Named(NamedKey::Escape) => self.s.display.fullscreen = false,
            Key::Character(c) if c.as_str() == "?" => self.panel.show_keys = !self.panel.show_keys,
            Key::Named(NamedKey::F11) => self.s.display.fullscreen = !self.s.display.fullscreen,
            Key::Named(NamedKey::Enter) if self.mods.alt_key() => self.s.display.fullscreen = !self.s.display.fullscreen,
            Key::Named(NamedKey::Space) if self.drilling() => self.handle_action(UiAction::Drill(drills_ui::DrillAct::Space)),
            Key::Named(NamedKey::Enter) if self.drilling() => self.handle_action(UiAction::Drill(drills_ui::DrillAct::Skip)),
            Key::Named(NamedKey::Space) => self.play_pause(),
            Key::Named(NamedKey::F8) => self.take_clip(),
            Key::Named(NamedKey::Enter) if self.learn.as_ref().is_some_and(|l| l.results) => self.review_take(),
            Key::Named(NamedKey::ArrowLeft) => self.seek(-5.0),
            Key::Named(NamedKey::ArrowRight) => self.seek(5.0),
            Key::Named(NamedKey::Home) => self.seek_to(-self.s.playback.lead_in),
            Key::Named(NamedKey::ArrowUp) => {
                self.s.notes.speed = (self.s.notes.speed * 1.15).min(5000.0);
                self.flash(format!("note speed {:.0}", self.s.notes.speed));
            }
            Key::Named(NamedKey::ArrowDown) => {
                self.s.notes.speed = (self.s.notes.speed / 1.15).max(20.0);
                self.flash(format!("note speed {:.0}", self.s.notes.speed));
            }
            _ => {}
        }
    }


    /// Run the settings menu. Done before the swapchain acquire so it never delays note input.
    fn run_ui(&mut self) -> Option<UiPaint> {
        let window = self.window.clone()?;
        let state = self.ui_state.as_mut()?;
        let raw = state.take_egui_input(&window);
        // the part of the window above (or below) the keyboard, in egui points
        let together = self.net.snapshot();
        self.tv = together.clone();
        let mut tags = Vec::new();
        let mut harmony = Vec::new();
        let mut ripples = Vec::new();
        let mut band_labels = Vec::new();
        let (free, keys_bottom) = {
            let sz = window.inner_size();
            let (ww, wh) = (sz.width.max(1) as f32, sz.height.max(1) as f32);
            self.my_presses.retain(|x| x.1.elapsed() < Duration::from_millis(1500));
            let lay = Layout::new(&self.s, ww, wh);
            let ppp = self.ui_ctx.pixels_per_point().max(0.1);
            // each player's keyboard edge, in points (stacked pianos: each in their own band)
            let edge_of = |slot: Option<u8>| {
                let (l, oy) = self.player_band(slot, ww, wh);
                (oy + l.edge) / ppp
            };
            let (my_lay, my_oy) = self.player_band(None, ww, wh);
            if !self.bands.is_empty() {
                let bh = (wh / (self.bands.len() + 1) as f32).floor();
                for (i, b) in self.bands.iter().enumerate() {
                    if let Some(p) = together.players.iter().find(|p| p.slot == b.0) {
                        band_labels.push((p.name.clone(), p.color, (wh - bh * (i + 2) as f32) / ppp));
                    }
                }
                if let Some(m) = together.players.iter().find(|p| p.me) {
                    band_labels.push((m.name.clone(), m.color, (wh - bh) / ppp));
                }
            }
            // name tags over the keys friends just pressed (newest per key)
            let now = Instant::now();
            let mut seen = [false; 128];
            for &(slot, pitch, t) in together.tags.iter().rev() {
                let Some(p) = together.players.iter().find(|p| p.slot == slot) else { continue };
                if seen[pitch as usize] || pitch < self.s.layout.first_key || pitch > self.s.layout.last_key {
                    continue;
                }
                seen[pitch as usize] = true;
                let x = (lay.key_x[pitch as usize] + lay.key_w[pitch as usize] / 2.0) / ppp;
                // one tag per hand position: a newer tag of the same player nearby covers this one
                if tags.iter().any(|(n, _, tx, _, _): &(String, [u8; 3], f32, f32, f32)| *n == p.name && (tx - x).abs() < 90.0) {
                    continue;
                }
                tags.push((p.name.clone(), p.color, x, edge_of(Some(slot)), now.duration_since(t).as_secs_f32()));
            }
            // harmony: two players striking keys together get an arc of light between them
            let kx = |p: u8| (lay.key_x[p as usize] + lay.key_w[p as usize] / 2.0) / ppp;
            let in_view = |p: u8| p >= self.s.layout.first_key && p <= self.s.layout.last_key;
            let me = together.players.iter().find(|p| p.me);
            let mut presses: Vec<(u8, u8, Instant, [u8; 3])> = Vec::new();
            for &(slot, pitch, t) in &together.tags {
                if let Some(p) = together.players.iter().find(|p| p.slot == slot) {
                    presses.push((slot, pitch, t, p.color));
                }
            }
            if let Some(m) = me {
                for &(pitch, t) in &self.my_presses {
                    presses.push((m.slot, pitch, t, m.color));
                }
            }
            presses.sort_by_key(|x| x.2);
            for (i, a) in presses.iter().enumerate() {
                let Some(b) = presses[i + 1..].iter().filter(|b| b.0 != a.0 && b.2.duration_since(a.2) < Duration::from_millis(120)).last() else { continue };
                if !in_view(a.1) || !in_view(b.1) || harmony.len() >= 6 {
                    continue;
                }
                let ey = |slot: u8| if me.is_some_and(|m| m.slot == slot) { edge_of(None) } else { edge_of(Some(slot)) };
                harmony.push((kx(a.1), ey(a.0), a.3, kx(b.1), ey(b.0), b.3, now.duration_since(b.2).as_secs_f32()));
            }
            // a ring where each friend's note lands, wider the farther it traveled
            for &(slot, pitch, t) in &together.tags {
                let age = now.duration_since(t).as_secs_f32();
                let Some(p) = together.players.iter().find(|p| p.slot == slot) else { continue };
                if age < 0.7 && in_view(pitch) {
                    ripples.push((kx(pitch), edge_of(Some(slot)), p.color, age, p.ping_ms.unwrap_or(0.0) / 2.0));
                }
            }
            let my_edge = my_oy + my_lay.edge;
            (if lay.bottom { (0.0, my_edge / ppp) } else { (my_edge / ppp, wh / ppp) }, lay.bottom)
        };
        let info = UiInfo {
            free,
            thumbs: self.thumbs.textures(),
            presets: self.mgr.preset_names(),
            active_preset: self.mgr.active_preset,
            midi_connected: self.hub.status.lock().map(|v| v.clone()).unwrap_or_default(),
            audio_status: self.audio.status.clone(),
            audio_loading: self.audio.is_loading(),
            sample_rate: self.audio.sample_rate(),
            gpu: self.gfx.as_ref().map(|g| g.info.clone()).unwrap_or_default(),
            present_mode: self.gfx.as_ref().map(|g| format!("{:?}", g.present_mode())).unwrap_or_default(),
            fps: self.fps_last,
            latency_ms: self.lat_last,
            song: self.player.as_ref().map(|p| (p.song.name.trim_end_matches(".midi").trim_end_matches(".mid").to_string(), p.pos, p.song.duration, p.playing)),
            last_song: self.last_song.as_ref().map(|s| s.name.clone()),
            clip: self.clip.as_ref().map(|c| ui::ClipView { notes: c.notes.clone(), length: c.length, sel: c.sel }),
            clip_msg: self.clip_msg.clone(),
            recording: self.recorder.is_some(),
            base_dir: self.mgr.base_dir.clone(),
            export: self.export.as_ref().map(|e| e.progress()),
            export_msg: self.export_msg.clone(),
            ffmpeg: self.ffmpeg.as_ref().map(|p| p.display().to_string()),
            ffmpeg_busy: self.ffmpeg_rx.is_some() || self.ffmpeg_dl.is_some(),
            preset_paths: self.mgr.preset_files.clone(),
            update: ui::UpdateView {
                available: self.update_rel.as_ref().map(|r| (r.version.clone(), r.notes.clone())),
                checking: self.update_rx.is_some(),
                progress: self.update_dl.as_ref().map(|d| d.fraction()),
                msg: self.update_msg.clone(),
            },
            have_sound: self.audio.font().is_some() || (!self.s.audio.soundfont.is_empty() && Path::new(&self.s.audio.soundfont).is_file()),
            sound_progress: self.sound_dl.as_ref().map(|d| d.fraction()),
            sound_msg: self.sound_msg.clone(),
            toast: self.toast.as_ref().map(|(m, t)| (m.clone(), t.elapsed().as_secs_f32())).filter(|(_, t)| *t < 3.0),
            show_welcome: !self.s.display.welcome_done,
            together,
            tags,
            harmony,
            ripples,
            band_labels,
            keys_bottom,
            theory: self.theory_view(),
            drill: self.drill_view(),
            reflex: self.reflex_view(),
            flow: self.flow_view(),
            daily: self.daily.as_ref().map(|d| coach_ui::DailyView { step: d.step, left: d.left }),
            known: self.known_view(),
            tutorial: {
                let sz = window.inner_size();
                self.tutorial_view(sz.width.max(1) as f32, sz.height.max(1) as f32, self.ui_ctx.pixels_per_point().max(0.1))
            },
            fetch: self.fetch.as_ref().map(|f| (f.status.clone(), f.progress)),
            fetch_msg: self.fetch_msg.clone(),
        };
        let mut acts = Vec::new();
        let panel = &mut self.panel;
        let s = &mut self.s;
        let out = self.ui_ctx.run_ui(raw, |ui| acts.extend(panel.draw(ui, s, &info)));
        self.ui_state.as_mut()?.handle_platform_output(&window, out.platform_output);
        for a in acts {
            self.handle_action(a);
        }
        let prims = self.ui_ctx.tessellate(out.shapes, out.pixels_per_point);
        let k = out.pixels_per_point;
        let glass = self.panel.glass.iter().map(|(r, rad)| [r.left() * k, r.top() * k, r.right() * k, r.bottom() * k, rad * k]).collect();
        Some(UiPaint { prims, textures: out.textures_delta, ppp: out.pixels_per_point, glass })
    }

    fn frame(&mut self) {
        // 1. frame cap (before reading input, so waiting never makes input older)
        if self.s.display.max_fps > 0 {
            let target = self.last_frame + Duration::from_secs_f64(1.0 / self.s.display.max_fps as f64);
            loop {
                let now = Instant::now();
                if now >= target {
                    break;
                }
                let left = target - now;
                if left > Duration::from_micros(1500) {
                    std::thread::sleep(left - Duration::from_micros(1000));
                } else {
                    std::hint::spin_loop();
                }
            }
        }
        let frame_start = Instant::now();
        let dt = (frame_start - self.last_frame).as_secs_f32().min(0.1);
        self.last_frame = frame_start;

        if self.mgr.changed() {
            self.reload();
        }
        self.audio.poll();
        if let Some(p) = self.pending_file.take() {
            self.open_file(p);
        }
        let mut ui_paint = self.run_ui();
        self.sync_settings();

        let Some(gfx) = self.gfx.as_mut() else {
            if let Some(mut p) = ui_paint {
                p.textures.clear();
            }
            return;
        };
        if let Some(p) = ui_paint.as_mut() {
            gfx.ui_upload(&mut p.textures);
        }
        // 2. acquire (blocks under vsync/back-pressure)
        let Some(frame) = gfx.acquire() else {
            if let Some(mut p) = ui_paint {
                gfx.ui_free(&mut p.textures);
            }
            std::thread::sleep(Duration::from_millis(2));
            return;
        };
        let (w, h) = (gfx.config.width as f32, gfx.config.height as f32);
        let has_bg = gfx.has_background();

        // 3. sample input as late as possible
        let sampled = Instant::now();
        let now = self.now();
        let mut oldest: Option<Instant> = None;
        let prev_start = frame_start - Duration::from_secs_f32(dt);
        self.sync_bands();
        while let Some((_, b)) = self.test_midi.pop_if(|e| e.0 <= now) {
            if piano_key::CATCHER.catch(b, Instant::now()) {
                continue;
            }
            let bytes = half::from_keyboard(b);
            if self.play_live.load(Ordering::Relaxed) {
                self.audio_tx.midi(bytes);
            }
            let _ = self.hub.inject.send(midi::RawMidi { t: Instant::now(), bytes, len: 3, remote: false });
        }
        while let Ok(ev) = self.hub.rx.try_recv() {
            let t = ev.t.saturating_duration_since(self.t0).as_secs_f64();
            let slot = (ev.bytes[0] & 0x0F).wrapping_sub(net::FIRST_CH);
            match self.bands.iter_mut().find(|b| ev.remote && b.0 == slot) {
                Some(b) => b.1.midi(ev.bytes, t, false, &self.s),
                None => self.scene.midi(ev.bytes, t, false, &self.s),
            }
            let st = ev.bytes[0] & 0xF0;
            if ev.remote {
                // a friend's note: shown, heard and clipped, but never scored as yours
                if let Some(r) = self.recorder.as_mut() {
                    r.push(ev.t, ev.bytes, ev.len);
                }
                if self.s.clips.enabled {
                    self.clip_buf.push(ev.t, ev.bytes, ev.len, self.s.clips.keep_minutes.clamp(0.5, 10.0) * 60.0);
                }
                continue;
            }
            if st == 0x90 && ev.bytes[2] > 0 && matches!(self.tv.role, net::Role::Hosting | net::Role::Joined) {
                self.my_presses.push((ev.bytes[1] & 0x7F, ev.t));
                if self.my_presses.len() > 64 {
                    self.my_presses.drain(..32);
                }
            }
            if st == 0x80 || (st == 0x90 && ev.bytes[2] == 0) {
                self.drill.on_release(ev.bytes[1] & 0x7F);
                self.reflex.on_release(ev.bytes[1] & 0x7F);
                if let (Some(l), Some(p)) = (self.learn.as_mut(), self.player.as_ref()) {
                    if p.playing {
                        let since = ev.t.saturating_duration_since(prev_start).as_secs_f64();
                        l.on_release(ev.bytes[1] & 0x7F, p.pos + since * self.s.playback.speed);
                    }
                }
            }
            self.pedal.midi(ev.bytes, t);
            self.half.midi(ev.bytes, t);
            if (ev.bytes[0] & 0xF0) == 0x90 && ev.bytes[2] > 0 {
                self.trainer.on_press(ev.bytes[1] & 0x7F, t);
                self.drill.on_press(ev.bytes[1] & 0x7F, t, self.s.learn.offset_ms as f64 / 1000.0);
                self.reflex.on_press(ev.bytes[1] & 0x7F, t, &mut self.progress, progress::unix_now());
                self.flow.on_press(ev.bytes[1] & 0x7F, t, self.s.learn.offset_ms as f64 / 1000.0);
            }
            if (ev.bytes[0] & 0xF0) == 0x90 && ev.bytes[2] > 0 {
                if let (Some(l), Some(p)) = (self.learn.as_mut(), self.player.as_ref()) {
                    if l.active() && p.playing {
                        // song position at the moment the key went down
                        let since = ev.t.saturating_duration_since(prev_start).as_secs_f64();
                        let st = if l.mode == learn::Mode::Wait { p.pos } else { p.pos + since * self.s.playback.speed };
                        l.on_press(&p.song, &self.s.learn, ev.bytes[1] & 0x7F, st, self.s.playback.speed, t);
                    }
                }
            }
            if let Some(r) = self.recorder.as_mut() {
                r.push(ev.t, ev.bytes, ev.len);
            }
            if self.s.clips.enabled {
                self.clip_buf.push(ev.t, ev.bytes, ev.len, self.s.clips.keep_minutes.clamp(0.5, 10.0) * 60.0);
            }
            if (ev.bytes[0] & 0xF0) == 0x90 {
                oldest = Some(oldest.map_or(ev.t, |o: Instant| o.min(ev.t)));
            }
        }
        self.practice(now);
        self.drill_step(now);
        if let Some(d) = self.demo.as_mut() {
            let mut evs = Vec::new();
            d.tick(now, &mut evs);
            // test hook: PV_DEMO_SHIFT moves the demo up some semitones (two demos in a room)
            if let Some(k) = std::env::var("PV_DEMO_SHIFT").ok().and_then(|v| v.parse::<i32>().ok()) {
                for b in evs.iter_mut().filter(|b| b[0] & 0xE0 == 0x80) {
                    b[1] = (b[1] as i32 + k).clamp(0, 127) as u8;
                }
            }
            for b in evs {
                self.scene.midi(b, now, false, &self.s);
                if b[0] & 0xF0 == 0x90 && b[2] > 0 {
                    self.trainer.on_press(b[1], now);
                }
                if self.s.clips.enabled {
                    self.clip_buf.push(Instant::now(), b, 3, self.s.clips.keep_minutes.clamp(0.5, 10.0) * 60.0);
                }
                if self.play_live.load(Ordering::Relaxed) {
                    self.audio_tx.midi(b);
                }
                net::tap(b);
                if b[0] & 0xF0 == 0x90 && b[2] > 0 && matches!(self.tv.role, net::Role::Hosting | net::Role::Joined) {
                    self.my_presses.push((b[1], Instant::now()));
                }
            }
        }

        // test hook: PV_TEST_CLIP=seconds takes a clip that long after start
        if let Some(secs) = std::env::var("PV_TEST_CLIP").ok().and_then(|v| v.parse::<f64>().ok()) {
            if self.clip.is_none() && now > secs {
                self.take_clip();
            }
        }
        // test hook: PV_TEST_REVIEW watches the take back as soon as the results card shows
        if std::env::var("PV_TEST_REVIEW").is_ok() && self.learn.as_ref().is_some_and(|l| l.results && !l.review) {
            self.review_take();
        }
        self.together_song_sync();
        // file playback
        let mut due = Vec::new();
        let mut finished = false;
        if let Some(p) = self.player.as_mut() {
            let mut limit = f64::INFINITY;
            if let Some(l) = self.learn.as_mut() {
                l.configure(&p.song, &self.s.learn, p.pos);
                if l.active() {
                    limit = l.limit(&p.song, p.pos, now);
                }
            }
            p.advance(dt as f64 * self.s.playback.speed, limit, &mut due);
            finished = p.finished();
            if let Some(l) = self.learn.as_mut() {
                l.update(&p.song, &self.s.learn, p.pos, self.s.playback.speed, now);
            }
        }
        // watching a take back: your recorded keys play as if live
        let mut take_due = Vec::new();
        if let (Some(l), Some(p)) = (self.learn.as_mut(), self.player.as_ref()) {
            if l.review && p.playing {
                l.review_due(p.pos, now, &mut take_due);
            }
        }
        for b in take_due {
            self.scene.midi(b, now, false, &self.s);
            if self.play_live.load(Ordering::Relaxed) {
                self.audio_tx.midi(b);
            }
        }
        self.metronome(now);
        if self.learn_sim {
            self.simulate_player(now);
        }
        let mute_mine = self.learn.as_ref().filter(|l| l.active() && !self.s.learn.hear_my_part);
        // parts friends in the room are playing live: their keys, not the file, sound them
        let claimed = if self.together_shared_song() { self.tv.claimed_hands() } else { 0 };
        let friend_part = |e: &song::SongEvent| -> bool {
            let st = e.bytes[0] & 0xF0;
            claimed != 0 && (st == 0x90 || st == 0x80) && self.learn.as_ref().is_some_and(|l| claimed >> l.hand_of(e.track, e.bytes[0] & 0x0F, e.bytes[1] & 0x7F) & 1 == 1)
        };
        let due: Vec<[u8; 3]> = due.iter().filter(|e| !mute_mine.is_some_and(|l| l.is_my_note_event(e)) && !friend_part(e)).map(|e| e.bytes).collect();
        for b in &due {
            self.scene.midi(*b, now, true, &self.s);
            if self.s.audio.enabled && self.s.audio.play_files {
                self.audio_tx.midi(*b);
            }
            if let Some(out) = self.midi_out.as_mut() {
                let n = match b[0] & 0xF0 {
                    0xC0 | 0xD0 => 2,
                    _ => 3,
                };
                let _ = out.send(&b[..n]);
            }
        }
        // practice loop: jump back to A at B; speed up a step after a good pass
        let lc = &self.s.learn;
        if lc.loop_section && lc.loop_b > lc.loop_a + 0.2 {
            if let Some(p) = &self.player {
                if p.playing && p.pos >= lc.loop_b {
                    let (a, step, target, auto) = (lc.loop_a, lc.auto_speed_step, lc.auto_speed_target, lc.auto_speed);
                    let mut msg = None;
                    if let Some(l) = self.learn.as_ref().filter(|l| l.active()) {
                        let pass = l.pass;
                        if auto && pass.judged() > 0 && pass.accuracy() >= target && self.s.playback.speed < 1.0 {
                            self.s.playback.speed = (self.s.playback.speed + step).min(1.0);
                            msg = Some(format!("{:.0}% on that pass - speed up to {:.0}%", pass.accuracy() * 100.0, self.s.playback.speed * 100.0));
                        } else if pass.judged() > 0 {
                            msg = Some(format!("{:.0}% on that pass", pass.accuracy() * 100.0));
                        }
                    }
                    if let Some(m) = msg {
                        self.flash(m.clone());
                        if let Some(l) = self.learn.as_mut() {
                            l.banner = Some((m, now));
                        }
                    }
                    self.seek_to(a - 1.5 * self.s.playback.speed);
                }
            }
        }
        if finished {
            let learning = self.learn.as_ref().is_some_and(|l| l.active());
            if self.s.playback.loop_playback {
                self.seek_to(-self.s.playback.lead_in);
            } else if learning {
                if let (Some(l), Some(p)) = (self.learn.as_mut(), self.player.as_mut()) {
                    if !l.results {
                        l.results = true;
                        p.playing = false;
                    }
                }
            } else {
                self.player = None;
                self.learn = None;
            }
        }

        self.tutorial_frame(w, h);
        let has_bg = has_bg || self.tutorial.as_ref().is_some_and(|t| t.shown);

        // 4. simulate, build, render
        if self.bands.is_empty() {
            let lay = Layout::new(&self.s, w, h);
            self.scene.update(now, dt, &self.s, &lay);
            self.scene.build(now, &self.s, &lay, self.player.as_ref(), self.learn.as_ref().filter(|l| l.active()), has_bg, &mut self.list);
        } else {
            // stacked pianos: my band at the bottom, each friend's above it
            let bh = (h / (self.bands.len() + 1) as f32).floor().max(1.0);
            let lay = Layout::new(&self.s, w, bh);
            self.scene.update(now, dt, &self.s, &lay);
            self.scene.build(now, &self.s, &lay, self.player.as_ref(), self.learn.as_ref().filter(|l| l.active()), has_bg, &mut self.band_list);
            for (_, sc, list) in self.bands.iter_mut() {
                sc.update(now, dt, &self.s, &lay);
                sc.build(now, &self.s, &lay, None, None, has_bg, list);
            }
            let mut parts: Vec<(&DrawList, f32)> = vec![(&self.band_list, h - bh)];
            for (i, b) in self.bands.iter().enumerate() {
                parts.push((&b.2, h - bh * (i + 2) as f32));
            }
            self.list.stack(&parts, h / bh);
        }
        let gfx = self.gfx.as_mut().unwrap();
        self.list.dt = dt;
        gfx.render(frame, &self.list, &self.s, now as f32, ui_paint);
        // look previews for the gallery, one per frame, after this frame is out
        if self.panel.open && self.panel.want_thumbs {
            self.thumbs.step(gfx, &self.ui_ctx, &self.mgr.preset_files, &self.mgr.base_dir.join("cache").join("looks"));
        }
        self.poll_export();
        self.poll_downloads();

        if let Some(o) = oldest {
            let l = o.elapsed().as_secs_f64() * 1000.0;
            self.lat_sum += l;
            self.lat_n += 1;
            self.lat_max = self.lat_max.max(l);
        }
        self.work_sum += sampled.elapsed().as_secs_f64() * 1000.0;
        self.frames += 1;
        self.update_title();
    }

    fn update_title(&mut self) {
        let el = self.stat_t.elapsed().as_secs_f64();
        if el < 0.5 {
            return;
        }
        self.fps_last = self.frames as f64 / el;
        if self.lat_n > 0 {
            self.lat_last = self.lat_sum / self.lat_n as f64;
        }
        let mut t = String::from(appinfo::NAME);
        if self.s.display.show_stats_in_title {
            let midi = self.hub.status.lock().map(|v| v.join(", ")).unwrap_or_default();
            let midi = if midi.is_empty() { "no MIDI input".to_string() } else { midi };
            let lat = if self.lat_n > 0 {
                format!(" | note->GPU {:.2} ms avg, {:.2} max", self.lat_sum / self.lat_n as f64, self.lat_max)
            } else {
                String::new()
            };
            t += &format!(" | {midi} | {} | {:.0} fps{lat}", self.audio.status, self.fps_last);
            if let Some(p) = &self.player {
                t += &format!(" | {} {:.0}/{:.0}s", p.song.name, p.pos.max(0.0), p.song.duration);
            }
            if self.recorder.is_some() {
                t += " | REC";
            }
            if std::env::var("PV_STATS_LOG").is_ok() {
                crate::log!("{t} | input->submit {:.2} ms", self.work_sum / self.frames.max(1) as f64);
            }
            if !self.title_extra.is_empty() {
                t += &format!(" | {}", self.title_extra);
            }
        }
        if let Some(w) = &self.window {
            w.set_title(&t);
        }
        self.frames = 0;
        self.work_sum = 0.0;
        self.lat_sum = 0.0;
        self.lat_n = 0;
        self.lat_max = 0.0;
        self.stat_t = Instant::now();
    }
}

/// Learning from a tutorial video.
impl App {
    fn open_tutorial(&mut self, path: &str) {
        let Some(ff) = self.ffmpeg.clone() else {
            if self.ffmpeg_rx.is_some() || self.ffmpeg_dl.is_some() {
                self.pending_tutorial = Some(path.to_string());
                return;
            }
            self.fetch_msg = "Videos need ffmpeg (free). Get it below.".into();
            self.flash("Tutorial videos need ffmpeg: Menu > Learn > Videos".into());
            self.panel.set_tab("videos");
            self.panel.open = true;
            return;
        };
        if self.tutorial.is_some() {
            self.close_tutorial();
        }
        // a song and a video don't play at once
        self.stop_song_sound();
        self.player = None;
        self.learn = None;
        self.bg_video = None;
        let prefs = self.s.tutorial.videos.entry(path.to_string()).or_default();
        if prefs.title.is_empty() {
            prefs.title = tutorial::title_of(path);
        }
        let (start, speed, need_keys) = (prefs.last_pos, prefs.speed, prefs.keys.is_none());
        match tutorial::Tutorial::open(&ff, path, self.audio.sample_rate(), start) {
            Ok(mut t) => {
                log!("Tutorial: {path} ({:.0}s, {}x{}, {:.2} fps, sound: {})", t.info.duration, t.info.w, t.info.h, t.info.fps, t.info.audio);
                t.set_speed(speed);
                if need_keys {
                    t.detect();
                }
                if let Some(g) = self.gfx.as_mut() {
                    g.set_background(None);
                }
                let fps = t.info.fps;
                self.tutorial = Some(t);
                self.tutorial_loop = None;
                self.release_video_keys();
                self.tutorial_base = tutorial::LitState::new(fps);
                let r = &mut self.s.tutorial.recent;
                r.retain(|x| x != path);
                r.insert(0, path.to_string());
                r.truncate(12);
                self.fetch_msg.clear();
                self.flash(if need_keys { "Finding the keyboard in the video...".into() } else { "Press Space to play".into() });
            }
            Err(e) => {
                self.fetch_msg = format!("Couldn't open that video: {e}");
                self.flash(self.fetch_msg.clone());
            }
        }
    }

    fn close_tutorial(&mut self) {
        let Some(t) = self.tutorial.take() else { return };
        if let Some(p) = self.s.tutorial.videos.get_mut(&t.path) {
            p.last_pos = t.pos();
        }
        self.audio.set_track(None);
        self.tutorial_loop = None;
        self.scene.video_bg = false;
        self.scene.keys_alpha = 1.0;
        self.release_video_keys();
        if let Some(g) = self.gfx.as_mut() {
            g.image_view = None;
            g.set_background(None);
        }
        // the look's own background picture or video comes back
        self.bg_requested = "\u{0}".into();
    }

    fn fetch_tutorial(&mut self, url: String) {
        let url = url.trim().to_string();
        if !ytdl::is_link(&url) {
            self.fetch_msg = "That doesn't look like a link (it should start with https://)".into();
            return;
        }
        let Some(ff) = self.ffmpeg.clone() else {
            self.fetch_msg = "Videos need ffmpeg (free). Get it below.".into();
            return;
        };
        // fetched before: open the copy already here
        if let Some((p, _)) = self.s.tutorial.videos.iter().find(|(p, v)| v.url == url && Path::new(p).is_file()) {
            let p = p.clone();
            self.open_tutorial(&p);
            return;
        }
        let f = Path::new(&self.s.tutorial.folder);
        let folder = if f.is_absolute() { f.to_path_buf() } else { self.mgr.base_dir.join(f) };
        self.fetch_msg.clear();
        self.fetch = Some(ytdl::start(self.mgr.base_dir.clone(), ff, url, folder));
    }

    fn poll_fetch(&mut self) {
        let Some(f) = self.fetch.as_mut() else { return };
        let Some(r) = f.poll() else { return };
        let url = f.url.clone();
        self.fetch = None;
        match r {
            Ok(p) => {
                let ps = p.to_string_lossy().into_owned();
                log!("Fetched {url} -> {ps}");
                self.s.tutorial.videos.entry(ps.clone()).or_default().url = url;
                self.open_tutorial(&ps);
            }
            Err(e) => {
                log!("Fetch {url}: {e}");
                self.fetch_msg = format!("Couldn't get that video: {e}");
            }
        }
    }

    fn tutorial_play_pause(&mut self) {
        let Some(t) = self.tutorial.as_mut() else { return };
        let on = !t.playing;
        t.set_playing(on);
        let pos = t.pos();
        log!("Tutorial {} at {pos:.2}", if on { "plays" } else { "paused" });
        if !on {
            if let Some(p) = self.s.tutorial.videos.get_mut(&t.path) {
                p.last_pos = pos;
            }
        }
    }

    fn tutorial_prefs(&mut self) -> Option<&mut settings::VideoPrefs> {
        let path = self.tutorial.as_ref()?.path.clone();
        Some(self.s.tutorial.videos.entry(path).or_default())
    }

    fn add_checkpoint(&mut self) {
        let Some(pos) = self.tutorial.as_ref().map(|t| t.pos()) else { return };
        let Some(p) = self.tutorial_prefs() else { return };
        if let Some(i) = p.checkpoints.iter().position(|c| (c.t - pos).abs() < 0.3) {
            let n = p.checkpoints[i].name.clone();
            self.flash(format!("Already a checkpoint here{}", if n.is_empty() { String::new() } else { format!(": {n}") }));
            return;
        }
        let i = p.checkpoints.partition_point(|c| c.t < pos);
        p.checkpoints.insert(i, settings::Checkpoint { t: pos, name: String::new() });
        let n = p.checkpoints.len();
        self.flash(format!("Checkpoint {} at {} (press {} to jump back here)", i + 1, ui::mmss(pos), if i < 9 { (i + 1).to_string() } else { "Page Up".into() }));
        let _ = n;
    }

    /// Jump to the checkpoint before (-1) or after (+1) the play position, or the n-th (0-based).
    fn jump_checkpoint(&mut self, dir: i32, nth: Option<usize>) {
        let Some(pos) = self.tutorial.as_ref().map(|t| t.pos()) else { return };
        let cps: Vec<f64> = self.tutorial_prefs().map(|p| p.checkpoints.iter().map(|c| c.t).collect()).unwrap_or_default();
        let target = match nth {
            Some(i) => cps.get(i).copied(),
            // going back from just after a checkpoint goes to the one before it, so it can be pressed again
            None if dir < 0 => cps.iter().rev().find(|&&t| t < pos - 0.6).copied().or(Some(0.0)),
            None => cps.iter().find(|&&t| t > pos + 0.05).copied(),
        };
        match target {
            Some(t) => {
                if let Some(tu) = self.tutorial.as_mut() {
                    tu.seek(t, true);
                }
            }
            None if nth.is_some() => self.flash(format!("No checkpoint {} yet (press M to add one)", nth.unwrap_or(0) + 1)),
            None => {}
        }
    }

    fn toggle_tutorial_loop(&mut self) {
        if self.tutorial_loop.take().is_some() {
            self.flash("Loop off".into());
            return;
        }
        let Some((pos, dur)) = self.tutorial.as_ref().map(|t| (t.pos(), t.duration())) else { return };
        let cps: Vec<f64> = self.tutorial_prefs().map(|p| p.checkpoints.iter().map(|c| c.t).collect()).unwrap_or_default();
        let a = cps.iter().rev().find(|&&t| t <= pos + 0.05).copied().unwrap_or(0.0);
        let b = cps.iter().find(|&&t| t > pos + 0.05).copied().unwrap_or(dur);
        if b - a < 0.5 {
            self.flash("Add checkpoints around the part to loop (M)".into());
            return;
        }
        self.tutorial_loop = Some((a, b));
        self.flash(format!("Looping {} to {} (L to stop)", ui::mmss(a), ui::mmss(b)));
    }

    /// Keys while a tutorial video is open. True when the key was used.
    fn tutorial_key(&mut self, key: &Key) -> bool {
        let shift = self.mods.shift_key();
        let ctrl = self.mods.control_key();
        let Some((pos, fps)) = self.tutorial.as_ref().map(|t| (t.pos(), t.info.fps)) else { return false };
        let seek = |app: &mut Self, t: f64| {
            if let Some(tu) = app.tutorial.as_mut() {
                tu.seek(t, true);
            }
        };
        match key {
            Key::Named(NamedKey::Space) => self.tutorial_play_pause(),
            Key::Named(NamedKey::ArrowLeft) => seek(self, pos - if ctrl { 0.2 } else if shift { 1.0 } else { 5.0 }),
            Key::Named(NamedKey::ArrowRight) => seek(self, pos + if ctrl { 0.2 } else if shift { 1.0 } else { 5.0 }),
            Key::Named(NamedKey::Home) => seek(self, self.tutorial_loop.map_or(0.0, |l| l.0)),
            Key::Named(NamedKey::PageUp) => self.jump_checkpoint(-1, None),
            Key::Named(NamedKey::PageDown) => self.jump_checkpoint(1, None),
            Key::Named(NamedKey::Backspace) => self.jump_checkpoint(-1, None),
            Key::Named(NamedKey::ArrowUp) | Key::Named(NamedKey::ArrowDown) => {
                const STEPS: [f64; 8] = [0.25, 0.4, 0.5, 0.6, 0.75, 0.9, 1.0, 1.25];
                let sp = self.tutorial.as_ref().map_or(1.0, |t| t.speed);
                let v = if matches!(key, Key::Named(NamedKey::ArrowUp)) {
                    STEPS.iter().copied().find(|v| *v > sp + 0.001).unwrap_or(1.25)
                } else {
                    STEPS.iter().rev().copied().find(|v| *v < sp - 0.001).unwrap_or(0.25)
                };
                if let Some(p) = self.tutorial_prefs() {
                    p.speed = v;
                }
                self.flash(format!("Speed {:.0}%", v * 100.0));
            }
            Key::Character(c) => match c.to_lowercase().as_str() {
                "m" => self.add_checkpoint(),
                "l" => self.toggle_tutorial_loop(),
                "," | "<" => {
                    if let Some(t) = self.tutorial.as_mut() {
                        t.set_playing(false);
                    }
                    seek(self, pos - 1.0 / fps);
                }
                "." | ">" => {
                    if let Some(t) = self.tutorial.as_mut() {
                        t.set_playing(false);
                    }
                    seek(self, pos + 1.0 / fps);
                }
                "[" => self.jump_checkpoint(-1, None),
                "]" => self.jump_checkpoint(1, None),
                d if d.len() == 1 && ("1"..="9").contains(&d) => self.jump_checkpoint(0, Some(d.parse::<usize>().unwrap_or(1) - 1)),
                _ => return false,
            },
            _ => return false,
        }
        true
    }

    /// The piano key that pauses (one press) and rewinds (two quick ones) the video or song.
    fn piano_key_frame(&mut self) {
        let key = self.piano_key_now();
        piano_key::CATCHER.watch(key);
        for at in piano_key::CATCHER.take() {
            if let Some(t) = self.tutorial.as_mut() {
                match self.piano_taps.press(at, t.pos(), 0.0, t.playing) {
                    piano_key::Act::PlayPause => self.tutorial_play_pause(),
                    piano_key::Act::Rewind { to, play } => {
                        t.seek(to, true);
                        t.set_playing(play);
                        self.flash(format!("Back to {}", ui::mmss(to)));
                    }
                }
            } else if let Some(p) = self.player.as_ref() {
                let first = -self.s.playback.lead_in;
                match self.piano_taps.press(at, p.pos, first, p.playing) {
                    piano_key::Act::PlayPause => self.play_pause(),
                    piano_key::Act::Rewind { to, play } => {
                        self.seek_to(to);
                        if let Some(p) = self.player.as_mut() {
                            p.playing = play;
                        }
                        self.flash(format!("Back to {}", ui::mmss(to.max(0.0))));
                    }
                }
            }
        }
    }

    /// Which piano key that is right now: none unless it's turned on and there is something to pause.
    fn piano_key_now(&mut self) -> Option<u8> {
        let c = &self.s.tutorial;
        if !c.piano_key_on {
            self.piano_key_said = None;
            return None;
        }
        if self.tutorial.is_some() {
            return Some(c.piano_key);
        }
        // drills need every key, and in a shared song only the host's play and pause count
        let guest = matches!(self.tv.role, net::Role::Joined) && self.together_song.is_some();
        let p = self.player.as_ref().filter(|_| !self.drilling() && !guest)?;
        let key = piano_key::for_song(c.piano_key, self.s.layout.last_key, |k| p.plays(k));
        // say so once per song when it isn't the usual key
        let now = (p.song.name.clone(), key);
        if self.piano_key_said.as_ref() != Some(&now) {
            let usual = c.piano_key;
            self.piano_key_said = Some(now);
            if key != Some(usual) {
                let usual = ui::note_name(usual);
                self.flash(match key {
                    Some(k) => format!("This song plays {usual}, so {} pauses and rewinds it", ui::note_name(k)),
                    None => format!("This song plays {usual}, so it can't pause this one"),
                });
            }
        }
        key
    }

    /// Each frame: sound, keyboard finding, the loop, and the picture lined up with the keys.
    fn tutorial_frame(&mut self, w: f32, h: f32) {
        self.poll_fetch();
        if self.pending_tutorial.is_some() && self.ffmpeg_rx.is_none() && self.ffmpeg_dl.is_none() {
            if let Some(p) = self.pending_tutorial.take() {
                self.open_tutorial(&p);
            }
        }
        self.piano_key_frame();
        let rate = self.audio.sample_rate();
        let running = self.audio.running();
        let Some(t) = self.tutorial.as_mut() else { return };
        if let Some(track) = t.poll_audio(rate) {
            self.audio.set_track(Some(track));
        }
        let mut detected = None;
        if let Some(rx) = &t.detect_rx {
            if let Ok(r) = rx.try_recv() {
                detected = Some(r);
            }
        }
        if let Some(r) = detected {
            t.detect_rx = None;
            let path = t.path.clone();
            match r {
                Some(k) => {
                    log!("Tutorial keyboard: {k:?}");
                    t.calibrating = false;
                    self.s.tutorial.videos.entry(path).or_default().keys = Some(k);
                    self.flash(format!("Keyboard found ({} to {}). Press Space to play", ui::note_name(k.lo), ui::note_name(k.hi)));
                }
                None => {
                    t.calibrating = true;
                    self.panel.set_tab("videos");
                    self.panel.open = true;
                    self.flash("Couldn't find the keyboard: drag the lines onto it".into());
                }
            }
        }
        let Some(t) = self.tutorial.as_mut() else { return };
        let prefs = self.s.tutorial.videos.get(&t.path).cloned().unwrap_or_default();
        if (prefs.speed - t.speed).abs() > 1e-6 {
            t.set_speed(prefs.speed);
        }
        t.set_volume(self.s.tutorial.volume);
        // the loop: back to its start at its end
        if let Some((a, b)) = self.tutorial_loop {
            if t.playing && t.pos() >= b - 0.01 {
                t.seek(a, true);
            }
        }
        let frame = t.tick(running);
        let aspect = t.info.aspect();
        let (fw, fh) = t.info.decode_size();
        let calibrating = t.calibrating || prefs.keys.is_none();
        self.scene.video_bg = true;
        let lay = Layout::new(&self.s, w, h);
        let view = if calibrating { tutorial::fitted(aspect, &lay).0 } else { tutorial::lined_up(&prefs.keys.unwrap(), aspect, &lay, self.s.layout.first_key) };
        let k = self.s.tutorial.brightness.clamp(0.0, 1.5);
        self.scene.keys_alpha = if calibrating { 1.0 } else { self.s.tutorial.key_opacity.clamp(0.0, 1.0) };
        if let Some(g) = self.gfx.as_mut() {
            if let Some(f) = &frame {
                g.update_background(fw, fh, f);
            }
            g.image_view = Some((view.0, view.1, k));
        }
        // the video's lit keys light up yours
        match (&frame, prefs.keys, self.s.tutorial.light_keys && !calibrating) {
            (Some(f), Some(keys), true) => {
                let before = self.tutorial_lit;
                tutorial::lit_keys(f, fw as usize, fh as usize, &keys, &mut self.tutorial_base, &mut self.tutorial_lit);
                let now = self.now();
                for p in 0..128u8 {
                    let (was, is) = (before[p as usize], self.tutorial_lit[p as usize]);
                    if is && !was {
                        self.scene.midi([0x90, p, 90], now, true, &self.s);
                    } else if was && !is {
                        self.scene.midi([0x80, p, 0], now, true, &self.s);
                    }
                }
            }
            (_, _, false) if self.tutorial_lit.iter().any(|l| *l) => self.release_video_keys(),
            _ => {}
        }
    }

    fn release_video_keys(&mut self) {
        let now = self.now();
        for p in 0..128u8 {
            if std::mem::take(&mut self.tutorial_lit[p as usize]) {
                self.scene.midi([0x80, p, 0], now, true, &self.s);
            }
        }
        self.tutorial_base.jumped();
    }

    fn tutorial_view(&self, ww: f32, wh: f32, ppp: f32) -> Option<ui::TutorialView> {
        let t = self.tutorial.as_ref()?;
        let prefs = self.s.tutorial.videos.get(&t.path);
        let lay = Layout::new(&self.s, ww, wh);
        let calibrating = t.calibrating || prefs.is_none_or(|p| p.keys.is_none());
        let r = tutorial::fitted(t.info.aspect(), &lay).1;
        Some(ui::TutorialView {
            path: t.path.clone(),
            title: prefs.map(|p| p.title.clone()).unwrap_or_default(),
            pos: t.pos(),
            duration: t.duration(),
            playing: t.playing,
            loading_sound: t.loading_sound(),
            no_sound: !t.info.audio || t.audio_failed || !self.audio.running(),
            detecting: t.detect_rx.is_some(),
            calibrating,
            video_rect: egui::Rect::from_min_size(egui::pos2(r[0] / ppp, r[1] / ppp), egui::vec2(r[2] / ppp, r[3] / ppp)),
            loop_range: self.tutorial_loop,
            busy: t.busy(),
        })
    }
}

fn window_icon() -> Option<winit::window::Icon> {
    let img = image::load_from_memory(include_bytes!("../assets/icon.png")).ok()?.into_rgba8();
    let (w, h) = img.dimensions();
    winit::window::Icon::from_rgba(img.into_raw(), w, h).ok()
}

/// The piano sound to use when none is set (or the set one is gone): the soundfonts folder next
/// to the app first (the downloaded piano), then other known places. None = keep what is set.
fn find_soundfont(current: &str, base_dir: &Path) -> Option<String> {
    if !current.trim().is_empty() && Path::new(current).is_file() {
        return None;
    }
    let mut cands: Vec<PathBuf> = Vec::new();
    let dir = base_dir.join("soundfonts");
    cands.push(dir.join(appinfo::SOUND_FILE));
    if let Ok(rd) = std::fs::read_dir(&dir) {
        let mut v: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("sf2"))).collect();
        v.sort();
        cands.extend(v);
    }
    cands.push(PathBuf::from(r"C:\Program Files\SeeMusic\SeeMusic_Data\StreamingAssets\sample soundfonts\grand piano.sf2"));
    cands.into_iter().find(|p| p.is_file()).map(|p| p.to_string_lossy().into_owned())
}

/// Semitones above the Z key: Z S X D C V G B H N J M , L . ; / is one octave and a bit,
/// Q 2 W 3 E R 5 T 6 Y 7 U I 9 O 0 P [ = ] the next.
fn computer_key_offset(code: winit::keyboard::KeyCode) -> Option<i32> {
    use winit::keyboard::KeyCode as K;
    Some(match code {
        K::KeyZ => 0,
        K::KeyS => 1,
        K::KeyX => 2,
        K::KeyD => 3,
        K::KeyC => 4,
        K::KeyV => 5,
        K::KeyG => 6,
        K::KeyB => 7,
        K::KeyH => 8,
        K::KeyN => 9,
        K::KeyJ => 10,
        K::KeyM => 11,
        K::Comma => 12,
        K::KeyL => 13,
        K::Period => 14,
        K::Semicolon => 15,
        K::Slash => 16,
        K::KeyQ => 12,
        K::Digit2 => 13,
        K::KeyW => 14,
        K::Digit3 => 15,
        K::KeyE => 16,
        K::KeyR => 17,
        K::Digit5 => 18,
        K::KeyT => 19,
        K::Digit6 => 20,
        K::KeyY => 21,
        K::Digit7 => 22,
        K::KeyU => 23,
        K::KeyI => 24,
        K::Digit9 => 25,
        K::KeyO => 26,
        K::Digit0 => 27,
        K::KeyP => 28,
        K::BracketLeft => 29,
        K::Equal => 30,
        K::BracketRight => 31,
        _ => return None,
    })
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let mut attrs = Window::default_attributes()
            .with_title(appinfo::NAME)
            .with_window_icon(window_icon())
            .with_inner_size(winit::dpi::LogicalSize::new(1400.0, 800.0));
        if self.s.display.fullscreen {
            attrs = attrs.with_fullscreen(Some(Fullscreen::Borderless(None)));
        }
        let window = Arc::new(el.create_window(attrs).expect("create window"));
        match Gfx::new(window.clone(), &self.s) {
            Ok(g) => {
                log!("GPU: {} | present mode {:?}", g.info, g.present_mode());
                let max_tex = g.max_texture_side();
                self.gfx = Some(g);
                if let (Ok(dir), Some(gfx)) = (std::env::var("PV_LOOKBOOK"), self.gfx.as_mut()) {
                    thumbs::lookbook(gfx, &self.mgr.preset_files, std::path::Path::new(&dir));
                    el.exit();
                    return;
                }
                self.ui_state = Some(egui_winit::State::new(
                    self.ui_ctx.clone(),
                    egui::ViewportId::ROOT,
                    &window,
                    Some(window.scale_factor() as f32),
                    None,
                    Some(max_tex.min(4096)),
                ));
            }
            Err(e) => {
                log!("Graphics init failed: {e}");
                el.exit();
                return;
            }
        }
        self.window = Some(window);
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        // Menu toggle keys are handled before the menu sees them.
        if let WindowEvent::KeyboardInput { event: ke, .. } = &event {
            if ke.state == ElementState::Pressed && !ke.repeat {
                match &ke.logical_key {
                    Key::Named(NamedKey::Tab) | Key::Named(NamedKey::F1) => {
                        self.panel.open = !self.panel.open;
                        return;
                    }
                    Key::Named(NamedKey::Escape) if self.panel.open => {
                        self.panel.open = false;
                        return;
                    }
                    _ => {}
                }
            }
        }
        let mut consumed = false;
        if let (Some(st), Some(w)) = (self.ui_state.as_mut(), self.window.as_ref()) {
            consumed = st.on_window_event(w, &event).consumed;
        }
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(sz) => {
                if let Some(g) = self.gfx.as_mut() {
                    g.resize(sz.width, sz.height);
                }
            }
            WindowEvent::CursorMoved { .. } => self.panel.mouse_moved(),
            WindowEvent::ModifiersChanged(m) => self.mods = m.state(),
            WindowEvent::KeyboardInput { event, .. } => {
                if !consumed && !self.ui_ctx.egui_wants_keyboard_input() && self.computer_key(&event) {
                    return;
                }
                if !consumed
                    && !self.ui_ctx.egui_wants_keyboard_input()
                    && event.state == ElementState::Pressed
                    && !event.repeat
                {
                    self.key(el, event.logical_key.clone());
                }
            }
            WindowEvent::Focused(false) => self.release_computer_keys(),
            WindowEvent::DroppedFile(path) => self.open_file(path),
            WindowEvent::RedrawRequested => self.frame(),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _el: &ActiveEventLoop) {
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    fn exiting(&mut self, _el: &ActiveEventLoop) {
        // say goodbye so the others release your notes at once
        self.net.leave();
        std::thread::sleep(Duration::from_millis(60));
        self.progress.save();
        if self.s != self.saved {
            let _ = self.mgr.save_config(&self.s);
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let demo = args.iter().any(|a| a == "--demo");
    let menu = args.iter().any(|a| a == "--menu");
    let file = args
        .iter()
        .enumerate()
        .find(|(i, a)| !a.starts_with("--") && !a.starts_with("keyfall:") && (*i == 0 || !["--preset", "--tab"].contains(&args[i - 1].as_str())))
        .map(|(_, a)| PathBuf::from(a));
    // a clicked keyfall://join/... invite link
    let invite = args.iter().find(|a| a.starts_with("keyfall:")).cloned();
    let event_loop = EventLoop::new().expect("event loop");
    event_loop.set_control_flow(ControlFlow::Poll);
    updater::cleanup();
    let mut app = App::new(file);
    app.look_for_ffmpeg();
    // update check on every start (skipped for the test/preview modes)
    if !args.iter().any(|a| a.starts_with("--")) {
        app.check_updates(false, true);
    }
    if app.fresh_install {
        // new users start on the first built-in look
        app.apply_preset(Some(0));
        app.toast = None;
    }
    if let Some(i) = args.iter().position(|a| a == "--preset") {
        if let Some(n) = args.get(i + 1).and_then(|v| v.parse::<usize>().ok()) {
            app.apply_preset(Some(n.saturating_sub(1)));
        }
    }
    if let Some(i) = args.iter().position(|a| a == "--tab") {
        if let Some(t) = args.get(i + 1) {
            app.panel.set_tab(t);
        }
    }
    app.panel.open = menu;
    if let Some(link) = invite {
        app.s.together.last_address = link;
        let t = &app.s.together;
        app.net.join(&t.last_address, &t.name, net::parse_color(&t.color));
        app.panel.set_tab("play");
        app.panel.open = true;
    }
    // test hook: PV_TEST_DRILL=keys starts a drill
    if let Ok(d) = std::env::var("PV_TEST_DRILL") {
        app.panel.drill = d;
    }
    if demo {
        app.demo = Some(Demo { next: 0.5, step: 0, offs: Vec::new() });
    }
    if let Err(e) = event_loop.run_app(&mut app) {
        log!("{e}");
    }
}
