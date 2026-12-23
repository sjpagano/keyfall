//! Visual state (held keys, note bars, particles, ripples) and per-frame draw-list building.

use crate::gfx::fluid::Splat;
use crate::learn::{Grade, Learn};
use crate::gfx::{Blend, DrawList, Quad, K_BEAM, K_BG, K_BLACK, K_RECT, K_RING, K_SHADOW, K_SKY, K_SOFT, K_STAR, K_STREAK, K_WHITE, K_CONFETTI, K_GLYPH, K_HAND, K_HAND_SHADOW, K_INK};
use crate::settings::Settings;
use crate::song::Player;

// ---------------------------------------------------------------------------------------------
// Colors

pub fn hex(s: &str) -> [f32; 3] {
    let h = s.trim().trim_start_matches('#');
    let v = u32::from_str_radix(h, 16).unwrap_or(0xffffff);
    let (r, g, b) = if h.len() == 3 {
        (((v >> 8) & 0xF) * 17, ((v >> 4) & 0xF) * 17, (v & 0xF) * 17)
    } else {
        ((v >> 16) & 0xFF, (v >> 8) & 0xFF, v & 0xFF)
    };
    [srgb(r as f32 / 255.0), srgb(g as f32 / 255.0), srgb(b as f32 / 255.0)]
}

fn srgb(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn hsv(h: f32, s: f32, v: f32) -> [f32; 3] {
    let h = h.rem_euclid(1.0) * 6.0;
    let i = h.floor();
    let f = h - i;
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - s * f), v * (1.0 - s * (1.0 - f)));
    let (r, g, b) = match i as i32 {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    [srgb(r), srgb(g), srgb(b)]
}

pub(crate) fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

fn scale3(a: [f32; 3], k: f32) -> [f32; 3] {
    [a[0] * k, a[1] * k, a[2] * k]
}

/// Smoothly blends the palette stops; t in 0..1.
pub fn palette_color(stops: &[String], t: f32) -> [f32; 3] {
    match stops.len() {
        0 => [1.0, 1.0, 1.0],
        1 => hex(&stops[0]),
        n => {
            let x = t.clamp(0.0, 1.0) * (n - 1) as f32;
            let i = (x.floor() as usize).min(n - 2);
            let f = x - i as f32;
            let f = f * f * (3.0 - 2.0 * f);
            lerp3(hex(&stops[i]), hex(&stops[i + 1]), f)
        }
    }
}

pub fn note_color(s: &Settings, pitch: u8, vel: u8, ch: u8) -> [f32; 3] {
    let c = &s.colors;
    // a friend in a Play together room: their own color
    let remote = crate::net::player_color(ch);
    let base = if let Some([r, g, b]) = remote {
        [srgb(r as f32 / 255.0), srgb(g as f32 / 255.0), srgb(b as f32 / 255.0)]
    } else {
        match c.scheme.to_lowercase().as_str() {
        "single" => hex(&c.single),
        // the shader shades by height on screen; this is the color where notes land
        "screen" => hex(&c.screen_bottom),
        "velocity" => lerp3(hex(&c.velocity_low), hex(&c.velocity_high), (vel as f32 / 127.0).powf(1.3)),
        "rainbow" => {
            let (a, b) = (s.layout.first_key as f32, s.layout.last_key.max(s.layout.first_key + 1) as f32);
            hsv(c.hue_offset + (pitch as f32 - a) / (b - a) * 0.85, c.saturation, 1.0)
        }
        "palette" => {
            let (a, b) = (s.layout.first_key as f32, s.layout.last_key.max(s.layout.first_key + 1) as f32);
            palette_color(&c.palette, (pitch as f32 - a) / (b - a))
        }
        "chromatic" => hsv(c.hue_offset + (pitch % 12) as f32 / 12.0, c.saturation, 1.0),
        "fifths" => hsv(c.hue_offset + ((pitch % 12) as u32 * 7 % 12) as f32 / 12.0, c.saturation, 1.0),
        "channel" => {
            if c.channel_palette.is_empty() {
                hex(&c.single)
            } else {
                hex(&c.channel_palette[ch as usize % c.channel_palette.len()])
            }
        }
        _ => {
            if pitch < c.split_note {
                hex(&c.left_hand)
            } else {
                hex(&c.right_hand)
            }
        }
    }
    };
    let vb = 1.0 - c.velocity_brightness.clamp(0.0, 1.0) * (1.0 - vel as f32 / 127.0);
    let bk = if is_black(pitch) { c.black_key_shade } else { 1.0 };
    scale3(base, vb * bk)
}

pub fn is_black(p: u8) -> bool {
    matches!(p % 12, 1 | 3 | 6 | 8 | 10)
}

// ---------------------------------------------------------------------------------------------
// Layout

pub struct Layout {
    pub w: f32,
    pub h: f32,
    pub kb_h: f32,
    /// y of the keyboard edge that touches the note area
    pub edge: f32,
    pub bottom: bool,
    /// length of the note travel area in px
    pub area: f32,
    /// width of a white key
    pub ww: f32,
    pub key_x: [f32; 128],
    pub key_w: [f32; 128],
}

impl Layout {
    pub fn new(s: &Settings, w: f32, h: f32) -> Self {
        let l = &s.layout;
        let first = l.first_key.min(126);
        let last = l.last_key.clamp(first + 1, 127);
        let n_white = (first..=last).filter(|&p| !is_black(p)).count().max(1) as f32;
        let ww = w / n_white;
        let kb_h = if !l.show_keyboard {
            0.0
        } else if l.key_length > 0.0 {
            // keys keep a real piano's proportions; never more than 40% of the window
            (ww * l.key_length.clamp(2.0, 12.0)).min(h * 0.4).round()
        } else {
            (h * l.keyboard_height.clamp(0.02, 0.6)).round()
        };
        let bottom = l.keyboard_position.to_lowercase() != "top";
        let front = if bottom { (h * l.front.clamp(0.0, 0.5)).round() } else { 0.0 };
        let edge = if bottom { h - kb_h - front } else { kb_h };
        let bw = ww * 0.6;
        let mut key_x = [0.0; 128];
        let mut key_w = [0.0; 128];
        let mut wi = 0.0;
        for p in first..=last {
            if is_black(p) {
                let off = match p % 12 {
                    1 => -0.12,
                    3 => 0.12,
                    6 => -0.16,
                    8 => 0.0,
                    _ => 0.16,
                };
                key_x[p as usize] = wi * ww - bw * 0.5 + off * bw;
                key_w[p as usize] = bw;
            } else {
                key_x[p as usize] = wi * ww;
                key_w[p as usize] = ww;
                wi += 1.0;
            }
        }
        Self { w, h, kb_h, edge, bottom, area: h - kb_h - front, ww, key_x, key_w }
    }

    /// Rect (x,y,w,h) for a span at distances [d0, d1] from the keyboard edge.
    fn span_rect(&self, x: f32, w: f32, d0: f32, d1: f32) -> [f32; 4] {
        if self.bottom {
            [x, self.edge - d1, w, d1 - d0]
        } else {
            [x, self.edge + d0, w, d1 - d0]
        }
    }

    fn center(&self, p: u8) -> f32 {
        self.key_x[p as usize] + self.key_w[p as usize] * 0.5
    }

    /// +1 if "away from keyboard" is +y, else -1.
    fn away(&self) -> f32 {
        if self.bottom { -1.0 } else { 1.0 }
    }
}

// ---------------------------------------------------------------------------------------------
// State

struct Span {
    pitch: u8,
    vel: u8,
    ch: u8,
    start: f64,
    end: Option<f64>,
    pedal_hold: bool,
}

#[derive(Clone, Copy, Default)]
struct Held {
    vel: u8,
    ch: u8,
    since: f64,
}

struct Particle {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    life: f32,
    max: f32,
    size: f32,
    col: [f32; 3],
    seed: f32,
}

struct Flare {
    x: f32,
    t0: f64,
    col: [f32; 3],
    vel: f32,
    seed: f32,
}

struct Ripple {
    x: f32,
    y: f32,
    t0: f64,
    col: [f32; 3],
    vel: f32,
}

/// Hands playing along with a song (for videos).
pub struct HandsOn {
    pub rig: crate::hands::Rig,
    /// seconds of video before the song starts
    pub lead: f64,
    pub ghost: bool,
    pub skin: [f32; 3],
    pub sleeve: [f32; 3],
}

pub struct Scene {
    pub hands: Option<HandsOn>,
    /// words over the notes: (first line, second line, shown from, until)
    pub title: Option<(String, String, f64, f64)>,
    /// a tutorial video is the background: leave out the animated sky and stars
    pub video_bg: bool,
    /// how solid the keyboard is drawn, 0..1 (lowered to see a tutorial video's keys)
    pub keys_alpha: f32,
    live: [Option<Held>; 128],
    /// which channels hold each live key (in a Play together room each player has a channel,
    /// so one person letting go never cuts off another holding the same key)
    live_mask: [u16; 128],
    /// channels with the sustain pedal down; `sustain` is any of them
    sustain_mask: u16,
    file: [Option<Held>; 128],
    sustain: bool,
    /// how far down it is on each channel, 0..127 (for the light with a continuous pedal)
    depth: [u8; 16],
    /// when the sustain pedal last went down / up
    pedal_t: f64,
    spans: Vec<Span>,
    particles: Vec<Particle>,
    ripples: Vec<Ripple>,
    flares: Vec<Flare>,
    pending: Vec<(u8, u8, u8)>, // note-ons waiting for effects spawn
    emit_acc: [f32; 128],
    rng: u64,
    stars: Vec<[f32; 4]>,
    /// note-ons this frame (pitch, velocity 0..1, color) for the smoke burst
    bursts: Vec<(u8, f32, [f32; 3])>,
    /// smoothed playing energy, drives reactive backgrounds
    activity: f32,
    sky_time: f32,
    dt: f32,
    /// short punch on each loud hit, drives the glitch effect
    hit_pulse: f32,
    /// last metronome click (time, downbeat), for the beat light
    pub beat: Option<(f64, bool)>,
    /// chord being shown: (name, when it started, when its keys were let go)
    chord: Option<(String, f64, Option<f64>)>,
    /// practice lights on keys nobody is pressing: 0 off, 1 in the scale, 2 a chord tone or the
    /// key's root, 3 the key to press next
    pub guide: [u8; 128],
}

impl Scene {
    pub fn new() -> Self {
        Self {
            hands: None,
            title: None,
            video_bg: false,
            keys_alpha: 1.0,
            live: [None; 128],
            live_mask: [0; 128],
            sustain_mask: 0,
            depth: [0; 16],
            file: [None; 128],
            sustain: false,
            pedal_t: -1e9,
            spans: Vec::new(),
            particles: Vec::with_capacity(4096),
            ripples: Vec::new(),
            flares: Vec::new(),
            pending: Vec::new(),
            emit_acc: [0.0; 128],
            rng: 0x9E3779B97F4A7C15,
            stars: Vec::new(),
            bursts: Vec::new(),
            activity: 0.0,
            sky_time: 0.0,
            dt: 1.0 / 60.0,
            hit_pulse: 0.0,
            beat: None,
            chord: None,
            guide: [0; 128],
        }
    }

    /// Keys down now, plus notes the sustain pedal is still holding.
    pub fn sounding(&self) -> Vec<u8> {
        let mut on = [false; 128];
        for p in 0..128usize {
            on[p] = self.live[p].is_some() || self.file[p].is_some();
        }
        for sp in self.spans.iter().filter(|sp| sp.end.is_none()) {
            on[sp.pitch as usize] = true;
        }
        (0..128u8).filter(|&p| on[p as usize]).collect()
    }

    fn rand(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng >> 40) as f32 / (1u64 << 24) as f32
    }

    /// Apply one MIDI message at time `t` (seconds since start).
    pub fn midi(&mut self, b: [u8; 3], t: f64, from_file: bool, s: &Settings) {
        let (st, d1, d2) = (b[0] & 0xF0, b[1] & 0x7F, b[2] & 0x7F);
        let ch = b[0] & 0x0F;
        match st {
            0x90 if d2 > 0 => {
                let held = Held { vel: d2, ch, since: t };
                if from_file {
                    self.file[d1 as usize] = Some(held);
                } else {
                    self.live[d1 as usize] = Some(held);
                    self.live_mask[d1 as usize] |= 1 << ch;
                }
                if !from_file || s.playback.rising_notes_from_file {
                    // close any previous span of the same key (re-strike under pedal)
                    if let Some(sp) = self.spans.iter_mut().rev().find(|sp| sp.pitch == d1 && sp.ch == ch && sp.end.is_none()) {
                        sp.end = Some(t);
                    }
                    self.spans.push(Span { pitch: d1, vel: d2, ch, start: t, end: None, pedal_hold: false });
                }
                self.pending.push((d1, d2, ch));
            }
            0x80 | 0x90 => {
                if from_file {
                    self.file[d1 as usize] = None;
                } else {
                    let m = &mut self.live_mask[d1 as usize];
                    *m &= !(1 << ch);
                    if *m == 0 {
                        self.live[d1 as usize] = None;
                    } else if let Some(h) = self.live[d1 as usize].as_mut() {
                        h.ch = m.trailing_zeros() as u8; // still held by someone else
                    }
                }
                if !from_file || s.playback.rising_notes_from_file {
                    if let Some(sp) = self.spans.iter_mut().rev().find(|sp| sp.pitch == d1 && sp.ch == ch && sp.end.is_none() && !sp.pedal_hold) {
                        if self.sustain_mask >> ch & 1 == 1 && s.notes.sustain_extends {
                            sp.pedal_hold = true;
                        } else {
                            sp.end = Some(t);
                        }
                    }
                }
            }
            0xB0 if d1 == 64 => {
                // with a continuous pedal, notes hold on for as long as the dampers are off the strings at all
                let down = d2 >= if s.audio.half_pedal { crate::half::LIFT } else { 64 };
                self.depth[ch as usize] = d2;
                let was = self.sustain_mask >> ch & 1 == 1;
                if was && !down {
                    for sp in self.spans.iter_mut().filter(|sp| sp.pedal_hold && sp.ch == ch && sp.end.is_none()) {
                        sp.end = Some(t);
                    }
                }
                if down {
                    self.sustain_mask |= 1 << ch;
                } else {
                    self.sustain_mask &= !(1 << ch);
                }
                let any = self.sustain_mask != 0;
                if any != self.sustain {
                    self.pedal_t = t;
                }
                self.sustain = any;
            }
            0xB0 if d1 == 123 || d1 == 120 => {
                self.release_all(t, from_file);
            }
            _ => {}
        }
    }

    pub fn release_all(&mut self, t: f64, file_only: bool) {
        if file_only {
            self.file = [None; 128];
        } else {
            self.live = [None; 128];
            self.live_mask = [0; 128];
            self.sustain_mask = 0;
            self.depth = [0; 16];
            self.sustain = false;
            self.file = [None; 128];
            for sp in self.spans.iter_mut().filter(|sp| sp.end.is_none()) {
                sp.end = Some(t);
            }
        }
    }

    pub fn update(&mut self, now: f64, dt: f32, s: &Settings, lay: &Layout) {
        if s.labels.chords {
            let held = self.sounding();
            let flats = s.labels.accidentals.eq_ignore_ascii_case("flats");
            match crate::chords::name(&held, flats) {
                Some(n) => {
                    if self.chord.as_ref().is_none_or(|c| c.0 != n || c.2.is_some()) {
                        let since = match &self.chord {
                            Some(c) if c.0 == n => c.1,
                            _ => now,
                        };
                        self.chord = Some((n, since, None));
                    }
                }
                None => {
                    if let Some(c) = self.chord.as_mut() {
                        if c.2.is_none() && held.len() < 2 {
                            c.2 = Some(now);
                        }
                    }
                }
            }
        } else {
            self.chord = None;
        }
        // prune spans that left the screen
        let speed = s.notes.speed.max(1.0) as f64;
        let area = lay.area as f64 + 50.0;
        self.spans.retain(|sp| match sp.end {
            Some(e) => (now - e) * speed < area,
            None => true,
        });

        self.dt = dt;
        self.bursts.clear();
        self.activity *= (-dt * 1.2).exp();
        self.hit_pulse *= (-dt * 7.0).exp();
        self.sky_time += dt * s.background.motion * (1.0 + 0.8 * s.background.react * self.activity.min(2.0));
        // effects for new notes
        let pending = std::mem::take(&mut self.pending);
        for (p, v, ch) in pending {
            if lay.key_w[p as usize] <= 0.0 {
                continue;
            }
            let col = note_color(s, p, v, ch);
            let vel = v as f32 / 127.0;
            self.activity = (self.activity + 0.12 * vel).min(3.0);
            self.hit_pulse = self.hit_pulse.max(vel * vel * 1.3);
            self.bursts.push((p, vel, col));
            if s.particles.enabled {
                let n = (s.particles.burst as f32 * (0.3 + 0.7 * vel)) as u32;
                for _ in 0..n {
                    self.spawn_particle(p, col, vel, 1.0, s, lay);
                }
            }
            if s.ripples.enabled {
                self.ripples.push(Ripple { x: lay.center(p), y: lay.edge, t0: now, col, vel });
            }
            if s.keys.hit_flare > 0.0 {
                let seed = self.rand();
                self.flares.push(Flare { x: lay.center(p), t0: now, col, vel, seed });
            }
        }

        // continuous emission from held keys
        if s.particles.enabled && s.particles.emit_rate > 0.0 {
            for p in 0..128u8 {
                let h = self.live[p as usize].or(self.file[p as usize]);
                if let Some(h) = h {
                    if lay.key_w[p as usize] <= 0.0 {
                        continue;
                    }
                    self.emit_acc[p as usize] += s.particles.emit_rate * dt * (0.4 + 0.6 * h.vel as f32 / 127.0);
                    let col = note_color(s, p, h.vel, h.ch);
                    while self.emit_acc[p as usize] >= 1.0 {
                        self.emit_acc[p as usize] -= 1.0;
                        self.spawn_particle(p, col, h.vel as f32 / 127.0, 0.55, s, lay);
                    }
                } else {
                    self.emit_acc[p as usize] = 0.0;
                }
            }
        }

        // simulate particles
        let pc = &s.particles;
        let away = lay.away();
        let ay = -away * pc.gravity;
        let drag = (-pc.drag * dt).exp();
        let t = now as f32;
        let (w, h) = (lay.w, lay.h);
        let inv_scale = 1.0 / pc.flow_scale.max(20.0);
        // swirl speed in px/s^2; with drag this settles to a drift of a few hundred px/s
        let flow_k = pc.flow * 900.0 * (pc.flow_scale.max(20.0) / 160.0).sqrt();
        for q in self.particles.iter_mut() {
            q.life -= dt;
            let (swirl, lift) = if pc.turbulence != 0.0 {
                (
                    (q.y * 0.013 + t * 1.7 + q.seed * 6.28).sin() + 0.5 * (q.y * 0.031 - t * 2.3 + q.x * 0.007).sin(),
                    (q.x * 0.017 + t * 1.3 + q.seed * 3.1).cos() * 0.6,
                )
            } else {
                (0.0, 0.0)
            };
            let mut curl = 0.0;
            if pc.curl > 0.0 {
                // twin flame tongues: each particle leans out to its side, then curls back in
                let age = q.max - q.life;
                let side = if q.seed < 0.5 { -1.0 } else { 1.0 };
                let k = (q.seed * 2.0 - 1.0).abs(); // 0..1: which strand of the tongue
                curl = side * pc.curl * (600.0 + 700.0 * k) * (age * (4.5 + 2.0 * k)).cos();
            }
            let (mut fx, mut fy) = (0.0, 0.0);
            if pc.flow > 0.0 {
                let (cx, cy) = flow_field(q.x * inv_scale, q.y * inv_scale, t * 0.35 + q.seed * 0.15);
                fx = cx * flow_k;
                fy = cy * flow_k;
            }
            q.vx = (q.vx + (swirl * pc.turbulence + curl + fx) * dt) * drag;
            q.vy = (q.vy + (ay + lift * pc.turbulence + fy) * dt) * drag;
            q.x += q.vx * dt;
            q.y += q.vy * dt;
        }
        self.particles.retain(|q| q.life > 0.0 && q.x > -50.0 && q.x < w + 50.0 && q.y > -50.0 && q.y < h + 50.0);

        let dur = s.ripples.duration.max(0.05) as f64;
        self.ripples.retain(|r| now - r.t0 < dur);
        self.flares.retain(|f| now - f.t0 < 0.6);
        if self.flares.len() > 256 {
            let cut = self.flares.len() - 256;
            self.flares.drain(..cut);
        }

        // starfield
        let n = s.background.stars as usize;
        if self.stars.len() != n {
            self.stars.clear();
            for _ in 0..n {
                let star = [self.rand(), self.rand(), 0.4 + self.rand() * 1.4, self.rand() * 6.28];
                self.stars.push(star);
            }
        }
    }

    fn spawn_particle(&mut self, p: u8, col: [f32; 3], vel: f32, power: f32, s: &Settings, lay: &Layout) {
        let pc = &s.particles;
        if self.particles.len() >= pc.max {
            return;
        }
        let x = lay.key_x[p as usize] + self.rand() * lay.key_w[p as usize];
        let spd = pc.speed * power * (0.5 + 0.5 * vel) * (1.0 + pc.speed_jitter * (self.rand() - 0.5) * 2.0).max(0.05);
        let ang = pc.spread_deg.to_radians() * (self.rand() * 2.0 - 1.0);
        let life = pc.lifetime * (0.6 + 0.8 * self.rand());
        let size = pc.size * (1.0 + pc.size_jitter * (self.rand() - 0.5) * 2.0).max(0.2);
        let seed = self.rand();
        self.particles.push(Particle {
            x,
            y: lay.edge,
            vx: spd * ang.sin(),
            vy: lay.away() * spd * ang.cos(),
            life,
            max: life,
            size,
            col,
            seed,
        });
    }

    /// Build all draw calls for this frame.
    #[allow(clippy::too_many_arguments)]
    pub fn build(&self, now: f64, s: &Settings, lay: &Layout, player: Option<&Player>, learn: Option<&Learn>, has_bg_image: bool, out: &mut DrawList) {
        out.clear();
        let t = now as f32;
        // light shafts radiate from just inside the keyboard
        out.light = [lay.w * 0.5, lay.edge - lay.away() * lay.kb_h.max(20.0) * 0.35];
        out.light_dir = -lay.away();
        out.glitch = if s.post.glitch > 0.0 {
            let p = (self.hit_pulse - 0.15).max(0.0);
            s.post.glitch * p * (0.6 + 0.4 * (t * 37.0).sin().abs())
        } else {
            0.0
        };

        // background
        out.begin(Blend::Alpha);
        let top = hex(&s.background.top);
        let bot = hex(&s.background.bottom);
        if !has_bg_image { out.push(Quad {
            rect: [0.0, 0.0, lay.w, lay.h],
            color: [top[0], top[1], top[2], 1.0],
            params: [0.0, 0.0, K_BG, 0.0],
            extra: [bot[0], bot[1], bot[2], 0.0],
            ..Default::default()
        }); }

        // animated sky
        let style = s.background.style.to_lowercase();
        let sky = match style.as_str() {
            "nebula" => 1.0,
            "aurora" => 2.0,
            "grid" | "synthwave" => 3.0,
            "paper" => 4.0,
            "warp" | "hyperspace" => 5.0,
            "caustics" | "underwater" => 6.0,
            _ => 0.0,
        };
        if sky > 0.0 && s.background.intensity > 0.0 && !self.video_bg {
            out.begin(if sky == 4.0 { Blend::Alpha } else { Blend::Add });
            let a = hex(&s.background.accent);
            let b = hex(&s.background.accent2);
            let k = s.background.intensity * (1.0 + s.background.react * self.activity.min(2.0) * 0.6);
            out.push(Quad {
                rect: [0.0, 0.0, lay.w, lay.h],
                color: [a[0], a[1], a[2], 1.0],
                params: [0.0, 0.0, K_SKY, k],
                extra: [b[0], b[1], b[2], 0.0],
                extra2: [
                    self.sky_time,
                    sky,
                    (lay.area / lay.h.max(1.0)) * if lay.bottom { 1.0 } else { -1.0 },
                    (self.activity * s.background.react).min(2.0),
                ],
                ..Default::default()
            });
        }

        // stars
        if !self.stars.is_empty() && !self.video_bg {
            out.begin(Blend::Add);
            let b = s.background.star_brightness;
            for st in &self.stars {
                let tw = 0.65 + 0.35 * (t * s.background.star_twinkle * (0.5 + st[2]) + st[3]).sin();
                let r = st[2] * 1.6;
                let y = st[1] * lay.area + if lay.bottom { 0.0 } else { lay.kb_h };
                out.push(Quad {
                    rect: [st[0] * lay.w - r, y - r, r * 2.0, r * 2.0],
                    color: [b, b, b * 1.1, tw],
                    params: [0.0, 0.0, K_SOFT, 0.0],
                    extra: [0.0; 4],
                    ..Default::default()
                });
            }
        }

        // everything after this starts a new batch, so the background can be told apart
        out.bg_end = out.batches.len();
        let n = out.quads.len() as u32;
        out.batches.push((Blend::Alpha, n..n));
        // octave guide lines
        out.begin(Blend::Alpha);
        if s.layout.octave_lines {
            let c = hex(&s.layout.octave_line_color);
            let (y0, y1) = if lay.bottom { (0.0, lay.edge) } else { (lay.edge, lay.h) };
            for p in (0..128u8).filter(|p| p % 12 == 0 && lay.key_w[*p as usize] > 0.0) {
                out.push(Quad {
                    rect: [lay.key_x[p as usize], y0, 1.0, y1 - y0],
                    color: [c[0], c[1], c[2], s.layout.octave_line_alpha],
                    params: [0.0, 0.0, K_RECT, 0.0],
                    extra: [1.0, 1.0, 0.0, 0.0],
                    ..Default::default()
                });
            }
        }

        // smoke layer (GPU fluid) goes here: behind beams, notes and particles
        if s.smoke.enabled {
            out.mark_smoke();
            self.smoke_splats(now, s, lay, out);
        }

        // light beams from held keys
        if s.keys.beams && s.keys.beam_intensity > 0.0 {
            out.begin(Blend::Add);
            let len = lay.area * s.keys.beam_length.clamp(0.05, 1.0);
            for p in 0..128u8 {
                let Some(h) = self.live[p as usize].or(self.file[p as usize]) else { continue };
                if lay.key_w[p as usize] <= 0.0 {
                    continue;
                }
                let col = note_color(s, p, h.vel, h.ch);
                let age = (now - h.since) as f32;
                let k = s.keys.beam_intensity * (0.5 + 0.5 * h.vel as f32 / 127.0) * (1.0 + 0.8 * (-age * 5.0).exp());
                let bw = lay.key_w[p as usize].max(lay.ww * 0.6) * s.keys.beam_width;
                let rect = lay.span_rect(lay.center(p) - bw * 0.5, bw, 0.0, len);
                let (at, ab) = if lay.bottom { (0.0, 1.0) } else { (1.0, 0.0) };
                out.push(Quad {
                    rect,
                    color: [col[0] * k, col[1] * k, col[2] * k, 1.0],
                    params: [0.0, 0.0, K_BEAM, 0.0],
                    extra: [at, ab, 0.0, 0.0],
                    ..Default::default()
                });
            }
        }

        // notes (and where their name labels go, drawn later on top of the bloom)
        // (pitch, near end, far end, color, alpha, finger)
        let mut note_labels: Vec<(u8, f32, f32, [f32; 3], f32, u8)> = Vec::new();
        let want_labels = s.labels.on_notes || s.labels.fingers;
        if s.notes.enabled {
            let n = &s.notes;
            let speed = n.speed.max(1.0);
            let fade_a = |d: f32| -> f32 {
                let f = d / lay.area.max(1.0);
                let fs = n.fade_start.clamp(0.0, 0.999);
                1.0 - smooth((f - fs) / (1.0 - fs))
            };
            // falling notes from a playing file (move toward the keyboard)
            if let Some(pl) = player {
                let horizon = (lay.area / speed) as f64;
                let pos = pl.pos;
                let lo = pl.song.notes.partition_point(|x| x.start < pos - 60.0);
                for (k, sn) in pl.song.notes[lo..].iter().take_while(|x| x.start < pos + horizon).enumerate() {
                    if sn.end < pos || lay.key_w[sn.pitch as usize] <= 0.0 {
                        continue;
                    }
                    let idx = lo + k;
                    let d0 = (((sn.start - pos) as f32) * speed).max(0.0);
                    let d1 = ((sn.end - pos) as f32 * speed).min(lay.area + 20.0);
                    if d1 - d0 < 0.5 {
                        continue;
                    }
                    let playing = sn.start <= pos;
                    let mut col = note_color(s, sn.pitch, sn.vel, sn.ch);
                    let mut k = n.emissive * if playing { 1.0 + n.attack_flash * 0.5 } else { 1.0 };
                    if let Some(l) = learn {
                        if !l.target[idx] {
                            // the hand that plays itself: fainter so your notes stand out
                            if s.learn.dim_other_hand {
                                k *= 0.3;
                            }
                        } else {
                            match l.grade[idx] {
                                Grade::Missed => {
                                    let g = (col[0] + col[1] + col[2]) / 3.0 * 0.45;
                                    col = [g, g, g];
                                }
                                Grade::Perfect | Grade::Good => k *= 1.25,
                                Grade::Pending => {}
                            }
                        }
                    }
                    // texture anchor: where the note's start is, unclipped (moves with the note)
                    let anchor = lay.edge + lay.away() * ((sn.start - pos) as f32 * speed);
                    let seed = ((sn.start * 7.31).fract() as f32 + sn.pitch as f32 * 0.137).fract();
                    let sounding = if playing { 1.0 } else { 0.0 };
                    self.push_note(out, s, lay, sn.pitch, d0, d1, col, k, 1.0, 1.0, [anchor, seed, sounding]);
                    if want_labels {
                        note_labels.push((sn.pitch, d0, d1, scale3(col, k), 1.0, sn.finger));
                    }
                }
            }
            // live notes rising away from the keyboard
            for sp in &self.spans {
                if lay.key_w[sp.pitch as usize] <= 0.0 {
                    continue;
                }
                let d0 = ((now - sp.end.unwrap_or(now)) as f32 * speed).max(0.0);
                let d1 = ((now - sp.start) as f32 * speed).max(d0 + 2.0);
                if d0 > lay.area {
                    continue;
                }
                let d1c = d1.min(lay.area + 10.0);
                let col = note_color(s, sp.pitch, sp.vel, sp.ch);
                let flash = 1.0 + n.attack_flash * (-((now - sp.start) as f32) * 7.0).exp();
                let (a_near, a_far) = (fade_a(d0), fade_a(d1c));
                let anchor = lay.edge + lay.away() * d1;
                let seed = ((sp.start * 7.31).fract() as f32 + sp.pitch as f32 * 0.137).fract();
                let sounding = if sp.end.is_none() { 1.0 } else { 0.0 };
                self.push_note(out, s, lay, sp.pitch, d0, d1c, col, n.emissive * flash, a_near, a_far, [anchor, seed, sounding]);
                if want_labels {
                    note_labels.push((sp.pitch, d0, d1c, scale3(col, n.emissive), a_near.min(a_far.max(0.3)), 0));
                }
            }
        }

        // ripples
        if !self.ripples.is_empty() {
            out.begin(Blend::Add);
            let rc = &s.ripples;
            for r in &self.ripples {
                let f = ((now - r.t0) as f32 / rc.duration.max(0.05)).clamp(0.0, 1.0);
                let rad = rc.max_radius * (0.4 + 0.6 * r.vel) * (1.0 - (1.0 - f).powi(3));
                let a = (1.0 - f).powi(2) * rc.intensity * (0.5 + 0.5 * r.vel);
                out.push(Quad {
                    rect: [r.x - rad, r.y - rad, rad * 2.0, rad * 2.0],
                    color: [r.col[0], r.col[1], r.col[2], a],
                    params: [rc.thickness, rc.thickness * 4.0, K_RING, 0.6],
                    extra: [0.0; 4],
                    ..Default::default()
                });
            }
        }

        // horizon glow: a wide soft gradient rising from the hit line
        if s.keys.horizon_glow > 0.0 && lay.kb_h > 0.0 {
            out.begin(Blend::Add);
            let c = hex(&s.keys.horizon_color);
            let k = s.keys.horizon_glow * (0.55 + 0.45 * self.activity.min(1.5));
            let hh = lay.area * 0.42;
            let rect = lay.span_rect(0.0, lay.w, 0.0, hh);
            let (at, ab) = if lay.bottom { (0.0, 1.0) } else { (1.0, 0.0) };
            out.push(Quad {
                rect,
                color: [c[0] * k * 0.35, c[1] * k * 0.35, c[2] * k * 0.35, 1.0],
                params: [0.0, 0.0, K_BEAM, 0.0],
                extra: [at, ab, 0.0, 0.0],
                extra2: [1.0, 0.0, 0.0, 0.0],
                ..Default::default()
            });
            // bright band right at the line
            let band = lay.span_rect(0.0, lay.w, 0.0, (lay.h * 0.018).max(6.0));
            out.push(Quad {
                rect: band,
                color: [c[0] * k * 1.2, c[1] * k * 1.2, c[2] * k * 1.2, 1.0],
                params: [0.0, 0.0, K_BEAM, 0.0],
                extra: [at, ab, 0.0, 0.0],
                extra2: [1.0, 0.0, 0.0, 0.0],
                ..Default::default()
            });
        }

        // LED strip: colored light pooling along the keyboard edge (blooms)
        if s.keys.led_strip && s.keys.led_intensity > 0.0 && lay.kb_h > 0.0 {
            out.begin(Blend::Add);
            let k = &s.keys;
            for p in 0..128u8 {
                let Some(h) = self.live[p as usize].or(self.file[p as usize]) else { continue };
                if lay.key_w[p as usize] <= 0.0 {
                    continue;
                }
                let col = note_color(s, p, h.vel.max(70), h.ch);
                let age = (now - h.since) as f32;
                let pulse = 1.0 + 1.2 * (-age * 5.0).exp();
                let kw = lay.ww;
                let a = k.led_intensity * (0.45 + 0.55 * h.vel as f32 / 127.0) * pulse;
                let cx = lay.center(p);
                let ww = kw * k.led_spread.max(0.5) * 2.0;
                let hh = (lay.h * 0.03).max(10.0);
                out.push(Quad {
                    rect: [cx - ww * 0.5, lay.edge - hh * 0.5, ww, hh],
                    color: [col[0] * a * 0.6, col[1] * a * 0.6, col[2] * a * 0.6, 1.0],
                    params: [0.0, 0.0, K_SOFT, 0.0],
                    ..Default::default()
                });
                let cw = kw * 1.6;
                out.push(Quad {
                    rect: [cx - cw * 0.5, lay.edge - 2.5, cw, 5.0],
                    color: [col[0] * a * 2.5 + a * 0.6, col[1] * a * 2.5 + a * 0.6, col[2] * a * 2.5 + a * 0.6, 1.0],
                    params: [0.0, 0.0, K_SOFT, 0.0],
                    ..Default::default()
                });
            }
        }

        // particles
        if !self.particles.is_empty() {
            let pc = &s.particles;
            let style = pc.style.to_lowercase();
            out.begin(if style == "confetti" || style == "ink" { Blend::Alpha } else { Blend::Add });
            let mode = pc.color_mode.to_lowercase();
            let b = pc.brightness;
            for q in &self.particles {
                let lf = (q.life / q.max).clamp(0.0, 1.0);
                let tw = if pc.twinkle > 0.0 {
                    1.0 - pc.twinkle * (0.5 + 0.5 * (now as f32 * (6.0 + q.seed * 18.0) + q.seed * 91.0).sin())
                } else {
                    1.0
                };
                let lf_a = lf.sqrt() * tw;
                let base = match mode.as_str() {
                    "fire" => fire_color(lf),
                    "white" => [1.0, 0.97, 0.92],
                    "rainbow" => hsv(q.seed, 0.8, 1.0),
                    "palette" => palette_color(&s.colors.palette, q.seed),
                    "fade" => lerp3(hex(&pc.end_color), hex(&pc.start_color), lf * lf),
                    _ => q.col,
                };
                let col = lerp3(base, [1.0, 1.0, 1.0], pc.white_core * lf * lf);
                match style.as_str() {
                    "sparks" | "streaklets" => {
                        let sp = (q.vx * q.vx + q.vy * q.vy).sqrt();
                        let (dx, dy) = if sp > 1e-3 { (q.vx / sp, q.vy / sp) } else { (0.0, -1.0) };
                        let thread = style == "streaklets";
                        let th = q.size * (0.35 + 0.65 * lf) * if thread { 0.9 } else { 1.4 };
                        let len = th * 2.0 + sp * pc.stretch * if thread { 1.6 } else { 1.0 };
                        out.push(Quad {
                            rect: [q.x - len * 0.5, q.y - th * 0.5, len, th],
                            color: [col[0] * b, col[1] * b, col[2] * b, lf_a],
                            params: [0.0, 0.0, K_STREAK, 0.0],
                            extra: [dx, dy, 0.0, 0.0],
                            ..Default::default()
                        });
                    }
                    "bubbles" => {
                        let r = q.size * (0.6 + 0.4 * lf) * 2.2;
                        let k = b * 0.6;
                        out.push(Quad {
                            rect: [q.x - r, q.y - r, r * 2.0, r * 2.0],
                            color: [col[0] * k, col[1] * k, col[2] * k, lf_a],
                            params: [1.1, 2.0, K_RING, 0.5],
                            ..Default::default()
                        });
                        let hr = r * 0.35;
                        out.push(Quad {
                            rect: [q.x - r * 0.45 - hr, q.y - r * 0.45 - hr, hr * 2.0, hr * 2.0],
                            color: [k, k, k, lf_a * 0.8],
                            params: [0.0, 0.0, K_SOFT, 0.0],
                            ..Default::default()
                        });
                    }
                    "confetti" | "pixels" => {
                        let px = style == "pixels";
                        let sz = q.size * if px { 1.6 } else { 2.2 };
                        let spin = now as f32 * (2.0 + q.seed * 6.0) + q.seed * 40.0;
                        let (ang, tumble) = if px { (0.0f32, 1.0f32) } else { (spin * 0.4, (spin * 1.3).cos()) };
                        let (w, h) = if px { (sz, sz) } else { (sz * 1.6, sz) };
                        let (c, a) = if px { (scale3(col, b), lf_a) } else { (col, lf.sqrt().min(1.0)) };
                        out.push(Quad {
                            rect: [q.x - w * 0.5, q.y - h * 0.5, w, h],
                            color: [c[0], c[1], c[2], a],
                            params: [0.0, 0.0, K_CONFETTI, 0.0],
                            extra: [ang.cos(), ang.sin(), tumble, if px { 1.0 } else { 0.0 }],
                            ..Default::default()
                        });
                    }
                    "ink" => {
                        let r = q.size * (1.0 + 0.8 * (1.0 - lf)) * 1.4;
                        let ink = scale3(q.col, 0.18);
                        out.push(Quad {
                            rect: [q.x - r, q.y - r, r * 2.0, r * 2.0],
                            color: [ink[0], ink[1], ink[2], lf.sqrt() * 0.85],
                            params: [0.0, 0.0, K_INK, 0.0],
                            extra: [q.seed, 0.0, 0.0, 0.0],
                            ..Default::default()
                        });
                    }
                    "stars" => {
                        let r = q.size * (0.35 + 0.65 * lf) * 3.2;
                        let ang = q.seed * 6.28 + now as f32 * (q.seed - 0.5) * 2.0;
                        out.push(Quad {
                            rect: [q.x - r, q.y - r, r * 2.0, r * 2.0],
                            color: [col[0] * b, col[1] * b, col[2] * b, lf_a],
                            params: [0.0, 0.0, K_STAR, 0.0],
                            extra: [ang.cos(), ang.sin(), 0.0, 0.0],
                            ..Default::default()
                        });
                    }
                    _ => {
                        let flick = match style.as_str() {
                            "embers" => 0.55 + 0.45 * (now as f32 * (9.0 + q.seed * 14.0) + q.seed * 40.0).sin().abs(),
                            // glitter: mostly faint, with brief bright glints
                            "dust" => 0.35 + 1.6 * (now as f32 * (3.0 + q.seed * 9.0) + q.seed * 77.0).sin().max(0.0).powi(6),
                            _ => 1.0,
                        };
                        let r = q.size * (0.35 + 0.65 * lf);
                        out.push(Quad {
                            rect: [q.x - r, q.y - r, r * 2.0, r * 2.0],
                            color: [col[0] * b * flick, col[1] * b * flick, col[2] * b * flick, lf_a],
                            params: [0.0, 0.0, K_SOFT, 0.0],
                            extra: [0.0; 4],
                            ..Default::default()
                        });
                    }
                }
            }
        }

        // note names on the falling notes (sharp text: drawn after the bloom)
        if !note_labels.is_empty() {
            out.begin_overlay(Blend::Alpha);
            let ww = lay.ww;
            let gap = s.notes.gap.max(0.0);
            for &(p, d0, d1, col, a, finger) in &note_labels {
                let bw = (lay.key_w[p as usize] - 2.0 * gap).max(1.0);
                let finger = if s.labels.fingers { finger } else { 0 };
                let name = if s.labels.on_notes { note_name(p, &s.labels) } else { String::new() };
                if name.is_empty() && finger == 0 {
                    continue;
                }
                let mut size = (bw * 0.62).min(ww * 0.52) * s.labels.size.clamp(0.3, 3.0);
                let tw = text_width(&name, size);
                if tw > bw * 0.92 {
                    size *= bw * 0.92 / tw;
                }
                let lines = (!name.is_empty()) as usize + (finger > 0) as usize;
                if size < 6.0 || d1 - d0 < size * (0.5 + lines as f32) {
                    continue;
                }
                let mut y = lay.edge + lay.away() * (d0 + size * 0.95);
                // white letters with a soft dark halo read on every note color, even under bloom
                let _ = col;
                if !name.is_empty() {
                    push_text(out, &name, lay.center(p), y, size, [1.4, 1.4, 1.4], a, 0.55);
                    y += lay.away() * size * 1.15;
                }
                if finger > 0 {
                    // the finger number in a dark circle, so it isn't mistaken for a note name
                    let fs = size.max(9.0) * 1.05;
                    let r = (fs * 0.62).min(bw * 0.5);
                    out.push(Quad {
                        rect: [lay.center(p) - r, y - r, r * 2.0, r * 2.0],
                        color: [0.02, 0.02, 0.03, 0.55 * a],
                        params: [r, 0.0, K_RECT, 0.0],
                        extra: [1.0, 1.0, 0.0, 0.0],
                        ..Default::default()
                    });
                    push_text(out, &finger.to_string(), lay.center(p), y, fs, [1.4, 1.4, 1.4], a, 0.3);
                }
            }
        }

        // keyboard (drawn after the bloom source so bright keys don't haze the image)
        if lay.kb_h > 0.0 {
            let kb_q0 = out.quads.len();
            if out.overlay_from.is_none() {
                out.begin_overlay(Blend::Alpha);
            } else {
                out.begin(Blend::Alpha);
            }
            let k = &s.keys;
            let (ky, flip) = if lay.bottom { (lay.edge, 0.0) } else { (0.0, 1.0) };
            let dir = if lay.bottom { 1.0 } else { -1.0 }; // +y = toward the player
            let white = hex(&k.white_color);
            let black = hex(&k.black_color);
            let held = |p: u8| self.live[p as usize].or(self.file[p as usize]);
            let light = |p: u8| -> ([f32; 3], f32, f32) {
                match held(p) {
                    Some(h) if k.light_up => (note_color(s, p, h.vel.max(90), h.ch), k.light_intensity.clamp(0.0, 1.0), 1.0),
                    Some(_) => ([0.0; 3], 0.0, 1.0),
                    // wait mode: the keys you need next glow softly
                    None if s.learn.hints && learn.is_some_and(|l| l.hint(p)) => {
                        let pulse = 0.5 + 0.5 * (now as f32 * 5.0).sin();
                        (note_color(s, p, 100, 0), 0.14 + 0.2 * pulse, 0.0)
                    }
                    // scale practice: the next key pulses, the scale's keys glow faintly
                    None if self.guide[p as usize] > 0 => {
                        let pulse = 0.5 + 0.5 * (now as f32 * 5.0).sin();
                        match self.guide[p as usize] {
                            3 => (note_color(s, p, 110, 0), 0.3 + 0.3 * pulse, 0.0),
                            2 => ([0.62, 0.55, 1.0], 0.26, 0.0),
                            _ => ([0.5, 0.45, 0.9], 0.11, 0.0),
                        }
                    }
                    None => ([0.0; 3], 0.0, 0.0),
                }
            };
            let felt_h = if k.felt { (lay.kb_h * 0.045).max(4.0) } else { 0.0 };
            // keyboard bed (shows through the gaps between keys)
            out.push(Quad {
                rect: [0.0, ky, lay.w, lay.kb_h],
                color: [0.04, 0.037, 0.035, 1.0],
                params: [0.0, 0.0, K_RECT, 0.0],
                extra: [1.0, 1.0, 0.0, 0.0],
                ..Default::default()
            });
            for p in 0..128u8 {
                if is_black(p) || lay.key_w[p as usize] <= 0.0 {
                    continue;
                }
                let (lc, la, pr) = light(p);
                let dep = pr * k.press_depth * dir;
                out.push(Quad {
                    rect: [lay.key_x[p as usize] + 0.5, ky + dep, lay.key_w[p as usize] - 1.0, lay.kb_h],
                    color: [white[0] * 1.05, white[1] * 1.05, white[2] * 1.05, 1.0],
                    params: [3.0, if la > 0.0 { 10.0 } else { 0.0 }, K_WHITE, k.key_glow * 0.5],
                    extra: [flip, pr, 0.0, 0.0],
                    extra2: [lc[0], lc[1], lc[2], la],
                    ..Default::default()
                });
            }
            let bh = lay.kb_h * 0.65;
            let by = if lay.bottom { ky } else { ky + lay.kb_h - bh };
            if k.shadows {
                for p in 0..128u8 {
                    if !is_black(p) || lay.key_w[p as usize] <= 0.0 {
                        continue;
                    }
                    let ext = lay.kb_h * 0.05;
                    let (y, h) = if lay.bottom { (by, bh + ext) } else { (by - ext, bh + ext) };
                    out.push(Quad {
                        rect: [lay.key_x[p as usize] + 1.0, y, lay.key_w[p as usize] + 2.5, h],
                        color: [0.0, 0.0, 0.0, 0.5],
                        params: [3.0, 7.0, K_SHADOW, 0.0],
                        ..Default::default()
                    });
                }
            }
            for p in 0..128u8 {
                if !is_black(p) || lay.key_w[p as usize] <= 0.0 {
                    continue;
                }
                let (lc, la, pr) = light(p);
                let dep = pr * k.press_depth * 0.7 * dir;
                out.push(Quad {
                    rect: [lay.key_x[p as usize], by + dep, lay.key_w[p as usize], bh],
                    color: [black[0], black[1], black[2], 1.0],
                    params: [2.5, if la > 0.0 { 8.0 } else { 0.0 }, K_BLACK, k.key_glow * 0.5],
                    extra: [flip, pr, 0.0, 0.0],
                    extra2: [lc[0], lc[1], lc[2], la],
                    ..Default::default()
                });
            }
            if k.felt {
                let c = hex(&k.felt_color);
                let y = if lay.bottom { ky } else { ky + lay.kb_h - felt_h };
                if k.shadows {
                    // soft shadow the felt and the note area cast onto the keys
                    let sh = lay.kb_h * 0.05;
                    let (sy, at, ab) = if lay.bottom { (ky + felt_h, 0.5, 0.0) } else { (y - sh, 0.0, 0.5) };
                    out.push(Quad {
                        rect: [0.0, sy, lay.w, sh],
                        color: [0.0, 0.0, 0.0, 1.0],
                        params: [0.0, 0.0, K_RECT, 0.0],
                        extra: [at, ab, 0.0, 0.0],
                        ..Default::default()
                    });
                }
                out.push(Quad {
                    rect: [0.0, y, lay.w, felt_h],
                    color: [c[0], c[1], c[2], 1.0],
                    params: [0.0, 0.0, K_RECT, 0.0],
                    extra: [1.0, 1.0, 0.25, if lay.bottom { -0.45 } else { 0.45 }],
                    ..Default::default()
                });
            }
            if k.edge_line {
                let c = hex(&k.edge_line_color);
                let y = if lay.bottom { lay.edge - 2.0 } else { lay.edge };
                out.push(Quad {
                    rect: [0.0, y, lay.w, 2.0],
                    color: [c[0] * 1.2, c[1] * 1.2, c[2] * 1.2, 1.0],
                    params: [0.0, 6.0, K_RECT, 0.4],
                    extra: [1.0, 1.0, 0.0, 0.0],
                    ..Default::default()
                });
                if k.edge_glow > 0.0 {
                    // the line is a light: a hot thin core, a haze rising into the note area
                    // and a little light falling onto the backs of the keys
                    out.begin(Blend::Add);
                    let g = k.edge_glow * (0.85 + 0.15 * self.activity.min(1.5));
                    let up = (lay.h * 0.045).max(14.0);
                    let down = (lay.kb_h * 0.1).max(6.0);
                    let hz = [c[0] * g * 0.55, c[1] * g * 0.55, c[2] * g * 0.55, 1.0];
                    let (ry, rat, rab) = if lay.bottom { (lay.edge - up, 0.0, 1.0) } else { (lay.edge, 1.0, 0.0) };
                    out.push(Quad {
                        rect: [0.0, ry, lay.w, up],
                        color: hz,
                        params: [0.0, 0.0, K_BEAM, 0.0],
                        extra: [rat, rab, 0.0, 0.0],
                        extra2: [1.0, 0.0, 0.0, 0.0],
                        ..Default::default()
                    });
                    let (dy, dat, dab) = if lay.bottom { (lay.edge, 1.0, 0.0) } else { (lay.edge - down, 0.0, 1.0) };
                    out.push(Quad {
                        rect: [0.0, dy, lay.w, down],
                        color: [hz[0] * 0.7, hz[1] * 0.7, hz[2] * 0.7, 1.0],
                        params: [0.0, 0.0, K_BEAM, 0.0],
                        extra: [dat, dab, 0.0, 0.0],
                        extra2: [1.0, 0.0, 0.0, 0.0],
                        ..Default::default()
                    });
                    let core = [c[0] * g * 1.6 + g * 0.25, c[1] * g * 1.6 + g * 0.25, c[2] * g * 1.6 + g * 0.25, 1.0];
                    out.push(Quad {
                        rect: [0.0, lay.edge - 1.0, lay.w, 2.0],
                        color: core,
                        params: [0.0, 0.0, K_BEAM, 0.0],
                        extra: [1.0, 1.0, 0.0, 0.0],
                        extra2: [1.0, 0.0, 0.0, 0.0],
                        ..Default::default()
                    });
                    out.begin(Blend::Alpha);
                }
            }
            // light spilling from each pressed key into the keys around it
            if s.keys.light_spill > 0.0 {
                out.begin(Blend::Add);
                for p in 0..128u8 {
                    let Some(h) = held(p) else { continue };
                    if lay.key_w[p as usize] <= 0.0 {
                        continue;
                    }
                    let col = note_color(s, p, h.vel.max(80), h.ch);
                    let age = (now - h.since) as f32;
                    let a = s.keys.light_spill * 0.35 * (0.5 + 0.5 * h.vel as f32 / 127.0) * (1.0 + (-age * 5.0).exp());
                    let sw = lay.ww * 4.0;
                    let (y, at, ab) = if lay.bottom { (ky, 1.0, 0.0) } else { (ky, 0.0, 1.0) };
                    out.push(Quad {
                        rect: [lay.center(p) - sw * 0.5, y, sw, lay.kb_h],
                        color: [col[0] * a, col[1] * a, col[2] * a, 1.0],
                        params: [0.0, 0.0, K_BEAM, 0.0],
                        extra: [at, ab * 0.15, 0.0, 0.0],
                        ..Default::default()
                    });
                }
            }
            // flares where active notes meet the keys
            if s.keys.flare {
                out.begin(Blend::Add);
                for p in 0..128u8 {
                    let Some(h) = held(p) else { continue };
                    if lay.key_w[p as usize] <= 0.0 {
                        continue;
                    }
                    let col = note_color(s, p, h.vel, h.ch);
                    let age = (now - h.since) as f32;
                    let pulse = 1.0 + 1.5 * (-age * 6.0).exp();
                    let k = s.keys.flare_intensity * (0.4 + 0.6 * h.vel as f32 / 127.0) * pulse;
                    let fw = lay.key_w[p as usize].max(lay.ww) * 3.0 * s.keys.flare_size;
                    let fh = 46.0 * s.keys.flare_size * (0.7 + 0.3 * pulse);
                    let cx = lay.center(p);
                    out.push(Quad {
                        rect: [cx - fw * 0.5, lay.edge - fh * 0.5, fw, fh],
                        color: [col[0] * k, col[1] * k, col[2] * k, 1.0],
                        params: [0.0, 0.0, K_SOFT, 0.0],
                        extra: [0.0; 4],
                        ..Default::default()
                    });
                    let cw = fw * 0.35;
                    out.push(Quad {
                        rect: [cx - cw * 0.5, lay.edge - cw * 0.25, cw, cw * 0.5],
                        color: [k, k, k, 0.8],
                        params: [0.0, 0.0, K_SOFT, 0.0],
                        extra: [0.0; 4],
                        ..Default::default()
                    });
                }
            }
            // a tutorial video's own keyboard shows through
            if self.keys_alpha < 0.999 {
                for q in &mut out.quads[kb_q0..] {
                    q.color[3] *= self.keys_alpha;
                }
            }
        }

        // the hands, over the keys
        if let Some(rig) = &self.hands {
            self.draw_hands(now, s, lay, rig, out);
        }

        // note names on the keys
        let mode = s.labels.on_keys.to_lowercase();
        if lay.kb_h > 0.0 && mode != "off" && !mode.is_empty() {
            out.begin(Blend::Alpha);
            let ww = lay.ww;
            let bh = lay.kb_h * 0.65;
            let k = &s.keys;
            for p in 0..128u8 {
                if lay.key_w[p as usize] <= 0.0 {
                    continue;
                }
                let held = self.live[p as usize].or(self.file[p as usize]);
                let show = match mode.as_str() {
                    "pressed" => held.is_some(),
                    "c" => p % 12 == 0 || held.is_some(),
                    "white" => !is_black(p) || held.is_some(),
                    _ => true,
                };
                if !show {
                    continue;
                }
                let black = is_black(p);
                let name = note_name(p, &s.labels);
                let fit = if black { lay.key_w[p as usize] * 0.9 } else { ww * 0.86 };
                let mut size = ww * if black { 0.36 } else { 0.48 } * s.labels.size.clamp(0.3, 3.0);
                let tw = text_width(&name, size);
                if tw > fit {
                    size *= fit / tw;
                }
                if size < 5.0 {
                    continue;
                }
                // white keys: in the open part below the black keys; black keys: near their front
                let from_edge = if black { bh - size * 1.1 } else { bh + (lay.kb_h - bh) * 0.46 };
                let y = lay.edge - lay.away() * from_edge;
                let lit = held.is_some() && k.light_up && k.light_intensity > 0.2;
                let (tc, halo, a) = if lit {
                    ([1.3, 1.3, 1.3], 0.35, 1.0)
                } else if black {
                    ([0.8, 0.8, 0.82], 0.0, 0.85)
                } else {
                    ([0.03, 0.03, 0.035], 0.0, 1.0)
                };
                push_text(out, &name, lay.center(p), y, size, tc, a, halo);
            }
        }

        // star flares where notes are struck (on top of the keys)
        if s.keys.hit_flare > 0.0 && !self.flares.is_empty() {
            if out.overlay_from.is_none() {
                out.begin_overlay(Blend::Add);
            } else {
                out.begin(Blend::Add);
            }
            let kw = lay.ww;
            for f in &self.flares {
                let age = (now - f.t0) as f32;
                let env = (age * 60.0).min(1.0) * (-age * 6.5).exp();
                let k = s.keys.hit_flare * (0.35 + 0.65 * f.vel) * env * 1.8;
                if k < 0.01 {
                    continue;
                }
                let r = kw * 4.5 * s.keys.hit_flare_size.max(0.1) * (0.55 + 0.45 * f.vel) * (1.0 + age * 0.8);
                let ang = (f.seed - 0.5) * 0.5;
                out.push(Quad {
                    rect: [f.x - r, lay.edge - r, r * 2.0, r * 2.0],
                    color: [f.col[0] * k + k * 0.3, f.col[1] * k + k * 0.3, f.col[2] * k + k * 0.3, 1.0],
                    params: [0.0, 0.0, K_STAR, 0.0],
                    extra: [ang.cos(), ang.sin(), 0.6, 0.0],
                    ..Default::default()
                });
            }
        }

        // chord name, centered over the notes
        if let Some((name, t0, released)) = &self.chord {
            let age_in = (now - t0) as f32;
            let fade = released.map_or(1.0, |r| (1.0 - (now - r) as f32 / 1.2).clamp(0.0, 1.0));
            if fade > 0.0 {
                if out.overlay_from.is_none() {
                    out.begin_overlay(Blend::Alpha);
                } else {
                    out.begin(Blend::Alpha);
                }
                let u = (lay.h / 800.0).clamp(0.6, 2.5);
                let pop = 1.0 + 0.08 * (-age_in * 12.0).exp();
                let size = 40.0 * u * s.labels.size.clamp(0.5, 2.0) * pop;
                let sheet = sheet_height(s, lay, player);
                let y = if sheet > 0.0 {
                    lay.edge + lay.away() * (lay.area - sheet - 46.0 * u)
                } else {
                    lay.edge + lay.away() * lay.area * 0.82
                };
                push_text(out, name, lay.w * 0.5, y, size, [1.25, 1.25, 1.3], fade * (age_in * 10.0).min(1.0), 0.55);
            }
        }

        // the song's name
        if let Some((a, b, t0, t1)) = &self.title {
            let k = (((now - t0) / 0.5).min((t1 - now) / 0.7) as f32).clamp(0.0, 1.0);
            if k > 0.0 {
                if out.overlay_from.is_none() {
                    out.begin_overlay(Blend::Alpha);
                } else {
                    out.begin(Blend::Alpha);
                }
                let k = k * k * (3.0 - 2.0 * k);
                let room = lay.w * 0.86;
                let fit = |text: &str, size: f32| size.min(size * room / text_width(text, size).max(1.0));
                let (sa, sb) = (fit(a, lay.w * 0.068), fit(b, lay.w * 0.038));
                let y = lay.h * 0.15 - (1.0 - k) * 10.0;
                push_text(out, a, lay.w * 0.5, y, sa, [1.2, 1.2, 1.25], k, 0.6);
                if !b.is_empty() {
                    push_text(out, b, lay.w * 0.5, y + sa * 0.75 + sb * 0.8, sb, [0.75, 0.76, 0.82], k, 0.6);
                }
            }
        }

        // metronome beat light (top left)
        if let Some((t0, down)) = self.beat {
            let age = (now - t0) as f32;
            if s.metronome.visual && age < 0.3 && age >= 0.0 {
                if out.overlay_from.is_none() {
                    out.begin_overlay(Blend::Add);
                } else {
                    out.begin(Blend::Add);
                }
                let u = (lay.h / 800.0).clamp(0.6, 2.5);
                let k = (1.0 - age / 0.3).powi(2) * if down { 1.4 } else { 0.8 };
                let c = if down { [1.0, 0.75, 0.35] } else { [0.5, 0.75, 1.0] };
                let r = 16.0 * u;
                let sh = sheet_height(s, lay, player);
                // over the page when it fills the note area
                let sh = if sh > lay.area - 80.0 * u { 0.0 } else { sh };
                let top = if lay.bottom { sh } else { lay.kb_h };
                out.push(Quad {
                    rect: [28.0 * u - r, top + 28.0 * u - r, r * 2.0, r * 2.0],
                    color: [c[0] * k, c[1] * k, c[2] * k, 1.0],
                    params: [0.0, 0.0, K_SOFT, 0.0],
                    ..Default::default()
                });
            }
        }
        // sustain pedal lamp (left, just above the keys)
        if s.labels.pedal && lay.kb_h > 0.0 {
            if out.overlay_from.is_none() {
                out.begin_overlay(Blend::Alpha);
            } else {
                out.begin(Blend::Alpha);
            }
            let u = (lay.h / 800.0).clamp(0.6, 2.5);
            let age = ((now - self.pedal_t) as f32).max(0.0);
            let k = if self.sustain { (age / 0.06).min(1.0) } else { 1.0 - (age / 0.18).min(1.0) };
            let depth = self.depth.iter().max().map_or(0.0, |&d| d as f32 / 127.0);
            let half = s.audio.half_pedal;
            // a continuous pedal fills the light as far as it's pressed
            let k = if half { 0.0 } else { k };
            let (w, h) = (58.0 * u, 22.0 * u);
            let x = 14.0 * u;
            let y = if lay.bottom { lay.edge - 14.0 * u - h } else { lay.edge + 14.0 * u };
            let on = [1.0, 0.78, 0.42];
            let off = [0.10, 0.10, 0.12];
            let c = lerp3(off, scale3(on, 1.3), k);
            out.push(Quad {
                rect: [x, y, w, h],
                color: [c[0], c[1], c[2], 0.55 + 0.4 * k],
                params: [h * 0.5, 10.0 * u * k, K_RECT, 0.8 * k],
                extra: [1.0, 1.0, 0.0, 0.0],
                ..Default::default()
            });
            if half && depth > 0.01 {
                let fw = w * depth;
                let c = scale3(on, 0.75 + 0.55 * depth);
                out.push(Quad {
                    rect: [x, y, fw, h],
                    color: [c[0], c[1], c[2], 0.95],
                    params: [(h * 0.5).min(fw * 0.5), 10.0 * u * depth, K_RECT, 0.8 * depth],
                    extra: [1.0, 1.0, 0.0, 0.0],
                    ..Default::default()
                });
            }
            let tc = lerp3([0.75, 0.75, 0.8], [0.08, 0.05, 0.02], if half { ((depth - 0.4) / 0.2).clamp(0.0, 1.0) } else { k });
            push_text(out, "Ped", x + w * 0.5, y + h * 0.5, 14.0 * u, tc, 0.95, 0.0);
        }
        if let Some(pl) = player {
            let h = sheet_height(s, lay, player);
            if h > 0.0 {
                match pl.song.score.as_deref().filter(|_| page_view(s, pl)) {
                    Some(sc) => {
                        let top = if lay.bottom { 0.0 } else { lay.h - h };
                        crate::page::draw(s, lay, pl, sc, learn, top, top + h, out);
                    }
                    None => draw_sheet(s, lay, pl, learn, out),
                }
            }
        }
        if let (Some(l), Some(pl)) = (learn, player) {
            self.draw_learn(now, s, lay, l, pl, out);
        }
    }

    /// The case in front of the keys, then the hands with their shadows. `now` is the video's clock;
    /// the rig runs on the song's.
    fn draw_hands(&self, now: f64, s: &Settings, lay: &Layout, rig: &HandsOn, out: &mut DrawList) {
        if !lay.bottom || lay.kb_h <= 0.0 {
            return;
        }
        out.begin(Blend::Alpha);
        let front = lay.edge + lay.kb_h;
        // dark lacquer, catching a little light along its top edge
        out.push(Quad {
            rect: [0.0, front, lay.w, lay.h - front],
            color: [0.014, 0.0135, 0.016, 1.0],
            params: [0.0, 0.0, K_BG, 0.0],
            extra: [0.002, 0.002, 0.003, 0.0],
            ..Default::default()
        });
        for (y, h, k) in [(front, 5.0, 0.0), (front + 5.0, 2.0, 0.05)] {
            out.push(Quad {
                rect: [0.0, y, lay.w, h],
                color: [k, k, k * 1.1, 1.0],
                params: [0.0, 0.0, K_RECT, 0.0],
                extra: [1.0, 1.0, 0.0, 0.0],
                ..Default::default()
            });
        }
        let ppm = lay.ww / crate::hands::KEY_MM;
        let light = |l: &crate::hands::Lit| -> [f32; 3] {
            if l.amount <= 0.0 {
                return [0.0; 3];
            }
            let c = match s.keys.press_colors.iter().filter(|c| !c.trim().is_empty()).nth(1) {
                Some(c) => hex(c),
                None => note_color(s, l.pitch, 110, 0),
            };
            let m = c[0].max(c[1]).max(c[2]).max(1e-3);
            scale3(c, (0.35 + 0.65 * l.vel) / m)
        };
        let (packed, areas) = rig.rig.pack(now - rig.lead, front, ppm, rig.ghost, rig.skin, rig.sleeve, &light);
        for kind in [K_HAND_SHADOW, K_HAND] {
            for (h, a) in areas.iter().enumerate() {
                let Some([x0, y0, x1, y1]) = *a else { continue };
                // shadows fall down and to the right
                let grow = if kind == K_HAND_SHADOW { 60.0 * ppm } else { 0.0 };
                let (x0, y0) = (x0.max(0.0), y0.max(0.0));
                let (x1, y1) = ((x1 + grow).min(lay.w), (y1 + grow).min(lay.h));
                if x1 <= x0 || y1 <= y0 {
                    continue;
                }
                let alpha = if kind == K_HAND_SHADOW && rig.ghost { 0.35 } else { 1.0 };
                out.push(Quad {
                    rect: [x0, y0, x1 - x0, y1 - y0],
                    color: [1.0, 1.0, 1.0, alpha],
                    params: [(h * crate::hands::HAND_VECS) as f32, 0.0, kind, 0.0],
                    ..Default::default()
                });
            }
        }
        out.hands = Some(Box::new(packed));
    }

    /// Learning mode overlay: hit feedback above the keys, the running score, end-of-song results.
    fn draw_learn(&self, now: f64, s: &Settings, lay: &Layout, l: &Learn, pl: &Player, out: &mut DrawList) {
        if out.overlay_from.is_none() {
            out.begin_overlay(Blend::Alpha);
        } else {
            out.begin(Blend::Alpha);
        }
        let u = (lay.h / 800.0).clamp(0.6, 2.5); // text scale
        let ww = lay.ww;
        if s.learn.show_score {
            for p in &l.popups {
                if lay.key_w[p.pitch as usize] <= 0.0 {
                    continue;
                }
                let age = (now - p.t0) as f32;
                let a = (1.0 - age / 0.9).clamp(0.0, 1.0).powf(0.7);
                let rise = 18.0 * u + age * 50.0 * u;
                let size = if p.text.len() <= 2 { 26.0 * u } else { (13.0 * u).max(ww * 0.5) };
                let y = lay.edge + lay.away() * rise;
                push_text(out, p.text, lay.center(p.pitch), y, size, scale3(p.color, 1.3), a, 0.6);
            }
        }
        let t = l.tally;
        let pct = |v: f32| format!("{:.0}%", (v * 100.0).clamp(0.0, 100.0));
        let speed = s.playback.speed;
        let wait = l.mode == crate::learn::Mode::Wait;
        let sheet = sheet_height(s, lay, Some(pl));
        // the printed page can fill the note area: then the score sits on the page, on a dark card
        let on_page = lay.area - sheet < 200.0 * u;
        let (top, room) = if on_page {
            (if lay.bottom { 0.0 } else { lay.h - sheet }, sheet)
        } else {
            (if lay.bottom { sheet } else { lay.kb_h }, lay.area - sheet)
        };
        if s.learn.show_score && !l.results {
            // top-right corner, small and quiet
            let x = lay.w - 150.0 * u;
            let mut y = top + 74.0 * u;
            if on_page {
                let lines = 3.0 + l.review as u8 as f32 + (wait && l.waiting) as u8 as f32;
                let h = 62.0 * u + (lines - 2.0) * 22.0 * u;
                y = top + 34.0 * u;
                out.push(Quad {
                    rect: [x - 110.0 * u, y - 26.0 * u, 220.0 * u, h],
                    color: [0.02, 0.022, 0.035, 0.86],
                    params: [12.0 * u, 0.0, K_RECT, 0.0],
                    extra: [1.0, 1.0, 0.0, 0.0],
                    ..Default::default()
                });
            }
            let white = [1.15, 1.15, 1.2];
            let dim = [0.7, 0.72, 0.78];
            push_text(out, &pct(t.accuracy()), x, y, 30.0 * u, white, 0.95, 0.5);
            y += 30.0 * u;
            let line = if wait {
                format!("{} chords  {} wrong", t.perfect + t.good, t.wrong)
            } else {
                format!("{} perfect  {} good  {} miss", t.perfect, t.good, t.missed)
            };
            push_text(out, &line, x, y, 12.5 * u, dim, 0.9, 0.5);
            y += 20.0 * u;
            let line = format!("streak {}   speed {:.0}%", l.streak, speed * 100.0);
            push_text(out, &line, x, y, 12.5 * u, dim, 0.9, 0.5);
            if l.review {
                y += 22.0 * u;
                push_text(out, "replaying your take", x, y, 12.5 * u, PERFECT_TEXT, 0.85, 0.5);
            }
            if wait && l.waiting {
                y += 22.0 * u;
                push_text(out, "waiting for you", x, y, 12.5 * u, PERFECT_TEXT, 0.6 + 0.3 * (now as f32 * 4.0).sin().abs(), 0.5);
            }
        }
        if let Some((msg, t0)) = &l.banner {
            let age = (now - t0) as f32;
            if age < 2.5 && !l.results {
                let a = (1.0 - ((age - 2.0) / 0.5).max(0.0)).min(age * 6.0).clamp(0.0, 1.0);
                let y = top + room * 0.3;
                if on_page {
                    let w = text_width(msg, 22.0 * u) + 40.0 * u;
                    out.push(Quad {
                        rect: [lay.w * 0.5 - w * 0.5, y - 22.0 * u, w, 44.0 * u],
                        color: [0.02, 0.022, 0.035, 0.86 * a],
                        params: [12.0 * u, 0.0, K_RECT, 0.0],
                        extra: [1.0, 1.0, 0.0, 0.0],
                        ..Default::default()
                    });
                }
                push_text(out, msg, lay.w * 0.5, y, 22.0 * u, [1.2, 1.2, 1.25], a, 0.6);
            }
        }
        if l.results {
            // end of song: a quiet card in the middle of the note area
            let cx = lay.w * 0.5;
            let cy = top + room * 0.45;
            let (cw, ch) = (420.0 * u, 250.0 * u);
            out.push(Quad {
                rect: [cx - cw * 0.5, cy - ch * 0.5, cw, ch],
                color: [0.01, 0.012, 0.02, 0.82],
                params: [18.0 * u, 0.0, K_RECT, 0.0],
                extra: [1.0, 1.0, 0.0, 0.0],
                ..Default::default()
            });
            let white = [1.2, 1.2, 1.25];
            let dim = [0.72, 0.74, 0.8];
            let mut y = cy - ch * 0.5 + 40.0 * u;
            push_text(out, &pl.song.name.replace(".mid", ""), cx, y, 15.0 * u, dim, 1.0, 0.0);
            y += 56.0 * u;
            push_text(out, &pct(t.accuracy()), cx, y, 56.0 * u, white, 1.0, 0.0);
            y += 50.0 * u;
            let line = if wait {
                format!("{} first try  {} with mistakes  {} wrong keys", t.perfect, t.good, t.wrong)
            } else {
                format!("{} perfect  {} good  {} missed  {} wrong", t.perfect, t.good, t.missed, t.wrong)
            };
            push_text(out, &line, cx, y, 14.0 * u, white, 1.0, 0.0);
            y += 28.0 * u;
            push_text(out, &format!("best streak {}   speed {:.0}%", l.best_streak, speed * 100.0), cx, y, 14.0 * u, dim, 1.0, 0.0);
            y += 40.0 * u;
            let hint = if l.take.is_empty() { "Space: play again" } else { "Space: play again   \u{b7}   Enter: watch your take" };
            push_text(out, hint, cx, y, 13.0 * u, PERFECT_TEXT, 0.9, 0.0);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn push_note(
        &self,
        out: &mut DrawList,
        s: &Settings,
        lay: &Layout,
        p: u8,
        d0: f32,
        d1: f32,
        col: [f32; 3],
        k: f32,
        a_near: f32,
        a_far: f32,
        mat: [f32; 3],
    ) {
        let n = &s.notes;
        let gap = n.gap.max(0.0);
        let x = lay.key_x[p as usize] + gap;
        let w = (lay.key_w[p as usize] - 2.0 * gap).max(1.0);
        let rect = lay.span_rect(x, w, d0, d1);
        // uv.y = 0 at the top of the rect
        let (a_top, a_bot) = if lay.bottom { (a_far, a_near) } else { (a_near, a_far) };
        let grad = n.gradient.clamp(0.0, 1.0) * if lay.bottom { 1.0 } else { -1.0 };
        out.begin(Blend::Alpha);
        out.push(Quad {
            rect,
            color: [col[0] * k, col[1] * k, col[2] * k, 1.0],
            params: [n.corner_radius, n.glow_size, K_RECT, n.glow_strength],
            extra: [a_top, a_bot, n.edge_highlight, grad],
            extra2: [n.outline.max(0.0), n.outline_brightness, note_style(&n.style), n.style_amount],
            extra3: [mat[0], mat[1], mat[2], lay.edge.max(0.5)],
        });
    }

    /// Smoke sources: each held key breathes colored smoke upward; note-ons add a puff;
    /// rising notes drag the smoke along with them.
    fn smoke_splats(&self, now: f64, s: &Settings, lay: &Layout, out: &mut DrawList) {
        let sm = &s.smoke;
        let ink = sm.mode.eq_ignore_ascii_case("ink");
        let dt = self.dt.clamp(0.001, 0.05);
        let away = lay.away();
        let kw = lay.ww;
        let t = now as f32;
        for p in 0..128u8 {
            let Some(h) = self.live[p as usize].or(self.file[p as usize]) else { continue };
            if lay.key_w[p as usize] <= 0.0 {
                continue;
            }
            let v = h.vel as f32 / 127.0;
            let mut col = note_color(s, p, h.vel.max(60), h.ch);
            if ink {
                // ink density must not depend on how dark the note color is
                let m = col[0].max(col[1]).max(col[2]).max(1e-3);
                col = scale3(col, 1.0 / m);
            }
            let age = (now - h.since) as f32;
            let fade_in = (age * 12.0).min(1.0);
            let cx = lay.center(p) + (t * 7.0 + p as f32).sin() * kw * 0.12;
            let r = kw * sm.size.max(0.1) * 0.5;
            let y = lay.edge + away * r * 0.6;
            let wob = (t * 3.1 + p as f32 * 1.7).sin() * sm.speed * 0.12;
            out.vel_splats.push(Splat {
                pos_r: [cx, y, r, r * 1.3],
                value: [wob, away * sm.speed * (0.6 + 0.4 * v), 0.0, (1.0 - (-dt * 14.0).exp()) * fade_in],
            });
            let amt = sm.amount * (0.35 + 0.65 * v) * dt * 6.0 * fade_in;
            out.dye_splats.push(Splat { pos_r: [cx, y, r * 0.9, r * 1.1], value: [col[0] * amt, col[1] * amt, col[2] * amt, 0.0] });
        }
        for &(p, v, col) in &self.bursts {
            let col = if ink { scale3(col, 1.0 / col[0].max(col[1]).max(col[2]).max(1e-3)) } else { col };
            let cx = lay.center(p);
            let r = kw * sm.size.max(0.1) * 0.8;
            let y = lay.edge + away * r * 0.5;
            let b = sm.burst * (0.3 + 0.7 * v);
            out.vel_splats.push(Splat { pos_r: [cx, y, r * 1.2, r], value: [0.0, away * sm.speed * 1.6 * b, 0.0, 0.0] });
            let a = sm.amount * b * 0.45;
            out.dye_splats.push(Splat { pos_r: [cx, y, r, r], value: [col[0] * a, col[1] * a, col[2] * a, 0.0] });
        }
        if sm.notes_stir && s.notes.enabled {
            let speed = s.notes.speed.max(1.0);
            for sp in &self.spans {
                if lay.key_w[sp.pitch as usize] <= 0.0 {
                    continue;
                }
                // the leading end of a rising note, while it is on screen
                let d1 = (now - sp.start) as f32 * speed;
                if d1 > lay.area {
                    continue;
                }
                let x = lay.center(sp.pitch);
                let y = lay.edge + away * d1;
                let r = lay.key_w[sp.pitch as usize] * 0.9;
                out.vel_splats.push(Splat {
                    pos_r: [x, y, r, r * 2.0],
                    value: [0.0, away * speed, 0.0, 1.0 - (-dt * 6.0).exp()],
                });
            }
        }
    }
}

/// A divergence-free swirling current (the curl of a few drifting waves): particles carried by it
/// gather into smooth wisps and filaments instead of spreading out evenly. Returns roughly unit size.
fn flow_field(x: f32, y: f32, t: f32) -> (f32, f32) {
    // (kx, ky, speed, phase, amplitude): two scales, directions spread around the circle
    const W: [(f32, f32, f32, f32, f32); 5] = [
        (0.91, 0.42, 0.7, 0.0, 1.0),
        (-0.38, 0.93, -0.5, 1.7, 0.9),
        (0.55, -0.83, 0.9, 4.1, 0.8),
        (1.93, 1.12, -1.3, 2.3, 0.45),
        (-1.41, 1.74, 1.1, 5.2, 0.4),
    ];
    // one slow warp shared by all the waves, so the pattern doesn't look like a regular grid
    let warp = 0.8 * (x * 0.37 - y * 0.41 + t * 0.3).sin();
    let (mut dx, mut dy) = (0.0f32, 0.0f32);
    for (kx, ky, sp, ph, a) in W {
        let c = (kx * x + ky * y + sp * t + ph + warp).cos() * a;
        dx += kx * c;
        dy += ky * c;
    }
    // curl of the stream function: (d/dy, -d/dx)
    (dy * 0.45, -dx * 0.45)
}

fn note_style(s: &str) -> f32 {
    match s.to_lowercase().as_str() {
        "neon" => 1.0,
        "glass" => 2.0,
        "gem" => 3.0,
        "hollow" => 4.0,
        "comet" => 5.0,
        "bubble" => 6.0,
        _ => 0.0,
    }
}

/// White-hot to orange to deep red as a particle ages (lf = 1 at birth, 0 at death).
fn fire_color(lf: f32) -> [f32; 3] {
    let stops = [(0.0, [0.25, 0.02, 0.01]), (0.35, [0.9, 0.12, 0.02]), (0.7, [1.0, 0.45, 0.08]), (1.0, [1.0, 0.9, 0.6])];
    for w in stops.windows(2) {
        let (a, ca) = w[0];
        let (b, cb) = w[1];
        if lf <= b {
            return lerp3(ca, cb, ((lf - a) / (b - a)).clamp(0.0, 1.0));
        }
    }
    stops[3].1
}

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

const PERFECT_TEXT: [f32; 3] = [1.2, 1.0, 0.55];

/// Note name for a label, e.g. "C", "C#", "Db4", "Sol".
pub fn note_name(p: u8, l: &crate::settings::LabelsCfg) -> String {
    const SHARP: [(u8, bool); 12] = [(0, false), (0, true), (1, false), (1, true), (2, false), (3, false), (3, true), (4, false), (4, true), (5, false), (5, true), (6, false)];
    const FLAT: [(u8, bool); 12] = [(0, false), (1, true), (1, false), (2, true), (2, false), (3, false), (4, true), (4, false), (5, true), (5, false), (6, true), (6, false)];
    let flats = l.accidentals.eq_ignore_ascii_case("flats");
    let (deg, acc) = if flats { FLAT[(p % 12) as usize] } else { SHARP[(p % 12) as usize] };
    let solfege = l.naming.eq_ignore_ascii_case("solfege");
    let base = if solfege {
        ["Do", "Re", "Mi", "Fa", "Sol", "La", "Si"][deg as usize]
    } else {
        ["C", "D", "E", "F", "G", "A", "B"][deg as usize]
    };
    let mut out = String::from(base);
    if acc {
        out.push(if flats { '\u{266d}' } else { '#' });
    }
    if l.octave {
        let oct = p as i32 / 12 - 1;
        out.push_str(&oct.to_string());
    }
    out
}

/// Height of the sheet-music strip (0 when off or no song is loaded).
pub fn sheet_height(s: &Settings, lay: &Layout, player: Option<&Player>) -> f32 {
    let Some(pl) = player.filter(|_| s.learn.sheet_music) else { return 0.0 };
    if page_view(s, pl) {
        return (lay.area * s.learn.page_height.clamp(0.3, 1.0)).round();
    }
    sheet_space(lay) * 18.5
}

/// The printed page (rather than the scrolling staff), when the song has printed music.
fn page_view(s: &Settings, pl: &Player) -> bool {
    s.learn.sheet_view != "staff" && pl.song.score.as_ref().is_some_and(|sc| !sc.measures.is_empty())
}

/// Distance between two staff lines.
fn sheet_space(lay: &Layout) -> f32 {
    (lay.h / 800.0).clamp(0.6, 2.5) * 10.0
}

/// A scrolling grand staff: upcoming notes slide toward a playhead, placed in time like a piano
/// roll (no rhythm spelling), right hand on the treble staff, left hand on the bass staff.
fn draw_sheet(s: &Settings, lay: &Layout, pl: &Player, learn: Option<&Learn>, out: &mut DrawList) {
    let sp = sheet_space(lay);
    let h = sp * 18.5;
    let y0 = if lay.bottom { 0.0 } else { lay.h - h };
    if out.overlay_from.is_none() {
        out.begin_overlay(Blend::Alpha);
    } else {
        out.begin(Blend::Alpha);
    }
    let rect = |out: &mut DrawList, x: f32, y: f32, w: f32, hh: f32, c: [f32; 3], a: f32, r: f32| {
        out.push(Quad {
            rect: [x, y, w, hh],
            color: [c[0], c[1], c[2], a],
            params: [r, 0.0, K_RECT, 0.0],
            extra: [1.0, 1.0, 0.0, 0.0],
            ..Default::default()
        });
    };
    // panel
    out.glow_mask = Some((y0, y0 + h));
    rect(out, 0.0, y0, lay.w, h, [0.012, 0.012, 0.02], 1.0, 0.0);
    rect(out, 0.0, if lay.bottom { y0 + h - 1.0 } else { y0 }, lay.w, 1.0, [0.25, 0.25, 0.32], 0.8, 0.0);
    // staff geometry: treble bottom line E4 (diatonic 30), bass bottom line G2 (diatonic 18)
    let treble_bottom = y0 + sp * 7.0;
    let bass_bottom = y0 + sp * 15.0;
    let ink = [0.55, 0.56, 0.62];
    let x_left = sp * 1.2;
    let clef_w = sp * 5.0;
    for i in 0..5 {
        let yt = treble_bottom - i as f32 * sp;
        let yb = bass_bottom - i as f32 * sp;
        rect(out, x_left, yt - 0.6, lay.w - x_left, 1.2, ink, 0.7, 0.0);
        rect(out, x_left, yb - 0.6, lay.w - x_left, 1.2, ink, 0.7, 0.0);
    }
    // system bar on the left and the clefs
    rect(out, x_left, treble_bottom - 4.0 * sp, 1.6, bass_bottom - treble_bottom + 4.0 * sp, ink, 0.9, 0.0);
    push_clef(out, '\u{1d11e}', x_left + sp * 2.2, treble_bottom - 1.9 * sp, sp * 7.6, [0.85, 0.85, 0.9]);
    push_clef(out, '\u{1d122}', x_left + sp * 2.2, bass_bottom - 2.6 * sp, sp * 3.6, [0.85, 0.85, 0.9]);
    // time axis
    let play_x = x_left + clef_w + sp * 6.0;
    let ahead = s.learn.sheet_seconds.clamp(1.0, 30.0) as f64;
    let px_s = ((lay.w - play_x) as f64 / ahead) as f32;
    let behind = ((play_x - x_left - clef_w) / px_s) as f64;
    let pos = pl.pos;
    let xt = |t: f64| play_x + ((t - pos) as f32) * px_s;
    let fade_in = |x: f32| ((x - (x_left + clef_w)) / (sp * 2.0)).clamp(0.0, 1.0);
    // bar lines from the song's beat grid
    for &(t, down) in &pl.song.beats {
        if !down || t < pos - behind || t > pos + ahead {
            continue;
        }
        let x = xt(t);
        let a = fade_in(x) * 0.6;
        if a > 0.0 {
            rect(out, x - 0.6, treble_bottom - 4.0 * sp, 1.2, 4.0 * sp, ink, a, 0.0);
            rect(out, x - 0.6, bass_bottom - 4.0 * sp, 1.2, 4.0 * sp, ink, a, 0.0);
        }
    }
    // playhead
    rect(out, play_x - 1.0, y0 + sp * 1.0, 2.0, h - sp * 2.0, [1.0, 0.85, 0.5], 0.75, 1.0);
    let flats = s.labels.accidentals.eq_ignore_ascii_case("flats");
    const SHARP: [(i32, i32); 12] = [(0, 0), (0, 1), (1, 0), (1, 1), (2, 0), (3, 0), (3, 1), (4, 0), (4, 1), (5, 0), (5, 1), (6, 0)];
    const FLAT: [(i32, i32); 12] = [(0, 0), (1, -1), (1, 0), (2, -1), (2, 0), (3, 0), (4, -1), (4, 0), (5, -1), (5, 0), (6, -1), (6, 0)];
    let first = pl.song.notes.partition_point(|n| n.end < pos - behind);
    for (i, n) in pl.song.notes.iter().enumerate().skip(first) {
        if n.start > pos + ahead {
            break;
        }
        if n.end < pos - behind {
            continue;
        }
        let (deg, acc) = if flats { FLAT[(n.pitch % 12) as usize] } else { SHARP[(n.pitch % 12) as usize] };
        let dia = (n.pitch as i32 / 12 - 1) * 7 + deg;
        let right = match learn {
            Some(l) => l.hand_of(n.track, n.ch, n.pitch) == 1,
            None => n.pitch >= 60,
        };
        let (bottom_line, staff_bottom) = if right { (30, treble_bottom) } else { (18, bass_bottom) };
        let y = staff_bottom - (dia - bottom_line) as f32 * sp * 0.5;
        let x = xt(n.start);
        let x1 = xt(n.end);
        let a = fade_in(x);
        if a <= 0.0 && x1 < x_left + clef_w {
            continue;
        }
        let x = x.max(x_left + clef_w);
        let played = n.start <= pos;
        let col = note_color(s, n.pitch, n.vel.max(90), n.ch);
        let mut head = if played { lerp3(col, [1.0, 1.0, 1.0], 0.25) } else { lerp3(col, [1.0, 1.0, 1.0], 0.55) };
        let mut ha = a;
        if let Some(l) = learn {
            if l.active() && !l.target.get(i).copied().unwrap_or(true) {
                ha *= 0.4; // the part you aren't playing
            }
            if l.grade.get(i).is_some_and(|g| *g == crate::learn::Grade::Missed) {
                head = [0.35, 0.35, 0.38];
            }
        }
        // ledger lines
        let top_line = bottom_line + 8;
        let mut lines = Vec::new();
        let mut d = bottom_line - 2;
        while d >= dia {
            lines.push(d);
            d -= 2;
        }
        let mut d = top_line + 2;
        while d <= dia {
            lines.push(d);
            d += 2;
        }
        for d in lines {
            let ly = staff_bottom - (d - bottom_line) as f32 * sp * 0.5;
            rect(out, x - sp * 0.95, ly - 0.6, sp * 1.9, 1.2, ink, ha * 0.9, 0.0);
        }
        // how long it sounds
        if x1 > x + sp * 0.8 {
            rect(out, x, y - sp * 0.16, x1 - x, sp * 0.32, col, ha * 0.45, sp * 0.16);
        }
        // note head and accidental
        rect(out, x - sp * 0.62, y - sp * 0.45, sp * 1.24, sp * 0.9, head, ha, sp * 0.45);
        if acc != 0 {
            let g = if acc > 0 { "\u{266f}" } else { "\u{266d}" };
            push_text(out, g, x - sp * 1.35, y - sp * 0.25, sp * 1.9, lerp3(head, [1.0; 3], 0.2), ha, 0.0);
        }
        if s.learn.fingers && n.finger > 0 {
            let fy = if right { y - sp * 1.3 } else { y.max(staff_bottom) + sp * 1.2 };
            push_text(out, &n.finger.to_string(), x, fy, sp * 1.3, [0.62, 0.76, 1.0], ha, 0.0);
        }
    }
}

/// A clef from the glyph atlas, `height` px tall, centered on (cx, cy).
fn push_clef(out: &mut DrawList, ch: char, cx: f32, cy: f32, height: f32, col: [f32; 3]) {
    push_sym(out, ch, cx, cy, height, col, 0.95);
}

/// A music symbol from the glyph atlas (clef, rest, note head), `height` px tall, centered on (cx, cy).
pub(crate) fn push_sym(out: &mut DrawList, ch: char, cx: f32, cy: f32, height: f32, col: [f32; 3], alpha: f32) {
    use crate::gfx::glyphs::{ATLAS_H, ATLAS_W, CELL, COLS, SPREAD_EM, CELL_EM};
    let Some((i, frac)) = glyph(ch) else { return };
    let cell = height / frac.max(0.05);
    let (cu, cv) = (CELL / ATLAS_W as f32, CELL / ATLAS_H as f32);
    let (col_i, row_i) = ((i as u32 % COLS) as f32, (i as u32 / COLS) as f32);
    // the field's spread scales with the cell like a glyph of size cell / CELL_EM
    let aa = 0.32 / (SPREAD_EM * cell / CELL_EM).max(0.5);
    out.push(Quad {
        rect: [cx - cell * 0.5, cy - cell * 0.5, cell, cell],
        color: [col[0], col[1], col[2], alpha],
        params: [aa, 0.0, K_GLYPH, 0.0],
        extra: [col_i * cu, row_i * cv, cu, cv],
        ..Default::default()
    });
}

pub(crate) fn glyph(ch: char) -> Option<(usize, f32)> {
    crate::gfx::glyphs::GLYPHS.iter().position(|g| g.0 == ch).map(|i| (i, crate::gfx::glyphs::GLYPHS[i].1))
}

/// Width in px of a label at this font size.
pub(crate) fn text_width(text: &str, size: f32) -> f32 {
    text.chars().map(|c| glyph(c).map_or(0.3, |g| g.1)).sum::<f32>() * size
}

/// Draw a label centered on (cx, cy). size = font size in px; halo darkens behind the letters.
pub(crate) fn push_text(out: &mut DrawList, text: &str, cx: f32, cy: f32, size: f32, col: [f32; 3], alpha: f32, halo: f32) {
    use crate::gfx::glyphs::{ATLAS_H, ATLAS_W, CELL, CELL_EM, COLS, ORIGIN_EM, SPREAD_EM};
    let mut pen = cx - text_width(text, size) * 0.5;
    let base = cy + size * 0.36; // cap height is about 0.72 em
    let (cu, cv) = (CELL / ATLAS_W as f32, CELL / ATLAS_H as f32);
    let cell = CELL_EM * size;
    let aa = 0.32 / (SPREAD_EM * size).max(0.5);
    for ch in text.chars() {
        let Some((i, adv)) = glyph(ch) else {
            pen += 0.3 * size;
            continue;
        };
        let (col_i, row_i) = ((i as u32 % COLS) as f32, (i as u32 / COLS) as f32);
        out.push(Quad {
            rect: [pen - ORIGIN_EM[0] * size, base - ORIGIN_EM[1] * size, cell, cell],
            color: [col[0], col[1], col[2], alpha],
            params: [aa, 0.0, K_GLYPH, halo],
            extra: [col_i * cu, row_i * cv, cu, cv],
            ..Default::default()
        });
        pen += adv * size;
    }
}
