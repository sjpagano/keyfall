//! Built-in SoundFont (SF2) piano with reverb.
//!
//! The synth lives entirely inside the audio callback. MIDI arrives straight from the MIDI input
//! thread through a channel, so the render loop is never in the audio path. With a 128-frame
//! buffer at 48 kHz each callback is ~2.7 ms; total output latency is then set by Windows' audio
//! engine (WASAPI shared mode, typically ~10 ms).

use crate::settings::{AudioCfg, ReverbCfg};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use rustysynth::{SoundFont, Synthesizer, SynthesizerSettings};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

pub enum AudioCmd {
    Midi([u8; 3]),
    Synth(Box<Synthesizer>),
    Params { volume: f32, reverb: ReverbCfg },
}

#[derive(Clone)]
pub struct AudioTx(Sender<AudioCmd>);
impl AudioTx {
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
            status: "audio off".into(),
        }
    }

    pub fn sender(&self) -> AudioTx {
        AudioTx(self.tx.clone())
    }

    /// Apply (possibly changed) settings. Cheap to call on every settings reload.
    pub fn apply(&mut self, cfg: &AudioCfg) {
        let prev = self.cfg.clone();
        let need_stream = match &prev {
            None => true,
            Some(p) => p.enabled != cfg.enabled || p.device != cfg.device || p.buffer_frames != cfg.buffer_frames,
        };
        let poly_changed = prev.as_ref().map(|p| p.max_polyphony != cfg.max_polyphony).unwrap_or(false);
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
                    eprintln!("Audio: {e}");
                    self.status = format!("audio error: {e}");
                    return;
                }
            }
        }
        if cfg.soundfont != self.font_path {
            self.font_path = cfg.soundfont.clone();
            self.font = None;
            let path = cfg.soundfont.clone();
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
                    eprintln!("Audio: soundfont loaded in {:.1}s", t0.elapsed().as_secs_f32());
                }
                let _ = tx.send(res);
            });
        } else if need_stream || poly_changed {
            self.send_synth();
        }
        let _ = self.tx.send(AudioCmd::Params { volume: cfg.volume, reverb: cfg.reverb.clone() });
    }

    /// Call once per frame; picks up a finished soundfont load.
    pub fn poll(&mut self) {
        if let Some(rx) = &self.loading {
            if let Ok(res) = rx.try_recv() {
                self.loading = None;
                match res {
                    Ok(f) => {
                        self.font = Some(f);
                        self.send_synth();
                    }
                    Err(e) => {
                        eprintln!("Audio: {e}");
                        self.status = "no soundfont (see console)".into();
                    }
                }
            }
        }
    }

    fn send_synth(&mut self) {
        let (Some(font), Some(cfg)) = (&self.font, &self.cfg) else { return };
        let mut s = SynthesizerSettings::new(self.sample_rate as i32);
        s.maximum_polyphony = cfg.max_polyphony.clamp(8, 256);
        s.enable_reverb_and_chorus = false; // we run our own reverb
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
        let err_fn = |e: cpal::Error| eprintln!("Audio stream: {e}");
        let build = |config: cpal::StreamConfig, mut dsp: Dsp| {
            let rx = rx.clone();
            device.build_output_stream::<f32, _, _>(
                config,
                move |data: &mut [f32], _| dsp.callback(&rx, data, channels),
                err_fn,
                None,
            )
        };
        let stream = match build(config.clone(), dsp) {
            Ok(s) => s,
            Err(e) if cfg.buffer_frames > 0 => {
                eprintln!("Audio: {}-frame buffer refused ({e}); using device default", cfg.buffer_frames);
                config.buffer_size = cpal::BufferSize::Default;
                dsp = Dsp::new(sample_rate as f32);
                build(config, dsp).map_err(|e| e.to_string())?
            }
            Err(e) => return Err(e.to_string()),
        };
        stream.play().map_err(|e| e.to_string())?;
        let name = device.description().map(|d| d.name().to_string()).unwrap_or_default();
        eprintln!("Audio output: {name}, {sample_rate} Hz, {channels} ch, buffer {:?}", cfg.buffer_frames);
        self.stream = Some(stream);
        Ok(())
    }
}

const MAX_BLOCK: usize = 2048;

struct Dsp {
    synth: Option<Box<Synthesizer>>,
    reverb: Reverb,
    volume: f32,
    rcfg: ReverbCfg,
    l: Vec<f32>,
    r: Vec<f32>,
}

impl Dsp {
    fn new(sr: f32) -> Self {
        Self {
            synth: None,
            reverb: Reverb::new(sr),
            volume: 0.8,
            rcfg: ReverbCfg::default(),
            l: vec![0.0; MAX_BLOCK],
            r: vec![0.0; MAX_BLOCK],
        }
    }

    fn callback(&mut self, rx: &Mutex<Receiver<AudioCmd>>, data: &mut [f32], channels: usize) {
        if let Ok(rx) = rx.try_lock() {
            while let Ok(cmd) = rx.try_recv() {
                match cmd {
                    AudioCmd::Midi(b) => {
                        if let Some(s) = self.synth.as_mut() {
                            let st = b[0];
                            if st >= 0x80 && st < 0xF0 {
                                s.process_midi_message((st & 0x0F) as i32, (st & 0xF0) as i32, b[1] as i32, b[2] as i32);
                            }
                        }
                    }
                    AudioCmd::Synth(s) => self.synth = Some(s),
                    AudioCmd::Params { volume, reverb } => {
                        self.volume = volume;
                        self.reverb.set(&reverb);
                        self.rcfg = reverb;
                    }
                }
            }
        }
        if channels == 0 {
            return;
        }
        for chunk in data.chunks_mut(MAX_BLOCK * channels) {
            let n = chunk.len() / channels;
            let (l, r) = (&mut self.l[..n], &mut self.r[..n]);
            match self.synth.as_mut() {
                Some(s) => s.render(l, r),
                None => {
                    l.fill(0.0);
                    r.fill(0.0);
                }
            }
            if self.rcfg.enabled {
                self.reverb.process(l, r);
            }
            let v = self.volume;
            for i in 0..n {
                let (a, b) = (soft_clip(l[i] * v), soft_clip(r[i] * v));
                let frame = &mut chunk[i * channels..(i + 1) * channels];
                frame[0] = a;
                if channels > 1 {
                    frame[1] = b;
                    for x in &mut frame[2..] {
                        *x = 0.0;
                    }
                }
            }
        }
    }
}

#[inline]
fn soft_clip(x: f32) -> f32 {
    if x.abs() < 0.9 { x } else { x.signum() * (0.9 + 0.1 * ((x.abs() - 0.9) * 10.0).tanh()) }
}

// ---------------------------------------------------------------------------------------------
// Freeverb-style stereo reverb with decay specified in seconds.

const COMBS: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
const ALLPASSES: [usize; 4] = [556, 441, 341, 225];
const SPREAD: usize = 23;

struct Comb {
    buf: Vec<f32>,
    idx: usize,
    store: f32,
    fb: f32,
}
struct Allpass {
    buf: Vec<f32>,
    idx: usize,
}

struct Reverb {
    sr: f32,
    combs: [Vec<Comb>; 2],
    aps: [Vec<Allpass>; 2],
    damp: f32,
    wet1: f32,
    wet2: f32,
    dry: f32,
}

impl Reverb {
    fn new(sr: f32) -> Self {
        let scale = sr / 44100.0;
        let mk = |extra: usize| {
            let c = COMBS
                .iter()
                .map(|&n| Comb { buf: vec![0.0; ((n + extra) as f32 * scale) as usize + 1], idx: 0, store: 0.0, fb: 0.8 })
                .collect();
            let a = ALLPASSES
                .iter()
                .map(|&n| Allpass { buf: vec![0.0; ((n + extra) as f32 * scale) as usize + 1], idx: 0 })
                .collect();
            (c, a)
        };
        let (cl, al) = mk(0);
        let (cr, ar) = mk(SPREAD);
        let mut r = Self { sr, combs: [cl, cr], aps: [al, ar], damp: 0.3, wet1: 0.0, wet2: 0.0, dry: 1.0 };
        r.set(&ReverbCfg::default());
        r
    }

    fn set(&mut self, c: &ReverbCfg) {
        let t60 = c.decay.max(0.1);
        for side in &mut self.combs {
            for comb in side.iter_mut() {
                let d = comb.buf.len() as f32;
                comb.fb = 10f32.powf(-3.0 * d / (t60 * self.sr)).min(0.98);
            }
        }
        self.damp = c.damping.clamp(0.0, 0.95);
        let wet = c.wet.clamp(0.0, 1.5);
        let w = c.width.clamp(0.0, 1.0);
        self.wet1 = wet * (w / 2.0 + 0.5);
        self.wet2 = wet * ((1.0 - w) / 2.0);
        self.dry = c.dry.clamp(0.0, 1.5);
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        let damp = self.damp;
        for i in 0..l.len() {
            let input = (l[i] + r[i]) * 0.015;
            let mut out = [0.0f32; 2];
            for s in 0..2 {
                let mut acc = 0.0;
                for c in self.combs[s].iter_mut() {
                    let y = c.buf[c.idx];
                    c.store = y * (1.0 - damp) + c.store * damp;
                    c.buf[c.idx] = input + c.store * c.fb;
                    c.idx += 1;
                    if c.idx >= c.buf.len() {
                        c.idx = 0;
                    }
                    acc += y;
                }
                for a in self.aps[s].iter_mut() {
                    let b = a.buf[a.idx];
                    let o = -acc + b;
                    a.buf[a.idx] = acc + b * 0.5;
                    a.idx += 1;
                    if a.idx >= a.buf.len() {
                        a.idx = 0;
                    }
                    acc = o;
                }
                out[s] = acc;
            }
            let (dl, dr) = (l[i], r[i]);
            l[i] = out[0] * self.wet1 + out[1] * self.wet2 + dl * self.dry;
            r[i] = out[1] * self.wet1 + out[0] * self.wet2 + dr * self.dry;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        tx.send(AudioCmd::Params { volume: 0.8, reverb: ReverbCfg::default() }).unwrap();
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
        eprintln!(
            "rendered 6 s in {:.3} s ({:.0}x realtime), peak {peak:.3}, held rms {:.4}, tail rms {tail:.5}, end rms {late:.6}",
            el,
            6.0 / el,
            rms(2000, n1)
        );
        assert!(out.iter().all(|x| x.is_finite()));
        assert!(peak > 0.01 && peak <= 1.0);
        assert!(tail > late);
    }
}
