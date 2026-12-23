//! Built-in SoundFont (SF2) piano with reverb.
//!
//! The synth lives entirely inside the audio callback. MIDI arrives straight from the MIDI input
//! thread through a channel, so the render loop is never in the audio path. With a 128-frame
//! buffer at 48 kHz each callback is ~2.7 ms; total output latency is then set by Windows' audio
//! engine (WASAPI shared mode, typically ~10 ms).

use crate::settings::{AudioCfg, ReverbCfg};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use rustysynth::{SoundFont, Synthesizer, SynthesizerSettings};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

pub enum AudioCmd {
    Midi([u8; 3]),
    Synth(Box<Synthesizer>),
    Params(Box<AudioCfg>),
    /// Metronome tick: (accented downbeat, volume 0..1)
    Click(bool, f32),
    /// A tutorial video's sound track to play along with the piano (None stops it).
    Track(Option<Arc<Track>>),
}

/// A video's sound, decoded into memory, played by the audio thread. The audio thread is the clock
/// the video follows: it publishes where it is, and the app reads that to pick the frame to show.
pub struct Track {
    /// interleaved stereo
    pub samples: Vec<i16>,
    pub rate: u32,
    pub ctl: TrackCtl,
}

#[derive(Default)]
pub struct TrackCtl {
    pub playing: AtomicBool,
    /// playback speed, f32 bits (below 1 the sound is slowed down without changing its pitch)
    speed: AtomicU32,
    /// volume, f32 bits
    volume: AtomicU32,
    /// seek requests: the position (f64 bits, seconds) and a counter bumped after writing it
    seek_to: AtomicU64,
    seek_gen: AtomicU32,
    /// where the sound is now (f64 bits, seconds), written by the audio thread
    pos: AtomicU64,
    /// the audio thread has played this track at least once (so `pos` is live)
    pub alive: AtomicBool,
}

impl TrackCtl {
    pub fn set_speed(&self, v: f32) {
        self.speed.store(v.clamp(0.1, 4.0).to_bits(), Ordering::Relaxed);
    }
    pub fn speed(&self) -> f32 {
        f32::from_bits(self.speed.load(Ordering::Relaxed))
    }
    pub fn set_volume(&self, v: f32) {
        self.volume.store(v.clamp(0.0, 2.0).to_bits(), Ordering::Relaxed);
    }
    pub fn volume(&self) -> f32 {
        f32::from_bits(self.volume.load(Ordering::Relaxed))
    }
    pub fn seek(&self, t: f64) {
        self.seek_to.store(t.max(0.0).to_bits(), Ordering::Relaxed);
        self.pos.store(t.max(0.0).to_bits(), Ordering::Relaxed);
        self.seek_gen.fetch_add(1, Ordering::Release);
    }
    pub fn pos(&self) -> f64 {
        f64::from_bits(self.pos.load(Ordering::Relaxed))
    }
}

impl Track {
    pub fn new(samples: Vec<i16>, rate: u32) -> Self {
        let t = Self { samples, rate: rate.max(1), ctl: TrackCtl::default() };
        t.ctl.set_speed(1.0);
        t.ctl.set_volume(1.0);
        t
    }
}

#[derive(Clone)]
pub struct AudioTx(Sender<AudioCmd>);

#[cfg(test)]
pub fn test_sender() -> (AudioTx, Receiver<AudioCmd>) {
    let (tx, rx) = channel();
    (AudioTx(tx), rx)
}
impl AudioTx {
    #[inline]
    pub fn click(&self, accent: bool, vol: f32) {
        let _ = self.0.send(AudioCmd::Click(accent, vol));
    }
    #[inline]
    pub fn midi(&self, b: [u8; 3]) {
        let _ = self.0.send(AudioCmd::Midi(b));
    }
}

pub struct AudioEngine {
    tx: Sender<AudioCmd>,
    rx: Arc<Mutex<Receiver<AudioCmd>>>,
    stream: Option<cpal::Stream>,
    sample_rate: u32,
    font: Option<Arc<SoundFont>>,
    font_path: String,
    loading: Option<Receiver<Result<Arc<SoundFont>, String>>>,
    cfg: Option<AudioCfg>,
    /// set by the audio thread after it had to drop a faulted synth
    need_synth: Arc<std::sync::atomic::AtomicBool>,
    track: Option<Arc<Track>>,
    pub status: String,
}

impl AudioEngine {
    pub fn new() -> Self {
        let (tx, rx) = channel();
        Self {
            tx,
            rx: Arc::new(Mutex::new(rx)),
            stream: None,
            sample_rate: 48000,
            font: None,
            font_path: String::new(),
            loading: None,
            cfg: None,
            need_synth: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            track: None,
            status: "audio off".into(),
        }
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn is_loading(&self) -> bool {
        self.loading.is_some()
    }

    /// Names of the system's audio output devices.
    pub fn list_outputs() -> Vec<String> {
        let host = cpal::default_host();
        host.output_devices()
            .map(|it| it.filter_map(|d| d.description().ok().map(|n| n.name().to_string())).collect())
            .unwrap_or_default()
    }

    pub fn sender(&self) -> AudioTx {
        AudioTx(self.tx.clone())
    }

    /// Sound is coming out (a device is open).
    pub fn running(&self) -> bool {
        self.stream.is_some()
    }

    /// Play a tutorial video's sound track (None stops it). Kept across device changes.
    pub fn set_track(&mut self, t: Option<Arc<Track>>) {
        self.track = t.clone();
        let _ = self.tx.send(AudioCmd::Track(t));
    }

    /// Apply (possibly changed) settings. Cheap to call on every settings reload.
    pub fn apply(&mut self, cfg: &AudioCfg) {
        let prev = self.cfg.clone();
        let need_stream = match &prev {
            None => true,
            Some(p) => p.enabled != cfg.enabled || p.device != cfg.device || p.buffer_frames != cfg.buffer_frames,
        };
        let poly_changed = prev
            .as_ref()
            .map(|p| {
                p.max_polyphony != cfg.max_polyphony
                    || p.interpolation != cfg.interpolation
                    || p.retrigger_fade_ms != cfg.retrigger_fade_ms
                    || p.dynamics != cfg.dynamics
                    || p.release_scale != cfg.release_scale
                    || p.half_pedal != cfg.half_pedal
            })
            .unwrap_or(false);
        self.cfg = Some(cfg.clone());

        if !cfg.enabled {
            self.stream = None;
            self.status = "audio off".into();
            return;
        }
        if need_stream {
            self.stream = None;
            match self.build_stream(cfg) {
                Ok(()) => {}
                Err(e) => {
                    crate::log!("Audio: {e}");
                    self.status = format!("audio error: {e}");
                    // videos have sound without a working output too
                    self.need_font(cfg);
                    return;
                }
            }
        }
        if cfg.soundfont != self.font_path && cfg.soundfont.trim().is_empty() {
            self.font_path = String::new();
            self.font = None;
            self.status = "no piano sound yet".into();
        } else if cfg.soundfont != self.font_path {
            self.load_font(&cfg.soundfont);
        } else if need_stream || poly_changed {
            self.send_synth();
        }
        let _ = self.tx.send(AudioCmd::Params(Box::new(cfg.clone())));
    }

    fn load_font(&mut self, path: &str) {
        self.font_path = path.to_string();
        self.font = None;
        let path = path.to_string();
        let (tx, rx) = channel();
        self.loading = Some(rx);
        self.status = "loading piano...".into();
        std::thread::spawn(move || {
            let t0 = std::time::Instant::now();
            let res = std::fs::File::open(&path)
                .map_err(|e| format!("can't open soundfont '{path}': {e}"))
                .and_then(|f| {
                    let mut r = std::io::BufReader::with_capacity(1 << 20, f);
                    SoundFont::new(&mut r).map_err(|e| format!("bad soundfont: {e:?}"))
                })
                .map(Arc::new);
            if res.is_ok() {
                crate::log!("Audio: soundfont loaded in {:.1}s", t0.elapsed().as_secs_f32());
            }
            let _ = tx.send(res);
        });
    }

    /// Make sure the piano is there for a video, even with sound output off or not working.
    /// True = it's still on its way.
    pub fn need_font(&mut self, cfg: &AudioCfg) -> bool {
        if self.font.is_none() && self.loading.is_none() && !cfg.soundfont.trim().is_empty() && cfg.soundfont != self.font_path {
            self.load_font(&cfg.soundfont);
        }
        self.loading.is_some()
    }

    /// The loaded piano, if any (for rendering audio off line).
    pub fn font(&self) -> Option<Arc<SoundFont>> {
        self.font.clone()
    }

    /// Call once per frame; picks up a finished soundfont load.
    pub fn poll(&mut self) {
        if self.need_synth.swap(false, std::sync::atomic::Ordering::Relaxed) {
            crate::log!("Audio: the synth hit an error and was restarted");
            self.send_synth();
        }
        if let Some(rx) = &self.loading {
            if let Ok(res) = rx.try_recv() {
                self.loading = None;
                match res {
                    Ok(f) => {
                        self.font = Some(f);
                        self.send_synth();
                    }
                    Err(e) => {
                        crate::log!("Audio: {e}");
                        self.status = "couldn't load the piano sound (see About > log)".into();
                    }
                }
            }
        }
    }

    fn send_synth(&mut self) {
        let (Some(font), Some(cfg)) = (&self.font, &self.cfg) else { return };
        let s = synth_settings(self.sample_rate, cfg);
        match Synthesizer::new(font, &s) {
            Ok(synth) => {
                let _ = self.tx.send(AudioCmd::Synth(Box::new(synth)));
                let name = std::path::Path::new(&self.font_path)
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                self.status = format!("{name} @ {} Hz", self.sample_rate);
            }
            Err(e) => self.status = format!("synth error: {e:?}"),
        }
    }

    fn build_stream(&mut self, cfg: &AudioCfg) -> Result<(), String> {
        let host = cpal::default_host();
        let device = if cfg.device.is_empty() {
            host.default_output_device()
        } else {
            let f = cfg.device.to_lowercase();
            host.output_devices().ok().and_then(|mut it| {
                it.find(|d| d.description().map(|n| n.name().to_lowercase().contains(&f)).unwrap_or(false))
            })
        }
        .ok_or("no audio output device")?;
        let def = device.default_output_config().map_err(|e| e.to_string())?;
        let channels = def.channels() as usize;
        let sample_rate = def.sample_rate();
        let mut config: cpal::StreamConfig = def.config();
        if cfg.buffer_frames > 0 {
            config.buffer_size = cpal::BufferSize::Fixed(cfg.buffer_frames);
        }
        self.sample_rate = sample_rate;

        let rx = self.rx.clone();
        let mut dsp = Dsp::new(sample_rate as f32);
        dsp.track = self.track.clone().map(TrackPlayer::new);
        let need_synth_flag = self.need_synth.clone();
        let err_fn = |e: cpal::Error| crate::log!("Audio stream: {e}");
        let build = |config: cpal::StreamConfig, mut dsp: Dsp| {
            let rx = rx.clone();
            let need_synth = need_synth_flag.clone();
            device.build_output_stream::<f32, _, _>(
                config,
                move |data: &mut [f32], _| {
                    // Never let a synth fault kill the audio thread (which leaves WASAPI looping a
                    // buffer as a loud buzz). Output silence, drop the synth, and ask for a new one.
                    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| dsp.callback(&rx, data, channels)));
                    if r.is_err() {
                        data.fill(0.0);
                        dsp.recover();
                        need_synth.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                },
                err_fn,
                None,
            )
        };
        let stream = match build(config.clone(), dsp) {
            Ok(s) => s,
            Err(e) if cfg.buffer_frames > 0 => {
                crate::log!("Audio: {}-frame buffer refused ({e}); using device default", cfg.buffer_frames);
                config.buffer_size = cpal::BufferSize::Default;
                dsp = Dsp::new(sample_rate as f32);
                dsp.track = self.track.clone().map(TrackPlayer::new);
                build(config, dsp).map_err(|e| e.to_string())?
            }
            Err(e) => return Err(e.to_string()),
        };
        stream.play().map_err(|e| e.to_string())?;
        let name = device.description().map(|d| d.name().to_string()).unwrap_or_default();
        crate::log!("Audio output: {name}, {sample_rate} Hz, {channels} ch, buffer {:?}", cfg.buffer_frames);
        self.stream = Some(stream);
        Ok(())
    }
}

const MAX_BLOCK: usize = 2048;

fn db(x: f32) -> f32 {
    10f32.powf(x / 20.0)
}

struct Dsp {
    sr: f32,
    /// metronome click being played: (samples since start, frequency, amplitude)
    click: Option<(u32, f32, f32)>,
    synth: Option<Box<Synthesizer>>,
    reverb: Reverb,
    cfg: AudioCfg,
    gain: f32,
    eq: [[Biquad; 2]; 2], // [low, high][channel]
    side_hp: Biquad,      // high-pass on the side signal (mono bass)
    lim_gain: f32,
    lim_release: f32,
    lim_attack: f32,
    faults: u32,
    l: Vec<f32>,
    r: Vec<f32>,
    track: Option<TrackPlayer>,
    tl: Vec<f32>,
    tr: Vec<f32>,
}

impl Dsp {
    fn new(sr: f32) -> Self {
        let mut d = Self {
            sr,
            click: None,
            synth: None,
            reverb: Reverb::new(sr),
            cfg: AudioCfg::default(),
            gain: 1.0,
            eq: [[Biquad::default(); 2]; 2],
            side_hp: Biquad::default(),
            lim_gain: 1.0,
            lim_release: (-1.0 / (0.15 * sr)).exp(),
            lim_attack: (-1.0 / (0.0007 * sr)).exp(),
            faults: 0,
            l: vec![0.0; MAX_BLOCK],
            r: vec![0.0; MAX_BLOCK],
            track: None,
            tl: vec![0.0; MAX_BLOCK],
            tr: vec![0.0; MAX_BLOCK],
        };
        d.set(AudioCfg::default());
        d
    }

    /// Reset all state after a fault: drop the synth, clear filters and reverb.
    fn recover(&mut self) {
        self.synth = None;
        self.reset_state();
    }

    fn reset_state(&mut self) {
        self.reverb = Reverb::new(self.sr);
        self.reverb.set(&self.cfg.reverb);
        for ch in 0..2 {
            self.eq[0][ch].reset();
            self.eq[1][ch].reset();
        }
        self.lim_gain = 1.0;
    }

    fn set(&mut self, c: AudioCfg) {
        self.gain = db(c.gain_db) * c.volume.max(0.0);
        let lo = Biquad::low_shelf(self.sr, 200.0, c.eq_low_db);
        let hi = Biquad::high_shelf(self.sr, 4000.0, c.eq_high_db);
        for ch in 0..2 {
            self.eq[0][ch].set_coefs(&lo);
            self.eq[1][ch].set_coefs(&hi);
        }
        if c.mono_bass_hz > 0.0 {
            let h = Biquad::high_pass(self.sr, c.mono_bass_hz);
            self.side_hp.set_coefs(&h);
        }
        self.reverb.set(&c.reverb);
        self.cfg = c;
    }

    fn callback(&mut self, rx: &Mutex<Receiver<AudioCmd>>, data: &mut [f32], channels: usize) {
        if let Ok(rx) = rx.try_lock() {
            while let Ok(cmd) = rx.try_recv() {
                match cmd {
                    AudioCmd::Midi(b) => {
                        if let Some(s) = self.synth.as_mut() {
                            let st = b[0];
                            if (0x80..0xF0).contains(&st) {
                                s.process_midi_message((st & 0x0F) as i32, (st & 0xF0) as i32, b[1] as i32, b[2] as i32);
                            }
                        }
                    }
                    AudioCmd::Synth(s) => self.synth = Some(s),
                    AudioCmd::Params(c) => self.set(*c),
                    AudioCmd::Click(acc, v) => self.click = Some((0, if acc { 1760.0 } else { 1320.0 }, v.clamp(0.0, 1.0) * if acc { 0.5 } else { 0.35 })),
                    AudioCmd::Track(t) => self.track = t.map(TrackPlayer::new),
                }
            }
        }
        if channels == 0 {
            return;
        }
        for chunk in data.chunks_mut(MAX_BLOCK * channels) {
            let n = chunk.len() / channels;
            {
                let (l, r) = (&mut self.l[..n], &mut self.r[..n]);
                match self.synth.as_mut() {
                    Some(s) => s.render(l, r),
                    None => {
                        l.fill(0.0);
                        r.fill(0.0);
                    }
                }
            }
            // A NaN/inf from the synth would poison the reverb and filters forever (stuck noise
            // or silence). Drop the bad block and reset the effect state instead.
            if !self.l[..n].iter().chain(self.r[..n].iter()).all(|x| x.is_finite()) {
                self.l[..n].fill(0.0);
                self.r[..n].fill(0.0);
                if let Some(s) = self.synth.as_mut() {
                    s.note_off_all(true);
                }
                self.reset_state();
                self.faults += 1;
            }
            let track_on = match self.track.as_mut() {
                Some(tp) => tp.render(&mut self.tl[..n], &mut self.tr[..n], self.sr),
                None => false,
            };
            let (l, r) = (&mut self.l[..n], &mut self.r[..n]);
            let eq_on = self.cfg.eq_low_db.abs() > 0.05 || self.cfg.eq_high_db.abs() > 0.05;
            if eq_on {
                for i in 0..n {
                    let a = self.eq[0][0].run(l[i] + 1e-18);
                    l[i] = self.eq[1][0].run(a);
                    let b = self.eq[0][1].run(r[i] + 1e-18);
                    r[i] = self.eq[1][1].run(b);
                }
            }
            let w = self.cfg.stereo_width.clamp(0.0, 1.5);
            let mono_bass = self.cfg.mono_bass_hz > 0.0;
            if (w - 1.0).abs() > 0.01 || mono_bass {
                // mid/side: keep the mid, scale the side (and take the bass out of it)
                for i in 0..n {
                    let mut sd = (l[i] - r[i]) * 0.5;
                    if mono_bass {
                        sd = self.side_hp.run(sd + 1e-18);
                    }
                    let (m, sd) = ((l[i] + r[i]) * 0.5, sd * w);
                    l[i] = m + sd;
                    r[i] = m - sd;
                }
            }
            if self.cfg.reverb.enabled {
                self.reverb.process(l, r);
            }
            let g = self.gain;
            let limit = self.cfg.limiter;
            for i in 0..n {
                let (mut a, mut b) = (l[i] * g, r[i] * g);
                if limit {
                    // Smooth limiter: ~0.7 ms attack and 150 ms release on the gain, so loud chords
                    // are turned down without the gain jumping inside a waveform (which crackles);
                    // whatever slips past the attack is caught by a soft clipper.
                    let peak = a.abs().max(b.abs());
                    let target = if peak > 0.9 { 0.9 / peak } else { 1.0 };
                    let coef = if target < self.lim_gain { self.lim_attack } else { self.lim_release };
                    self.lim_gain = target + (self.lim_gain - target) * coef;
                    a = soft_clip(a * self.lim_gain);
                    b = soft_clip(b * self.lim_gain);
                }
                if track_on {
                    // the video's own sound: already mixed and mastered, so it skips the piano's effects
                    a += self.tl[i];
                    b += self.tr[i];
                }
                if let Some((k, f, amp)) = self.click.as_mut() {
                    // a short woodblock-like tick: sine with a fast decay, added after the limiter
                    let t = *k as f32 / self.sr;
                    let env = (-t * 90.0).exp() * (t * 4000.0).min(1.0);
                    let x = (t * *f * std::f32::consts::TAU).sin() * env * *amp;
                    a += x;
                    b += x;
                    *k += 1;
                    if t > 0.08 {
                        self.click = None;
                    }
                }
                let frame = &mut chunk[i * channels..(i + 1) * channels];
                frame[0] = a.clamp(-1.0, 1.0);
                if channels > 1 {
                    frame[1] = b.clamp(-1.0, 1.0);
                    for x in &mut frame[2..] {
                        *x = 0.0;
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Tutorial video sound: plays at any speed. At 1x it is read straight through; slower or faster it
// is time-stretched (WSOLA: overlapping windowed grains, each one placed where it best continues
// the last), so a slowed-down tutorial keeps its pitch.

const GRAIN: usize = 2048;
const HOP: usize = GRAIN / 2;
/// how far (output samples) a grain may move to line up with the last one
const TOL: usize = 480;

struct TrackPlayer {
    t: Arc<Track>,
    /// position in the track, in track frames (the nominal one, ahead of what is heard by `ready`)
    pos: f64,
    gen: u32,
    /// stretched sound ready to play
    ready: std::collections::VecDeque<(f32, f32)>,
    /// overlap-add accumulator, GRAIN long
    ola: Vec<(f32, f32)>,
    /// where the last grain would naturally continue (track frames); None = start afresh
    nat: Option<f64>,
    window: Vec<f32>,
}

impl TrackPlayer {
    fn new(t: Arc<Track>) -> Self {
        let pos = t.ctl.pos() * t.rate as f64;
        let gen = t.ctl.seek_gen.load(Ordering::Acquire);
        let window = (0..GRAIN).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / GRAIN as f32).cos()).collect();
        Self { t, pos, gen, ready: Default::default(), ola: vec![(0.0, 0.0); GRAIN], nat: None, window }
    }

    fn reset_stretch(&mut self) {
        self.ready.clear();
        self.ola.iter_mut().for_each(|x| *x = (0.0, 0.0));
        self.nat = None;
    }

    /// The track at a fractional frame (linear interpolation), silence outside it.
    #[inline]
    fn at(&self, f: f64) -> (f32, f32) {
        let s = &self.t.samples;
        let n = s.len() / 2;
        if f < 0.0 {
            return (0.0, 0.0);
        }
        let i = f as usize;
        if i + 1 >= n {
            return (0.0, 0.0);
        }
        let k = (f - i as f64) as f32;
        const SC: f32 = 1.0 / 32768.0;
        let (a0, b0, a1, b1) = (s[2 * i] as f32, s[2 * i + 1] as f32, s[2 * i + 2] as f32, s[2 * i + 3] as f32);
        ((a0 + (a1 - a0) * k) * SC, (b0 + (b1 - b0) * k) * SC)
    }

    #[inline]
    fn mono(&self, f: f64) -> f32 {
        let (a, b) = self.at(f);
        a + b
    }

    /// One stretched grain: HOP samples more into `ready`.
    fn grain(&mut self, step: f64, speed: f64) {
        let target = self.pos;
        let start = match self.nat {
            None => target,
            Some(nat) => {
                // find the offset where this grain's start sounds most like the natural continuation
                let mut best = (f32::MIN, 0i64);
                let mut d = -(TOL as i64);
                while d <= TOL as i64 {
                    let s0 = target + d as f64 * step;
                    let mut c = 0.0f32;
                    let mut e = 1e-9f32;
                    let mut i = 0;
                    while i < HOP {
                        let x = self.mono(s0 + i as f64 * step);
                        c += x * self.mono(nat + i as f64 * step);
                        e += x * x;
                        i += 8;
                    }
                    let score = c / e.sqrt();
                    if score > best.0 {
                        best = (score, d);
                    }
                    d += 4;
                }
                target + best.1 as f64 * step
            }
        };
        for i in 0..GRAIN {
            let (a, b) = self.at(start + i as f64 * step);
            let w = self.window[i];
            self.ola[i].0 += a * w;
            self.ola[i].1 += b * w;
        }
        self.ready.extend(self.ola[..HOP].iter().copied());
        self.ola.copy_within(HOP.., 0);
        self.ola[GRAIN - HOP..].iter_mut().for_each(|x| *x = (0.0, 0.0));
        self.nat = Some(start + HOP as f64 * step);
        self.pos += HOP as f64 * step * speed;
    }

    /// Fill l/r with the next stretch of the track. False when there is nothing to add.
    fn render(&mut self, l: &mut [f32], r: &mut [f32], out_rate: f32) -> bool {
        let t = self.t.clone();
        let ctl = &t.ctl;
        let rate = t.rate as f64;
        let g = ctl.seek_gen.load(Ordering::Acquire);
        if g != self.gen {
            self.gen = g;
            self.pos = f64::from_bits(ctl.seek_to.load(Ordering::Relaxed)) * rate;
            self.reset_stretch();
        }
        ctl.alive.store(true, Ordering::Relaxed);
        let len = (self.t.samples.len() / 2) as f64;
        if !ctl.playing.load(Ordering::Relaxed) || self.pos >= len {
            self.reset_stretch();
            return false;
        }
        let speed = ctl.speed() as f64;
        let vol = ctl.volume();
        let step = rate / out_rate as f64;
        if (speed - 1.0).abs() < 1e-3 && self.nat.is_none() {
            for i in 0..l.len() {
                let (a, b) = self.at(self.pos);
                l[i] = a * vol;
                r[i] = b * vol;
                self.pos += step;
            }
            ctl.pos.store((self.pos / rate).to_bits(), Ordering::Relaxed);
        } else {
            if (speed - 1.0).abs() < 1e-3 {
                // back to normal speed: carry on reading straight from what is being heard
                let heard = self.pos - (self.ready.len() + GRAIN - HOP) as f64 * step;
                self.reset_stretch();
                self.pos = heard.max(0.0);
                return self.render(l, r, out_rate);
            }
            for i in 0..l.len() {
                if self.ready.is_empty() {
                    self.grain(step, speed);
                }
                let (a, b) = self.ready.pop_front().unwrap_or((0.0, 0.0));
                l[i] = a * vol;
                r[i] = b * vol;
            }
            // what is heard lags the grain position by what is still queued
            let lag = (self.ready.len() + GRAIN - HOP) as f64 * step * speed;
            ctl.pos.store(((self.pos - lag).max(0.0) / rate).to_bits(), Ordering::Relaxed);
        }
        true
    }
}

// ---------------------------------------------------------------------------------------------
// Biquad filters (RBJ cookbook)

#[derive(Clone, Copy, Default)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Biquad {
    fn shelf(sr: f32, f: f32, gain_db: f32, high: bool) -> Self {
        let a = 10f32.powf(gain_db / 40.0);
        let w = 2.0 * std::f32::consts::PI * f / sr;
        let (sn, cs) = w.sin_cos();
        let alpha = sn / 2.0 * (2.0f32).sqrt(); // slope 1
        let sa = 2.0 * a.sqrt() * alpha;
        let (b0, b1, b2, a0, a1, a2) = if high {
            (
                a * ((a + 1.0) + (a - 1.0) * cs + sa),
                -2.0 * a * ((a - 1.0) + (a + 1.0) * cs),
                a * ((a + 1.0) + (a - 1.0) * cs - sa),
                (a + 1.0) - (a - 1.0) * cs + sa,
                2.0 * ((a - 1.0) - (a + 1.0) * cs),
                (a + 1.0) - (a - 1.0) * cs - sa,
            )
        } else {
            (
                a * ((a + 1.0) - (a - 1.0) * cs + sa),
                2.0 * a * ((a - 1.0) - (a + 1.0) * cs),
                a * ((a + 1.0) - (a - 1.0) * cs - sa),
                (a + 1.0) + (a - 1.0) * cs + sa,
                -2.0 * ((a - 1.0) + (a + 1.0) * cs),
                (a + 1.0) + (a - 1.0) * cs - sa,
            )
        };
        Self { b0: b0 / a0, b1: b1 / a0, b2: b2 / a0, a1: a1 / a0, a2: a2 / a0, z1: 0.0, z2: 0.0 }
    }
    fn low_shelf(sr: f32, f: f32, g: f32) -> Self {
        Self::shelf(sr, f, g, false)
    }
    fn high_shelf(sr: f32, f: f32, g: f32) -> Self {
        Self::shelf(sr, f, g, true)
    }
    fn high_pass(sr: f32, f: f32) -> Self {
        let w = 2.0 * std::f32::consts::PI * f.clamp(10.0, sr * 0.45) / sr;
        let (sn, cs) = w.sin_cos();
        let alpha = sn / (2.0 * std::f32::consts::FRAC_1_SQRT_2);
        let a0 = 1.0 + alpha;
        Self {
            b0: (1.0 + cs) / 2.0 / a0,
            b1: -(1.0 + cs) / a0,
            b2: (1.0 + cs) / 2.0 / a0,
            a1: -2.0 * cs / a0,
            a2: (1.0 - alpha) / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }
    fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }
    fn set_coefs(&mut self, o: &Biquad) {
        self.b0 = o.b0;
        self.b1 = o.b1;
        self.b2 = o.b2;
        self.a1 = o.a1;
        self.a2 = o.a2;
    }
    #[inline]
    fn run(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

// ---------------------------------------------------------------------------------------------
// Dattorro plate reverb (J. Dattorro, "Effect Design Part 1", 1997): smooth, dense and free of
// the metallic ringing that comb-filter reverbs get at high wet levels. Decay is set in seconds.

struct Line {
    buf: Vec<f32>,
    idx: usize,
}

impl Line {
    fn new(len: usize) -> Self {
        Self { buf: vec![0.0; len.max(2)], idx: 0 }
    }
    #[inline]
    fn push(&mut self, x: f32) {
        self.buf[self.idx] = x;
        self.idx += 1;
        if self.idx == self.buf.len() {
            self.idx = 0;
        }
    }
    /// Sample written `n` samples ago (n >= 1).
    #[inline]
    fn tap(&self, n: usize) -> f32 {
        let len = self.buf.len();
        self.buf[(self.idx + len - n.min(len)) % len]
    }
    #[inline]
    fn tap_frac(&self, d: f32) -> f32 {
        let i = d.floor();
        let f = d - i;
        let i = i as usize;
        self.tap(i) * (1.0 - f) + self.tap(i + 1) * f
    }
}

/// Allpass diffuser built on a delay line: w = x + g*d, y = d - g*w.
struct Ap {
    line: Line,
    len: usize,
    g: f32,
}

impl Ap {
    fn new(len: usize, g: f32) -> Self {
        Self { line: Line::new(len + 1), len, g }
    }
    #[inline]
    fn run(&mut self, x: f32) -> f32 {
        let d = self.line.tap(self.len);
        let w = x + self.g * d;
        self.line.push(w);
        d - self.g * w
    }
}

struct Reverb {
    sr: f32,
    scale: f32,
    pre: Line,
    pre_len: usize,
    hp: Biquad,
    bw: f32,
    bw_state: f32,
    input: [Ap; 4],
    // tank, left/right halves
    mod_line: [Line; 2],
    mod_len: [f32; 2],
    mod_g: f32,
    d1: [Line; 2],
    d1_len: [usize; 2],
    ap2: [Ap; 2],
    d2: [Line; 2],
    d2_len: [usize; 2],
    damp_state: [f32; 2],
    out_prev: [f32; 2],
    phase: f32,
    decay: f32,
    damp: f32,
    wet1: f32,
    wet2: f32,
    dry: f32,
}

impl Reverb {
    fn new(sr: f32) -> Self {
        let k = sr / 29761.0;
        let n = |x: f32| (x * k).round() as usize;
        let mut r = Self {
            sr,
            scale: k,
            pre: Line::new((sr * 0.25) as usize + 2),
            pre_len: 1,
            hp: Biquad::high_pass(sr, 100.0),
            bw: 0.9995,
            bw_state: 0.0,
            input: [Ap::new(n(142.0), 0.75), Ap::new(n(107.0), 0.75), Ap::new(n(379.0), 0.625), Ap::new(n(277.0), 0.625)],
            mod_line: [Line::new(n(672.0 + 40.0)), Line::new(n(908.0 + 40.0))],
            mod_len: [672.0 * k, 908.0 * k],
            mod_g: 0.7,
            d1: [Line::new(n(4453.0) + 1), Line::new(n(4217.0) + 1)],
            d1_len: [n(4453.0), n(4217.0)],
            ap2: [Ap::new(n(1800.0), 0.5), Ap::new(n(2656.0), 0.5)],
            d2: [Line::new(n(3720.0) + 1), Line::new(n(3163.0) + 1)],
            d2_len: [n(3720.0), n(3163.0)],
            damp_state: [0.0; 2],
            out_prev: [0.0; 2],
            phase: 0.0,
            decay: 0.5,
            damp: 0.3,
            wet1: 0.0,
            wet2: 0.0,
            dry: 1.0,
        };
        r.set(&ReverbCfg::default());
        r
    }

    fn set(&mut self, c: &ReverbCfg) {
        // Four decay multiplies per trip around the 0.725 s tank => T60 mapping.
        let t60 = c.decay.clamp(0.1, 30.0);
        self.decay = 10f32.powf(-3.0 * 0.7254 / (4.0 * t60)).min(0.985);
        self.pre_len = ((c.predelay_ms.clamp(0.0, 200.0) / 1000.0 * self.sr) as usize).clamp(1, self.pre.buf.len() - 1);
        let hp = Biquad::high_pass(self.sr, c.low_cut_hz.max(10.0));
        self.hp.set_coefs(&hp);
        self.damp = c.damping.clamp(0.0, 1.0) * 0.8;
        let wet = c.wet.clamp(0.0, 2.0) * 1.3;
        let w = c.width.clamp(0.0, 1.0);
        self.wet1 = wet * (w / 2.0 + 0.5);
        self.wet2 = wet * ((1.0 - w) / 2.0);
        self.dry = c.dry.clamp(0.0, 1.5);
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        let k = self.scale;
        let t = |x: f32| (x * k) as usize;
        let taps_l = [t(266.0), t(2974.0), t(1913.0), t(1996.0), t(1990.0), t(187.0), t(1066.0)];
        let taps_r = [t(353.0), t(3627.0), t(1228.0), t(2673.0), t(2111.0), t(335.0), t(121.0)];
        let dphase = 2.0 * std::f32::consts::PI * 0.8 / self.sr;
        let exc = 12.0 * k;
        for i in 0..l.len() {
            // pre-delay, low cut, bandwidth
            let x = (l[i] + r[i]) * 0.5;
            let delayed = self.pre.tap(self.pre_len);
            self.pre.push(x);
            let x = self.hp.run(delayed + 1e-18);
            self.bw_state += self.bw * (x - self.bw_state);
            let mut d = self.bw_state;
            for ap in self.input.iter_mut() {
                d = ap.run(d);
            }
            self.phase += dphase;
            if self.phase > 6.283_185 {
                self.phase -= 6.283_185;
            }
            let lfo = [self.phase.sin(), self.phase.cos()];
            let mut outs = [0.0f32; 2];
            for s in 0..2 {
                let fb = self.out_prev[1 - s] * self.decay;
                let x = d + fb;
                // modulated allpass (decay diffusion 1)
                let delay = self.mod_len[s] + exc * lfo[s];
                let md = self.mod_line[s].tap_frac(delay);
                let w = x - self.mod_g * md;
                self.mod_line[s].push(w);
                let a = md + self.mod_g * w;
                self.d1[s].push(a);
                let b = self.d1[s].tap(self.d1_len[s]);
                self.damp_state[s] = b * (1.0 - self.damp) + self.damp_state[s] * self.damp + 1e-18;
                let c = self.damp_state[s] * self.decay;
                let e = self.ap2[s].run(c);
                self.d2[s].push(e);
                outs[s] = self.d2[s].tap(self.d2_len[s]);
            }
            self.out_prev = outs;
            let (d1l, d1r) = (&self.d1[0], &self.d1[1]);
            let (a2l, a2r) = (&self.ap2[0].line, &self.ap2[1].line);
            let (d2l, d2r) = (&self.d2[0], &self.d2[1]);
            let yl = d1r.tap(taps_l[0]) + d1r.tap(taps_l[1]) - a2r.tap(taps_l[2]) + d2r.tap(taps_l[3])
                - d1l.tap(taps_l[4]) - a2l.tap(taps_l[5]) - d2l.tap(taps_l[6]);
            let yr = d1l.tap(taps_r[0]) + d1l.tap(taps_r[1]) - a2l.tap(taps_r[2]) + d2l.tap(taps_r[3])
                - d1r.tap(taps_r[4]) - a2r.tap(taps_r[5]) - d2r.tap(taps_r[6]);
            let (yl, yr) = (yl * 0.6, yr * 0.6);
            let (dl, dr) = (l[i], r[i]);
            l[i] = yl * self.wet1 + yr * self.wet2 + dl * self.dry;
            r[i] = yr * self.wet1 + yl * self.wet2 + dr * self.dry;
        }
    }
}


/// Transparent below 0.9, then bends smoothly toward 1.0 instead of clipping hard.
#[inline]
fn soft_clip(x: f32) -> f32 {
    let ax = x.abs();
    if ax <= 0.9 {
        x
    } else {
        (0.9 + 0.1 * ((ax - 0.9) / 0.1).tanh()).copysign(x)
    }
}

/// Synth settings for our piano: our own reverb, cubic interpolation, re-strike fades.
pub fn synth_settings(sample_rate: u32, cfg: &AudioCfg) -> SynthesizerSettings {
    let mut s = SynthesizerSettings::new(sample_rate as i32);
    s.maximum_polyphony = cfg.max_polyphony.clamp(8, 256);
    s.enable_reverb_and_chorus = false; // we run our own reverb
    s.cubic_interpolation = !cfg.interpolation.eq_ignore_ascii_case("linear");
    s.retrigger_fade_ms = cfg.retrigger_fade_ms.clamp(0.0, 1000.0);
    s.velocity_db = cfg.dynamics.clamp(0.25, 3.0);
    s.release_scale = cfg.release_scale.clamp(0.1, 8.0);
    s.half_pedal = cfg.half_pedal;
    s
}

/// Render MIDI events (time in seconds, already scaled for playback speed) to 48 kHz stereo,
/// through the same synth and effects as live playback. `progress` gets 0..1.
pub fn render_offline(
    font: &Arc<SoundFont>,
    cfg: &AudioCfg,
    events: &[(f64, [u8; 3])],
    seconds: f64,
    progress: &dyn Fn(f32),
) -> Result<Vec<i16>, String> {
    let sr = 48000.0f32;
    let st = synth_settings(sr as u32, cfg);
    let synth = Synthesizer::new(font, &st).map_err(|e| format!("{e:?}"))?;
    let (tx, rx) = channel();
    let rx = Mutex::new(rx);
    let _ = tx.send(AudioCmd::Synth(Box::new(synth)));
    let _ = tx.send(AudioCmd::Params(Box::new(cfg.clone())));
    let mut dsp = Dsp::new(sr);
    let blk = 32usize;
    let mut buf = vec![0f32; blk * 2];
    let total = (seconds.max(0.0) * sr as f64) as usize;
    let mut out: Vec<i16> = Vec::with_capacity(total * 2 + blk * 2);
    let (mut k, mut t) = (0usize, 0usize);
    while t < total {
        while k < events.len() && events[k].0 * sr as f64 <= t as f64 {
            let _ = tx.send(AudioCmd::Midi(events[k].1));
            k += 1;
        }
        dsp.callback(&rx, &mut buf, 2);
        out.extend(buf.iter().map(|x| (x.clamp(-1.0, 1.0) * 32767.0) as i16));
        t += blk;
        if t % (sr as usize * 2) < blk {
            progress(t as f32 / total.max(1) as f32);
        }
    }
    Ok(out)
}

/// Bring a recording up to about the loudness other videos have (one gain for all of it, so the
/// louds and softs stay as played), rounding off the few peaks that would clip.
pub fn level(pcm: &mut [i16]) {
    // loudness of the parts that aren't near silence
    let blocks: Vec<f64> = pcm.chunks(48000 * 2 * 2 / 5).map(|c| c.iter().map(|&x| (x as f64 / 32768.0).powi(2)).sum::<f64>() / c.len().max(1) as f64).collect();
    let top = blocks.iter().copied().fold(0.0, f64::max);
    if top <= 1e-9 {
        return;
    }
    let loud: Vec<f64> = blocks.iter().copied().filter(|b| *b > top * 0.01).collect();
    let rms = (loud.iter().sum::<f64>() / loud.len() as f64).sqrt();
    let peak = pcm.iter().map(|x| (*x as f64 / 32768.0).abs()).fold(0.0, f64::max);
    let gain = (0.158 / rms).min(1.35 / peak.max(1e-6)); // -16 dB, at most 2.6 dB into the knee
    for x in pcm.iter_mut() {
        let v = *x as f64 / 32768.0 * gain;
        let a = v.abs();
        let v = if a > 0.7 { v.signum() * (0.7 + 0.22 * ((a - 0.7) / 0.22).tanh()) } else { v };
        *x = (v * 32767.0) as i16;
    }
}

/// 48 kHz 16-bit stereo WAV.
pub fn write_wav(path: &std::path::Path, out: &[i16]) -> std::io::Result<()> {
    let mut f = Vec::with_capacity(44 + out.len() * 2);
    let data = (out.len() * 2) as u32;
    f.extend_from_slice(b"RIFF");
    f.extend_from_slice(&(36 + data).to_le_bytes());
    f.extend_from_slice(b"WAVEfmt ");
    f.extend_from_slice(&16u32.to_le_bytes());
    f.extend_from_slice(&1u16.to_le_bytes());
    f.extend_from_slice(&2u16.to_le_bytes());
    f.extend_from_slice(&48000u32.to_le_bytes());
    f.extend_from_slice(&(48000u32 * 4).to_le_bytes());
    f.extend_from_slice(&4u16.to_le_bytes());
    f.extend_from_slice(&16u16.to_le_bytes());
    f.extend_from_slice(b"data");
    f.extend_from_slice(&data.to_le_bytes());
    for s in out {
        f.extend_from_slice(&s.to_le_bytes());
    }
    std::fs::write(path, f)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How a held chord note and a bass note fade with the pedal at different depths.
    /// Needs a SoundFont: PV_SF2=path cargo test half_pedal_sound
    #[test]
    fn half_pedal_sound() {
        let Ok(path) = std::env::var("PV_SF2") else { return };
        let font = Arc::new(SoundFont::new(&mut std::fs::File::open(path).unwrap()).unwrap());
        // level (dB) a second after the pedal moves to `v`, with the key already let go
        let level = |half: bool, key: u8, v: u8| {
            let mut cfg = AudioCfg { half_pedal: half, limiter: false, ..Default::default() };
            cfg.reverb.enabled = false;
            let ev = [(0.0, [0xB0, 64, 127]), (0.1, [0x90, key, 90]), (0.5, [0x80, key, 0]), (1.0, [0xB0, 64, v])];
            let out = super::render_offline(&font, &cfg, &ev, 2.2, &|_| {}).unwrap();
            let s = &out[(1.9 * 48000.0) as usize * 2..(2.1 * 48000.0) as usize * 2];
            10.0 * (s.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / s.len() as f64 + 1e-3).log10()
        };
        for key in [36u8, 64] {
            let l: Vec<f64> = [0u8, 45, 64, 80, 127].iter().map(|&v| level(true, key, v) - level(true, key, 127)).collect();
            println!("key {key}: up {:.0}, 45 {:.0}, 64 {:.0}, 80 {:.0} dB", l[0], l[1], l[2], l[3]);
            assert!(l.windows(2).all(|w| w[0] < w[1]), "deeper rings longer: {l:?}");
            // off: a switch at 64, as before
            assert_eq!(level(false, key, 64), level(false, key, 127));
            assert_eq!(level(false, key, 63), level(false, key, 0));
        }
        let drop = |key| level(true, key, 127) - level(true, key, 64);
        assert!(drop(64) > drop(36) + 10.0, "the bass outlasts the chord");
    }

    /// Measures how loud the reverb tail is after a phrase ends, relative to the phrase.
    /// Measures the reverb tail after a phrase ends (diagnostic). Defaults were fitted with render_notes.
    #[test]
    fn reverb_tail_level() {
        let Ok(path) = std::env::var("PV_SF2") else { return };
        let sr = 48000.0;
        let font = Arc::new(SoundFont::new(&mut std::fs::File::open(path).unwrap()).unwrap());
        for (label, wet) in [("dry", 0.0f32), ("default", ReverbCfg::default().wet)] {
            let mut st = SynthesizerSettings::new(sr as i32);
            st.enable_reverb_and_chorus = false;
            let synth = Synthesizer::new(&font, &st).unwrap();
            let (tx, rx) = channel();
            let rx = Mutex::new(rx);
            tx.send(AudioCmd::Synth(Box::new(synth))).unwrap();
            let mut cfg = AudioCfg::default();
            cfg.reverb.wet = wet;
            cfg.limiter = false;
            tx.send(AudioCmd::Params(Box::new(cfg))).unwrap();
            let mut dsp = Dsp::new(sr);
            let mut buf = vec![0f32; 256 * 2];
            let mut out = Vec::new();
            let notes = [60u8, 64, 67, 72, 67, 64, 62, 65, 69, 74, 69, 65];
            let bl = 256.0 / sr;
            for b in 0..(5.0 / bl) as usize {
                let t = b as f32 * bl;
                let step = (t / 0.17) as usize;
                if t < 2.0 && (t % 0.17) < bl {
                    let p = notes[step % notes.len()];
                    tx.send(AudioCmd::Midi([0x90, p, 90])).unwrap();
                    tx.send(AudioCmd::Midi([0x80, notes[(step + notes.len() - 1) % notes.len()], 0])).unwrap();
                }
                if (t - 2.0).abs() < bl / 2.0 {
                    for p in notes {
                        tx.send(AudioCmd::Midi([0x80, p, 0])).unwrap();
                    }
                }
                dsp.callback(&rx, &mut buf, 2);
                out.extend_from_slice(&buf);
            }
            let rms = |a: f32, b: f32| {
                let s = &out[(a * sr) as usize * 2..(b * sr) as usize * 2];
                10.0 * (s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32).log10()
            };
            let play = rms(0.5, 2.0);
            crate::log!(
                "{label}: tail 0.3-0.8 s after release {:+.1} dB, 1.0-1.5 s {:+.1} dB (vs playing)",
                rms(2.3, 2.8) - play,
                rms(3.0, 3.5) - play
            );
        }
    }

    /// Offline render through the real callback path. Set PV_SF2 to an .sf2 to run.
    #[test]
    fn render_offline() {
        let Ok(path) = std::env::var("PV_SF2") else { return };
        let sr = 48000.0;
        let font = Arc::new(SoundFont::new(&mut std::fs::File::open(path).unwrap()).unwrap());
        let mut st = SynthesizerSettings::new(sr as i32);
        st.enable_reverb_and_chorus = false;
        st.maximum_polyphony = 128;
        let synth = Synthesizer::new(&font, &st).unwrap();
        let (tx, rx) = channel();
        let rx = Mutex::new(rx);
        tx.send(AudioCmd::Synth(Box::new(synth))).unwrap();
        let _ = ReverbCfg::default();
        tx.send(AudioCmd::Params(Box::new(AudioCfg::default()))).unwrap();
        let mut dsp = Dsp::new(sr);
        let mut buf = vec![0f32; 128 * 2];
        let mut out = Vec::new();
        let t0 = std::time::Instant::now();
        let blocks = (sr as usize * 6) / 128;
        for b in 0..blocks {
            if b == 10 {
                for p in [48u8, 60, 64, 67, 72, 76] {
                    tx.send(AudioCmd::Midi([0x90, p, 100])).unwrap();
                }
            }
            if b == 400 {
                for p in [48u8, 60, 64, 67, 72, 76] {
                    tx.send(AudioCmd::Midi([0x80, p, 0])).unwrap();
                }
            }
            dsp.callback(&rx, &mut buf, 2);
            out.extend_from_slice(&buf);
        }
        let el = t0.elapsed().as_secs_f64();
        let peak = out.iter().fold(0f32, |a, &x| a.max(x.abs()));
        let rms = |a: usize, b: usize| (out[a * 2..b * 2].iter().map(|x| x * x).sum::<f32>() / ((b - a) * 2) as f32).sqrt();
        let n1 = 400 * 128;
        let tail = rms(n1 + 24000, n1 + 48000); // 0.5..1.0 s after release
        let late = rms(out.len() / 2 - 12000, out.len() / 2);
        crate::log!(
            "rendered 6 s in {:.3} s ({:.0}x realtime), peak {peak:.3}, held rms {:.4}, tail rms {tail:.5}, end rms {late:.6}",
            el,
            6.0 / el,
            rms(2000, n1)
        );
        assert!(out.iter().all(|x| x.is_finite()));
        assert!(peak > 0.01 && peak <= 1.0);
        assert!(tail > late);
    }

    /// Offline render of a note list through the full engine, for A/B tuning against recordings.
    /// PV_SF2=font PV_NOTES=file("on off key vel" per line) PV_OUT=out.wav [PV_CFG=audio.toml]
    #[test]
    #[ignore]
    fn render_notes() {
        let (Ok(path), Ok(notes), Ok(outp)) = (std::env::var("PV_SF2"), std::env::var("PV_NOTES"), std::env::var("PV_OUT")) else { return };
        let sr = 48000.0f32;
        let cfg: AudioCfg = match std::env::var("PV_CFG") {
            Ok(c) => toml::from_str(&std::fs::read_to_string(c).unwrap()).unwrap(),
            Err(_) => AudioCfg::default(),
        };
        let font = Arc::new(SoundFont::new(&mut std::fs::File::open(path).unwrap()).unwrap());
        let st = synth_settings(sr as u32, &cfg);
        let synth = Synthesizer::new(&font, &st).unwrap();
        let (tx, rx) = channel();
        let rx = Mutex::new(rx);
        tx.send(AudioCmd::Synth(Box::new(synth))).unwrap();
        tx.send(AudioCmd::Params(Box::new(cfg))).unwrap();
        if let Ok(p) = std::env::var("PV_PROG") {
            tx.send(AudioCmd::Midi([0xC0, p.parse().unwrap(), 0])).unwrap();
        }
        let mut ev: Vec<(f32, [u8; 3])> = Vec::new();
        for line in std::fs::read_to_string(notes).unwrap().lines() {
            let v: Vec<f32> = line.split_whitespace().filter_map(|x| x.parse().ok()).collect();
            if v.len() < 4 { continue; }
            ev.push((v[0], [0x90, v[2] as u8, v[3] as u8]));
            ev.push((v[1], [0x80, v[2] as u8, 0]));
        }
        ev.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        let end = ev.last().map(|e| e.0).unwrap_or(0.0) + 4.0;
        let mut dsp = Dsp::new(sr);
        let blk = 32usize;
        let mut buf = vec![0f32; blk * 2];
        let mut out: Vec<i16> = Vec::new();
        let mut k = 0;
        let mut t = 0usize;
        while (t as f32) < end * sr {
            while k < ev.len() && ev[k].0 * sr <= t as f32 {
                tx.send(AudioCmd::Midi(ev[k].1)).unwrap();
                k += 1;
            }
            dsp.callback(&rx, &mut buf, 2);
            out.extend(buf.iter().map(|x| (x * 32767.0) as i16));
            t += blk;
        }
        let mut f = Vec::new();
        let data = (out.len() * 2) as u32;
        f.extend_from_slice(b"RIFF");
        f.extend_from_slice(&(36 + data).to_le_bytes());
        f.extend_from_slice(b"WAVEfmt ");
        for v in [16u32] { f.extend_from_slice(&v.to_le_bytes()); }
        f.extend_from_slice(&1u16.to_le_bytes());
        f.extend_from_slice(&2u16.to_le_bytes());
        f.extend_from_slice(&48000u32.to_le_bytes());
        f.extend_from_slice(&(48000u32 * 4).to_le_bytes());
        f.extend_from_slice(&4u16.to_le_bytes());
        f.extend_from_slice(&16u16.to_le_bytes());
        f.extend_from_slice(b"data");
        f.extend_from_slice(&data.to_le_bytes());
        for s in out { f.extend_from_slice(&s.to_le_bytes()); }
        std::fs::write(outp, f).unwrap();
    }

    /// Renders a .mid file through the real engine and reports limiter activity.
    /// PV_SF2=font PV_MID=file.mid PV_OUT=out.wav [PV_CFG=audio.toml] cargo test --release render_midi -- --ignored --nocapture
    #[test]
    #[ignore]
    fn render_midi() {
        let (Ok(path), Ok(mid), Ok(outp)) = (std::env::var("PV_SF2"), std::env::var("PV_MID"), std::env::var("PV_OUT")) else { return };
        let sr = 48000.0f32;
        let cfg: AudioCfg = match std::env::var("PV_CFG") {
            Ok(c) => toml::from_str(&std::fs::read_to_string(c).unwrap()).unwrap(),
            Err(_) => AudioCfg::default(),
        };
        let song = crate::song::Song::load(std::path::Path::new(&mid)).unwrap();
        let font = Arc::new(SoundFont::new(&mut std::fs::File::open(path).unwrap()).unwrap());
        let st = synth_settings(sr as u32, &cfg);
        let synth = Synthesizer::new(&font, &st).unwrap();
        let (tx, rx) = channel();
        let rx = Mutex::new(rx);
        tx.send(AudioCmd::Synth(Box::new(synth))).unwrap();
        tx.send(AudioCmd::Params(Box::new(cfg))).unwrap();
        let end = song.duration as f32 + 4.0;
        let mut dsp = Dsp::new(sr);
        let blk = 32usize;
        let mut buf = vec![0f32; blk * 2];
        let mut out: Vec<i16> = Vec::new();
        let (mut k, mut t) = (0usize, 0usize);
        let (mut limited, mut min_gain, mut total) = (0usize, 1.0f32, 0usize);
        while (t as f32) < end * sr {
            while k < song.events.len() && song.events[k].t as f32 * sr <= t as f32 {
                tx.send(AudioCmd::Midi(song.events[k].bytes)).unwrap();
                k += 1;
            }
            dsp.callback(&rx, &mut buf, 2);
            if dsp.lim_gain < 0.89 {
                limited += 1;
            }
            min_gain = min_gain.min(dsp.lim_gain);
            total += 1;
            out.extend(buf.iter().map(|x| (x * 32767.0) as i16));
            t += blk;
        }
        eprintln!(
            "limiter >1 dB reduction {:.1}% of the time, deepest {:.1} dB",
            limited as f32 * 100.0 / total as f32,
            20.0 * min_gain.log10()
        );
        write_wav(&outp, &out);
    }

    fn write_wav(outp: &str, out: &[i16]) {
        let mut f = Vec::new();
        let data = (out.len() * 2) as u32;
        f.extend_from_slice(b"RIFF");
        f.extend_from_slice(&(36 + data).to_le_bytes());
        f.extend_from_slice(b"WAVEfmt ");
        f.extend_from_slice(&16u32.to_le_bytes());
        f.extend_from_slice(&1u16.to_le_bytes());
        f.extend_from_slice(&2u16.to_le_bytes());
        f.extend_from_slice(&48000u32.to_le_bytes());
        f.extend_from_slice(&(48000u32 * 4).to_le_bytes());
        f.extend_from_slice(&4u16.to_le_bytes());
        f.extend_from_slice(&16u16.to_le_bytes());
        f.extend_from_slice(b"data");
        f.extend_from_slice(&data.to_le_bytes());
        for s in out {
            f.extend_from_slice(&s.to_le_bytes());
        }
        std::fs::write(outp, f).unwrap();
    }

    /// Throws every kind of channel message a General MIDI file can contain at the real engine.
    /// PV_SF2=font cargo test --release fuzz_messages -- --ignored --nocapture
    #[test]
    #[ignore]
    fn fuzz_messages() {
        let Ok(path) = std::env::var("PV_SF2") else { return };
        let sr = 48000.0;
        let font = Arc::new(SoundFont::new(&mut std::fs::File::open(path).unwrap()).unwrap());
        let st = SynthesizerSettings::new(sr as i32);
        let synth = Synthesizer::new(&font, &st).unwrap();
        let (tx, rx) = channel();
        let rx = Mutex::new(rx);
        tx.send(AudioCmd::Synth(Box::new(synth))).unwrap();
        let mut dsp = Dsp::new(sr);
        let mut buf = vec![0f32; 128 * 2];
        let mut rng = 12345u64;
        let mut r = || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };
        let mut peak = 0f32;
        for blk in 0..20000 {
            for _ in 0..(r() % 6) {
                let ch = (r() % 16) as u8;
                let kind = [0x80u8, 0x90, 0x90, 0x90, 0xA0, 0xB0, 0xB0, 0xC0, 0xD0, 0xE0][(r() % 10) as usize];
                let d1 = (r() % 128) as u8;
                let d2 = (r() % 128) as u8;
                tx.send(AudioCmd::Midi([kind | ch, d1, d2])).unwrap();
            }
            dsp.callback(&rx, &mut buf, 2);
            for x in &buf {
                assert!(x.is_finite(), "non-finite sample at block {blk}");
                peak = peak.max(x.abs());
            }
        }
        crate::log!("fuzz ok, peak {peak}");
    }
}

#[cfg(test)]
mod track_tests {
    use super::*;

    /// 440 Hz for `secs` seconds, stereo, at 48 kHz.
    fn tone(secs: f64) -> Arc<Track> {
        let n = (48000.0 * secs) as usize;
        let mut s = Vec::with_capacity(n * 2);
        for i in 0..n {
            let v = ((i as f64 / 48000.0 * 440.0 * std::f64::consts::TAU).sin() * 12000.0) as i16;
            s.push(v);
            s.push(v);
        }
        let t = Arc::new(Track::new(s, 48000));
        t.ctl.playing.store(true, Ordering::Relaxed);
        t
    }

    fn play(t: &Arc<Track>, secs: f64) -> Vec<f32> {
        let mut p = TrackPlayer::new(t.clone());
        let mut out = Vec::new();
        let (mut l, mut r) = (vec![0.0; 512], vec![0.0; 512]);
        while (out.len() as f64) < secs * 48000.0 {
            p.render(&mut l, &mut r, 48000.0);
            out.extend_from_slice(&l);
        }
        out
    }

    fn crossings(x: &[f32]) -> usize {
        x.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count()
    }

    #[test]
    fn plays_straight_at_normal_speed() {
        let t = tone(3.0);
        let out = play(&t, 1.0);
        assert!((t.ctl.pos() - 1.0).abs() < 0.02, "{}", t.ctl.pos());
        assert!((crossings(&out[..48000]) as i32 - 440).abs() <= 2);
    }

    #[test]
    fn slowed_down_keeps_its_pitch() {
        let t = tone(3.0);
        t.ctl.set_speed(0.5);
        let out = play(&t, 2.0);
        // two seconds played cover one second of the video
        assert!((t.ctl.pos() - 1.0).abs() < 0.08, "{}", t.ctl.pos());
        // and the tone is still 440 Hz (skip the start while the first grains fill in)
        let c = crossings(&out[9600..9600 + 48000]);
        assert!((c as i32 - 440).abs() <= 6, "{c}");
        let rms = (out[9600..57600].iter().map(|x| x * x).sum::<f32>() / 48000.0).sqrt();
        assert!(rms > 0.2, "{rms}"); // no big dips where grains overlap
    }

    #[test]
    fn jumps() {
        let t = tone(5.0);
        t.ctl.seek(3.0);
        let _ = play(&t, 0.5);
        assert!((t.ctl.pos() - 3.5).abs() < 0.02, "{}", t.ctl.pos());
    }
}

#[cfg(test)]
mod stretch_sample {
    /// PV_STRETCH_IN=raw.s16 PV_STRETCH_OUT=out.wav PV_STRETCH_SPEED=0.6 cargo test write_stretched -- --ignored
    #[test]
    #[ignore]
    fn write_stretched() {
        use super::*;
        let (Ok(i), Ok(o)) = (std::env::var("PV_STRETCH_IN"), std::env::var("PV_STRETCH_OUT")) else { return };
        let speed: f32 = std::env::var("PV_STRETCH_SPEED").ok().and_then(|v| v.parse().ok()).unwrap_or(0.6);
        let raw = std::fs::read(i).unwrap();
        let s: Vec<i16> = raw.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
        let secs = s.len() as f64 / 2.0 / 48000.0;
        let t = Arc::new(Track::new(s, 48000));
        t.ctl.playing.store(true, Ordering::Relaxed);
        t.ctl.set_speed(speed);
        let mut p = TrackPlayer::new(t.clone());
        let (mut l, mut r) = (vec![0.0; 512], vec![0.0; 512]);
        let mut out = Vec::new();
        while (out.len() as f64) < secs / speed as f64 * 48000.0 * 2.0 {
            p.render(&mut l, &mut r, 48000.0);
            for k in 0..512 {
                out.push((l[k] * 32767.0) as i16);
                out.push((r[k] * 32767.0) as i16);
            }
        }
        write_wav(std::path::Path::new(&o), &out).unwrap();
    }
}
