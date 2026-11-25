//! Piano Visualizer: low-latency MIDI piano visualizer with a built-in SF2 piano.
//!
//! Frame order is chosen for minimum input-to-photon latency:
//!   1. optional frame-cap wait
//!   2. acquire swapchain image (where vsync/back-pressure blocks)
//!   3. drain MIDI that arrived up to *this instant*
//!   4. simulate + build + submit + present
//! so every frame shows input that is at most a few hundred microseconds old when GPU work starts.

mod audio;
mod gfx;
mod midi;
mod scene;
mod settings;
mod song;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use winit::application::ApplicationHandler;
use winit::event::{ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{Fullscreen, Window, WindowId};

use audio::{AudioEngine, AudioTx};
use gfx::{DrawList, Gfx};
use midi::MidiHub;
use scene::{Layout, Scene};
use settings::{Settings, SettingsManager};
use song::{Player, Recorder, Song};

struct App {
    mgr: SettingsManager,
    s: Settings,
    t0: Instant,
    window: Option<Arc<Window>>,
    gfx: Option<Gfx>,
    scene: Scene,
    list: DrawList,
    audio: AudioEngine,
    audio_tx: AudioTx,
    play_live: Arc<AtomicBool>,
    hub: MidiHub,
    midi_out: Option<midir::MidiOutputConnection>,
    midi_out_name: String,
    player: Option<Player>,
    recorder: Option<Recorder>,
    mods: ModifiersState,
    last_frame: Instant,
    // stats
    frames: u32,
    stat_t: Instant,
    lat_sum: f64,
    lat_n: u32,
    lat_max: f64,
    title_extra: String,
    pending_file: Option<PathBuf>,
    demo: Option<Demo>,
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

impl App {
    fn new(pending_file: Option<PathBuf>) -> Self {
        let mut mgr = SettingsManager::new();
        let s = match mgr.load() {
            Ok(s) => s,
            Err(e) => {
                eprintln!("Settings error, using defaults: {e}");
                Settings::default()
            }
        };
        eprintln!("Config: {}", mgr.config_path.display());
        let mut audio = AudioEngine::new();
        let audio_tx = audio.sender();
        audio.apply(&s.audio);
        let play_live = Arc::new(AtomicBool::new(s.audio.enabled && s.audio.play_live_input));
        let hub = MidiHub::start(&s.midi.input_filter, audio_tx.clone(), play_live.clone());
        let midi_out = midi::open_output(&s.midi.playback_output);
        Self {
            midi_out_name: s.midi.playback_output.clone(),
            mgr,
            s,
            t0: Instant::now(),
            window: None,
            gfx: None,
            scene: Scene::new(),
            list: DrawList::default(),
            audio,
            audio_tx,
            play_live,
            hub,
            midi_out,
            player: None,
            recorder: None,
            mods: ModifiersState::empty(),
            last_frame: Instant::now(),
            frames: 0,
            stat_t: Instant::now(),
            lat_sum: 0.0,
            lat_n: 0,
            lat_max: 0.0,
            title_extra: String::new(),
            pending_file,
            demo: None,
        }
    }

    fn now(&self) -> f64 {
        self.t0.elapsed().as_secs_f64()
    }

    fn apply_settings(&mut self) {
        self.audio.apply(&self.s.audio);
        self.play_live.store(self.s.audio.enabled && self.s.audio.play_live_input, Ordering::Relaxed);
        self.hub.set_filter(&self.s.midi.input_filter);
        if self.s.midi.playback_output != self.midi_out_name {
            self.midi_out_name = self.s.midi.playback_output.clone();
            self.midi_out = midi::open_output(&self.midi_out_name);
        }
        if let Some(g) = self.gfx.as_mut() {
            g.reconfigure(&self.s);
        }
        if let Some(w) = &self.window {
            let fs = w.fullscreen().is_some();
            if fs != self.s.display.fullscreen {
                w.set_fullscreen(if self.s.display.fullscreen { Some(Fullscreen::Borderless(None)) } else { None });
            }
        }
    }

    fn reload(&mut self) {
        match self.mgr.load() {
            Ok(s) => {
                self.s = s;
                self.apply_settings();
                self.flash(format!("loaded {}", self.mgr.preset_name()));
            }
            Err(e) => {
                eprintln!("{e}");
                self.flash("config error (see console)".into());
            }
        }
    }

    fn flash(&mut self, msg: String) {
        eprintln!("{msg}");
        self.title_extra = msg;
    }

    fn load_song(&mut self, path: PathBuf) {
        match Song::load(&path) {
            Ok(song) => {
                self.stop_song_sound();
                eprintln!("Loaded {} ({} notes, {:.0}s)", song.name, song.notes.len(), song.duration);
                self.flash(format!("playing {}", song.name));
                self.player = Some(Player::new(song, self.s.playback.lead_in));
            }
            Err(e) => self.flash(format!("can't load {}: {e}", path.display())),
        }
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

    fn seek(&mut self, delta: f64) {
        self.stop_song_sound();
        if let Some(p) = self.player.as_mut() {
            let to = p.pos + delta;
            p.seek(to);
            let ctl = p.controller_state();
            for b in ctl {
                if self.s.audio.play_files {
                    self.audio_tx.midi(b);
                }
            }
        }
    }

    fn key(&mut self, el: &ActiveEventLoop, key: Key) {
        let ctrl = self.mods.control_key();
        match key {
            Key::Named(NamedKey::Escape) => {
                if let Some(w) = &self.window {
                    if w.fullscreen().is_some() {
                        w.set_fullscreen(None);
                        self.s.display.fullscreen = false;
                        return;
                    }
                }
                el.exit();
            }
            Key::Named(NamedKey::F11) | Key::Named(NamedKey::Enter) if key != Key::Named(NamedKey::Enter) || self.mods.alt_key() => {
                self.s.display.fullscreen = !self.s.display.fullscreen;
                self.apply_settings();
            }
            Key::Named(NamedKey::Space) => {
                if let Some(p) = self.player.as_mut() {
                    p.playing = !p.playing;
                    if !p.playing {
                        self.stop_song_sound();
                    }
                }
            }
            Key::Named(NamedKey::ArrowLeft) => self.seek(-5.0),
            Key::Named(NamedKey::ArrowRight) => self.seek(5.0),
            Key::Named(NamedKey::Home) => {
                let lead = self.s.playback.lead_in;
                if let Some(p) = self.player.as_mut() {
                    let back = -lead - p.pos;
                    let _ = p;
                    self.seek(back);
                }
            }
            Key::Named(NamedKey::ArrowUp) => {
                self.s.notes.speed = (self.s.notes.speed * 1.15).min(5000.0);
                self.flash(format!("note speed {:.0}", self.s.notes.speed));
            }
            Key::Named(NamedKey::ArrowDown) => {
                self.s.notes.speed = (self.s.notes.speed / 1.15).max(20.0);
                self.flash(format!("note speed {:.0}", self.s.notes.speed));
            }
            Key::Character(c) => {
                let c = c.to_lowercase();
                match c.as_str() {
                    "s" if ctrl => match self.mgr.save_preset(&self.s) {
                        Ok(p) => self.flash(format!("saved preset {}", p.display())),
                        Err(e) => self.flash(format!("save failed: {e}")),
                    },
                    "0" => {
                        self.mgr.active_preset = None;
                        self.reload();
                    }
                    d if d.len() == 1 && d.as_bytes()[0].is_ascii_digit() => {
                        self.mgr.scan_presets();
                        let i = (d.as_bytes()[0] - b'1') as usize;
                        if i < self.mgr.preset_files.len() {
                            self.mgr.active_preset = Some(i);
                            self.reload();
                        } else {
                            self.flash(format!("no preset {}", i + 1));
                        }
                    }
                    "n" => toggle(&mut self.s.notes.enabled, "notes", &mut self.title_extra),
                    "p" => toggle(&mut self.s.particles.enabled, "particles", &mut self.title_extra),
                    "g" => toggle(&mut self.s.ripples.enabled, "ripples", &mut self.title_extra),
                    "b" => toggle(&mut self.s.bloom.enabled, "bloom", &mut self.title_extra),
                    "k" => toggle(&mut self.s.layout.show_keyboard, "keyboard", &mut self.title_extra),
                    "l" => toggle(&mut self.s.keys.light_up, "key lighting", &mut self.title_extra),
                    "f" => toggle(&mut self.s.keys.flare, "flares", &mut self.title_extra),
                    "a" => {
                        self.s.audio.play_live_input = !self.s.audio.play_live_input;
                        self.apply_settings();
                        let on = self.s.audio.play_live_input;
                        self.flash(format!("piano sound for live input {}", if on { "on" } else { "off" }));
                    }
                    "t" => {
                        self.s.layout.keyboard_position =
                            if self.s.layout.keyboard_position == "top" { "bottom".into() } else { "top".into() };
                        self.scene.release_all(self.now(), false);
                    }
                    "c" => {
                        const SCHEMES: [&str; 7] = ["hands", "single", "velocity", "rainbow", "chromatic", "fifths", "channel"];
                        let i = SCHEMES.iter().position(|x| *x == self.s.colors.scheme).unwrap_or(0);
                        self.s.colors.scheme = SCHEMES[(i + 1) % SCHEMES.len()].into();
                        self.flash(format!("colors: {}", self.s.colors.scheme));
                    }
                    "v" => {
                        self.s.display.present_mode = match self.s.display.present_mode.as_str() {
                            "immediate" => "mailbox",
                            "mailbox" => "fifo",
                            _ => "immediate",
                        }
                        .into();
                        self.apply_settings();
                        let pm = self.gfx.as_ref().map(|g| format!("{:?}", g.present_mode())).unwrap_or_default();
                        self.flash(format!("present mode {pm}"));
                    }
                    "r" => {
                        if let Some(rec) = self.recorder.take() {
                            let n = rec.len();
                            let folder = self.mgr.base_dir.join(&self.s.recording.folder);
                            match rec.save(&folder) {
                                Ok(p) => self.flash(format!("saved {n} events to {}", p.display())),
                                Err(e) => self.flash(format!("recording failed: {e}")),
                            }
                        } else {
                            self.recorder = Some(Recorder::start());
                            self.flash("recording...".into());
                        }
                    }
                    "m" => {
                        self.hub.force_rescan();
                        self.flash("rescanning MIDI devices".into());
                    }
                    "[" => {
                        self.s.playback.speed = (self.s.playback.speed - 0.1).max(0.1);
                        self.flash(format!("playback speed {:.1}x", self.s.playback.speed));
                    }
                    "]" => {
                        self.s.playback.speed = (self.s.playback.speed + 0.1).min(4.0);
                        self.flash(format!("playback speed {:.1}x", self.s.playback.speed));
                    }
                    "x" => {
                        self.stop_song_sound();
                        self.player = None;
                        self.flash("playback stopped".into());
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn frame(&mut self) {
        // 1. frame cap (before acquiring input, so it adds no input latency)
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

        // housekeeping that may block briefly happens before acquiring input
        if self.mgr.changed() {
            self.reload();
        }
        self.audio.poll();
        if let Some(p) = self.pending_file.take() {
            self.load_song(p);
        }

        let Some(gfx) = self.gfx.as_mut() else { return };
        // 2. acquire (blocks under vsync/back-pressure)
        let Some(frame) = gfx.acquire() else {
            std::thread::sleep(Duration::from_millis(2));
            return;
        };
        let (w, h) = (gfx.config.width as f32, gfx.config.height as f32);

        // 3. sample input as late as possible
        let now_i = Instant::now();
        let now = (now_i - self.t0).as_secs_f64();
        let mut oldest: Option<Instant> = None;
        while let Ok(ev) = self.hub.rx.try_recv() {
            let t = ev.t.saturating_duration_since(self.t0).as_secs_f64();
            self.scene.midi(ev.bytes, t, false, &self.s);
            if let Some(r) = self.recorder.as_mut() {
                r.push(ev.t, ev.bytes, ev.len);
            }
            if (ev.bytes[0] & 0xF0) == 0x90 {
                oldest = Some(oldest.map_or(ev.t, |o: Instant| o.min(ev.t)));
            }
        }

        if let Some(d) = self.demo.as_mut() {
            let mut evs = Vec::new();
            d.tick(now, &mut evs);
            for b in evs {
                self.scene.midi(b, now, false, &self.s);
                if self.play_live.load(Ordering::Relaxed) {
                    self.audio_tx.midi(b);
                }
            }
        }

        // file playback
        let mut due = Vec::new();
        let mut finished = false;
        if let Some(p) = self.player.as_mut() {
            p.advance(dt as f64 * self.s.playback.speed, &mut due);
            finished = p.finished();
        }
        for b in &due {
            self.scene.midi(*b, now, true, &self.s);
            if self.s.audio.play_files {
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
        if finished {
            if self.s.playback.loop_playback {
                let lead = self.s.playback.lead_in;
                let back = -lead - self.player.as_ref().map(|p| p.pos).unwrap_or(0.0);
                self.seek(back);
            } else {
                self.player = None;
            }
        }

        // 4. simulate, build, render
        let lay = Layout::new(&self.s, w, h);
        self.scene.update(now, dt, &self.s, &lay);
        self.scene.build(now, &self.s, &lay, self.player.as_ref(), &mut self.list);
        let gfx = self.gfx.as_mut().unwrap();
        gfx.render(frame, &self.list, &self.s, now as f32);

        if let Some(o) = oldest {
            let l = o.elapsed().as_secs_f64() * 1000.0;
            self.lat_sum += l;
            self.lat_n += 1;
            self.lat_max = self.lat_max.max(l);
        }
        let _ = now_i;
        self.frames += 1;
        self.update_title();
    }

    fn update_title(&mut self) {
        let el = self.stat_t.elapsed().as_secs_f64();
        if el < 0.5 {
            return;
        }
        let fps = self.frames as f64 / el;
        let mut t = String::from("Piano Visualizer");
        if self.s.display.show_stats_in_title {
            let midi = self.hub.status.lock().map(|v| v.join(", ")).unwrap_or_default();
            let midi = if midi.is_empty() { "no MIDI input".to_string() } else { midi };
            let lat = if self.lat_n > 0 {
                format!(" | note->GPU {:.2} ms avg, {:.2} max", self.lat_sum / self.lat_n as f64, self.lat_max)
            } else {
                String::new()
            };
            let pm = self.gfx.as_ref().map(|g| format!("{:?}", g.present_mode())).unwrap_or_default();
            t += &format!(" | {midi} | {} | {:.0} fps {pm}{lat} | preset {}", self.audio.status, fps, self.mgr.preset_name());
            if let Some(p) = &self.player {
                t += &format!(" | {} {:.0}/{:.0}s", p.song.name, p.pos.max(0.0), p.song.duration);
            }
            if self.recorder.is_some() {
                t += " | REC";
            }
            if !self.title_extra.is_empty() {
                t += &format!(" | {}", self.title_extra);
            }
        }
        if let Some(w) = &self.window {
            w.set_title(&t);
        }
        self.frames = 0;
        self.lat_sum = 0.0;
        self.lat_n = 0;
        self.lat_max = 0.0;
        self.stat_t = Instant::now();
    }
}

fn toggle(v: &mut bool, name: &str, msg: &mut String) {
    *v = !*v;
    *msg = format!("{name} {}", if *v { "on" } else { "off" });
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let mut attrs = Window::default_attributes()
            .with_title("Piano Visualizer")
            .with_inner_size(winit::dpi::LogicalSize::new(1400.0, 800.0));
        if self.s.display.fullscreen {
            attrs = attrs.with_fullscreen(Some(Fullscreen::Borderless(None)));
        }
        let window = Arc::new(el.create_window(attrs).expect("create window"));
        match Gfx::new(window.clone(), &self.s) {
            Ok(g) => {
                eprintln!("GPU: {} | present mode {:?}", g.info, g.present_mode());
                self.gfx = Some(g);
            }
            Err(e) => {
                eprintln!("Graphics init failed: {e}");
                el.exit();
                return;
            }
        }
        self.window = Some(window);
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(sz) => {
                if let Some(g) = self.gfx.as_mut() {
                    g.resize(sz.width, sz.height);
                }
            }
            WindowEvent::ModifiersChanged(m) => self.mods = m.state(),
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state == ElementState::Pressed && !event.repeat {
                    self.key(el, event.logical_key.clone());
                }
            }
            WindowEvent::DroppedFile(path) => self.load_song(path),
            WindowEvent::RedrawRequested => self.frame(),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _el: &ActiveEventLoop) {
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let demo = args.iter().any(|a| a == "--demo");
    let file = args
        .iter()
        .enumerate()
        .find(|(i, a)| !a.starts_with("--") && (*i == 0 || args[i - 1] != "--preset"))
        .map(|(_, a)| PathBuf::from(a));
    let event_loop = EventLoop::new().expect("event loop");
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = App::new(file);
    if let Some(i) = args.iter().position(|a| a == "--preset") {
        if let Some(n) = args.get(i + 1).and_then(|v| v.parse::<usize>().ok()) {
            app.mgr.active_preset = Some(n.saturating_sub(1));
            app.reload();
        }
    }
    if demo {
        app.demo = Some(Demo { next: 0.5, step: 0, offs: Vec::new() });
    }
    if let Err(e) = event_loop.run_app(&mut app) {
        eprintln!("{e}");
    }
}
